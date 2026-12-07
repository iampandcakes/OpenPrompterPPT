// network.rs
//
// Lets two laptops share one teleprompter.
//
//   "host"    the laptop running PowerPoint. It sends everything the bridge
//             reports (slide, notes, builds, video time, focus) to the
//             display laptops, and passes their slide commands on.
//   "display" the laptop that shows the notes. It gets everything from the
//             host instead of running its own bridge, and sends slide
//             commands (next, previous, go to) back to the host.
//
// They talk over a TCP connection, one line of JSON at a time (the same
// lines the bridge prints). The host only accepts connections from addresses
// on a local network.
//
// The link is encrypted (see secure.rs). The pairing code is never sent:
//
//   display -> host   {"type":"hello","version":2,"pake":"..."}   (plain)
//   host -> display   {"type":"hello2","version":2,"pake":"..."}  (plain)
//
// Those two lines let both laptops work out the same secret key, but only if
// they used the same code. Everything after that is sealed, one message per
// line: the display's first message says who it is, and the host's first
// reply is "welcome". If either one cannot be opened, the codes differ.
// Someone watching the network sees nothing readable, and cannot change,
// repeat or reorder messages without the link ending.
//
// This file does not use Tauri. The rest of the app gives it "hooks" for
// the few things it needs, which also lets it be tested on its own.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::secure::{Cipher, Handshake};

pub const DEFAULT_PORT: u16 = 9100;
pub const MIN_CODE_LENGTH: usize = 6;
const MAX_CLIENTS: usize = 8;
// The most a display may send the host in one line (before the link is trusted
// and after: commands and pings are tiny).
const MAX_HELLO_BYTES: u64 = 8192;
// The most the host may send in one line (notes can be long). Sealed text is
// twice as long as the message because it is written in hex.
const MAX_FRAME_BYTES: u64 = 16 * 1024 * 1024;
const PROTOCOL_VERSION: u32 = 2;

// Too many wrong codes from one address locks that address out for a while.
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------
// What the rest of the app gives us, and what we are told to do
// ---------------------------------------------------------------------

#[derive(Clone)]
pub struct Hooks {
    // Tells the app something: (event name, text). Used for "bridge-event"
    // (the same lines the bridge prints) and "net-status".
    pub event: Arc<dyn Fn(&str, &str) + Send + Sync>,
    // Sends a command to the PowerPoint bridge, such as "next" or "goto 5".
    pub bridge_command: Arc<dyn Fn(&str) + Send + Sync>,
    // Opens or closes a Word / PDF script on the host, such as
    // "document:toggle" (see document_command_for).
    pub document_command: Arc<dyn Fn(&str) + Send + Sync>,
    // Stops this laptop's own bridge (a display does not run one).
    pub stop_bridge: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Config {
    pub role: String, // "standalone", "host" or "display"
    pub port: u16,
    pub code: String,
    pub address: String, // the host's address, when this is a display
    pub name: String,    // this laptop's name, shown to the host
}

const ROLE_STANDALONE: u8 = 0;
const ROLE_HOST: u8 = 1;
const ROLE_DISPLAY: u8 = 2;

static GENERATION: AtomicU64 = AtomicU64::new(0);
static ROLE: AtomicU8 = AtomicU8::new(ROLE_STANDALONE);

// The sending end of one encrypted link. The counter inside the cipher must
// only ever be used by one writer at a time, so a Sender always sits behind
// a lock (CLIENTS on the host, REMOTE on the display).
struct Sender {
    stream: TcpStream,
    cipher: Cipher,
}

impl Sender {
    fn send(&mut self, line: &str) -> std::io::Result<()> {
        let sealed = self.cipher.seal(line);
        self.stream.write_all(format!("{sealed}\n").as_bytes())
    }

    fn close(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

struct Client {
    id: u64,
    #[allow(dead_code)]
    name: String,
    sender: Sender,
}

static CLIENTS: Mutex<Vec<Client>> = Mutex::new(Vec::new());
static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(1);
// The latest line of each kind, so a display that joins late gets the
// current slide straight away instead of waiting for the next change.
static LAST_LINES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
static REMOTE: Mutex<Option<Sender>> = Mutex::new(None);
static STATUS: Mutex<String> = Mutex::new(String::new());
static FAILURES: Mutex<Option<HashMap<IpAddr, (u32, Instant)>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub fn is_display() -> bool {
    ROLE.load(Ordering::SeqCst) == ROLE_DISPLAY
}

#[allow(dead_code)]
pub fn is_host() -> bool {
    ROLE.load(Ordering::SeqCst) == ROLE_HOST
}

// ---------------------------------------------------------------------
// Small pure helpers (these are the parts with tests)
// ---------------------------------------------------------------------

// Is this address on a local network (your own router), not the internet?
pub fn is_local_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_address(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || (first & 0xfe00) == 0xfc00 // unique local, fc00::/7
                || (first & 0xffc0) == 0xfe80 // link local, fe80::/10
        }
    }
}

// Compares two texts without stopping at the first difference, so the time
// taken does not give away how much of the code was right.
#[cfg(test)]
pub fn same_code(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let mut difference: u32 = (a.len() != b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = *a.get(i).unwrap_or(&0);
        let y = *b.get(i).unwrap_or(&0);
        difference |= (x ^ y) as u32;
    }
    difference == 0
}

pub fn code_is_usable(code: &str) -> bool {
    code.trim().chars().count() >= MIN_CODE_LENGTH
}

// A display may only ask the host for slide changes. Returns the command
// the bridge understands ("next", "previous", "goto 5"), or None.
pub fn bridge_command_for(command: &str) -> Option<String> {
    match command {
        "slide:next" => Some("next".to_string()),
        "slide:previous" => Some("previous".to_string()),
        _ => {
            let number = command.strip_prefix("slide:goto:")?;
            if !number.is_empty() && number.len() <= 5 && number.chars().all(|c| c.is_ascii_digit()) {
                Some(format!("goto {number}"))
            } else {
                None
            }
        }
    }
}

// A display may also open or close the host's Word / PDF script, but only by
// these commands: never a file path. Returns the command, or None.
pub fn document_command_for(command: &str) -> Option<String> {
    match command {
        "document:close" | "document:toggle" => Some(command.to_string()),
        _ => {
            let number: u32 = command.strip_prefix("document:recent:")?.parse().ok()?;
            (1..=99).contains(&number).then(|| format!("document:recent:{number}"))
        }
    }
}

fn json_string(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

fn line_type(line: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    value.get("type")?.as_str().map(|s| s.to_string())
}

// ---------------------------------------------------------------------
// Status, for the page and the settings window
// ---------------------------------------------------------------------

fn client_count() -> usize {
    lock(&CLIENTS).len()
}

fn set_status(hooks: &Hooks, role: &str, state: &str, detail: &str) {
    let json = format!(
        "{{\"role\":{},\"state\":{},\"detail\":{},\"clients\":{}}}",
        json_string(role),
        json_string(state),
        json_string(detail),
        client_count()
    );
    *lock(&STATUS) = json.clone();
    (hooks.event)("net-status", &json);
}

pub fn status_json() -> String {
    let status = lock(&STATUS).clone();
    if status.is_empty() {
        "{\"role\":\"standalone\",\"state\":\"off\",\"detail\":\"\",\"clients\":0}".to_string()
    } else {
        status
    }
}

// Tells the teleprompter page about the link, in the same form as the
// bridge's own status lines, so the page shows it the same way.
fn link_status(hooks: &Hooks, state: &str) {
    (hooks.event)(
        "bridge-event",
        &format!("{{\"type\":\"status\",\"state\":\"{state}\"}}"),
    );
}

// This laptop's address on the local network, if it has one.
pub fn local_addresses() -> Vec<String> {
    let mut found = Vec::new();
    // Nothing is sent. Connecting a UDP socket only asks the system which
    // address it would use to reach the network.
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("192.0.2.1:9").is_ok() {
            if let Ok(address) = socket.local_addr() {
                found.push(address.ip().to_string());
            }
        }
    }
    found
}

// ---------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------

// Called for every line the bridge prints. Passes it on to every display.
pub fn broadcast(line: &str) {
    if ROLE.load(Ordering::SeqCst) != ROLE_HOST {
        return;
    }

    // Remember it, so a display that joins later gets the current state.
    {
        let kind = line_type(line).unwrap_or_default();
        let mut guard = lock(&LAST_LINES);
        let map = guard.get_or_insert_with(HashMap::new);
        match kind.as_str() {
            "slide" | "status" => {
                map.insert("main".to_string(), line.to_string());
                if kind == "status" {
                    // No deck, so no builds or video either.
                    map.remove("clicks");
                    map.remove("video");
                }
            }
            "" => {}
            other => {
                map.insert(other.to_string(), line.to_string());
            }
        }
    }

    let mut clients = lock(&CLIENTS);
    clients.retain_mut(|client| {
        let ok = client.sender.send(line).is_ok();
        if !ok {
            client.sender.close();
        }
        ok
    });
}

fn is_locked_out(ip: IpAddr) -> bool {
    let mut guard = lock(&FAILURES);
    let map = guard.get_or_insert_with(HashMap::new);
    match map.get(&ip) {
        Some((count, since)) if since.elapsed() < LOCKOUT => *count >= MAX_FAILURES,
        Some(_) => {
            map.remove(&ip);
            false
        }
        None => false,
    }
}

fn record_failure(ip: IpAddr) {
    let mut guard = lock(&FAILURES);
    let map = guard.get_or_insert_with(HashMap::new);
    let entry = map.entry(ip).or_insert((0, Instant::now()));
    if entry.1.elapsed() >= LOCKOUT {
        *entry = (0, Instant::now());
    }
    entry.0 += 1;
}

fn clear_failures(ip: IpAddr) {
    lock(&FAILURES).get_or_insert_with(HashMap::new).remove(&ip);
}

// Reads one line, but never more than max bytes of it.
fn read_limited_line(reader: &mut BufReader<TcpStream>, max: u64) -> Option<String> {
    let mut text = String::new();
    let read = reader.by_ref().take(max).read_line(&mut text).ok()?;
    if read == 0 || !text.ends_with('\n') {
        return None;
    }
    Some(text.trim().to_string())
}

fn deny(stream: &mut TcpStream, reason: &str) {
    let _ = stream.write_all(
        format!("{{\"type\":\"denied\",\"reason\":{}}}\n", json_string(reason)).as_bytes(),
    );
}

fn handle_client(hooks: Hooks, stream: TcpStream, peer: SocketAddr, code: String, generation: u64) {
    let mut stream = stream;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);

    if !is_local_address(peer.ip()) {
        // Not on a local network. Do not even answer.
        return;
    }
    if is_locked_out(peer.ip()) {
        deny(&mut stream, "Too many wrong codes. Try again in a minute.");
        return;
    }

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);

    // Step 1 (plain): the display's half of the key exchange. No code in it.
    let hello = match read_limited_line(&mut reader, MAX_HELLO_BYTES) {
        Some(line) => line,
        None => return,
    };
    let value: serde_json::Value = match serde_json::from_str(&hello) {
        Ok(v) => v,
        Err(_) => return,
    };
    if value.get("type").and_then(|t| t.as_str()) != Some("hello") {
        return;
    }
    let their_half = match value.get("pake").and_then(|p| p.as_str()) {
        Some(half) => half.to_string(),
        None => {
            // An older display that sends the code itself. Never accept that.
            deny(
                &mut stream,
                "This display is running an older version. Update the app on both laptops.",
            );
            return;
        }
    };

    // Step 2 (plain): our half. Then both sides can work out the same key,
    // but only if the codes match.
    let handshake = Handshake::start(&code, false);
    let reply = format!(
        "{{\"type\":\"hello2\",\"version\":{PROTOCOL_VERSION},\"pake\":{}}}\n",
        json_string(&handshake.message)
    );
    if stream.write_all(reply.as_bytes()).is_err() {
        return;
    }
    let mut session = match handshake.finish(&their_half) {
        Ok(session) => session,
        Err(_) => return,
    };

    // Step 3 (sealed): the display's first message. If it will not open, the
    // display used a different code.
    let first = match read_limited_line(&mut reader, MAX_HELLO_BYTES) {
        Some(line) => line,
        None => return,
    };
    let inner = session
        .receive
        .open(&first, MAX_HELLO_BYTES as usize)
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let inner = match inner {
        Some(v) if v.get("type").and_then(|t| t.as_str()) == Some("hello") => v,
        _ => {
            record_failure(peer.ip());
            thread::sleep(Duration::from_millis(500));
            deny(&mut stream, "Wrong pairing code.");
            return;
        }
    };
    clear_failures(peer.ip());

    let name = inner
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("Display")
        .chars()
        .take(40)
        .collect::<String>();

    if client_count() >= MAX_CLIENTS {
        deny(&mut stream, "Too many displays are connected.");
        return;
    }

    let writer = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = writer.set_write_timeout(Some(Duration::from_secs(2)));
    let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::SeqCst);

    {
        // Say welcome, send the current state, and add to the list under one
        // lock, so nothing from the bridge slips in between (the counter in the
        // sender must also only have one writer at a time).
        let mut clients = lock(&CLIENTS);
        let mut sender = Sender {
            stream: writer,
            cipher: session.send,
        };
        let welcome = format!("{{\"type\":\"welcome\",\"version\":{PROTOCOL_VERSION}}}");
        if sender.send(&welcome).is_err() {
            return;
        }
        let replay: Vec<String> = lock(&LAST_LINES)
            .as_ref()
            .map(|map| {
                let mut lines = Vec::new();
                if let Some(line) = map.get("main") {
                    lines.push(line.clone());
                }
                for (key, line) in map {
                    if key != "main" {
                        lines.push(line.clone());
                    }
                }
                lines
            })
            .unwrap_or_default();
        for line in replay {
            let _ = sender.send(&line);
        }
        clients.push(Client {
            id,
            name: name.clone(),
            sender,
        });
    }
    set_status(&hooks, "host", "listening", &format!("{name} connected"));

    // The display sends a ping every few seconds, so silence means it is gone.
    // A message that will not open (changed, repeated, out of order) ends the link.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    loop {
        if GENERATION.load(Ordering::SeqCst) != generation {
            break;
        }
        let line = match read_limited_line(&mut reader, MAX_HELLO_BYTES) {
            Some(line) => line,
            None => break,
        };
        let text = match session.receive.open(&line, MAX_HELLO_BYTES as usize) {
            Some(text) => text,
            None => break,
        };
        let value: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if value.get("type").and_then(|t| t.as_str()) == Some("command") {
            let command = value.get("command").and_then(|c| c.as_str()).unwrap_or("");
            if let Some(bridge_line) = bridge_command_for(command) {
                (hooks.bridge_command)(&bridge_line);
            } else if let Some(document) = document_command_for(command) {
                (hooks.document_command)(&document);
            }
        }
    }

    {
        let mut clients = lock(&CLIENTS);
        if let Some(position) = clients.iter().position(|c| c.id == id) {
            let gone = clients.remove(position);
            gone.sender.close();
        }
    }
    let detail = if client_count() == 0 {
        "Waiting for a display".to_string()
    } else {
        format!("{} display(s) connected", client_count())
    };
    set_status(&hooks, "host", "listening", &detail);
}

pub fn run_host(hooks: Hooks, generation: u64, port: u16, code: String) {
    if !code_is_usable(&code) {
        set_status(
            &hooks,
            "host",
            "needsSetup",
            &format!("Make a pairing code of at least {MIN_CODE_LENGTH} characters"),
        );
        return;
    }
    let listener = match TcpListener::bind(("0.0.0.0", port)) {
        Ok(l) => l,
        Err(e) => {
            set_status(
                &hooks,
                "host",
                "error",
                &format!("Could not listen on port {port}: {e}"),
            );
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    set_status(&hooks, "host", "listening", "Waiting for a display");

    loop {
        if GENERATION.load(Ordering::SeqCst) != generation {
            break;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                let hooks = hooks.clone();
                let code = code.clone();
                thread::spawn(move || handle_client(hooks, stream, peer, code, generation));
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

// ---------------------------------------------------------------------
// The display
// ---------------------------------------------------------------------

// Sends a command (such as "slide:next") to the host. Returns false if there
// is no connection.
pub fn send_command(command: &str) -> bool {
    let mut remote = lock(&REMOTE);
    if let Some(sender) = remote.as_mut() {
        let line = format!(
            "{{\"type\":\"command\",\"command\":{}}}",
            json_string(command)
        );
        return sender.send(&line).is_ok();
    }
    false
}

fn connect(address: &str, port: u16) -> Result<TcpStream, String> {
    let targets: Vec<SocketAddr> = (address, port)
        .to_socket_addrs()
        .map_err(|e| format!("Could not find {address}: {e}"))?
        .collect();
    let target = targets
        .iter()
        .find(|t| is_local_address(t.ip()))
        .ok_or_else(|| {
            "That address is not on a local network, so it will not be used".to_string()
        })?;
    TcpStream::connect_timeout(target, Duration::from_secs(3)).map_err(|e| e.to_string())
}

pub fn run_display(hooks: Hooks, generation: u64, config: Config) {
    let alive = || GENERATION.load(Ordering::SeqCst) == generation;
    let last_state = std::cell::RefCell::new(String::new());
    // Say something to the page and the settings only when it changes.
    let tell = |state: &str, detail: &str| {
        if *last_state.borrow() != state {
            *last_state.borrow_mut() = state.to_string();
            link_status(&hooks, match state {
                "needsSetup" => "link_setup",
                "connecting" => "link_connecting",
                "denied" => "link_denied",
                "connected" => "link_connected",
                _ => "link_lost",
            });
        }
        set_status(&hooks, "display", state, detail);
    };

    while alive() {
        if config.address.trim().is_empty() || !code_is_usable(&config.code) {
            tell(
                "needsSetup",
                "Enter the host laptop's address and pairing code",
            );
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        if *last_state.borrow() != "lost" && *last_state.borrow() != "denied" {
            tell("connecting", &format!("Connecting to {}", config.address));
        }

        let stream = match connect(config.address.trim(), config.port) {
            Ok(s) => s,
            Err(e) => {
                if *last_state.borrow() != "denied" {
                    let state = if *last_state.borrow() == "connected" || *last_state.borrow() == "lost" {
                        "lost"
                    } else {
                        "connecting"
                    };
                    tell(state, &e);
                }
                sleep_while_alive(&alive, 2000);
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));

        let mut writer = match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        };

        // Step 1 (plain): our half of the key exchange. The code is not sent.
        let handshake = Handshake::start(config.code.trim(), true);
        let hello = format!(
            "{{\"type\":\"hello\",\"version\":{PROTOCOL_VERSION},\"pake\":{}}}\n",
            json_string(&handshake.message)
        );
        if writer.write_all(hello.as_bytes()).is_err() {
            sleep_while_alive(&alive, 2000);
            continue;
        }

        let mut reader = BufReader::new(stream);
        let first = match read_limited_line(&mut reader, MAX_HELLO_BYTES) {
            Some(line) => line,
            None => {
                tell("lost", "The host did not answer");
                sleep_while_alive(&alive, 2000);
                continue;
            }
        };
        let their_half = match line_type(&first).as_deref() {
            Some("hello2") => serde_json::from_str::<serde_json::Value>(&first)
                .ok()
                .and_then(|v| v.get("pake").and_then(|p| p.as_str().map(String::from))),
            Some("denied") => {
                let reason = serde_json::from_str::<serde_json::Value>(&first)
                    .ok()
                    .and_then(|v| v.get("reason").and_then(|r| r.as_str().map(String::from)))
                    .unwrap_or_else(|| "The host refused the connection".to_string());
                tell("denied", &reason);
                sleep_while_alive(&alive, 4000);
                continue;
            }
            Some("welcome") => {
                tell("denied", "The host is running an older version. Update the app on both laptops.");
                sleep_while_alive(&alive, 4000);
                continue;
            }
            _ => None,
        };
        let their_half = match their_half {
            Some(half) => half,
            None => {
                tell("lost", "That is not a teleprompter host");
                sleep_while_alive(&alive, 3000);
                continue;
            }
        };
        let mut session = match handshake.finish(&their_half) {
            Ok(session) => session,
            Err(_) => {
                tell("lost", "That is not a teleprompter host");
                sleep_while_alive(&alive, 3000);
                continue;
            }
        };

        // Step 2 (sealed): say who we are. The host can only open this if
        // our code matches its code.
        let mut sender = Sender {
            stream: writer,
            cipher: session.send,
        };
        let who = format!("{{\"type\":\"hello\",\"name\":{}}}", json_string(&config.name));
        if sender.send(&who).is_err() {
            sleep_while_alive(&alive, 2000);
            continue;
        }

        // Step 3: the host's sealed "welcome". If it opens, the host knew the
        // code too, so this really is the right host. A host that did not
        // like our code sends a plain "denied" instead.
        let reply = match read_limited_line(&mut reader, MAX_FRAME_BYTES) {
            Some(line) => line,
            None => {
                tell("lost", "The host did not answer");
                sleep_while_alive(&alive, 2000);
                continue;
            }
        };
        if line_type(&reply).as_deref() == Some("denied") {
            let reason = serde_json::from_str::<serde_json::Value>(&reply)
                .ok()
                .and_then(|v| v.get("reason").and_then(|r| r.as_str().map(String::from)))
                .unwrap_or_else(|| "The host refused the connection".to_string());
            tell("denied", &reason);
            sleep_while_alive(&alive, 4000);
            continue;
        }
        let welcomed = session
            .receive
            .open(&reply, MAX_FRAME_BYTES as usize)
            .map(|text| line_type(&text).as_deref() == Some("welcome"))
            .unwrap_or(false);
        if !welcomed {
            tell("denied", "Could not confirm the host. Check the pairing code.");
            sleep_while_alive(&alive, 4000);
            continue;
        }

        *lock(&REMOTE) = Some(sender);
        tell("connected", &format!("Linked to {}", config.address));

        // From here: pass lines to the page, and ping so the host knows we
        // are here. The read times out every 2 seconds so there is time to ping.
        let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(2)));
        let mut last_heard = Instant::now();
        let mut last_ping = Instant::now();
        let mut buffer = String::new();
        while alive() {
            match reader.read_line(&mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    if buffer.ends_with('\n') {
                        let sealed = buffer.trim().to_string();
                        buffer.clear();
                        // Anything that will not open was changed, repeated or
                        // not from the host, so the link ends.
                        let line = match session.receive.open(&sealed, MAX_FRAME_BYTES as usize) {
                            Some(line) => line,
                            None => break,
                        };
                        last_heard = Instant::now();
                        if !line.is_empty() && line_type(&line).as_deref() != Some("ping") {
                            (hooks.event)("bridge-event", &line);
                        }
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => break,
            }
            if buffer.len() as u64 > MAX_FRAME_BYTES {
                break;
            }
            if last_ping.elapsed() >= Duration::from_secs(3) {
                last_ping = Instant::now();
                let sent = match lock(&REMOTE).as_mut() {
                    Some(sender) => sender.send("{\"type\":\"ping\"}").is_ok(),
                    None => false,
                };
                if !sent {
                    break;
                }
            }
            if last_heard.elapsed() > Duration::from_secs(10) {
                break;
            }
        }
        *lock(&REMOTE) = None;
        if alive() {
            tell("lost", "Lost the link. Trying again...");
            sleep_while_alive(&alive, 1500);
        }
    }
    *lock(&REMOTE) = None;
}

fn sleep_while_alive(alive: &dyn Fn() -> bool, milliseconds: u64) {
    let mut waited = 0;
    while waited < milliseconds && alive() {
        thread::sleep(Duration::from_millis(100));
        waited += 100;
    }
}

// ---------------------------------------------------------------------
// Starting and stopping, as the settings change
// ---------------------------------------------------------------------

fn close_everything() {
    let mut clients = lock(&CLIENTS);
    for client in clients.iter() {
        client.sender.close();
    }
    clients.clear();
    *lock(&LAST_LINES) = None;
    if let Some(sender) = lock(&REMOTE).take() {
        sender.close();
    }
}

// Watches the settings. When the role, port, code or address changes, the
// old connections end and the right new thing starts.
pub fn start(hooks: Hooks, read_config: Arc<dyn Fn() -> Config + Send + Sync>) {
    thread::spawn(move || {
        let mut current: Option<Config> = None;
        loop {
            let config = read_config();
            if current.as_ref() != Some(&config) {
                current = Some(config.clone());
                let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
                close_everything();

                let role = match config.role.as_str() {
                    "host" => ROLE_HOST,
                    "display" => ROLE_DISPLAY,
                    _ => ROLE_STANDALONE,
                };
                ROLE.store(role, Ordering::SeqCst);

                match role {
                    ROLE_HOST => {
                        let hooks = hooks.clone();
                        let (port, code) = (config.port, config.code.clone());
                        thread::spawn(move || run_host(hooks, generation, port, code));
                    }
                    ROLE_DISPLAY => {
                        (hooks.stop_bridge)();
                        let hooks = hooks.clone();
                        let config = config.clone();
                        thread::spawn(move || run_display(hooks, generation, config));
                    }
                    _ => set_status(&hooks, "standalone", "off", ""),
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_are_recognised() {
        let local = ["127.0.0.1", "192.168.1.20", "10.0.0.5", "172.16.4.4", "172.31.255.1",
                     "169.254.3.3", "::1", "fe80::1", "fd12:3456::1", "::ffff:192.168.0.9"];
        for text in local {
            assert!(is_local_address(text.parse().unwrap()), "{text} should be local");
        }
        let remote = ["8.8.8.8", "172.32.0.1", "100.64.0.1", "2001:db8::1", "::ffff:8.8.8.8", "11.0.0.1"];
        for text in remote {
            assert!(!is_local_address(text.parse().unwrap()), "{text} should not be local");
        }
    }

    #[test]
    fn codes_compare_properly() {
        assert!(same_code("482913", "482913"));
        assert!(!same_code("482913", "482914"));
        assert!(!same_code("482913", "48291"));
        assert!(!same_code("", "482913"));
        assert!(same_code("", ""));
        assert!(code_is_usable("482913"));
        assert!(!code_is_usable("1234"));
        assert!(!code_is_usable("  12345  "));
    }

    #[test]
    fn only_slide_commands_are_allowed() {
        assert_eq!(bridge_command_for("slide:next").as_deref(), Some("next"));
        assert_eq!(bridge_command_for("slide:previous").as_deref(), Some("previous"));
        assert_eq!(bridge_command_for("slide:goto:12").as_deref(), Some("goto 12"));
        for bad in ["slide:goto:", "slide:goto:1 2", "slide:goto:-1", "slide:goto:123456",
                    "slide:goto:5\nquit", "settings", "text:bigger", "toggle", ""] {
            assert_eq!(bridge_command_for(bad), None, "{bad:?} must be refused");
        }
        assert_eq!(document_command_for("document:toggle").as_deref(), Some("document:toggle"));
        assert_eq!(document_command_for("document:recent:2").as_deref(), Some("document:recent:2"));
        for bad in ["document:recent:0", "document:recent:-1", "document:recent:x", "document:open:a.docx",
                    "document:recent:2
quit", "slide:next", ""] {
            assert_eq!(document_command_for(bad), None, "{bad:?} must be refused");
        }
    }

    fn test_hooks() -> (Hooks, Arc<Mutex<Vec<(String, String)>>>, Arc<Mutex<Vec<String>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let commands = Arc::new(Mutex::new(Vec::new()));
        let (e, c) = (events.clone(), commands.clone());
        let hooks = Hooks {
            event: Arc::new(move |name, text| e.lock().unwrap().push((name.to_string(), text.to_string()))),
            bridge_command: Arc::new(move |line| c.lock().unwrap().push(line.to_string())),
            document_command: Arc::new(|_| {}),
            stop_bridge: Arc::new(|| {}),
        };
        (hooks, events, commands)
    }

    fn wait_for<F: Fn() -> bool>(what: &str, test: F) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            if test() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for: {what}");
    }

    // A relay that sits between a display and the host and remembers every
    // byte that passes, like someone listening on the WiFi.
    fn recording_relay(host_port: u16) -> (u16, Arc<Mutex<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let relay_port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(from_display) = incoming else { return };
                let Ok(to_host) = TcpStream::connect(("127.0.0.1", host_port)) else { return };
                for (mut from, mut to) in [
                    (from_display.try_clone().unwrap(), to_host.try_clone().unwrap()),
                    (to_host, from_display),
                ] {
                    let recorded = recorded.clone();
                    thread::spawn(move || {
                        let mut chunk = [0u8; 4096];
                        loop {
                            match from.read(&mut chunk) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    recorded.lock().unwrap().extend_from_slice(&chunk[..n]);
                                    if to.write_all(&chunk[..n]).is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        let _ = to.shutdown(std::net::Shutdown::Both);
                    });
                }
            }
        });
        (relay_port, seen)
    }

    // One test, because the host and display keep their state in globals.
    #[test]
    fn host_and_display_work_together() {
        let generation = 1;
        GENERATION.store(generation, Ordering::SeqCst);
        ROLE.store(ROLE_HOST, Ordering::SeqCst);
        let (host_hooks, _host_events, host_commands) = test_hooks();
        let port = {
            let probe = TcpListener::bind("127.0.0.1:0").unwrap();
            probe.local_addr().unwrap().port()
        };
        let code = "482913".to_string();
        {
            let (h, c) = (host_hooks.clone(), code.clone());
            thread::spawn(move || run_host(h, generation, port, c));
        }
        thread::sleep(Duration::from_millis(300));

        // The bridge prints a slide before any display has joined.
        broadcast("{\"type\":\"slide\",\"mode\":\"show\",\"slide\":2,\"total\":9,\"notes\":\"Hi\"}");
        broadcast("{\"type\":\"clicks\",\"slide\":2,\"index\":1,\"count\":3}");

        // An old-style display that sends the code itself is refused, and the
        // code it sent is not accepted as a login.
        {
            let mut old = TcpStream::connect(("127.0.0.1", port)).unwrap();
            old.write_all(b"{\"type\":\"hello\",\"version\":1,\"code\":\"482913\",\"name\":\"Old\"}\n").unwrap();
            let _ = old.set_read_timeout(Some(Duration::from_secs(3)));
            let mut answer = String::new();
            let _ = BufReader::new(old).read_line(&mut answer);
            assert!(answer.contains("denied") && answer.contains("older version"), "got {answer:?}");
        }

        // A wrong code is refused.
        let (wrong_hooks, wrong_events, _) = test_hooks();
        {
            let config = Config { role: "display".into(), port, code: "000000".into(),
                                  address: "127.0.0.1".into(), name: "Wrong".into() };
            // Run it for just one attempt by using a separate generation number.
            GENERATION.store(generation, Ordering::SeqCst);
            let h = wrong_hooks.clone();
            thread::spawn(move || run_display(h, generation, config));
        }
        wait_for("denied", || {
            wrong_events.lock().unwrap().iter().any(|(_, t)| t.contains("link_denied"))
        });
        assert!(!wrong_events.lock().unwrap().iter().any(|(_, t)| t.contains("\"slide\":2")),
                "a display with the wrong code must not get any notes");
        // Stop that display and start the right one under a new generation.
        let generation2 = 2;
        GENERATION.store(generation2, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(300));

        // Host keeps listening under the new generation? It stops when the
        // generation changes, so start it again, as the manager would.
        {
            let (h, c) = (host_hooks.clone(), code.clone());
            thread::spawn(move || run_host(h, generation2, port, c));
        }
        thread::sleep(Duration::from_millis(300));
        broadcast("{\"type\":\"slide\",\"mode\":\"show\",\"slide\":2,\"total\":9,\"notes\":\"Hi\"}");
        broadcast("{\"type\":\"clicks\",\"slide\":2,\"index\":1,\"count\":3}");

        let (display_hooks, display_events, _) = test_hooks();
        let (relay_port, wire) = recording_relay(port);
        let config = Config { role: "display".into(), port: relay_port, code: code.clone(),
                              address: "127.0.0.1".into(), name: "Laptop B".into() };
        {
            let h = display_hooks.clone();
            thread::spawn(move || run_display(h, generation2, config));
        }

        wait_for("the display to get the current slide", || {
            display_events.lock().unwrap().iter().any(|(n, t)| n == "bridge-event" && t.contains("\"slide\":2"))
        });
        wait_for("the display to get builds", || {
            display_events.lock().unwrap().iter().any(|(_, t)| t.contains("\"type\":\"clicks\""))
        });

        // New lines reach the display as they happen.
        broadcast("{\"type\":\"slide\",\"mode\":\"show\",\"slide\":3,\"total\":9,\"notes\":\"Next\"}");
        wait_for("slide 3", || {
            display_events.lock().unwrap().iter().any(|(_, t)| t.contains("\"slide\":3"))
        });

        // Commands go back to the host, but only slide commands.
        wait_for("the display to be linked", || is_display_connected());
        assert!(send_command("slide:next"));
        assert!(send_command("settings"));          // sent, but the host must ignore it
        assert!(send_command("slide:goto:7"));
        wait_for("slide commands to arrive", || host_commands.lock().unwrap().len() >= 2);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(*host_commands.lock().unwrap(), vec!["next".to_string(), "goto 7".to_string()]);

        // Someone listening in on the network saw none of it.
        {
            let seen = String::from_utf8_lossy(&wire.lock().unwrap()).to_string();
            assert!(seen.len() > 200, "the relay should have carried the whole conversation");
            for secret in ["482913", "Laptop B", "Next", "notes", "slide", "clicks", "command", "welcome", "goto"] {
                assert!(!seen.contains(secret), "the wire must not contain {secret:?}");
            }
            // Only the two plain handshake lines are readable.
            assert!(seen.contains("\"pake\""));
        }

        // Ending the generation closes the link.
        GENERATION.store(3, Ordering::SeqCst);
        wait_for("the link to close", || !send_command("slide:next") || lock(&REMOTE).is_none());
    }

    fn is_display_connected() -> bool {
        lock(&REMOTE).is_some()
    }

    #[test]
    fn lockout_after_many_wrong_codes() {
        let ip: IpAddr = "10.9.9.9".parse().unwrap();
        for _ in 0..MAX_FAILURES {
            assert!(!is_locked_out(ip));
            record_failure(ip);
        }
        assert!(is_locked_out(ip));
        clear_failures(ip);
        assert!(!is_locked_out(ip));
    }
}

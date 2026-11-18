// secure.rs
//
// The encryption for the link between two laptops. It does not use Tauri or
// the network, so it can be tested on its own.
//
// How it works:
//
//  1. Both laptops know the pairing code. They never send it. Instead they
//     run SPAKE2 (a "password-authenticated key exchange"): each sends one
//     short message, and both end up with the same secret key only if they
//     started with the same code. Someone listening in cannot work the code
//     out from those messages, and cannot test guesses offline. Each connection
//     lets an attacker test one guess, and the host locks out addresses that
//     keep getting it wrong.
//
//  2. From that secret, two keys are made: one for each direction.
//
//  3. Every message after that is sealed with ChaCha20-Poly1305: it is
//     unreadable to others, and any change, repeat or reordering of messages
//     is noticed (each message uses the next counter number) and ends the link.
//
// A fresh secret is made for every connection.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

const DISPLAY_ID: &[u8] = b"OpenPrompterPPT display";
const HOST_ID: &[u8] = b"OpenPrompterPPT host";
const SALT: &[u8] = b"OpenPrompterPPT link v2";

// ---------------------------------------------------------------------
// Hex, so a sealed message fits on one line of text
// ---------------------------------------------------------------------

pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 15) as usize] as char);
    }
    text
}

pub fn from_hex(text: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.len() % 2 != 0 || text.len() / 2 > max_bytes {
        return None;
    }
    fn digit(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    for pair in text.chunks(2) {
        bytes.push(digit(pair[0])? << 4 | digit(pair[1])?);
    }
    Some(bytes)
}

// ---------------------------------------------------------------------
// One direction of an encrypted link
// ---------------------------------------------------------------------

pub struct Cipher {
    aead: ChaCha20Poly1305,
    counter: u64,
}

impl Cipher {
    fn new(key: &[u8; 32]) -> Cipher {
        Cipher {
            aead: ChaCha20Poly1305::new(Key::from_slice(key)),
            counter: 0,
        }
    }

    fn nonce(counter: u64) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&counter.to_be_bytes());
        nonce
    }

    // Seals a message. The result is hex text, safe to put on one line.
    pub fn seal(&mut self, message: &str) -> String {
        let nonce = Self::nonce(self.counter);
        self.counter += 1;
        // Encrypting only fails for messages of many gigabytes.
        let sealed = self
            .aead
            .encrypt(Nonce::from_slice(&nonce), message.as_bytes())
            .unwrap_or_default();
        to_hex(&sealed)
    }

    // Opens the next message. Returns None if it was changed, repeated,
    // skipped, sent the other way, or sealed with a different key.
    pub fn open(&mut self, sealed: &str, max_bytes: usize) -> Option<String> {
        let bytes = from_hex(sealed.trim(), max_bytes)?;
        let nonce = Self::nonce(self.counter);
        let plain = self
            .aead
            .decrypt(Nonce::from_slice(&nonce), bytes.as_slice())
            .ok()?;
        self.counter += 1;
        String::from_utf8(plain).ok()
    }
}

pub struct Session {
    pub send: Cipher,
    pub receive: Cipher,
}

// ---------------------------------------------------------------------
// The handshake
// ---------------------------------------------------------------------

pub struct Handshake {
    state: Spake2<Ed25519Group>,
    is_display: bool,
    // Our half of the exchange, as hex, to send to the other laptop.
    pub message: String,
}

impl Handshake {
    pub fn start(code: &str, is_display: bool) -> Handshake {
        let password = Password::new(code.trim().as_bytes());
        let display = Identity::new(DISPLAY_ID);
        let host = Identity::new(HOST_ID);
        let (state, message) = if is_display {
            Spake2::<Ed25519Group>::start_a(&password, &display, &host)
        } else {
            Spake2::<Ed25519Group>::start_b(&password, &display, &host)
        };
        Handshake {
            state,
            is_display,
            message: to_hex(&message),
        }
    }

    // Finishes with the other laptop's half. This succeeds even when the
    // codes differ (the keys just will not match, so the first sealed message
    // fails to open). It only fails if the other half is not valid at all.
    pub fn finish(self, their_message: &str) -> Result<Session, String> {
        let theirs = from_hex(their_message, 64).ok_or("The handshake was not valid")?;
        let shared = self
            .state
            .finish(&theirs)
            .map_err(|_| "The handshake was not valid".to_string())?;

        let hkdf = Hkdf::<Sha256>::new(Some(SALT), &shared);
        let mut display_to_host = [0u8; 32];
        let mut host_to_display = [0u8; 32];
        hkdf.expand(b"display to host", &mut display_to_host)
            .map_err(|_| "Could not make keys".to_string())?;
        hkdf.expand(b"host to display", &mut host_to_display)
            .map_err(|_| "Could not make keys".to_string())?;

        let (send, receive) = if self.is_display {
            (display_to_host, host_to_display)
        } else {
            (host_to_display, display_to_host)
        };
        Ok(Session {
            send: Cipher::new(&send),
            receive: Cipher::new(&receive),
        })
    }
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 1 << 20;

    fn pair(display_code: &str, host_code: &str) -> (Session, Session) {
        let display = Handshake::start(display_code, true);
        let host = Handshake::start(host_code, false);
        let (dm, hm) = (display.message.clone(), host.message.clone());
        (display.finish(&hm).unwrap(), host.finish(&dm).unwrap())
    }

    #[test]
    fn hex_round_trips_and_rejects_rubbish() {
        let bytes = [0u8, 1, 15, 16, 255, 128];
        assert_eq!(from_hex(&to_hex(&bytes), 100).unwrap(), bytes);
        assert!(from_hex("abc", 100).is_none()); // odd length
        assert!(from_hex("zz", 100).is_none());
        assert!(from_hex("aabbcc", 2).is_none()); // too long
    }

    #[test]
    fn matching_codes_talk_both_ways() {
        let (mut display, mut host) = pair("482913", "482913");
        let a = display.send.seal("{\"type\":\"command\",\"command\":\"slide:next\"}");
        assert_eq!(host.receive.open(&a, MAX).unwrap(), "{\"type\":\"command\",\"command\":\"slide:next\"}");
        let b = host.send.seal("notes with 日本語 and \"quotes\"");
        assert_eq!(display.receive.open(&b, MAX).unwrap(), "notes with 日本語 and \"quotes\"");
        // Many messages in a row keep working.
        for i in 0..200 {
            let text = format!("line {i}");
            let sealed = host.send.seal(&text);
            assert_eq!(display.receive.open(&sealed, MAX).unwrap(), text);
        }
    }

    #[test]
    fn the_wrong_code_cannot_read_or_send_anything() {
        let (mut display, mut host) = pair("000000", "482913");
        let a = display.send.seal("hello");
        assert!(host.receive.open(&a, MAX).is_none());
        let b = host.send.seal("secret notes");
        assert!(display.receive.open(&b, MAX).is_none());
    }

    #[test]
    fn sealed_text_hides_the_message() {
        let (_, mut host) = pair("482913", "482913");
        let sealed = host.send.seal("The secret launch date is Friday");
        assert!(!sealed.contains("secret"));
        assert!(!sealed.to_lowercase().contains(&to_hex(b"secret")));
    }

    #[test]
    fn changed_repeated_skipped_or_reflected_messages_are_refused() {
        let (mut display, mut host) = pair("482913", "482913");

        // Changed: flip one character.
        let sealed = host.send.seal("one");
        let mut changed = sealed.clone().into_bytes();
        changed[0] = if changed[0] == b'0' { b'1' } else { b'0' };
        assert!(display.receive.open(&String::from_utf8(changed).unwrap(), MAX).is_none());

        // The refused message did not use up the counter, so the real one still opens.
        assert_eq!(display.receive.open(&sealed, MAX).unwrap(), "one");

        // Repeated.
        assert!(display.receive.open(&sealed, MAX).is_none());

        // Skipped: message 3 cannot be opened while 2 is missing.
        let _two = host.send.seal("two");
        let three = host.send.seal("three");
        assert!(display.receive.open(&three, MAX).is_none());

        // Reflected: a message the display sent cannot be played back to the display.
        let mine = display.send.seal("from the display");
        assert!(display.receive.open(&mine, MAX).is_none());
        assert_eq!(host.receive.open(&mine, MAX).unwrap(), "from the display");
    }

    #[test]
    fn every_connection_gets_new_keys() {
        let (mut first, _) = pair("482913", "482913");
        let (_, mut second_host) = pair("482913", "482913");
        let sealed = first.send.seal("hello");
        assert!(second_host.receive.open(&sealed, MAX).is_none(),
                "a recorded message must not open in a later connection");
    }

    #[test]
    fn rubbish_handshakes_are_refused() {
        let host = Handshake::start("482913", false);
        assert!(host.finish("not hex").is_err());
        let host = Handshake::start("482913", false);
        assert!(host.finish("").is_err());
        // A well-formed but meaningless half must not crash it.
        let host = Handshake::start("482913", false);
        let _ = host.finish(&"00".repeat(33));
    }
}

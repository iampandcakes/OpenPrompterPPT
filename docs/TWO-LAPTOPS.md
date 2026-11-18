# Two laptops: host and display

One laptop runs PowerPoint (the **host**). Another shows the notes (the **display**).

## Set up
1. Put both laptops on the same network (a cable is best; a router you control is next best).
2. Install and start OpenPrompterPPT on both.
3. On the host: Settings > Network > "This laptop's job" = Host.
   Click "Make a new code". Note the address it shows and the code.
   Windows may ask to allow the app through the firewall. Allow it on Private networks.
4. On the display: Settings > Network > job = Display.
   Type the host's address and the code.
5. The light on the display turns green when the notes arrive.

## What goes where
- The host reads PowerPoint and sends slide, notes, builds, video time and whether PowerPoint is in focus.
- The display scrolls the notes itself. Its own hotkeys, Companion (OSC) buttons and presets work as normal.
- Slide commands (next, previous, go to) from the display are sent to the host.
- Network settings belong to each laptop. Presets never change them.

## Security
- Only addresses on a local network are accepted (192.168.x.x, 10.x.x.x, 172.16-31.x.x, link-local).
- A wrong code is refused; five wrong codes lock that address out for a minute.
- The link is NOT encrypted. Anyone who can see the network traffic can read the notes and the code.
  Use your own router or a cable. Do not use public or venue WiFi.

## Port
The default is 9100 (TCP). Change it in Settings > Network if something else uses it.

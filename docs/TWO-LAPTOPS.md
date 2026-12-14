# Two laptops: host and display

One laptop runs PowerPoint (the **host**). Another shows the notes (the **display**).

<img src="images/Dual%20PC%20and%20OSC%20Control.png" alt="Two-laptop setup: the reader laptop runs PowerPoint and connects by Ethernet to the viewer laptop, which runs Companion with a Stream Deck over USB" width="800">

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
- The link is encrypted (ChaCha20-Poly1305). The pairing code is **never sent**: the laptops use
  SPAKE2, a password-based key exchange, to agree a fresh secret for every connection, and that only
  works if both have the same code. Someone watching the network cannot read the notes, cannot learn
  the code from what they see, and cannot change, repeat or reorder messages (the link just ends).
- Only addresses on a local network are accepted (192.168.x.x, 10.x.x.x, 172.16-31.x.x, link-local).
- A wrong code is refused; five wrong codes lock that address out for a minute. A rogue host that does
  not know the code cannot pass itself off as yours, because the display checks the host's first reply.
- Keep the code private. Anyone who knows it can connect as a display. Make a new one when you finish
  a job (Settings > Network > "Make a new code").
- What this does not do: hide that the app is running, or stop someone on the network from cutting the
  link (it reconnects by itself). Some venue networks also block laptops from talking to each other
  ("client isolation"). If so, use your own router or a cable between the two laptops.
- Both laptops must run the same version. An older display is refused with a message saying so.

## Port
The default is 9100 (TCP). Change it in Settings > Network if something else uses it.

## Trying it on one computer
See [TESTING-ON-ONE-LAPTOP.md](TESTING-ON-ONE-LAPTOP.md) to run a host and a display side by side while developing.

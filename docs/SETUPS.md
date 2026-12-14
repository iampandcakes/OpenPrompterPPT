# Recommended setups

## One laptop and a second screen
The simplest setup. PowerPoint shows the slideshow on the projector or main screen, and the
teleprompter runs on the laptop's own screen or a confidence monitor.

- In PowerPoint, Slide Show > Monitor: choose the projector, and turn **Presenter View** off if you
  want the laptop screen for the teleprompter.
- Drag the teleprompter onto the screen the speaker sees, then **Ctrl+Alt+F** for full screen.
- Turn on **Keep the teleprompter window on top** (Ctrl+Alt+T), so the teleprompter is not hidden behind PowerPoint.
- Clicker: PowerPoint must be the window in focus for the clicker to change slides. After clicking on
  the teleprompter, click back on the slideshow. The focus warning (Settings > Window) shows when
  PowerPoint is not in focus.

## Two laptops: one runs PowerPoint, one shows the notes
Best when the teleprompter is far from the presentation laptop, or an operator runs it. The host
laptop runs PowerPoint; the display laptop shows the notes and does its own scrolling and voice
follow. See [TWO-LAPTOPS.md](TWO-LAPTOPS.md) to set it up.

<img src="images/Dual%20PC%20and%20OSC%20Control.png" alt="Two-laptop setup: the reader laptop runs PowerPoint and connects by Ethernet to the viewer laptop, which runs Companion with a Stream Deck over USB" width="800">

- **Network:** a cable between the laptops, or your own small router, is the most reliable. Venue
  Wi-Fi often stops laptops talking to each other ("client isolation").
- **Companion:** point it at the **display** laptop. That is where scrolling, speed and voice follow
  happen, and slide and script commands are passed on to the host.
- Test the link before the doors open: unplug the network and check the display shows the link is
  lost, then plug it back in.

## Teleprompter glass
For a beam-splitter glass in front of a camera or lectern, the screen's picture is seen in a mirror.

- Settings > Mirror: flip left and right (and top and bottom if the monitor is mounted upside down).
  **Also flip this settings window the same way** makes the settings readable in the glass.
- Large text, a high-contrast colour (white or yellow on black) and the reading line (a highlight
  band, Settings > Reading Line) help at a distance.
- The top bar can be hidden (Ctrl+Alt+H) for a clean picture.

## A speaker reading a script, not slides
Open the Word or PDF script instead of PowerPoint notes ([DOCUMENTS.md](DOCUMENTS.md)). Voice follow
works well with a word-for-word script.

## Before every show
- Start PowerPoint and the teleprompter, open the deck and check the notes appear (green dot).
- Load the speaker's preset.
- If voice follow is used, check the microphone level in Settings > Voice Follow.
- Click once on the slideshow so PowerPoint is in focus for the clicker.
- Screen sharing or recording the laptop? The teleprompter is hidden from captures by default.

# Troubleshooting and questions

## Installing
**"Windows protected your PC" when running the installer.** The installer is not signed yet (signing
costs money every year). Click **More info**, then **Run anyway**.

**My antivirus blocks or removes a file.** The app includes a small helper program that reads
PowerPoint (`ppt-bridge`). Some antivirus tools are wary of new, unsigned programs. Allow it, or
build it yourself from this repository.

## PowerPoint
**The notes don't show.**
- Is a presentation open in the desktop PowerPoint? The top bar says what it can see: *PowerPoint is
  NOT running* or *No Open Presentation Found*.
- PowerPoint on the web and on Mac can't be read.
- If PowerPoint was started "as administrator" and the teleprompter wasn't (or the other way round),
  Windows keeps them apart. Start both the normal way.
- The link restarts by itself if it stops. If it doesn't come back, close and reopen the
  teleprompter.

**The clicker doesn't change slides.** The clicker sends keys to the window in focus. Click once on
the slideshow so PowerPoint is in focus. Turn on the focus warning (Settings > Window) to see when it
isn't.

**The notes lag a little behind the slide.** Up to about a second is normal, while PowerPoint
finishes changing slide.

## Two laptops
**The display never connects.**
- Both laptops must be on the same network, and run the same version of OpenPrompterPPT.
- Windows asks to allow the app through the firewall the first time: allow it on **Private**
  networks. If the network is set as Public in Windows, change it to Private or allow the app there.
- Check the address and pairing code on the display match the host (Settings > Network).
- Venue Wi-Fi often blocks laptops from talking to each other. Use a cable or your own router.

**Companion buttons don't change the display.** Point Companion at the laptop you want to control.
Scrolling and speed belong to each laptop, so for a display, point Companion at the display.

## Voice follow
**It doesn't hear anything.** Check the microphone in Settings > Voice follow and its level meter. In
Windows: Settings > Privacy & security > Microphone, and allow desktop apps to use it.

**It loses its place.** It holds still and shows *Voice: unsure* until it recognises the script
again. Nudge or scroll to help it; it carries on from where you put the notes. Word-for-word scripts
follow best. The Base model is the best balance of speed and accuracy for most laptops.

## Screen sharing and recording
**The teleprompter is black or missing in Teams, Zoom, OBS or a screenshot.** That is on purpose, so
the notes stay private. To show it, tick **Show the teleprompter in screenshots, recordings and
screen sharing** in Settings > Window.

## Privacy
- OpenPrompterPPT does not collect or send anything. No account, no tracking.
- Voice follow runs entirely on the laptop. The only time it uses the internet is the one-off download
  of the speech helper and model, which you start yourself, and each file is checked before use.
- Between two laptops the notes are encrypted, and the pairing code is never sent over the network.
- OSC (Companion) has no password, as is normal for OSC. Anyone on the same network can send
  commands, so use a network you trust. Commands can't open files other than your recent scripts.

## Still stuck?
Open an issue on GitHub with the OpenPrompterPPT version (Windows Settings > Apps > Installed apps),
your Windows and PowerPoint versions, and what you see.

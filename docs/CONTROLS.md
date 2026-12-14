# Keys, clicker and OSC

## Keyboard shortcuts
These work even when PowerPoint is the window in focus. Change them in Settings > Keyboard; they
belong to each laptop, so presets never change them.

| Keys | Does |
|---|---|
| Ctrl+Alt+Space | Play or pause scrolling |
| Ctrl+Alt+= / Ctrl+Alt+- | Faster / slower |
| Ctrl+Alt+Up / Ctrl+Alt+Down | Nudge the text up / down (hold to repeat) |
| Ctrl+Alt+Home | Back to the top of the notes |
| Ctrl+Alt+Right / Ctrl+Alt+Left | Next / previous slide |
| Ctrl+Alt+] / Ctrl+Alt+[ | Bigger / smaller text |
| Ctrl+Alt+T | Keep the teleprompter on top, on or off |
| Ctrl+Alt+F | Full screen on or off |
| Ctrl+Alt+H | Show or hide the top bar |
| Ctrl+Alt+S | Open or close the settings |
| Ctrl+Alt+V | Pause or resume voice follow |
| Ctrl+Alt+1, 2, 3... | Load a preset (set each preset's keys in Settings > Presets) |

To stop the app taking any keys (for example when two copies run on one computer), tick
**Disable all application keybinds** in Settings > Keyboard. That turns off the clicker button and
preset hotkeys too.

## Mouse
- The wheel scrolls the notes.
- Middle-click and move the mouse to scroll at a speed of your choosing.
- With voice follow on, it carries on from wherever you leave the notes.

## Clicker button
A spare button on a presentation clicker can control scrolling. In the clicker's own software, set that
button to press a key nothing else uses, such as F24. Then in Settings > Clicker Button, tick
**Use a clicker button for scrolling** and choose the same key.

- One press scrolls down.
- Two quick presses scroll up.
- Three go back to the top.

## OSC
OpenPrompterPPT listens for OSC on UDP port 9000 (change it in Settings > Network). The easiest way to
use it is the [Companion module](COMPANION.md). For other controllers, send these addresses. Where a
command is a button, a number 0 is treated as the button being let go and ignored.

| Address | Does |
|---|---|
| `/prompter/toggle`, `/prompter/play`, `/prompter/pause` | Scrolling |
| `/prompter/faster`, `/prompter/slower` | Speed one step |
| `/prompter/speed` 1-30 | Set the speed |
| `/prompter/up`, `/prompter/down`, `/prompter/top` | Nudge, back to the top |
| `/prompter/next`, `/prompter/previous` | One click in PowerPoint, like a clicker |
| `/prompter/goto` N | Go to slide N |
| `/prompter/text/bigger`, `/prompter/text/smaller` | Text size one step |
| `/prompter/text/size` N | Text size in pixels |
| `/prompter/preset/N` (or `/prompter/preset` N) | Load preset N |
| `/prompter/voice` (1 on, 0 off, nothing toggles) | Voice follow |
| `/prompter/ontop`, `/prompter/fullscreen` (1, 0, or nothing to toggle) | Window |
| `/prompter/bar`, `/prompter/settings` | Top bar, settings window |
| `/prompter/document/toggle`, `/prompter/document/close` | Word / PDF script ([DOCUMENTS.md](DOCUMENTS.md)) |
| `/prompter/document/recent` N | Open recent script N |
| `/prompter/subscribe` | Status replies, see [COMPANION.md](COMPANION.md#how-the-status-works) |

A preset can also have an OSC address of its own (Settings > Presets).

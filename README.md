# OpenPrompterPPT

A teleprompter for PowerPoint on Windows. It shows the presenter notes of the current slide in large, easy-to-read text and keeps up as the slides change.

**[Download the latest release](../../releases/latest)**, then see **[Getting started](docs/GETTING-STARTED.md)**.

<img src="docs/images/OPPPT%20Scroll.gif" alt="OpenPrompterPPT following a PowerPoint slideshow" width="800">

## What it does

- Shows the notes for the slide that is on screen, and follows PowerPoint as you click through, builds included.
- Reads a Word (.docx) or PDF script instead, as one continuous scroll: click **Open** in the top bar, or drop the file on the window. It updates when the file is saved again. See [docs/DOCUMENTS.md](docs/DOCUMENTS.md).
- Hidden from screenshots, recordings and screen sharing by default, so the notes stay private. This can be turned off in Settings > Window.
- Scrolls at a speed you set, or follows the speaker's voice (offline, nothing leaves the computer). See [docs/VOICE-FOLLOW.md](docs/VOICE-FOLLOW.md).
- Two laptops: one runs PowerPoint, the other shows the notes. See [docs/TWO-LAPTOPS.md](docs/TWO-LAPTOPS.md).
- Bitfocus Companion and OSC control, with live status on the buttons. See [docs/COMPANION.md](docs/COMPANION.md).
- Saved presets for different speakers and layouts, and the OpenDyslexic font.

## Screenshots

**The notes, with the reading line.** The top bar shows the PowerPoint link, the slide, and the scrolling speed.

<img src="docs/images/Note%20View.png" alt="The teleprompter showing a slide's notes" width="800">

**See-through window with outlined text**, over PowerPoint's Presenter View.

<img src="docs/images/Transparent%20Window.png" alt="A see-through teleprompter window with outlined red text over Presenter View" width="800">

**Hidden when sharing your screen.** What you see on the left; what the audience sees on a call or recording on the right.

<img src="docs/images/Screen%20Share.png" alt="Side by side: the presenter sees the notes over the slide, while the shared screen shows only the slide" width="800">

**Builds and video time** in the top bar.

<img src="docs/images/Builds%20and%20Media.png" alt="The top bar showing build 1 of 1 and a video's time played and remaining" width="800">

**Presets** for each speaker, with their own hotkeys and OSC addresses.

<img src="docs/images/Settings.png" alt="The settings window open at Presets" width="800">

**Word and PDF scripts** from the Open menu.

<img src="docs/images/Open%20Documents.png" alt="The Open menu with recent documents" width="320">

**Bitfocus Companion** buttons with live status.

<img src="docs/images/Companion.png" alt="Companion buttons for OpenPrompterPPT" width="690">

**Two laptops**: one runs PowerPoint, the other shows the notes and runs Companion with a Stream Deck.

<img src="docs/images/Dual%20PC%20and%20OSC%20Control.png" alt="Two-laptop setup: the reader laptop runs PowerPoint and connects by Ethernet to the viewer laptop, which runs Companion with a Stream Deck over USB" width="800">

**The connection status light**: green when PowerPoint is connected (slideshow or edit mode), amber when PowerPoint is closed or has no presentation open.

<img src="docs/images/Status1.png" alt="Green: connected, show mode" width="200"> <img src="docs/images/Status4.png" alt="Green: connected, edit mode" width="200"> <img src="docs/images/Status2.png" alt="Amber: PowerPoint is not running" width="200"> <img src="docs/images/Status3.png" alt="Amber: no presentation open" width="200">

## Guides

- [Getting started](docs/GETTING-STARTED.md): install and first run
- [Recommended setups](docs/SETUPS.md): one laptop, two laptops, teleprompter glass, and a pre-show checklist
- [Keys, clicker and OSC](docs/CONTROLS.md)
- [Word and PDF scripts](docs/DOCUMENTS.md)
- [Two laptops](docs/TWO-LAPTOPS.md)
- [Bitfocus Companion](docs/COMPANION.md)
- [Troubleshooting and privacy](docs/TROUBLESHOOTING.md)
- [What's new](CHANGELOG.md)

## Privacy

OpenPrompterPPT collects nothing and needs no account. Voice follow runs on the laptop; the internet is only used for the one-off download of its speech model, which you start yourself. Between two laptops the notes are encrypted.

## Building it

You need Windows, [Node.js](https://nodejs.org/), [Rust](https://www.rust-lang.org/tools/install) and a given file such as .pptx, .docx, or .pdf

```
npm install
powershell -ExecutionPolicy Bypass -File bridge\build.ps1
npm run tauri dev
```

`bridge\build.ps1` builds the small program that talks to PowerPoint. Run it again after changing `bridge\ppt-bridge.cs`.

## Logos

The first logo (left) and the current one (right). We have come a long way.

<img src="docs/images/OpenPromtPPT_Icon_V1.svg" alt="Version 1 logo" width="120"> <img src="docs/images/OpenPromtPPT_Icon_V2.svg" alt="Version 2 logo" width="120">

## AI assistance

Parts of the programming in this project were written with the help of Claude, an AI assistant made by Anthropic. The ideas, design, visuals and testing are my own, and all changes were reviewed and tested before being added.

## Licence

OpenPrompterPPT is free software under the GNU General Public License v3.0: see [LICENSE](LICENSE). You can use, change and share it, and shared versions must stay open under the same licence.

The Companion module in [companion/](companion/) is under the MIT License ([companion/LICENSE](companion/LICENSE)), as Bitfocus asks of Companion modules. The OpenDyslexic font is under the SIL Open Font License ([fonts/opendyslexic-0.92/OFL.txt](fonts/opendyslexic-0.92/OFL.txt)).

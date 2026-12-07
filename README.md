# OpenPrompterPPT

A teleprompter for PowerPoint on Windows. It shows the presenter notes of the current slide in large, easy-to-read text and keeps up as the slides change.

**[Download the latest release](../../releases/latest)**, then see **[Getting started](docs/GETTING-STARTED.md)**.

<!-- Screenshots: add images to docs/images and link them here, for example
<img src="docs/images/screenshot-prompter.png" alt="The teleprompter showing slide notes" width="700"> -->

## What it does

- Shows the notes for the slide that is on screen, and follows PowerPoint as you click through, builds included.
- Reads a Word (.docx) or PDF script instead, as one continuous scroll: click **Open** in the top bar, or drop the file on the window. It updates when the file is saved again. See [docs/DOCUMENTS.md](docs/DOCUMENTS.md).
- Hidden from screenshots, recordings and screen sharing by default, so the notes stay private. This can be turned off in Settings, Window.
- Scrolls at a speed you set, or follows the speaker's voice (offline, nothing leaves the computer). See [docs/VOICE-FOLLOW.md](docs/VOICE-FOLLOW.md).
- Two laptops: one runs PowerPoint, the other shows the notes. See [docs/TWO-LAPTOPS.md](docs/TWO-LAPTOPS.md).
- Bitfocus Companion and OSC control, with live status on the buttons. See [docs/COMPANION.md](docs/COMPANION.md).
- Saved presets for different speakers and layouts, and the OpenDyslexic font.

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

Parts of the programming in this project were written with the help of Claude, an AI assistant made by Anthropic. The ideas, design and testing are my own, and all changes were reviewed and tested before being added.

## Licence

OpenPrompterPPT is free software under the GNU General Public License v3.0: see [LICENSE](LICENSE). You can use, change and share it, and shared versions must stay open under the same licence.

The Companion module in [companion/](companion/) is under the MIT License ([companion/LICENSE](companion/LICENSE)), as Bitfocus asks of Companion modules. The OpenDyslexic font is under the SIL Open Font License ([fonts/opendyslexic-0.92/OFL.txt](fonts/opendyslexic-0.92/OFL.txt)).

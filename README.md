# OpenPrompterPPT

A teleprompter for PowerPoint on Windows. It shows the presenter notes of the current slide in large, easy-to-read text and keeps up as the slides change.

## What it does

- Shows the notes for the slide that is on screen, and follows PowerPoint as you click through, builds included.
- Reads a Word (.docx) or PDF script instead, as one continuous scroll: click **Open** in the top bar, or drop the file on the window. It updates when the file is saved again.
- Scrolls at a speed you set, or follows the speaker's voice (offline, nothing leaves the computer). See [docs/VOICE-FOLLOW.md](docs/VOICE-FOLLOW.md).
- Two laptops: one runs PowerPoint, the other shows the notes. See [docs/TWO-LAPTOPS.md](docs/TWO-LAPTOPS.md).
- Bitfocus Companion and OSC control, with live status on the buttons. See [docs/COMPANION.md](docs/COMPANION.md).
- Saved presets for different speakers and layouts, and the OpenDyslexic font.

## Building it

You need Windows, [Node.js](https://nodejs.org/), [Rust](https://www.rust-lang.org/tools/install) and PowerPoint.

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

See [LICENSE](LICENSE). The OpenDyslexic font is under the SIL Open Font License ([fonts/opendyslexic-0.92/OFL.txt](fonts/opendyslexic-0.92/OFL.txt)).

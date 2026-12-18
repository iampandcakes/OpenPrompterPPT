# Bitfocus Companion

OpenPrompterPPT has its own Companion connection (module), in the `companion` folder. It was built from Bitfocus's official `companion-module-template-js`.

It sends commands over OSC, and OpenPrompterPPT sends its status back, so buttons can light up (playing, voice follow, last slide...) and show text such as the slide number, speed or video time left. Word and PDF scripts can be opened and closed from it too: see [DOCUMENTS.md](DOCUMENTS.md#companion-and-osc).

<img src="images/Companion.png" alt="Companion buttons for OpenPrompterPPT" width="690">

## Installing it in Companion

1. Download the module from the [latest release](../../../releases/latest): the file named `openprompterppt-` and a version number, ending in `.tgz`. Don't unzip it.
2. In Companion's web page, open **Modules**, choose **Import module package**, and pick that `.tgz` file.
3. Open **Connections**, add **OpenPrompterPPT**, and enter:
   - the address of the computer running OpenPrompterPPT (`127.0.0.1` for this computer)
   - the OSC port from OpenPrompterPPT's **Settings > Network** (9000 by default; not the "OpenPrompterPPT link" port, which is for linking two laptops)
4. The connection turns green when OpenPrompterPPT replies. Drag buttons from the **Presets** tab (Scrolling, PowerPoint, Voice follow, Text, Presets, Window). Each has an icon, and lights up to show what OpenPrompterPPT is doing.

**No actions, feedbacks or presets showing?** Installing the module (step 2) is not enough: Companion only lists them once a connection has been added (step 3) and is enabled. Companion's log shows `Starting instance: <your label>` when the connection starts.

To update the module, download the newer `.tgz` and import it the same way.

### Building it yourself

Only needed if you change the module, for example to use your own icons. You need [Node.js](https://nodejs.org/).

```
cd companion
npm install
npm run package
```

This makes the `.tgz` file in the `companion` folder, ready to import as above. Raise `version` in `companion/package.json` first, or Companion says that version is already installed.

## Customising the buttons

**Colours and labels.** The connection's settings page in Companion has a **Preset buttons** part:

- colours for on, warning, problem, normal buttons, window and text size buttons, voice follow, preset loading, next / previous, Word / PDF script and display-only buttons
- **Labels on plain buttons**: turn it off for icon-only buttons; buttons with live text keep their text

These change what the Presets tab gives you. They are saved with the connection, so they are in Companion's config export too. Buttons already on a page keep their look: drag them in again, or edit them. Text turns black or white to suit the colour, but the icons are always white, so very light backgrounds hide them.

**Your own icons (for example from The Noun Project).** Put PNGs in `companion/icons`, named after the icon they replace (`play.png`, `mic.png`...). Then run `npm run icons` and `npm run package`. Each picture is used whole (made for 512 x 512) and turned white, and a white background is made clear. `companion/icons/README.md` lists the names, and covers keeping colours and crediting free Noun Project icons.

**One button only.** In Companion, any button's look can be changed on its own, including uploading a PNG for its icon. Companion saves that, not the module.

The built-in icons are the module's own, drawn in `companion/tools/make-icons.cjs` (bold, rounded, about two thirds of the button). They are drawn at 192 px because Companion stretches a preset's picture to fill the button; `ICON_OPACITY` there sets how faint they are.

While working on the module, you can skip packaging: in Companion's launcher window, open the settings (cog) and set **Developer modules path** to this project's folder (the one that contains `companion`). Companion looks in each folder inside it for a module, finds this one, and reloads it when a file changes. Run `npm install` in `companion` first.

## How the status works

- Every 3 seconds the module sends `/prompter/subscribe` to OpenPrompterPPT.
- OpenPrompterPPT replies to the address and port that message came from with `/opppt/status`, one string argument holding JSON, and keeps sending it whenever something changes.
- If a subscriber stops asking for 15 seconds, OpenPrompterPPT stops sending to it. If the module hears nothing for 8 seconds, it shows the connection as failed.
- `/prompter/unsubscribe` stops it straight away (sent when the connection is disabled or removed).
- When PowerPoint goes from working to a problem (no deck, not running, lost), the module waits about a second before showing it. Leaving a slideshow can report "no deck" for a moment, and this stops the button flashing red. Real problems still show after that second.

The JSON has: `playing`, `speed`, `slide`, `total`, `mode` (`show`, `edit`, or `document` while a Word or PDF script is open), `document` (the script's file name, or empty), `builds`, `buildsTotal`, `connection` (`ok`, `notRunning`, `noDeck`, `lost`), `pptFocused`, `voiceFollow`, `voicePaused`, `voiceState`, `followState`, `onTop`, `bar`, `textSize`, `preset`, `videoPresent`, `videoPlaying`, `videoPosition` and `videoLength` (seconds), `fullscreen`, `settingsOpen`, `role` (`host` or `display`) and `version`.

Any other OSC sender can use the same messages, for example to show status in another tool.

## Other computers

Companion on another computer works the same way: enter the OpenPrompterPPT computer's IP address. Windows Firewall must allow OpenPrompterPPT on the network (UDP, the OSC port). The status reply goes back through the same port, so nothing extra needs opening on the Companion side.

## Two-laptop setups

Point Companion at the **display** laptop (the one showing the prompter), using that laptop's address and OSC port. It gets the host's PowerPoint state (slide, notes, builds, video, link and focus) and runs the scrolling itself, so one connection covers everything. Slide commands are passed on to the host.

Scrolling, speed and play / pause changed on the host laptop do not reach the display laptop: whoever runs the prompter controls the scrolling.

## Checking the module

```
cd companion
npm test     # OSC encoding and status tests
npm run check
```

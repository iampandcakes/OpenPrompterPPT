# Bitfocus Companion

OpenPrompterPPT has its own Companion connection (module), in the `companion` folder. It was built from Bitfocus's official `companion-module-template-js`.

It sends commands over OSC, and OpenPrompterPPT sends its status back, so buttons can light up (playing, voice follow, last slide...) and show text such as the slide number, speed or video time left.

## Installing it in Companion

1. Build the package (once, or after changing the module):

   ```
   cd companion
   npm install
   npm run package
   ```

   This makes `companion/openprompterppt-0.1.0.tgz`.

2. In Companion's web page, open **Modules**, choose **Import module package**, and pick that `.tgz` file.
3. Open **Connections**, add **OpenPrompterPPT**, and enter:
   - the address of the computer running OpenPrompterPPT (`127.0.0.1` for this computer)
   - the OSC port from OpenPrompterPPT's **Settings > Network** (9000 by default)
4. The connection turns green when OpenPrompterPPT replies. Drag buttons from the **Presets** tab (Scrolling, PowerPoint, Voice follow, Text, Presets, Window).

While working on the module, you can skip packaging: in Companion's launcher window, open the settings (cog) and set **Developer modules path** to this project's folder (the one that contains `companion`). Companion looks in each folder inside it for a module, finds this one, and reloads it when a file changes. Run `npm install` in `companion` first.

## How the status works

- Every 3 seconds the module sends `/prompter/subscribe` to OpenPrompterPPT.
- OpenPrompterPPT replies to the address and port that message came from with `/opppt/status`, one string argument holding JSON, and keeps sending it whenever something changes.
- If a subscriber stops asking for 15 seconds, OpenPrompterPPT stops sending to it. If the module hears nothing for 8 seconds, it shows the connection as failed.
- `/prompter/unsubscribe` stops it straight away (sent when the connection is disabled or removed).

The JSON has: `playing`, `speed`, `slide`, `total`, `mode` (`show` or `edit`), `builds`, `buildsTotal`, `connection` (`ok`, `notRunning`, `noDeck`, `lost`), `pptFocused`, `voiceFollow`, `voicePaused`, `voiceState`, `followState`, `onTop`, `bar`, `textSize`, `preset`, `videoPresent`, `videoPlaying`, `videoPosition` and `videoLength` (seconds), `fullscreen`, `settingsOpen`, `role` (`host` or `display`) and `version`.

Any other OSC sender can use the same messages, for example to show status in another tool.

## Other computers

Companion on another computer works the same way: enter the OpenPrompterPPT computer's IP address. Windows Firewall must allow OpenPrompterPPT on the network (UDP, the OSC port). The status reply goes back through the same port, so nothing extra needs opening on the Companion side.

## Checking the module

```
cd companion
npm test     # OSC encoding and status tests
npm run check
```

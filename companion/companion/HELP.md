## OpenPrompterPPT

Controls OpenPrompterPPT (the PowerPoint presenter-notes teleprompter) over OSC, and shows its live status on your buttons.

### Setup

1. In OpenPrompterPPT, check the OSC port under **Settings > Network**, in the Companion (OSC) part (9000 unless you changed it).
2. Add this connection in Companion and enter:
   - **OpenPrompterPPT computer address**: `127.0.0.1` if it runs on this computer, otherwise that computer's IP address.
   - **OSC port**: the port from step 1.
3. The connection turns green once OpenPrompterPPT replies. Drag buttons from the **Presets** tab.

If the connection stays red: check OpenPrompterPPT is running, the address and port are right, and (for another computer) that Windows Firewall allows OpenPrompterPPT on private networks.

On a two-laptop setup, point Companion at the laptop you want to control. Slide commands sent to the display laptop are passed on to the host.

### Actions

- Scrolling: play / pause / toggle, faster / slower, set speed, nudge up / down, back to the top
- PowerPoint: next / previous (one click, like a clicker), go to slide
- Voice follow: pause / resume / toggle
- Text: bigger / smaller, set size
- Preset: load by number
- Window: top bar, keep on top, full screen, settings
- Custom OSC command

### Feedbacks

Playing / paused, speed is, PowerPoint connected / problem / in focus, slideshow running, last slide, slide is, builds left, video playing, voice listening / paused / lost its place, keep on top, full screen, top bar, settings open, loaded preset is, connected / not connected.

### Variables

`connected`, `scrolling`, `speed`, `slide`, `slides_total`, `slide_text`, `slides_remaining`, `builds`, `builds_total`, `builds_remaining`, `mode`, `powerpoint`, `powerpoint_focus`, `voice`, `voice_follow`, `text_size`, `preset`, `video_position`, `video_length`, `video_remaining`, `on_top`, `fullscreen`, `top_bar`, `role`, `version`.

Use them in button text as `$(opppt:slide_text)` (replace `opppt` with your connection's label).

### Status needs a recent OpenPrompterPPT

Versions from before this module (0.1.4 and earlier) accept the commands but never reply, so the connection stays red. Untick **Ask OpenPrompterPPT for its status** to use buttons without status.

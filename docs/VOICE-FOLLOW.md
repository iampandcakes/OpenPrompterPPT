# Voice follow: plan and decisions

Goal: the notes scroll by themselves, following the speaker's voice, so the operator only steps in when needed.

## Decisions (agreed 18 Nov 2026)
- **Engine:** offline, on the display laptop. Free, private, works with no internet. Whisper first (best with
  Australian, American, British, Indian and South-East Asian English). A fast second engine (Vosk) is only
  added if Whisper alone turns out too slow on real laptops; the engine is built as a swappable part.
- **Model size:** up to roughly 250-500 MB is acceptable; a 150-200 MB Whisper model is the starting point.
- **Hardware:** Dell Precision 7550 and newer (e.g. Dell 14 Pro Max).
- **Audio source:** straight into the display laptop (mic or sound-desk feed). Designed so a separate
  "listening laptop" could be added later.
- **Notes:** a mix of word-for-word scripts and ad-libbing, so matching works on words and rides out gaps.
- **Start:** following starts automatically at the top of the notes on every slide change.
  A shortcut / Companion button and a master switch will pause and resume it.
- **If it loses the place:** hold still, show "unsure", resume when the script is recognised again.
  The operator can nudge as normal.

## Stages
1. Microphone picker, level meter, automatic or manual gain. (done: Settings > Voice Follow)
2. Recognition and matching against the current slide's notes, with a live transcript view for testing.
3. Tuning: smoothness, recovery, accents, speed on real laptops. Needs real recordings of the
   people who will speak. Record, replay and score sessions with the tools in
   [VOICE-TUNING.md](VOICE-TUNING.md).

## Stage 1 notes
- Audio is captured in Rust with the cpal library (WASAPI on Windows), so there are no browser permission
  pop-ups and it works with the always-on-top window.
- The microphone choice and gain are per-laptop settings; presets never change them.
- Listening only runs while "Listen" is on and the settings window is open. If the window closes, it stops
  by itself within a few seconds.
- If Windows shows nothing coming in: Settings > Privacy & security > Microphone, and allow desktop apps.
- Automatic gain aims for about -20 dB (average level), never boosts silence, cuts quickly for sudden loud
  sounds and rises slowly. The numbers are in `src-tauri/src/audio.rs` and are meant to be tuned with real voices.

## Stage 2 notes: recognition and matching (first version)
**Set-up (once per laptop), automatic**
1. Settings > Voice Follow > **Set Up Automatically**. Choose Light (74 MB), Base (141 MB, recommended)
   or Large (465 MB; it is whisper "small.en", the real large models are far too slow for live use).
2. Press **Download and install**. It downloads the speech helper (whisper.cpp release b5454, 8 MB) and the
   model, checks the size and SHA-256 fingerprint of each, and switches voice follow on.
   Needs the internet once, uses Windows' own curl.exe and tar.exe, and can be cancelled.
3. For a laptop with no internet, copy the whole `whisper` folder (Open folder) from a set-up laptop.
- Windows 64-bit Intel/AMD only for now. On ARM Windows, copy the files in by hand (see below).
- The pinned files and fingerprints are in `src-tauri/src/installer.rs`. To move to a newer whisper.cpp
  release, change the URL, size and fingerprint there (Get-FileHash in PowerShell gives the fingerprint).

**Set-up by hand (any laptop)**
1. In Settings > Voice Follow, press **Open folder**.
2. Put in it `whisper-server.exe` and its `.dll` files (the whisper-bin-x64.zip from the whisper.cpp
   releases page, unpacked; a `Release` subfolder is fine) and a model such as `ggml-base.en.bin`.
3. Press **Check again**, then tick **Follow the speaker's voice**.

**How it works**
- The app starts the helper itself, listens to the microphone, and about every second sends the last few
  seconds of speech to it. The words that come back are lined up against the current slide's notes.
- It starts at the top of the notes on every slide. If it cannot find the place it holds still and the
  label says "Voice: unsure". If you scroll or nudge, it carries on from where you put the notes.
- Ctrl+Alt+V (or OSC `/prompter/voice`) pauses and resumes. Paused also stops sending sound to the helper.
- "Last words heard" in settings shows what the recogniser is hearing, and how long each reading took.

**What to test**
- Reading a script aloud at normal pace: does the notes line follow within a second or two?
- Ad-libbing and skipping a paragraph, then returning to the script.
- Different accents, with the real microphone and room. Short recordings of the people who will speak are
  the most useful thing for tuning (matcher settings are in `src/lib/follow.ts`).
- The "ms" figure in Last words heard: under about 1500 ms is comfortable on the Dell 7550.

**Not done yet / known limits**
- Untested with real Whisper audio (all tests so far use simulated speech and a fake helper).
- If the app is force-closed, the helper may be left running; the next start reuses it.
- A big jump (skipping far ahead) needs two readings in a row to be believed, by design.

## Diagnostics log, noise-aware detector and notes hint (20 Nov)
**Diagnostics log** (Settings > Voice Follow > Diagnostics Log)
- One block per reading from the recogniser: time, how long it took (ms), the words heard, how much of the
  8-second window was speech, the room's noise level and speech limit, and what the matcher decided and
  why (for example "no match: nothing in the nearby notes fits these words", or "big jump seen once;
  waiting for a second reading to agree"). Slide changes, nudges and pause/resume are shown as notes.
- Left edge colour: green moved the notes, grey stayed, amber did not fit, red was not used.
- **Copy log** puts the whole log (up to 300 lines) on the clipboard as text. After a test, paste it into a
  message. The log lives in the prompter window, so it fills while that window is open.

**Noise-aware speech detector** (automatic, nothing to set)
- It learns the room's background level (air conditioning, voices through walls) and only counts sound at
  least 10 dB above it as speech, within -50 to -30 dB. Before, a fixed -42 dB limit let hum through.
- The log shows "room" (learned noise) and "speech limit" for every reading. If the room is noisy and
  readings still arrive when nobody is speaking, that is what to look at first.
- Whisper is only asked about sound when there is speech in the window, with some in the newest 1.5 s.

**Notes as a hint** (Settings > Voice Follow, off by default)
- Sends Whisper part of the notes as its "prompt" (what was said just before), to help with names,
  jargon and accents. Since 30 Nov: a list of the unusual words (names, long words, numbers) near the
  place, then the notes said before the 8 seconds of sound being sent. It no longer sends the notes
  still to come. The first version (25 words before and 60 after the place) made Whisper slower.
  See "What the test recording showed" in [VOICE-TUNING.md](VOICE-TUNING.md). Keep it off unless a
  replay of real speakers shows it helps.
- If Whisper reads the hint back when it hears only noise, that reading is dropped (a long unbroken run of
  the hint's words, with far too little speech to have said them) and the log says so.

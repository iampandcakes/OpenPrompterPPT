<script lang="ts">
  // The microphone controls for voice follow: pick the input, listen, and
  // watch a level meter. The listening itself happens in Rust (audio.rs).
  //
  // Listening only runs while the "Listen" button is on. This window tells
  // Rust it is still watching every couple of seconds, and if it stops
  // (the window is closed) listening stops by itself.
  import { onMount, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";

  export let device = ""; // "" means the system's default microphone
  export let autoGain = true;
  export let gainDb = 0;

  type Input = { id: string; name: string; isDefault: boolean };
  type Levels = { inputPeak: number; rms: number; peak: number; gain: number; clipped: boolean };

  let inputs: Input[] = [];
  let listMessage = "";
  let listening = false;
  let starting = false;
  let state = "stopped";
  let detail = "";
  let deviceName = "";
  let rate = 0;
  let channels = 0;
  let levels: Levels | null = null;

  // Times (in milliseconds) used for the hints.
  let now = Date.now();
  let startedAt = 0;
  let lastSoundAt = 0;
  let lastClipAt = 0;
  let heldPeak = -90;
  let heldAt = 0;

  const METER_MIN = -60;
  function percent(db: number): number {
    return Math.max(0, Math.min(100, ((db - METER_MIN) / -METER_MIN) * 100));
  }

  async function refreshList() {
    listMessage = "";
    try {
      inputs = await invoke<Input[]>("list_audio_inputs");
      if (inputs.length === 0) {
        listMessage = "No microphones were found. Plug one in, then press Refresh.";
      }
    } catch (error) {
      listMessage = "Could not list the microphones: " + String(error);
    }
  }

  async function startListening() {
    starting = true;
    levels = null;
    heldPeak = -90;
    startedAt = Date.now();
    lastSoundAt = startedAt;
    lastClipAt = 0;
    listening = true;
    try {
      await invoke("start_audio_test", {
        device,
        autoGain,
        manualGainDb: gainDb,
      });
    } catch (error) {
      listening = false;
      state = "error";
      detail = String(error);
    }
    starting = false;
  }

  async function stopListening() {
    listening = false;
    levels = null;
    try {
      await invoke("stop_audio_test");
    } catch {
      // nothing more to do
    }
  }

  function toggle() {
    if (listening) stopListening();
    else startListening();
  }

  // Choosing another microphone while listening switches to it.
  function deviceChanged() {
    if (listening) startListening();
  }

  // Gain changes are heard straight away, without restarting.
  function sendGain(auto: boolean, db: number) {
    if (listening) {
      invoke("set_audio_gain", { autoGain: auto, manualGainDb: db }).catch(() => {});
    }
  }
  $: sendGain(autoGain, gainDb);

  function onLevels(raw: unknown) {
    try {
      const next = (typeof raw === "string" ? JSON.parse(raw) : raw) as Levels;
      const time = Date.now();
      levels = next;
      if (next.inputPeak > -60) lastSoundAt = time;
      if (next.clipped) lastClipAt = time;
      // The peak marker holds for a moment, then falls.
      const fallen = heldPeak - ((time - heldAt) / 1000) * 20;
      if (next.peak >= fallen) {
        heldPeak = next.peak;
      } else {
        heldPeak = fallen;
      }
      heldAt = time;
    } catch {
      // ignore a bad reading
    }
  }

  function onStatus(raw: unknown) {
    try {
      const status = (typeof raw === "string" ? JSON.parse(raw) : raw) as {
        state: string;
        detail: string;
        device: string;
        rate: number;
        channels: number;
      };
      state = status.state;
      detail = status.detail;
      deviceName = status.device;
      rate = status.rate;
      channels = status.channels;
      if (status.state === "error" || status.state === "stopped") {
        listening = false;
        levels = null;
      }
    } catch {
      // ignore a bad status
    }
  }

  let clock: ReturnType<typeof setInterval> | undefined;
  let keepAlive: ReturnType<typeof setInterval> | undefined;

  onMount(() => {
    refreshList();
    const unlistenLevels = listen<unknown>("audio-level", (event) => onLevels(event.payload));
    const unlistenStatus = listen<unknown>("audio-status", (event) => onStatus(event.payload));
    clock = setInterval(() => (now = Date.now()), 250);
    keepAlive = setInterval(() => {
      if (listening) invoke("audio_keep_alive").catch(() => {});
    }, 2000);
    const stopOnClose = () => {
      invoke("stop_audio_test").catch(() => {});
    };
    window.addEventListener("beforeunload", stopOnClose);
    return () => {
      unlistenLevels.then((fn) => fn());
      unlistenStatus.then((fn) => fn());
      window.removeEventListener("beforeunload", stopOnClose);
    };
  });

  onDestroy(() => {
    if (clock) clearInterval(clock);
    if (keepAlive) clearInterval(keepAlive);
    if (listening) invoke("stop_audio_test").catch(() => {});
  });

  // What to tell the person, most important first.
  let hint = "";
  let hintKind: "" | "good" | "bad" | "warn" = "";
  $: {
    if (state === "error" && !listening) {
      hint = detail || "The microphone could not be used.";
      hintKind = "bad";
    } else if (!listening) {
      hint = "Press Listen, then speak, to check the microphone.";
      hintKind = "";
    } else if (!levels) {
      hint = "Starting the microphone...";
      hintKind = "";
    } else if (now - lastClipAt < 1500 && lastClipAt > 0) {
      hint =
        "Too loud: the microphone signal is hitting its limit. Turn the microphone's volume down in Windows (Sound settings, Input), or move it further from the speaker.";
      hintKind = "warn";
    } else if (now - lastSoundAt > 4000 && now - startedAt > 4000) {
      hint =
        "Nothing is coming in from this microphone. Check that it is plugged in and not muted. A virtual input (such as NDI Webcam) only sends sound while something is connected to it. In Windows, also check Settings > Privacy & security > Microphone, and that desktop apps are allowed to use it.";
      hintKind = "bad";
    } else if (autoGain && levels.gain >= 29 && levels.rms < -35) {
      hint =
        "Very quiet: the automatic gain is at its maximum. Turn the microphone's volume up in Windows, or move it closer to the speaker.";
      hintKind = "warn";
    } else {
      hint = "Listening to " + (deviceName || "the microphone") + (rate ? " (" + Math.round(rate / 1000) + " kHz" + (channels ? ", " + channels + (channels === 1 ? " channel" : " channels") : "") + ")" : "") + ".";
      hintKind = "good";
    }
  }

  $: rmsPercent = levels ? percent(levels.rms) : 0;
  $: peakPercent = levels ? percent(heldPeak) : 0;
  $: levelText = levels ? Math.round(levels.rms) + " dB" : "--";
  $: gainText = levels ? (levels.gain >= 0 ? "+" : "") + levels.gain.toFixed(1) + " dB" : "--";
</script>

<div class="mic">
  <p class="note">
    The microphone (or line input) that voice follow will listen to. This is chosen for this laptop,
    so presets never change it.
  </p>

  <label>
    <span>Microphone</span>
    <div class="pick">
      <select bind:value={device} on:change={deviceChanged}>
        <option value="">System default{inputs.find((i) => i.isDefault) ? " (" + inputs.find((i) => i.isDefault)?.name + ")" : ""}</option>
        {#each inputs as input}
          <option value={input.id}>{input.name}</option>
        {/each}
        {#if device !== "" && !inputs.some((i) => i.id === device)}
          <option value={device}>(saved microphone, not found right now)</option>
        {/if}
      </select>
      <button type="button" on:click={refreshList}>Refresh</button>
    </div>
  </label>
  {#if listMessage}
    <p class="hint bad">{listMessage}</p>
  {/if}

  <label>
    <span>Gain</span>
    <select bind:value={autoGain}>
      <option value={true}>Automatic: keeps the voice at a steady level</option>
      <option value={false}>Manual: a fixed amount that you choose</option>
    </select>
  </label>
  {#if !autoGain}
    <label>
      <span>Manual gain <em>{gainDb > 0 ? "+" : ""}{gainDb} dB</em></span>
      <input type="range" min="-20" max="30" step="1" bind:value={gainDb} />
    </label>
  {/if}

  <div class="test">
    <button type="button" class="listen" class:on={listening} on:click={toggle} disabled={starting}>
      {listening ? "Stop listening" : "Listen"}
    </button>
    <div class="readout">
      <span>Level <b>{levelText}</b></span>
      <span>Gain <b>{gainText}</b>{autoGain ? " (automatic)" : ""}</span>
    </div>
  </div>

  <div class="meter" aria-label="Microphone level">
    <div class="zone"></div>
    <div class="bar" class:hot={levels?.clipped} style="width: {rmsPercent}%"></div>
    <div class="peak" style="left: {peakPercent}%" class:shown={listening && levels !== null}></div>
  </div>
  <div class="scale"><span>-60</span><span>-40</span><span>-20</span><span>0 dB</span></div>
  <p class="note small">The bar is the voice's level after gain, and the shaded band is where speech should sit. The thin white marker is the loudest recent point; it falls slowly. The Gain figure above shows how much boost is being applied.</p>

  <p class="hint" class:good={hintKind === "good"} class:bad={hintKind === "bad"} class:warn={hintKind === "warn"}>{hint}</p>
</div>

<style>
  .note {
    color: #9a9a9e;
    margin: 0.25rem 0 0.75rem;
  }
  .note.small {
    font-size: 0.85em;
    margin-top: 0.2rem;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    margin-bottom: 0.8rem;
  }
  em {
    font-style: normal;
    color: #aaaaaa;
    margin-left: 0.4rem;
  }
  select {
    padding: 0.4rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    min-width: 0;
    flex: 1;
  }
  .pick {
    display: flex;
    gap: 0.5rem;
  }
  button {
    padding: 0.4rem 0.8rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
    cursor: pointer;
  }
  button:hover:not(:disabled) {
    background: #3a3a3c;
  }
  .test {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin: 0.4rem 0 0.6rem;
  }
  .listen {
    min-width: 8.5rem;
  }
  .listen.on {
    background: #0a4a8a;
    border-color: #2a7ac8;
    color: #fff;
  }
  .readout {
    display: flex;
    gap: 1.2rem;
    color: #aaaaaa;
  }
  .readout b {
    color: #eeeeee;
    font-weight: 600;
  }
  .meter {
    position: relative;
    height: 1.1rem;
    background: #101012;
    border: 1px solid #48484a;
    border-radius: 4px;
    overflow: hidden;
  }
  .zone {
    position: absolute;
    top: 0;
    bottom: 0;
    /* -26 dB to -14 dB on a -60 to 0 scale */
    left: 56.667%;
    width: 20%;
    background: rgba(60, 170, 100, 0.25);
  }
  .bar {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    background: #3aa564;
    transition: width 60ms linear;
  }
  .bar.hot {
    background: #d9573b;
  }
  .peak {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: #f0f0f0;
    opacity: 0;
  }
  .peak.shown {
    opacity: 0.9;
  }
  .scale {
    display: flex;
    justify-content: space-between;
    margin-top: 0.15rem;
    color: #8a8a8e;
    font-size: 0.8em;
  }
  .hint {
    margin: 0.7rem 0 0;
    padding: 0.5rem 0.8rem;
    border-radius: 6px;
    background: #2c2c2e;
    color: #d0d0d4;
  }
  .hint.good {
    background: #14391f;
    color: #8fe3a8;
  }
  .hint.bad {
    background: #4a1d12;
    color: #ffb199;
  }
  .hint.warn {
    background: #4a3a12;
    color: #ffd98f;
  }
</style>

<script lang="ts">
  // Voice follow: the master switch, the speech helper's files, and what it is doing.
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";

  export let enabled = false;
  export let indicator = true;
  export let hint = false;
  export let model = "";
  export let threads = 0;
  export let port = 8178;

  type Files = { folder: string; program: string | null; model: string | null; modelSizeMb: number | null };

  let files: Files | null = null;
  let state = "off";
  let detail = "";
  let message = "";

  // ---- Automatic set-up ----
  type Option = { id: string; label: string; file: string; sizeMb: number };
  type Options = { supported: boolean; reason: string; busy: boolean; models: Option[]; helperMb: number };
  const BLURBS: Record<string, string> = {
    light: "Fastest, least accurate. For slow laptops, or a quick test.",
    base: "Recommended. Good accuracy and quick on a Dell Precision 7550 or newer.",
    large: "Most accurate, best with strong accents or a noisy room. Slower.",
  };
  let installOptions: Options | null = null;
  let choice = "base";
  let installing = false;
  let installStage = "";
  let installPercent = 0;
  let installDetail = "";
  let installError = "";
  let installDone = false;

  async function refreshFiles() {
    try {
      files = await invoke<Files>("get_voice_files");
    } catch (error) {
      message = String(error);
    }
  }

  async function openFolder() {
    message = "";
    try {
      await invoke("open_voice_folder");
    } catch (error) {
      message = "Could not open the folder: " + String(error);
    }
  }

  function parse<T>(raw: unknown): T | null {
    try {
      return (typeof raw === "string" ? JSON.parse(raw) : raw) as T;
    } catch {
      return null;
    }
  }

  async function startInstall() {
    installError = "";
    installDone = false;
    installing = true;
    installPercent = 0;
    installDetail = "Starting...";
    try {
      await invoke("start_voice_install", { model: choice });
    } catch (error) {
      installing = false;
      installError = String(error);
    }
  }

  function cancelInstall() {
    invoke("cancel_voice_install").catch(() => {});
    installDetail = "Cancelling...";
  }

  function onInstall(raw: unknown) {
    const e = parse<{ stage: string; percent: number; detail: string; model: string }>(raw);
    if (!e) return;
    installStage = e.stage;
    if (e.stage === "done") {
      installing = false;
      installDone = true;
      // Use the model that was just installed, and turn voice follow on.
      if (e.model) model = e.model;
      enabled = true;
      refreshFiles();
    } else if (e.stage === "error") {
      installing = false;
      installError = e.detail;
      refreshFiles();
    } else if (e.stage === "cancelled") {
      installing = false;
      installDetail = "";
      refreshFiles();
    } else {
      installing = true;
      installPercent = e.percent;
      installDetail = e.detail;
    }
  }

  onMount(() => {
    refreshFiles();
    invoke<Options>("get_voice_install_options")
      .then((o) => {
        installOptions = o;
        if (o.busy) installing = true;
      })
      .catch(() => {});
    invoke<string>("get_voice_status")
      .then((raw) => {
        const s = parse<{ state: string; detail: string }>(raw);
        if (s) {
          state = s.state;
          detail = s.detail;
        }
      })
      .catch(() => {});
    const a = listen<unknown>("voice-status", (event) => {
      const s = parse<{ state: string; detail: string }>(event.payload);
      if (s) {
        state = s.state;
        detail = s.detail;
        if (s.state === "needsFiles") refreshFiles();
      }
    });
    const c = listen<unknown>("voice-install", (event) => onInstall(event.payload));
    return () => {
      a.then((fn) => fn());
      c.then((fn) => fn());
    };
  });

  $: statusText = !enabled
    ? "Voice follow is off."
    : state === "needsFiles"
      ? "Waiting for the speech files (see below)."
      : state === "loading"
        ? "Starting the speech helper..."
        : state === "listening"
          ? "Listening."
          : state === "paused"
            ? "Paused."
            : state === "error"
              ? "Problem: " + detail
              : "Starting...";
  $: statusKind = !enabled ? "" : state === "listening" ? "good" : state === "error" || state === "needsFiles" ? "bad" : "";
</script>

<div class="voice">
  <label class="check">
    <input type="checkbox" bind:checked={enabled} />
    <span>Follow the speaker's voice (the notes scroll by themselves)</span>
  </label>
  <p class="note">
    Following starts at the top of the notes on every slide. Scrolling or nudging the notes yourself
    makes it carry on from where you put them. Ctrl+Alt+V (or a Companion button) pauses and resumes it.
  </p>
  <label class="check">
    <input type="checkbox" bind:checked={indicator} />
    <span>Show a small "Following / Unsure" label over the notes</span>
  </label>

  <label class="check">
    <input type="checkbox" bind:checked={hint} />
    <span>Give the speech recogniser the notes as a hint (experimental)</span>
  </label>
  <p class="note">
    Whisper is shown the words around your place in the notes, so names and technical words are more likely
    to be spelled the way the notes spell them. It helps most with scripted speeches. If the speaker
    ad-libs a lot it can pull the recogniser towards the script, so try it both ways. The Diagnostics log
    shows whether it is on.
  </p>

  <p class="status" class:good={statusKind === "good"} class:bad={statusKind === "bad"}>{statusText}</p>

  {#if installOptions && files && (!files.program || !files.model || installing || installDone)}
    <div class="install">
      <h3>Set up automatically</h3>
      {#if installDone}
        <p class="status good">Installed. Voice follow is now switched on. Check the microphone below, then try it on a slide with notes.</p>
      {:else if !installOptions.supported}
        <p class="note">{installOptions.reason}</p>
      {:else}
        <p class="note">
          Downloads the speech helper (about {installOptions.helperMb} MB) and the model you choose, and checks
          both. It needs the internet once; after that voice follow works offline. To set up a laptop with no
          internet, copy this whole folder from one that is already set up.
        </p>
        <div class="models" role="radiogroup" aria-label="Speech model">
          {#each installOptions.models as option}
            <label class="model" class:picked={choice === option.id}>
              <input type="radio" name="voice-model" value={option.id} bind:group={choice} disabled={installing} />
              <span class="model-text">
                <b>{option.label}</b> <em>{option.sizeMb} MB</em>
                <span class="blurb">{BLURBS[option.id] ?? ""}</span>
              </span>
            </label>
          {/each}
        </div>
        {#if installing}
          <div class="progress" aria-label="Download progress"><div class="fill" style="width: {installPercent}%"></div></div>
          <p class="note">{installDetail}</p>
          <button type="button" on:click={cancelInstall}>Cancel</button>
        {:else}
          <button type="button" class="go" on:click={startInstall}>Download and install</button>
        {/if}
        {#if installError}<p class="status bad">{installError}</p>{/if}
      {/if}
    </div>
  {/if}

  <h3>Speech helper files</h3>
  <p class="note">
    Voice follow runs offline using Whisper. It needs two files in one folder: the helper program
    (<code>whisper-server.exe</code>) and a model (a <code>ggml-....bin</code> file, such as
    <code>ggml-small.en.bin</code>).
  </p>
  <ul class="files">
    <li class:ok={files?.program} class:missing={files && !files.program}>
      Helper program: {files?.program ? "found" : "not found"}
    </li>
    <li class:ok={files?.model} class:missing={files && !files.model}>
      Model: {files?.model ? files.model + (files.modelSizeMb ? " (" + files.modelSizeMb + " MB)" : "") : "not found"}
    </li>
  </ul>
  {#if files}
    <p class="note small">Folder: <code>{files.folder}</code></p>
  {/if}
  <div class="row">
    <button type="button" on:click={openFolder}>Open folder</button>
    <button type="button" on:click={refreshFiles}>Check again</button>
  </div>
  {#if message}<p class="status bad">{message}</p>{/if}

  <h3>Advanced (this laptop only)</h3>
  <label class="field">
    <span>Model file name (leave empty to choose automatically)</span>
    <input type="text" bind:value={model} placeholder="ggml-small.en.bin" />
  </label>
  <label class="field">
    <span>Processor threads (0 = automatic)</span>
    <input type="number" min="0" max="32" bind:value={threads} />
  </label>
  <label class="field">
    <span>Helper port</span>
    <input type="number" min="1024" max="65535" bind:value={port} />
  </label>
</div>

<style>
  .check {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    margin: 0.3rem 0;
  }
  .note {
    color: #9a9a9e;
    margin: 0.25rem 0 0.7rem;
  }
  .note.small {
    font-size: 0.85em;
    word-break: break-all;
  }
  h3 {
    margin: 1.2rem 0 0.3rem;
    font-size: 1rem;
  }
  .status {
    margin: 0.7rem 0;
    padding: 0.5rem 0.8rem;
    border-radius: 6px;
    background: #2c2c2e;
    color: #d0d0d4;
  }
  .status.good {
    background: #14391f;
    color: #8fe3a8;
  }
  .status.bad {
    background: #4a1d12;
    color: #ffb199;
  }
  .files {
    list-style: none;
    padding: 0;
    margin: 0.3rem 0;
  }
  .files li {
    padding: 0.2rem 0;
  }
  .files li.ok::before {
    content: "\2713  ";
    color: #8fe3a8;
  }
  .files li.missing::before {
    content: "\2717  ";
    color: #ffb199;
  }
  .install {
    margin: 0.8rem 0;
    padding: 0.2rem 0.9rem 0.9rem;
    border: 1px solid #48484a;
    border-radius: 8px;
    background: #202023;
  }
  .models {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    margin: 0.5rem 0 0.8rem;
  }
  .model {
    display: flex;
    gap: 0.6rem;
    align-items: flex-start;
    padding: 0.5rem 0.7rem;
    border: 1px solid #48484a;
    border-radius: 6px;
    cursor: pointer;
  }
  .model.picked {
    border-color: #2a7ac8;
    background: #14283a;
  }
  .model-text {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
  }
  .model-text em {
    font-style: normal;
    color: #9a9a9e;
    margin-left: 0.3rem;
  }
  .blurb {
    color: #b0b0b4;
    font-size: 0.9em;
  }
  .progress {
    height: 0.8rem;
    background: #101012;
    border: 1px solid #48484a;
    border-radius: 4px;
    overflow: hidden;
    margin: 0.4rem 0;
  }
  .fill {
    height: 100%;
    background: #2a7ac8;
    transition: width 200ms linear;
  }
  .go {
    background: #0a4a8a;
    border-color: #2a7ac8;
    color: #fff;
  }
  .row {
    display: flex;
    gap: 0.5rem;
    margin: 0.5rem 0;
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
  button:hover {
    background: #3a3a3c;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    margin-bottom: 0.7rem;
  }
  input[type="text"],
  input[type="number"] {
    padding: 0.4rem 0.5rem;
    background: #2c2c2e;
    color: inherit;
    border: 1px solid #48484a;
    border-radius: 4px;
    font: inherit;
  }
  code {
    background: #2c2c2e;
    padding: 0 0.3rem;
    border-radius: 3px;
  }
</style>

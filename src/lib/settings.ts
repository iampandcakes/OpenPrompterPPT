// Settings shared by the teleprompter window and the settings window.
//
// To add a new setting: add it to the Settings type and to DEFAULTS below,
// add a control for it in src/routes/settings/+page.svelte, and use it in
// src/routes/+page.svelte. Anything missing from a saved settings file is
// filled in from DEFAULTS, so old settings files keep working.

import { invoke } from "@tauri-apps/api/core";

export type Settings = {
  // Text
  fontFamily: string;
  customFont: string; // if filled in, used instead of fontFamily
  fontSize: number; // pixels
  lineHeight: number; // multiple of the font size
  textColor: string;
  textOpacity: number; // percent (0-100)
  backgroundColor: string;
  backgroundOpacity: number; // percent (0-100)
  marginLeft: number; // pixels left of the text
  marginRight: number; // pixels right of the text
  marginTop: number; // pixels above the text area
  marginBottom: number; // pixels below the text area
  textOutlineWidth: number; // pixels round each letter, 0 for none
  textOutlineColor: string;
  textOutlineOpacity: number; // percent

  // Mirroring
  mirrorX: boolean; // flip left and right
  mirrorY: boolean; // flip top and bottom
  mirrorSettingsWindow: boolean; // flip the settings window the same way

  // Reading line
  bandEnabled: boolean; // show a highlight band behind one line
  bandPosition: number; // how far down the window the line sits, in percent
  bandColor: string;
  bandOpacity: number; // percent
  bandWidth: number; // percent of the window width, centred
  bandHeightScale: number; // scale factor multiplier for highlight band thickness
  dimOutside: boolean; // dim the text above and below the band
  dimAmount: number; // percent

  // Scrolling feel
  defaultSpeed: number; // speed level, 1 to 30
  nudge: number; // pixels moved by the up and down controls
  nudgeSmoothing: number; // higher = snappier nudges
  nudgeRepeatMs: number; // how often a held nudge key repeats, in milliseconds

  // Window
  barPosition: "top" | "bottom" | "off"; // where the top bar goes, or off
  keybinds: Record<string, string>; // keyboard shortcuts that differ from the standard ones
  hotkeysEnabled: boolean; // off = this laptop registers no keyboard shortcuts at all
  oscPort: number; // the port Companion / OSC messages are sent to (restart to change)
  // Microphone for voice follow. These belong to this laptop, not to presets.
  micDevice: string; // an id from the list of inputs, or "" for the system default
  micAutoGain: boolean; // keep the voice at a steady level automatically
  micGainDb: number; // the gain to use when automatic gain is off (-20 to +30)
  // Voice follow: the notes scroll by following the speaker's voice.
  voiceFollow: boolean;
  voiceHint: boolean; // give the speech recogniser the words around the current place in the notes as a hint
  voiceIndicator: boolean; // show a small "Following / Unsure" label over the notes
  voiceModel: string; // the speech model's file name, or "" to choose one automatically (this laptop only)
  voiceThreads: number; // processor threads for speech recognition, 0 = automatic (this laptop only)
  voicePort: number; // the port the speech helper listens on (this laptop only)
  role: "standalone" | "host" | "display"; // this laptop's job in a two-laptop setup
  networkPort: number; // the port the host listens on
  hostAddress: string; // the host laptop's address (display laptops only)
  pairingCode: string; // the shared code that lets a display connect
  deviceName: string; // this laptop's name, shown on the host
  settingsOnTop: boolean; // keep the settings window on top
  showBuilds: boolean; // builds (animation clicks) left on the slide, in the top bar
  showConnectionLight: boolean; // the coloured dot showing the PowerPoint link
  showPresetName: boolean; // the name of the loaded preset, under the Settings button
  keepOnTop: boolean; // the teleprompter window stays on top of other windows
  allowCapture: boolean; // let screenshots, recordings and screen sharing see the windows
  showFocusIndicator: boolean; // shows whether PowerPoint is the window in focus
  focusWarning: "off" | "top" | "bottom"; // a large bar over the notes when PowerPoint is not in focus
  focusWarningScale: number; // percent
  focusWarningColor: string; // background colour of the large bar
  buildsDisplay: "auto" | "always"; // builds only when the slide has some, or always
  buildsFormat: "of" | "left"; // "Build 2 of 5" or "3 Builds Left"
  videoDisplay: "auto" | "always" | "off"; // video time in the top bar
  videoScale: number; // percent
  videoColor: string;
  showClock: boolean; // the computer's time, in the top bar
  clock24h: boolean; // 24 hour clock instead of AM and PM
  clockSeconds: boolean; // show seconds on the clock

  // Top bar sizes and colours. A colour of "" means the bar's normal colour.
  barScale: number; // percent, for the whole top bar
  slideInfoScale: number; // percent, for "Slide 3 of 10 ... Edit Mode"
  slideInfoColor: string;
  buildsScale: number; // percent, for "Builds Left"
  buildsColor: string;
  clockScale: number; // percent, for the clock
  clockColor: string;

  // Presets leave these settings alone: they are the same in every preset.
  // Every other setting is remembered separately by each preset.
  globalKeys: string[];

  // Clicker button: a spare clicker button rebound to a key such as F24.
  // One press scrolls down, two presses scroll up, three go to the top.
  clickerEnabled: boolean;
  clickerKey: string; // for example "F24"
  clickerDoubleMs: number; // how quickly a second press must follow, in milliseconds

  // Look ahead: the next slide's notes
  lookAheadMode: "off" | "inline" | "strip"; // after the notes, in a strip, or off
  lookAheadOpacity: number; // percent

  // Web strip: any web page shown in a strip, such as a timer, clock or
  // cue display (for example an Ontime timer page)
  stripEnabled: boolean; // turns the strip on or off without losing its address
  stripUrl: string;
  stripPosition: "top" | "bottom" | "background";
  stripHeight: number; // pixels (at least MIN_STRIP_HEIGHT)
  stripScale: number; // zoom scale percentage for the iframe content (10% to 200%)
  stripMarginLeft: number; // pixels of space left of the page
  stripMarginRight: number; // pixels of space right of the page
  stripOffsetX: number; // pixels to slide the page left (negative) or right (positive)
};

export const DEFAULTS: Settings = {
  fontFamily: "Segoe UI",
  customFont: "",
  fontSize: 32,
  lineHeight: 1.5,
  textColor: "#ffffff",
  textOpacity: 100,
  backgroundColor: "#111111",
  backgroundOpacity: 100,
  marginLeft: 24,
  marginRight: 24,
  marginTop: 0,
  marginBottom: 0,
  textOutlineWidth: 0,
  textOutlineColor: "#000000",
  textOutlineOpacity: 100,

  mirrorX: false,
  mirrorY: false,
  mirrorSettingsWindow: false,

  bandEnabled: true,
  bandPosition: 30,
  bandColor: "#3a3a3a",
  bandOpacity: 100,
  bandWidth: 100,
  bandHeightScale: 1.0,
  dimOutside: false,
  dimAmount: 50,

  defaultSpeed: 3,
  nudge: 160,
  nudgeSmoothing: 6,
  nudgeRepeatMs: 140,

  barPosition: "top",
  keybinds: {},
  hotkeysEnabled: true,
  oscPort: 9000,
  micDevice: "",
  micAutoGain: true,
  micGainDb: 0,
  voiceFollow: false,
  voiceHint: false,
  voiceIndicator: true,
  voiceModel: "",
  voiceThreads: 0,
  voicePort: 8178,
  role: "standalone",
  networkPort: 9100,
  hostAddress: "",
  pairingCode: "",
  deviceName: "",
  settingsOnTop: true,
  showBuilds: true,
  showConnectionLight: true,
  showPresetName: false,
  keepOnTop: true,
  allowCapture: false,
  showFocusIndicator: false,
  focusWarning: "off",
  focusWarningScale: 100,
  focusWarningColor: "#ff4d00",
  buildsDisplay: "auto",
  buildsFormat: "of",
  videoDisplay: "auto",
  videoScale: 100,
  videoColor: "",
  showClock: false,
  clock24h: true,
  clockSeconds: false,

  barScale: 100,
  slideInfoScale: 100,
  slideInfoColor: "",
  buildsScale: 100,
  buildsColor: "",
  clockScale: 100,
  clockColor: "",

  globalKeys: [
    "mirrorX",
    "mirrorY",
    "keepOnTop",
    "allowCapture",
    "showPresetName",
    "settingsOnTop",
    "mirrorSettingsWindow",
  ],


  clickerEnabled: false,
  clickerKey: "F24",
  clickerDoubleMs: 250,

  lookAheadMode: "inline",
  lookAheadOpacity: 45,

  stripEnabled: false,
  stripUrl: "",
  stripPosition: "bottom",
  stripHeight: 200,
  stripScale: 100,
  stripMarginLeft: 0,
  stripMarginRight: 0,
  stripOffsetX: 0,
};

// Plain-English names for every setting. They are used in the list of which
// settings presets leave alone, and in "change one setting in every preset".
export const SETTING_LABELS: Record<keyof Settings, string> = {
  fontFamily: "Font",
  customFont: "Other installed font",
  fontSize: "Text size",
  lineHeight: "Line spacing",
  textColor: "Text colour",
  textOpacity: "Text opacity",
  backgroundColor: "Background colour",
  backgroundOpacity: "Background window opacity",
  marginLeft: "Left margin",
  marginRight: "Right margin",
  marginTop: "Top margin",
  marginBottom: "Bottom margin",
  textOutlineWidth: "Text outline width",
  textOutlineColor: "Text outline colour",
  textOutlineOpacity: "Text outline opacity",
  mirrorX: "Flip left and right",
  mirrorY: "Flip top and bottom",
  mirrorSettingsWindow: "Flip the settings window too",
  bandEnabled: "Show the highlight band",
  bandPosition: "Band position",
  bandColor: "Band colour",
  bandOpacity: "Band strength",
  bandWidth: "Band width",
  bandHeightScale: "Band thickness",
  dimOutside: "Dim the text above and below",
  dimAmount: "Dimming amount",
  defaultSpeed: "Starting speed",
  nudge: "Nudge distance",
  nudgeSmoothing: "Nudge smoothness",
  nudgeRepeatMs: "Held nudge repeat speed",
  barPosition: "Top bar position",
  keybinds: "Keyboard shortcuts",
  hotkeysEnabled: "Keyboard shortcuts on this laptop",
  oscPort: "OSC port",
  micDevice: "Microphone",
  micAutoGain: "Automatic microphone gain",
  micGainDb: "Manual microphone gain",
  voiceFollow: "Voice follow",
  voiceHint: "Give the speech recogniser the notes as a hint",
  voiceIndicator: "Voice follow label on the notes",
  voiceModel: "Speech model file",
  voiceThreads: "Speech recognition threads",
  voicePort: "Speech helper port",
  role: "This laptop's job",
  networkPort: "Network port",
  hostAddress: "Host laptop address",
  pairingCode: "Pairing code",
  deviceName: "This laptop's name",
  settingsOnTop: "Keep the settings window on top",
  showBuilds: "Show builds left",
  showConnectionLight: "Show the connection status light",
  showPresetName: "Show the preset name",
  keepOnTop: "Keep the teleprompter on top",
  allowCapture: "Show in screenshots and screen sharing",
  showFocusIndicator: "Show whether PowerPoint is in focus",
  focusWarning: "Large PowerPoint not in focus warning",
  focusWarningScale: "Focus warning size",
  focusWarningColor: "Focus warning colour",
  buildsDisplay: "When to show builds",
  buildsFormat: "Builds wording",
  videoDisplay: "Video time",
  videoScale: "Video time size",
  videoColor: "Video time colour",
  showClock: "Show the clock",
  clock24h: "24 hour clock",
  clockSeconds: "Clock seconds",
  barScale: "Top bar size",
  slideInfoScale: "Slide info size",
  slideInfoColor: "Slide info colour",
  buildsScale: "Builds left size",
  buildsColor: "Builds left colour",
  clockScale: "Clock size",
  clockColor: "Clock colour",
  globalKeys: "Which settings presets leave alone",
  clickerEnabled: "Use the clicker button",
  clickerKey: "Clicker key",
  clickerDoubleMs: "Double-press speed",
  lookAheadMode: "Look ahead mode",
  lookAheadOpacity: "Look-ahead strength",
  stripEnabled: "Show the web strip",
  stripUrl: "Web strip address",
  stripPosition: "Web strip position",
  stripHeight: "Web strip height",
  stripScale: "Web strip zoom",
  stripMarginLeft: "Web strip left margin",
  stripMarginRight: "Web strip right margin",
  stripOffsetX: "Web strip horizontal offset",
};

// Settings that belong to this laptop, never to a preset.
export const MACHINE_KEYS: string[] = [
  "role",
  "networkPort",
  "hostAddress",
  "pairingCode",
  "deviceName",
  "keybinds",
  "hotkeysEnabled",
  "oscPort",
  "micDevice",
  "micAutoGain",
  "micGainDb",
  "voiceModel",
  "voiceThreads",
  "voicePort",
];

// Every setting a preset can remember (all of them except the list of
// settings presets leave alone, and the ones that belong to this laptop).
export const PRESETTABLE_KEYS: string[] = Object.keys(SETTING_LABELS).filter(
  (key) => key !== "globalKeys" && !MACHINE_KEYS.includes(key)
);

// Is this setting the same in every preset?
export function isGlobal(globalKeys: string[], key: string): boolean {
  return globalKeys.includes(key);
}

// Are all of these settings the same in every preset?
export function allGlobal(globalKeys: string[], keys: string[]): boolean {
  return keys.every((key) => globalKeys.includes(key));
}

// Returns a new list with these settings made global (the same in every
// preset) or per preset (remembered by each preset).
export function withScope(globalKeys: string[], keys: string[], makeGlobal: boolean): string[] {
  const rest = globalKeys.filter((key) => !keys.includes(key));
  return makeGlobal ? [...rest, ...keys] : rest;
}

// Common fonts that come with Windows. Fonts you add to the "fonts" folder
// (see src/lib/fonts.ts) are listed separately, above these.
export const FONT_CHOICES: string[] = [
  "Segoe UI",
  "Arial",
  "Verdana",
  "Tahoma",
  "Trebuchet MS",
  "Georgia",
  "Consolas",
];

// The smallest web strip height the slider allows.
export const MIN_STRIP_HEIGHT = 20;

export function mergeSettings(saved: unknown): Settings {
  const merged: Settings = { ...DEFAULTS };
  if (saved && typeof saved === "object") {
    Object.assign(merged, saved);

    // Older settings files had one margin for both sides ("marginX").
    // Use it for the left and right margins, then drop it.
    const old = saved as Record<string, unknown>;
    if (typeof old.marginX === "number") {
      if (!("marginLeft" in old)) merged.marginLeft = old.marginX;
      if (!("marginRight" in old)) merged.marginRight = old.marginX;
    }
    delete (merged as Record<string, unknown>).marginX;

    // Older settings files had a tick box for the top bar ("showBar").
    if ("showBar" in old && !("barPosition" in old)) {
      merged.barPosition = old.showBar === false ? "off" : "top";
    }
    delete (merged as Record<string, unknown>).showBar;

    // Older settings had one switch for the two slide keys. Now each
    // shortcut can be changed, so "off" becomes "no key" for both.
    if (old.slideHotkeys === false) {
      const keys: Record<string, string> = { ...(merged.keybinds ?? {}) };
      if (!("slide:previous" in keys)) keys["slide:previous"] = "";
      if (!("slide:next" in keys)) keys["slide:next"] = "";
      merged.keybinds = keys;
    }
    delete (merged as Record<string, unknown>).slideHotkeys;

    // A web strip height of 0 used to be a second way to hide the strip.
    // Now only the "Show the web strip" switch does that.
    if (typeof merged.stripHeight === "number" && merged.stripHeight < MIN_STRIP_HEIGHT) {
      if (merged.stripHeight <= 0) merged.stripEnabled = false;
      merged.stripHeight = merged.stripHeight <= 0 ? DEFAULTS.stripHeight : MIN_STRIP_HEIGHT;
    }
  }
  return merged;
}

/** The outline colour as CSS, with its opacity mixed in. */
export function outlineColor(s: Settings): string {
  const color = /^#[0-9a-f]{6}$/i.test(s.textOutlineColor) ? s.textOutlineColor : "#000000";
  const opacity = Math.min(100, Math.max(0, Number(s.textOutlineOpacity) || 0));
  return `color-mix(in srgb, ${color} ${opacity}%, transparent)`;
}

/** Inline CSS for the text outline (for previews), or "" with the outline off. */
export function outlineStyle(s: Settings): string {
  const width = Number(s.textOutlineWidth) || 0;
  if (width <= 0) return "";
  return `-webkit-text-stroke: ${width * 2}px ${outlineColor(s)}; paint-order: stroke fill`;
}

export function fontStack(s: Settings): string {
  const chosen = s.customFont.trim() || s.fontFamily;
  const name = chosen.replace(/["';{}]/g, "").trim();
  if (name.includes(",")) return name;
  return '"' + name + '", sans-serif';
}

export async function loadSettings(): Promise<Settings> {
  try {
    const saved = await invoke("get_settings");
    return mergeSettings(saved);
  } catch (error) {
    console.error("Could not load settings:", error);
    return { ...DEFAULTS };
  }
}

export async function saveSettings(settings: Settings): Promise<void> {
  await invoke("save_settings", { settings });
}
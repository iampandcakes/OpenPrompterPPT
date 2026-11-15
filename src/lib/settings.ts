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

  // Window
  showBar: boolean; // the status line at the top
  settingsOnTop: boolean; // keep the settings window on top
  showBuilds: boolean; // builds (animation clicks) left on the slide, in the top bar
  showConnectionLight: boolean; // the coloured dot showing the PowerPoint link
  showPresetName: boolean; // the name of the loaded preset, under the Settings link

  // Slide hotkeys: Ctrl+Alt+Left is the previous slide, Ctrl+Alt+Right the next.
  slideHotkeys: boolean;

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
  stripHeight: number; // pixels; 0 hides the strip
  stripScale: number; // zoom scale percentage for the iframe content (10% to 200%)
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

  showBar: true,
  settingsOnTop: false,
  showBuilds: true,
  showConnectionLight: true,
  showPresetName: false,

  slideHotkeys: true,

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
};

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
  }
  return merged;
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
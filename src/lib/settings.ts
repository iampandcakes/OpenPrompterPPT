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
  marginX: number; // pixels left and right of the text

  // Mirroring
  mirrorX: boolean; // flip left and right
  mirrorY: boolean; // flip top and bottom

  // Reading line
  bandEnabled: boolean; // show a highlight band behind one line
  bandPosition: number; // how far down the window the line sits, in percent
  bandColor: string;
  bandOpacity: number; // percent
  bandHeightScale: number; // scale factor multiplier for highlight band thickness (e.g. 1.0 to 3.0)
  dimOutside: boolean; // dim the text above and below the band
  dimAmount: number; // percent

  // Scrolling feel
  defaultSpeed: number; // speed level, 1 to 30
  nudge: number; // pixels moved by the up and down controls
  nudgeSmoothing: number; // higher = snappier nudges

  // Window
  showBar: boolean; // the status line at the top

  // Timer strip (for example an Ontime timer page)
  stripUrl: string;
  stripPosition: "top" | "bottom" | "background";
  stripHeight: number; // pixels; 0 hides the strip
  stripScale: number; // zoom scale percentage for the iframe content to prevent cutoffs (50% to 200%)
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
  marginX: 24,

  mirrorX: false,
  mirrorY: false,

  bandEnabled: true,
  bandPosition: 30,
  bandColor: "#3a3a3a",
  bandOpacity: 100,
  bandHeightScale: 1.0,
  dimOutside: false,
  dimAmount: 50,

  defaultSpeed: 3,
  nudge: 160,
  nudgeSmoothing: 6,

  showBar: true,

  stripUrl: "",
  stripPosition: "top",
  stripHeight: 0,
  stripScale: 100,
};

// Fonts offered in the list. OpenDyslexic is bundled with the app (see
// src/lib/fonts.css); the others are common fonts that come with Windows.
export const FONT_CHOICES: string[] = [
  "OpenDyslexic",
  "Segoe UI",
  "Arial",
  "Verdana",
  "Tahoma",
  "Trebuchet MS",
  "Georgia",
  "Consolas",
];

// Fills in anything missing from saved settings with the defaults.
export function mergeSettings(saved: unknown): Settings {
  const merged: Settings = { ...DEFAULTS };
  if (saved && typeof saved === "object") {
    Object.assign(merged, saved);
  }
  return merged;
}

// The CSS font-family to use, based on the font settings.
export function fontStack(s: Settings): string {
  const chosen = s.customFont.trim() || s.fontFamily;
  // Remove characters that could break the CSS.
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
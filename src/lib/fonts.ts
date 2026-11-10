// Loads fonts from the "fonts" folder.
//
// Put font files (.woff2, .woff, .otf or .ttf) in the fonts folder, in
// subfolders if you like, and restart the app. Each font then appears in
// the font list in the settings window.
//
// Where the app looks is decided in src-tauri/src/lib.rs (font_dirs):
//   - while developing: the "fonts" folder in the project folder
//   - next to the program: a "fonts" folder beside the .exe
//   - for your user: a "fonts" folder in the app's config folder
//
// Fonts are named from their file names: "OpenDyslexic-Bold.otf" becomes
// the bold style of the font "OpenDyslexic". Names ending in -Regular,
// -Bold, -Italic or -BoldItalic are recognised.

import { invoke } from "@tauri-apps/api/core";

export type FontFileInfo = {
  path: string;
  family: string;
  weight: string;
  style: string;
  rank: number; // lower is preferred when the same font comes in several formats
};

const FORMAT_RANK: Record<string, number> = {
  woff2: 0,
  woff: 1,
  otf: 2,
  ttf: 3,
};

type StyleWord = { weight?: string; style?: string };

const STYLE_WORDS: Record<string, StyleWord> = {
  regular: {},
  bold: { weight: "bold" },
  italic: { style: "italic" },
  oblique: { style: "italic" },
  bolditalic: { weight: "bold", style: "italic" },
  boldoblique: { weight: "bold", style: "italic" },
};

// Works out the font name and style from a font file's path.
export function describeFontFile(path: string): FontFileInfo | null {
  const fileName = path.split(/[\\/]/).pop() ?? "";
  const dot = fileName.lastIndexOf(".");
  if (dot <= 0) return null;

  const extension = fileName.slice(dot + 1).toLowerCase();
  if (!(extension in FORMAT_RANK)) return null;

  let base = fileName.slice(0, dot);
  let weight = "normal";
  let style = "normal";

  // Take off style words from the end, such as "-Bold" and "-Italic".
  for (let i = 0; i < 2; i++) {
    const dash = base.lastIndexOf("-");
    if (dash <= 0) break;
    const word = base
      .slice(dash + 1)
      .toLowerCase()
      .replace(/[\s_]/g, "");
    const match = STYLE_WORDS[word];
    if (!match) break;
    if (match.weight) weight = match.weight;
    if (match.style) style = match.style;
    base = base.slice(0, dash);
  }

  const family = base.trim();
  if (family.length === 0) return null;

  return { path, family, weight, style, rank: FORMAT_RANK[extension] };
}

export type FolderFonts = {
  families: string[]; // the font names that were loaded
  folders: string[]; // the folders that are searched
};

// Finds the fonts in the fonts folders and makes them available to the page.
export async function loadFolderFonts(): Promise<FolderFonts> {
  let found: { folders: string[]; files: string[] };
  try {
    found = await invoke<{ folders: string[]; files: string[] }>("list_fonts");
  } catch (error) {
    console.warn("Could not look for fonts:", error);
    return { families: [], folders: [] };
  }

  // If the same font is there in several formats, use the best one.
  const best = new Map<string, FontFileInfo>();
  for (const path of found.files) {
    const info = describeFontFile(path);
    if (!info) continue;
    const key = info.family.toLowerCase() + "|" + info.weight + "|" + info.style;
    const existing = best.get(key);
    if (!existing || info.rank < existing.rank) {
      best.set(key, info);
    }
  }

  const families = new Set<string>();
  for (const info of best.values()) {
    try {
      const data = await invoke<ArrayBuffer>("read_font", { path: info.path });
      const face = new FontFace(info.family, data, {
        weight: info.weight,
        style: info.style,
      });
      await face.load();
      document.fonts.add(face);
      families.add(info.family);
    } catch (error) {
      console.warn("Could not load the font", info.path, error);
    }
  }

  return { families: Array.from(families).sort(), folders: found.folders };
}

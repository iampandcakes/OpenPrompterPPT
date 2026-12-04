# Your own button icons

The module has its own icons, drawn in `tools/make-icons.cjs`, so it needs no outside artwork. This folder is for swapping in your own.

Files in sub-folders are not used. `noun-project/` holds Noun Project downloads kept for reference; it is left out of git (see `.gitignore`).

Drop PNG files here to replace the built-in button icons, for example icons from The Noun Project (thenounproject.com).

1. Name the file after the icon it replaces, such as `play.png`. The names are:
   - Scrolling: `play`, `pause`, `playpause`, `faster`, `slower`, `speed`, `nudge_up`, `nudge_down`, `top`
   - PowerPoint: `next`, `previous`, `goto`, `slides`, `builds`, `powerpoint`, `video`
   - Voice follow: `mic`, `mic_off`
   - Text: `text_bigger`, `text_smaller`
   - Presets and window: `preset`, `bar`, `ontop`, `fullscreen`, `settings`, `link`
2. In the `companion` folder, run `npm run icons`, then `npm run package`, and import the new package into Companion. Bump the version in `package.json` first.

How the files are handled:

- The whole picture is used, including the space round its edges, so it looks as it does in the download. Square PNGs (512 x 512 or bigger) work best; others are centred.
- It is made white to match the other icons, so a plain black Noun Project download is ideal.
- A white background is made clear. Crop off any credit text first, or it becomes part of the icon.
- To keep a picture's own colours, name it `play.keep.png`.
- A name not in the list adds a new icon. Presets only use the names above, but you can use the new one in your own changes to `src/presets.js`.

Noun Project icons used under the free licence (CC BY) need a credit, such as "Play by Jane Doe from Noun Project". Put the credits in `CREDITS.md` in this folder, especially if the module is ever shared or published.

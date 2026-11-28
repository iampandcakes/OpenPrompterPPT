// voicepos.ts
//
// Links the words the matcher counts (follow.ts) to places on the screen.
// The matcher numbers every word of the notes. This works out how far down
// the notes each of those words is, so the page can scroll to the word the
// speaker has reached.

import { tokenize } from "./follow";

// For each word of the notes (in the order the matcher counts them), how far
// down it is, in pixels, measured from the top of the notes' first line.
// `content` is the notes element; each paragraph is a ".para" holding a
// ".text" with the words in it (bullets are outside ".text", so they are
// not counted, and neither is the "next slide" block below the notes).
export function wordOffsets(content: HTMLElement): number[] {
  const texts = Array.from(content.querySelectorAll<HTMLElement>(":scope > .para .text"));
  const contentTop = content.getBoundingClientRect().top;
  const padding = parseFloat(content.style.paddingTop || "0") || 0;
  const offsets: number[] = [];
  const range = document.createRange();
  let previous = 0;

  for (const element of texts) {
    // The text nodes in order, and where each starts within the paragraph.
    const nodes: { node: Text; start: number }[] = [];
    let text = "";
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      nodes.push({ node: node as Text, start: text.length });
      text += (node as Text).data;
    }

    let at = 0;
    for (const token of tokenize(text)) {
      while (at + 1 < nodes.length && nodes[at + 1].start <= token.start) at++;
      const { node, start } = nodes[at];
      const from = token.start - start;
      range.setStart(node, from);
      range.setEnd(node, Math.min(node.length, from + 1));
      const rect = range.getBoundingClientRect();
      // A word that cannot be measured (hidden) is taken to be where the last one was.
      const offset = rect.height > 0 ? rect.top - contentTop - padding : previous;
      offsets.push(offset);
      previous = offset;
    }
  }
  return offsets;
}

// How far down the word with this number is (the last word if it is past the end).
export function offsetOfWord(offsets: number[], word: number): number | null {
  if (offsets.length === 0) return null;
  return offsets[Math.max(0, Math.min(offsets.length - 1, Math.floor(word)))];
}

// The number of the first word at or below this distance down the notes.
export function wordAtOffset(offsets: number[], y: number, tolerance = 2): number {
  for (let i = 0; i < offsets.length; i++) {
    if (offsets[i] >= y - tolerance) return i;
  }
  return Math.max(0, offsets.length - 1);
}

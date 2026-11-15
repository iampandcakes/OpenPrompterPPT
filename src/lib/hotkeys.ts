// Turns a key press in the settings window into the text the app uses for a
// hotkey, such as "Ctrl+Alt+1" or "F24". Used by the "press the keys" boxes.

export type CapturedKey = {
  accelerator: string; // for example "Ctrl+Alt+Left"; empty if the key can't be used
  problem: string; // what to tell the person if it can't be used
};

// The parts of a keyboard event this needs (so it can be tested without a browser).
export type KeyInfo = {
  code: string;
  key: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
};

const MODIFIER_KEYS = ["Control", "Alt", "Shift", "Meta", "AltGraph"];

// Keys with their own names, from the browser's name to the app's.
const NAMED_KEYS: Record<string, string> = {
  Space: "Space",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  Insert: "Insert",
  Delete: "Delete",
  Enter: "Enter",
  Tab: "Tab",
  Minus: "Minus",
  Equal: "Equal",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  Backslash: "Backslash",
  Semicolon: "Semicolon",
  Quote: "Quote",
  BracketLeft: "BracketLeft",
  BracketRight: "BracketRight",
  Backquote: "Backquote",
};

// Returns null while only a modifier (Ctrl, Alt, Shift) is held, because the
// person is still part way through pressing the combination.
export function acceleratorFromEvent(event: KeyInfo): CapturedKey | null {
  if (MODIFIER_KEYS.includes(event.key)) return null;

  let key = "";
  const code = event.code;
  const letter = /^Key([A-Z])$/.exec(code);
  const digit = /^Digit([0-9])$/.exec(code);
  const numpad = /^Numpad([0-9])$/.exec(code);
  const functionKey = /^F([0-9]{1,2})$/.exec(code);

  if (letter) key = letter[1];
  else if (digit) key = digit[1];
  else if (numpad) key = "Numpad" + numpad[1];
  else if (functionKey) key = "F" + functionKey[1];
  else if (code in NAMED_KEYS) key = NAMED_KEYS[code];
  else return { accelerator: "", problem: "That key can't be used. Try another." };

  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (event.metaKey) parts.push("Super");
  parts.push(key);

  // Without Ctrl, Alt or the Windows key, the key would be taken from every
  // program, and typing it would stop working. F13 to F24 are the exception,
  // because keyboards do not have them.
  const hasMainModifier = event.ctrlKey || event.altKey || event.metaKey;
  const rareFunctionKey = functionKey !== null && Number(functionKey[1]) >= 13;
  if (!hasMainModifier && !rareFunctionKey) {
    return {
      accelerator: "",
      problem: "Add Ctrl or Alt, or use F13 to F24, so it does not block normal typing.",
    };
  }

  return { accelerator: parts.join("+"), problem: "" };
}

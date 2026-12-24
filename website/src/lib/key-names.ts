/**
 * The page writes keys as a Mac prints them. Elsewhere the app names them in
 * words (app/crates/kisa-ui/src/hotkeys/keys.rs), and so does the page.
 */
const WORDS: Record<string, string> = { "⌘": "Ctrl", "⇧": "Shift", "↵": "Enter" };

/** `⌘ ⇧ P` as `Ctrl+Shift+P`. Text without these keys stays as it is. */
export const inWords = (text: string) =>
  text.replace(
    /([⌘⇧↵])( ?)/g,
    (_, symbol: string, space: string) => `${WORDS[symbol]}${space && "+"}`
  );

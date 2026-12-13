import {
  ariaKeyshortcuts,
  formatShortcut,
  matchesShortcut,
} from "@ui-sdk/core/shortcuts";

import { HOTKEY_COMMANDS } from "@/hotkeys/commands";
import type { HotkeyCommandId, HotkeyPlatform } from "@/hotkeys/commands";

const isApple = (platform?: HotkeyPlatform): boolean =>
  platform === undefined
    ? ariaKeyshortcuts("mod") === "Meta"
    : platform === "mac";

export const getHotkeyModifierKey = (platform?: HotkeyPlatform): string =>
  ariaKeyshortcuts("mod", isApple(platform));

export const defaultBindings = (
  id: HotkeyCommandId,
  platform?: HotkeyPlatform
): readonly string[] => {
  const command = HOTKEY_COMMANDS[id];

  return "macBindings" in command && isApple(platform)
    ? command.macBindings
    : command.bindings;
};

export const parseHotkeyBinding = (binding: string) => {
  const parts = binding.split("+");

  return { key: parts.at(-1) ?? "", modifiers: parts.slice(0, -1) };
};

const KEY_NAMES = new Set([
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "Backspace",
  "Delete",
  "End",
  "Enter",
  "Escape",
  "Home",
  "Insert",
  "PageDown",
  "PageUp",
  "Space",
  "Tab",
]);

const MODIFIERS = ["Mod", "Control", "Alt", "Shift"];

const MODIFIER_KEYS = new Set([
  "Meta",
  "Control",
  "Alt",
  "Shift",
  "AltGraph",
  "CapsLock",
  "Fn",
]);

const LETTER_OR_DIGIT = /^[A-Z0-9]$/u;
const FUNCTION_KEY = /^F(?:[1-9]|1\d|2[0-4])$/u;
const PUNCTUATION = "-=[]\\;',./\u0060";

const SHIFTED_SYMBOLS = '!@#$%^&*()_+{}|:"<>?~';

// ui-sdk also matches a symbol by the character typed. Compare Shift+/ and
// ? as one shortcut, including on layouts where ? has its own key.
const SHIFTED_KEYS = new Map(
  [...`1234567890${PUNCTUATION}`].map((key, index) => [
    key,
    SHIFTED_SYMBOLS.charAt(index),
  ])
);

const isKey = (key: string) =>
  KEY_NAMES.has(key) ||
  FUNCTION_KEY.test(key) ||
  (key.length === 1 &&
    (LETTER_OR_DIGIT.test(key) ||
      PUNCTUATION.includes(key) ||
      SHIFTED_SYMBOLS.includes(key)));

export const toShortcutKeys = (binding: string): readonly string[] => {
  const { key, modifiers } = parseHotkeyBinding(binding);

  const shifted = modifiers.includes("Shift")
    ? SHIFTED_KEYS.get(key)
    : undefined;

  return shifted === undefined || shifted === "+"
    ? [binding.toLowerCase()]
    : [binding.toLowerCase(), [...modifiers, shifted].join("+").toLowerCase()];
};

export const canonicalBinding = (
  binding: string,
  platform?: HotkeyPlatform
): string => {
  const { key, modifiers } = parseHotkeyBinding(binding);

  const symbol = modifiers.includes("Shift")
    ? SHIFTED_KEYS.get(key)
    : undefined;

  const resolved = modifiers
    .filter((name) => name !== "Shift" || symbol === undefined)
    .map((name) => (name === "Mod" ? getHotkeyModifierKey(platform) : name))
    .toSorted();

  return [...resolved, symbol ?? key].join("+");
};

export const formatBinding = (
  binding: string,
  platform?: HotkeyPlatform
): string => formatShortcut(binding.toLowerCase(), isApple(platform));

export const ariaForBindings = (
  bindings: readonly string[],
  platform?: HotkeyPlatform
) =>
  bindings.length === 0
    ? undefined
    : ariaKeyshortcuts(bindings.join(" ").toLowerCase(), isApple(platform));

export const matchesBinding = (
  event: KeyboardEvent,
  binding: string
): boolean =>
  !event.isComposing &&
  event.keyCode !== 229 &&
  toShortcutKeys(binding).some((keys) => matchesShortcut(event, keys));

export const worksInText = (id: HotkeyCommandId, binding: string): boolean => {
  if (HOTKEY_COMMANDS[id].input === "ignore") {
    return false;
  }

  // A plain alternative such as C for New email must never eat typed text.
  return (
    binding === "Escape" ||
    binding.startsWith("Mod+") ||
    binding.startsWith("Control+")
  );
};

const RESERVED = new Set([
  "Mod+A",
  "Mod+C",
  "Mod+X",
  "Mod+V",
  "Mod+Shift+V",
  "Mod+Alt+Shift+V",
  "Mod+Y",
  "Mod+Shift+Z",
  "Mod+Q",
  "Mod+W",
  "Mod+Shift+W",
  "Mod+M",
  "Mod+H",
  "Mod+0",
  "Mod+-",
  "Mod+=",
  "Mod+Shift+=",
  "Mod+Shift+I",
  "Mod+Alt+I",
  "Mod+Alt+H",
  "Mod+Control+F",
  "F11",
  "F12",
  "Alt+F4",
  "Alt+Tab",
  "Mod+Space",
  "Mod+Tab",
  "Mod+Shift+Tab",
]);

// StarterKit's active formatting and text navigation commands. Shift+7
// and Shift+8 also arrive as the corresponding symbols on US keyboards.
const EDITING_KEYS = new Set([
  "Mod+B",
  "Mod+E",
  "Mod+I",
  "Mod+U",
  "Mod+Z",
  "Mod+Alt+0",
  "Mod+Alt+C",
  "Mod+Shift+7",
  "Mod+Shift+8",
  "Mod+&",
  "Mod+*",
  "Mod+Shift+B",
  "Mod+Shift+S",
  "Mod+Shift+U",
  "Control+A",
  "Control+D",
  "Control+E",
  "Control+H",
]);

const validModifiers = (binding: string, apple: boolean) => {
  const { key, modifiers } = parseHotkeyBinding(binding);
  const ordered = MODIFIERS.filter((name) => modifiers.includes(name));

  return (
    (apple || !modifiers.includes("Control")) &&
    !(modifiers.includes("Shift") && SHIFTED_SYMBOLS.includes(key)) &&
    [...ordered, key].join("+") === binding
  );
};

// Stored shortcuts pass the same checks as a newly recorded key. Only
// bindings are customizable. A command's scope and repeat policy stay fixed.
export const bindingProblem = (
  id: HotkeyCommandId,
  binding: string,
  platform?: HotkeyPlatform
): string | undefined => {
  const { key, modifiers } = parseHotkeyBinding(binding);
  const apple = isApple(platform);
  const definition = HOTKEY_COMMANDS[id];

  if (!isKey(key) || !validModifiers(binding, apple)) {
    return "That key isn’t supported. Try another shortcut.";
  }

  if (defaultBindings(id, platform).includes(binding)) {
    return;
  }

  if (
    key === "Tab" ||
    key === "Escape" ||
    key === "F6" ||
    RESERVED.has(binding)
  ) {
    return "That shortcut is reserved for navigation or editing.";
  }

  if (!apple && modifiers.includes("Alt") && modifiers.includes("Mod")) {
    return "Ctrl+Alt is reserved for typing with AltGr.";
  }

  if (
    (definition.scope === "composer" ||
      definition.scope === "thread-composer") &&
    !worksInText(id, binding)
  ) {
    return apple
      ? "Include Command or Control while composing."
      : "Include Ctrl while composing.";
  }

  if (
    worksInText(id, binding) &&
    (EDITING_KEYS.has(binding) ||
      key.startsWith("Arrow") ||
      ["Backspace", "Delete", "Home", "End", "PageUp", "PageDown"].includes(
        key
      ))
  ) {
    return "That shortcut is used to edit text.";
  }

  return undefined;
};

const keyFromEvent = (event: KeyboardEvent): string => {
  const { code, key } = event;

  if (key === " ") {
    return "Space";
  }

  if (key.length === 1 && isKey(key.toUpperCase())) {
    return key.toUpperCase();
  }

  // Option, dead keys and non-Latin layouts can hide the base letter.
  if (/^Key[A-Z]$/u.test(code)) {
    return code.slice(3);
  }

  if (/^Digit\d$/u.test(code)) {
    return code.slice(5);
  }

  return key;
};

export const recordBinding = (event: KeyboardEvent): string | undefined => {
  if (
    event.repeat ||
    event.isComposing ||
    event.keyCode === 229 ||
    MODIFIER_KEYS.has(event.key)
  ) {
    return;
  }

  const apple = isApple();
  const modifiers: string[] = [];

  if (apple ? event.metaKey : event.ctrlKey) {
    modifiers.push("Mod");
  }

  if (apple && event.ctrlKey) {
    modifiers.push("Control");
  }

  if (event.altKey) {
    modifiers.push("Alt");
  }

  let key = keyFromEvent(event);

  // Bind punctuation by the character the user typed, even when Shift
  // is needed for it on this layout. A literal + is ui-sdk's separator.
  if (event.shiftKey && key === "+") {
    modifiers.push("Shift");
    key = "=";
  } else if (
    event.shiftKey &&
    !(
      key.length === 1 &&
      (PUNCTUATION.includes(key) || SHIFTED_SYMBOLS.includes(key))
    )
  ) {
    modifiers.push("Shift");
  }

  const binding = [...modifiers, key].join("+");

  return isKey(key) && matchesBinding(event, binding) ? binding : "";
};

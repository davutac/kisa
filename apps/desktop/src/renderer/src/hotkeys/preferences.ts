import { createLocalStorage } from "@ui-sdk/core";
import { matchesShortcut, shortcuts } from "@ui-sdk/core/shortcuts";
import { useStore } from "zustand";
import { createStore } from "zustand/vanilla";

import {
  ariaForBindings,
  formatBinding,
  matchesBinding,
} from "@/hotkeys/bindings";
import { HOTKEY_COMMANDS } from "@/hotkeys/commands";
import type { HotkeyCommandId } from "@/hotkeys/commands";
import { bindingsFor, parseHotkeyOverrides } from "@/hotkeys/keymap";
import type { HotkeyOverrides } from "@/hotkeys/keymap";

const storage = createLocalStorage("kisa.shortcuts.v1");
const NO_BINDINGS: readonly string[] = [];

const store = createStore<HotkeyOverrides>()(() =>
  parseHotkeyOverrides(storage.get())
);

export const saveHotkeyOverrides = (overrides: HotkeyOverrides): boolean =>
  Object.keys(overrides).length === 0
    ? storage.remove()
    : storage.set(JSON.stringify(overrides));

// ui-sdk reports successful writes in this window and changes from other
// windows. Keep a single decoded snapshot for all command subscribers.
const updateOverrides = (value: string | null) =>
  store.setState(parseHotkeyOverrides(value), true);

export const watchHotkeyOverrides = () => {
  updateOverrides(storage.get());

  return storage.subscribe(updateOverrides);
};

export const useHotkeyOverrides = () => useStore(store);

export const useHotkeyBindings = (id: HotkeyCommandId | undefined) =>
  useStore(store, (overrides) =>
    id === undefined ? NO_BINDINGS : bindingsFor(overrides, id)
  );

export const useHotkey = (
  id: HotkeyCommandId | undefined,
  alternate?: HotkeyCommandId
) => {
  const primary = useHotkeyBindings(id);
  const additional = useHotkeyBindings(alternate);

  const bindings =
    additional.length === 0 ? primary : [...primary, ...additional];

  const label = id === undefined ? "" : HOTKEY_COMMANDS[id].label;
  const hints = bindings.map((binding) => formatBinding(binding));
  const modIndex = bindings.findIndex((binding) => binding.startsWith("Mod+"));

  return {
    aria: ariaForBindings(bindings),
    hints,
    label,
    modHint: hints[modIndex],
    title: (text: string = label) =>
      hints.length === 0 ? text : `${text} (${hints.join(" or ")})`,
  };
};

// Editor plugins outlive renders. Read the current bindings on the key press.
export const matchesHotkeyCommand = (
  event: KeyboardEvent,
  id: HotkeyCommandId
): boolean =>
  bindingsFor(store.getState(), id).some((binding) =>
    matchesBinding(event, binding)
  );

export type ComposerSendCommand = "composer.send" | "threadComposer.send";

export const matchesDeliveryCommand = (
  event: KeyboardEvent,
  sendCommand: ComposerSendCommand
): boolean =>
  matchesHotkeyCommand(event, sendCommand) ||
  (sendCommand === "composer.send" &&
    matchesHotkeyCommand(event, "composer.schedule"));

// ProseMirror prevents Enter and Escape even when its keymaps don't use
// them. Leave active commands on these keys to the shortcut dispatcher.
// A disabled Send still mustn't insert a hard break into a draft.
export const isEditorShortcut = (
  event: KeyboardEvent,
  sendCommand: ComposerSendCommand | undefined
): boolean => {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.keyCode === 229 ||
    (event.key !== "Escape" &&
      !(event.key === "Enter" && (event.ctrlKey || event.metaKey)))
  ) {
    return false;
  }

  if (sendCommand && matchesDeliveryCommand(event, sendCommand)) {
    return true;
  }

  return shortcuts.list().some(({ keys }) => matchesShortcut(event, keys));
};

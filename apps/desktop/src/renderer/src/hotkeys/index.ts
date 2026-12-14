export {
  AppHotkeysProvider,
  useHotkeyLayer,
} from "@/hotkeys/app-hotkeys-provider";

export {
  COMPOSER_ACCOUNT_COMMAND_IDS,
  OPEN_ACCOUNT_COMMAND_IDS,
} from "@/hotkeys/commands";

export type { HotkeyCommandId } from "@/hotkeys/commands";

export { HotkeyHint } from "@/hotkeys/hotkey-hint";

export { connectMessageFrame } from "@/hotkeys/message-frame";

export {
  isEditorShortcut,
  matchesDeliveryCommand,
  matchesHotkeyCommand,
  useHotkey,
} from "@/hotkeys/preferences";

export type { ComposerSendCommand } from "@/hotkeys/preferences";

export { AppCommand, useAppCommand } from "@/hotkeys/use-app-command";

export { useHotkeyHintsRevealed } from "@/hotkeys/use-hotkey-hints-revealed";

import { registerShortcut } from "@ui-sdk/core/shortcuts";
import { useEffectEvent, useLayoutEffect } from "react";

import { useIsHotkeyScopeActive } from "@/hotkeys/app-hotkeys-provider";
import { toShortcutKeys, worksInText } from "@/hotkeys/bindings";
import { HOTKEY_COMMANDS } from "@/hotkeys/commands";
import type { HotkeyCommandId } from "@/hotkeys/commands";
import { isBindingKeptByFocus } from "@/hotkeys/focused-control";
import {
  canUseMessageKeys,
  watchFocusedMessage,
} from "@/hotkeys/message-frame";
import { useHotkeyBindings } from "@/hotkeys/preferences";

export interface UseAppCommandOptions {
  readonly enabled?: boolean;
  /**
   * An element inside a popup that the command belongs to, so it runs while
   * that popup is open, though a modal pauses the page's commands.
   */
  readonly layer?: React.RefObject<HTMLElement | null>;
  readonly target?: React.RefObject<HTMLElement | null>;
}

interface AppCommandProps {
  readonly callback: () => void;
  readonly command: HotkeyCommandId;
  readonly options?: UseAppCommandOptions;
}

const hasFocusIn = (element: HTMLElement | null): boolean =>
  element?.contains(document.activeElement) ?? false;

const registerInDocument = (
  commandId: HotkeyCommandId,
  bindings: readonly string[],
  onCommand: () => void,
  { layer, target }: Pick<UseAppCommandOptions, "layer" | "target">,
  message?: Document
): (() => void) => {
  const command = HOTKEY_COMMANDS[commandId];

  const unregister = bindings.flatMap((binding) => {
    const allowInText = worksInText(commandId, binding);
    const guards: (() => boolean)[] = [];

    // ui-sdk's `"modifier"` still runs Mod chords in text fields, and its idea
    // of a text field includes read-only ones, so an `ignore` command checks
    // focus itself rather than passing `false`.
    if (message) {
      guards.push(
        () =>
          canUseMessageKeys(message) && !isBindingKeptByFocus(binding, message)
      );
    } else if (!allowInText) {
      guards.push(() => !isBindingKeptByFocus(binding));
    }

    if (target !== undefined) {
      guards.push(() => hasFocusIn(target.current));
    }

    // Only an unguarded shortcut gets ui-sdk's duplicate-key warning.
    const when =
      guards.length === 0
        ? {}
        : { when: () => guards.every((guard) => guard()) };

    const owner =
      layer === undefined ? message?.documentElement : () => layer.current;

    return toShortcutKeys(binding).map((keys) =>
      registerShortcut(
        keys,
        (event) => {
          if (!message || event.isTrusted) {
            onCommand();
          }
        },
        {
          allowInInput: allowInText ? true : "modifier",
          description: command.label,
          repeat: command.repeat === "allow",
          layer: owner,
          ...when,
        }
      )
    );
  });

  return () => {
    for (const off of unregister) {
      off();
    }
  };
};

export const useAppCommand = (
  commandId: HotkeyCommandId,
  onCommand: () => void,
  options: UseAppCommandOptions = {}
): void => {
  const { scope } = HOTKEY_COMMANDS[commandId];
  const scopeActive = useIsHotkeyScopeActive(scope);
  const bindings = useHotkeyBindings(commandId);
  const active = scopeActive && (options.enabled ?? true);
  const { layer, target } = options;
  const runCommand = useEffectEvent(onCommand);

  useLayoutEffect(() => {
    if (!active || bindings.length === 0) {
      return;
    }

    const register = (message?: Document) =>
      registerInDocument(
        commandId,
        bindings,
        () => runCommand(),
        { layer, target },
        message
      );

    const removePage = register();

    // Keep composer commands (including Send) and popup controls out of mail.
    if (target || layer || (scope !== "thread" && scope !== "app")) {
      return removePage;
    }

    const removeFrame = watchFocusedMessage(register);

    return () => {
      removeFrame();
      removePage();
    };
  }, [active, bindings, commandId, layer, scope, target]);
};

export const AppCommand = ({ callback, command, options }: AppCommandProps) => {
  useAppCommand(command, callback, options);

  return null;
};

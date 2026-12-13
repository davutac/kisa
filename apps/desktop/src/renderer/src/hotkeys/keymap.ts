import { Option, Schema } from "effect";

import {
  bindingProblem,
  canonicalBinding,
  defaultBindings,
} from "@/hotkeys/bindings";
import {
  HOTKEY_COMMAND_IDS,
  HOTKEY_COMMANDS,
  isHotkeyCommandId,
} from "@/hotkeys/commands";
import type { HotkeyCommandId, HotkeyPlatform } from "@/hotkeys/commands";
import { HOTKEY_LAYERS, isHotkeyScopeActive } from "@/hotkeys/layer-model";

export type HotkeyOverrides = Readonly<
  Partial<Record<HotkeyCommandId, readonly string[]>>
>;

export const MAX_BINDINGS = 4;
const LAYERS = [null, ...HOTKEY_LAYERS] as const;

export const bindingsFor = (
  overrides: HotkeyOverrides,
  id: HotkeyCommandId,
  platform?: HotkeyPlatform
): readonly string[] => overrides[id] ?? defaultBindings(id, platform);

export const sameBindings = (
  left: readonly string[],
  right: readonly string[]
): boolean =>
  left.length === right.length &&
  left.every((binding, index) => binding === right[index]);

const canCoexist = (left: HotkeyCommandId, right: HotkeyCommandId) =>
  LAYERS.some(
    (layer) =>
      isHotkeyScopeActive(HOTKEY_COMMANDS[left].scope, layer) &&
      isHotkeyScopeActive(HOTKEY_COMMANDS[right].scope, layer)
  );

export const bindingsProblem = (
  id: HotkeyCommandId,
  bindings: readonly string[],
  platform?: HotkeyPlatform
): string | undefined => {
  if (bindings.length > MAX_BINDINGS) {
    return "Too many shortcuts for this action.";
  }

  const seen = new Set<string>();

  for (const binding of bindings) {
    const problem = bindingProblem(id, binding, platform);

    if (problem !== undefined) {
      return problem;
    }

    const key = canonicalBinding(binding, platform);

    if (seen.has(key)) {
      return "This action already uses that shortcut.";
    }

    seen.add(key);
  }

  return undefined;
};

export const findHotkeyConflicts = (
  overrides: HotkeyOverrides,
  id: HotkeyCommandId,
  bindings: readonly string[],
  platform?: HotkeyPlatform
) => {
  const keys = new Set(
    bindings.map((binding) => canonicalBinding(binding, platform))
  );

  return HOTKEY_COMMAND_IDS.flatMap((other) => {
    if (other === id || !canCoexist(id, other)) {
      return [];
    }

    return bindingsFor(overrides, other, platform)
      .filter((binding) => keys.has(canonicalBinding(binding, platform)))
      .map((binding) => ({ binding, id: other }));
  });
};

const withoutOverride = (overrides: HotkeyOverrides, id: HotkeyCommandId) => {
  const { [id]: _previous, ...rest } = overrides;

  return rest;
};

// Reassign in a single change so snapshots never contain two owners, and
// leave every other alternative (such as Down alongside J) intact.
export const changeHotkeys = (
  current: HotkeyOverrides,
  id: HotkeyCommandId,
  bindings: readonly string[]
): HotkeyOverrides => {
  let next = { ...current };

  const set = (command: HotkeyCommandId, values: readonly string[]) => {
    if (sameBindings(values, defaultBindings(command))) {
      next = withoutOverride(next, command);
    } else {
      next[command] = values;
    }
  };

  set(id, bindings);

  for (const conflict of findHotkeyConflicts(current, id, bindings)) {
    set(
      conflict.id,
      bindingsFor(next, conflict.id).filter((key) => key !== conflict.binding)
    );
  }

  return next;
};

// Decode entries independently so one broken shortcut cannot reset the rest.
const decodeOverrides = Schema.decodeUnknownOption(
  Schema.fromJsonString(Schema.Record(Schema.String, Schema.Unknown))
);

const isBindings = Schema.is(
  Schema.Array(Schema.String.check(Schema.isMaxLength(48))).check(
    Schema.isMaxLength(MAX_BINDINGS)
  )
);

export const parseHotkeyOverrides = (raw: string | null): HotkeyOverrides => {
  if (!raw || raw.length > 32_768) {
    return {};
  }

  const parsed = decodeOverrides(raw);

  if (Option.isNone(parsed)) {
    return {};
  }

  let result: Partial<Record<HotkeyCommandId, readonly string[]>> = {};

  for (const [id, bindings] of Object.entries(parsed.value)) {
    if (
      isHotkeyCommandId(id) &&
      isBindings(bindings) &&
      bindingsProblem(id, bindings) === undefined &&
      !sameBindings(bindings, defaultBindings(id))
    ) {
      result[id] = bindings;
    }
  }

  // Check all changes together, including deliberate swaps. A new default
  // can displace an old override, whose restored default can in turn clash.
  let removed = true;

  while (removed) {
    removed = false;

    for (const id of HOTKEY_COMMAND_IDS) {
      const bindings = result[id];

      if (bindings && findHotkeyConflicts(result, id, bindings).length > 0) {
        result = withoutOverride(result, id);
        removed = true;
      }
    }
  }

  return result;
};

export const validateHotkeyCommands = (): readonly string[] => {
  const errors: string[] = [];

  for (const id of HOTKEY_COMMAND_IDS) {
    const { label } = HOTKEY_COMMANDS[id];

    if (label.trim().length === 0) {
      errors.push(`${id} has no label`);
    }

    for (const platform of ["mac", "windows", "linux"] as const) {
      const bindings = defaultBindings(id, platform);
      const problem = bindingsProblem(id, bindings, platform);

      if (problem) {
        errors.push([platform, id, problem].join(" "));
      }

      for (const conflict of findHotkeyConflicts({}, id, bindings, platform)) {
        errors.push(
          [platform, id, "conflicts with", conflict.id, conflict.binding].join(
            " "
          )
        );
      }
    }
  }

  return errors;
};

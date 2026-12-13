import { formatBinding, getHotkeyModifierKey } from "@/hotkeys/bindings";
import {
  COMPOSER_ACCOUNT_COMMAND_IDS,
  HOTKEY_COMMAND_IDS,
  HOTKEY_COMMANDS,
  OPEN_ACCOUNT_COMMAND_IDS,
} from "@/hotkeys/commands";
import type { HotkeyCommandId, HotkeyCommandScope } from "@/hotkeys/commands";
import { bindingsFor } from "@/hotkeys/keymap";
import type { HotkeyOverrides } from "@/hotkeys/keymap";

const GROUP_LABELS = {
  app: "Navigation",
  mailbox: "Mailbox",
  thread: "Conversation",
  composer: "New email",
  "thread-composer": "Replies and forwards",
  scheduled: "Scheduled",
  templates: "Templates",
  settings: "Settings",
  accounts: "Accounts",
} satisfies Record<HotkeyCommandScope | "accounts", string>;

const ACCOUNT_COMMANDS: readonly HotkeyCommandId[] = [
  "app.addAccount",
  "app.previousAccount",
  "app.nextAccount",
  "app.openAllAccounts",
  ...OPEN_ACCOUNT_COMMAND_IDS,
  ...COMPOSER_ACCOUNT_COMMAND_IDS,
];

const groupFor = (id: HotkeyCommandId) =>
  ACCOUNT_COMMANDS.includes(id) ? "accounts" : HOTKEY_COMMANDS[id].scope;

export const groupLabelFor = (id: HotkeyCommandId) =>
  GROUP_LABELS[groupFor(id)];

export const HOTKEY_GROUPS = Object.entries(GROUP_LABELS).map(
  ([group, label]) => {
    const commands =
      group === "accounts"
        ? ACCOUNT_COMMANDS
        : HOTKEY_COMMAND_IDS.filter((id) => groupFor(id) === group);

    return {
      id: group,
      label,
      commands: commands.map((id) => ({
        id,
        label: HOTKEY_COMMANDS[id].label,
      })),
    };
  }
);

// Readers may know the same actions by another mail client's names.
export const SHORTCUT_SEARCH_TERMS: Partial<Record<HotkeyCommandId, string>> = {
  "app.composeMessage": "compose write",
  "app.openShortcuts": "hotkeys keybindings",
  "app.searchMail": "find",
  "app.toggleSpam": "junk",
  "app.toggleStarred": "favorites favourites",
  "composer.attach": "attachments",
  "composer.focusMessage": "body editor",
  "composer.stash": "save draft",
  "mailbox.clearSelection": "deselect",
  "mailbox.notSpam": "not junk",
  "mailbox.openThread": "thread",
  "mailbox.popout": "pop out popout",
  "mailbox.reload": "refresh retry",
  "mailbox.reportSpam": "junk",
  "mailbox.trashThread": "delete",
  "scheduled.reload": "refresh retry",
  "thread.close": "back to list",
  "thread.notSpam": "not junk",
  "thread.popout": "pop out popout",
  "thread.reportSpam": "junk",
  "thread.toggleAllMessages": "fold unfold",
  "thread.toggleMessage": "fold unfold",
  "thread.trashThread": "delete",
};

const searchTerm = (text: string) =>
  text
    .toLowerCase()
    .replaceAll(/[\u2066-\u2069]/gu, "")
    .replaceAll(/\b(?:command|meta)\b/gu, "cmd")
    .replaceAll(/\bcontrol\b/gu, "ctrl")
    .replaceAll(/\boption\b/gu, "alt")
    .replaceAll("⌘", "cmd+")
    .replaceAll("⌥", "alt+")
    .replaceAll("⌃", "ctrl+")
    .replaceAll("⇧", "shift+")
    .replaceAll(/\breturn\b/gu, "enter")
    .replaceAll(/\bescape\b/gu, "esc")
    .replaceAll(
      /\barrow\s*(?<direction>up|down|left|right)\b/gu,
      "$<direction>"
    )
    .replaceAll(/\s+/gu, " ")
    .replaceAll(/ ?\+ ?/gu, "+")
    .replaceAll(/\b(?<mod>cmd|ctrl|shift|alt|mod) (?=\S)/gu, "$<mod>+");

// The order of modifiers in a query need not match the printed keycap.
const searchKey = (word: string) => {
  const parts = word.split("+");

  return parts.length < 3
    ? word
    : [...parts.slice(0, -1).toSorted(), parts.at(-1)].join("+");
};

// A key on its own means exactly that press. For example, S finds Star
// without including Shift+S (Sent) or Command+S (Stash).
const matchesTerm = (word: string, text: string, keys: readonly string[]) => {
  if (word.length === 1 || word.includes("+")) {
    return keys.includes(word);
  }

  return text.includes(word) || keys.some((key) => key.includes(word));
};

export const filterHotkeyGroups = (
  query: string,
  overrides: HotkeyOverrides,
  view = "all"
) => {
  const filter = searchTerm(query.trim());

  if (!filter && view === "all") {
    return HOTKEY_GROUPS;
  }

  // “Account 1” is a sidebar position. The key 1 opens All accounts by
  // default, so keep the numbered account name together during key lookup.
  const words = filter.match(/account \d+|\S+/gu)?.map(searchKey) ?? [];
  const mod = getHotkeyModifierKey() === "Meta" ? "cmd" : "ctrl";

  return HOTKEY_GROUPS.flatMap((group) => {
    if (view !== group.id && !["all", "custom", "unassigned"].includes(view)) {
      return [];
    }

    const commands = group.commands.filter(({ id, label }) => {
      const bindings = bindingsFor(overrides, id);

      if (
        (view === "custom" && !overrides[id]) ||
        (view === "unassigned" && bindings.length > 0)
      ) {
        return false;
      }

      if (words.length === 0) {
        return true;
      }

      const text =
        `${label} ${group.label} ${SHORTCUT_SEARCH_TERMS[id] ?? ""}`.toLowerCase();

      const keys = bindings.flatMap((binding) => [
        searchKey(searchTerm(binding)),
        searchKey(searchTerm(binding.replace("Mod", mod))),
        searchKey(searchTerm(formatBinding(binding))),
      ]);

      return words.every((word) => {
        if (word === "custom" || word === "default") {
          return word === (overrides[id] ? "custom" : "default");
        }

        if (word === "unassigned") {
          return bindings.length === 0;
        }

        return matchesTerm(word, text, keys);
      });
    });

    return commands.length === 0 ? [] : [{ ...group, commands }];
  });
};

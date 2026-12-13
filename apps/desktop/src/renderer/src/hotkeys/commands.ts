import type { HotkeyScope } from "@/hotkeys/layer-model";

export type HotkeyPlatform = "linux" | "mac" | "windows";

export type HotkeyRepeat = "allow" | "ignore-key-repeat" | "once";

interface HotkeyCommandDefinition {
  readonly bindings: readonly string[];
  readonly input: "allow" | "ignore";
  readonly label: string;
  readonly macBindings?: readonly string[];
  readonly repeat: HotkeyRepeat;
  readonly scope: HotkeyScope;
}

// Keep the same starting keys and field order across the three editors.
// Each command still has its own ID so one editor can be remapped alone.
const FOCUS_FIELDS = {
  To: { label: "Focus To", bindings: ["Mod+L"] },
  Cc: { label: "Focus Cc", bindings: ["Mod+Shift+C", "Mod+Shift+L"] },
  Bcc: {
    label: "Focus Bcc",
    bindings: ["Mod+Shift+H"],
    macBindings: ["Mod+Alt+B", "Mod+Shift+H"],
  },
  Subject: { label: "Focus subject", bindings: ["Mod+J"] },
  Message: { label: "Focus message body", bindings: ["Mod+Shift+M"] },
} as const;

// The key labelled Delete on a MacBook sends Backspace. On a PC these
// are separate keys, and Backspace can mean Archive in other mail apps.
const TRASH_KEYS = {
  bindings: ["Delete", "Mod+D"],
  macBindings: ["Backspace", "Delete", "Mod+D"],
} as const;

const focusField = (
  scope: "composer" | "templates" | "thread-composer",
  field: keyof typeof FOCUS_FIELDS
) =>
  ({
    ...FOCUS_FIELDS[field],
    input: "allow",
    repeat: "once",
    scope,
  }) as const;

// Settings follows this order. Keep related actions together so their keys
// can be learned in pairs, especially H/L for back/open and J/K for rows.
export const HOTKEY_COMMANDS = {
  // Navigation
  "app.composeMessage": {
    bindings: ["C", "Mod+N"],
    input: "allow",
    label: "New email",
    repeat: "once",
    scope: "app",
  },
  "app.searchMail": {
    bindings: ["/", "Mod+K"],
    input: "allow",
    label: "Search mail",
    repeat: "once",
    scope: "app",
  },
  "app.openInbox": {
    bindings: ["I"],
    input: "ignore",
    label: "Go to Inbox",
    repeat: "once",
    scope: "app",
  },
  "app.toggleUnread": {
    bindings: ["U"],
    input: "ignore",
    label: "Toggle unread filter",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.toggleStarred": {
    bindings: ["*"],
    input: "ignore",
    label: "Starred",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.toggleSent": {
    bindings: ["Shift+S"],
    input: "ignore",
    label: "Sent",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.toggleSpam": {
    bindings: ["!"],
    input: "ignore",
    label: "Spam",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.toggleTrash": {
    bindings: ["T"],
    input: "ignore",
    label: "Trash",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.navigateBack": {
    bindings: ["Mod+["],
    input: "ignore",
    label: "Go back",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.navigateForward": {
    bindings: ["Mod+]"],
    input: "ignore",
    label: "Go forward",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.toggleSidebar": {
    bindings: ["Mod+\\"],
    input: "allow",
    label: "Toggle sidebar",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.openScheduled": {
    bindings: ["Mod+Shift+S"],
    // The rich-text editor uses the same keys for strikethrough.
    input: "ignore",
    label: "Scheduled",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.openTemplates": {
    bindings: ["Mod+Shift+T"],
    input: "allow",
    label: "Templates",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.undo": {
    bindings: ["Mod+Z", "Z"],
    input: "ignore",
    label: "Undo last action",
    repeat: "once",
    scope: "app",
  },
  "app.openSettings": {
    bindings: ["Mod+,"],
    input: "allow",
    label: "Settings",
    repeat: "ignore-key-repeat",
    scope: "app",
  },
  "app.openShortcuts": {
    bindings: ["?"],
    input: "ignore",
    label: "Keyboard shortcuts",
    repeat: "once",
    scope: "app",
  },

  // Mailbox
  "mailbox.nextThread": {
    bindings: ["J", "ArrowDown"],
    input: "ignore",
    label: "Next conversation",
    repeat: "allow",
    scope: "mailbox",
  },
  "mailbox.previousThread": {
    bindings: ["K", "ArrowUp"],
    input: "ignore",
    label: "Previous conversation",
    repeat: "allow",
    scope: "mailbox",
  },
  "mailbox.openThread": {
    bindings: ["L", "Enter", "O"],
    input: "ignore",
    label: "Open conversation",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.clearSelection": {
    bindings: ["H", "Escape"],
    input: "ignore",
    label: "Clear selection",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.popout": {
    bindings: ["Mod+Enter"],
    input: "ignore",
    label: "Open in new window",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.toggleThreadSelection": {
    bindings: ["X"],
    input: "ignore",
    label: "Select conversation",
    repeat: "ignore-key-repeat",
    scope: "mailbox",
  },
  "mailbox.selectAll": {
    bindings: ["Mod+A"],
    input: "ignore",
    label: "Select all loaded conversations",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.toggleThreadStar": {
    bindings: ["S", "Mod+Shift+L"],
    input: "ignore",
    label: "Toggle star",
    repeat: "ignore-key-repeat",
    scope: "mailbox",
  },
  "mailbox.toggleThreadRead": {
    bindings: ["M", "Mod+Shift+U"],
    input: "ignore",
    label: "Toggle read status",
    repeat: "ignore-key-repeat",
    scope: "mailbox",
  },
  "mailbox.archiveThread": {
    bindings: ["E"],
    input: "ignore",
    label: "Archive",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.manageLabels": {
    bindings: ["Mod+L"],
    input: "ignore",
    label: "Manage selected labels",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.markRead": {
    bindings: ["Shift+I"],
    input: "ignore",
    label: "Mark as read",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.markUnread": {
    bindings: ["Shift+U"],
    input: "ignore",
    label: "Mark as unread",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.reportSpam": {
    bindings: ["Mod+Shift+J"],
    input: "ignore",
    label: "Report spam",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.notSpam": {
    bindings: ["Shift+N"],
    input: "ignore",
    label: "Not spam",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.trashThread": {
    ...TRASH_KEYS,
    input: "ignore",
    label: "Move to trash",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.clearSearch": {
    bindings: ["Mod+Shift+K"],
    input: "ignore",
    label: "Clear search results",
    repeat: "once",
    scope: "mailbox",
  },
  "mailbox.reload": {
    bindings: ["F5"],
    input: "ignore",
    label: "Reload mailbox or search results",
    repeat: "once",
    scope: "mailbox",
  },

  // Conversation
  "thread.close": {
    bindings: ["H", "Escape"],
    input: "ignore",
    label: "Close conversation",
    repeat: "once",
    scope: "thread",
  },
  "thread.nextMessage": {
    bindings: ["J", "ArrowDown", "N"],
    input: "ignore",
    label: "Next message",
    repeat: "allow",
    scope: "thread",
  },
  "thread.previousMessage": {
    bindings: ["K", "ArrowUp", "P"],
    input: "ignore",
    label: "Previous message",
    repeat: "allow",
    scope: "thread",
  },
  "thread.toggleMessage": {
    bindings: ["L", "O"],
    input: "ignore",
    label: "Expand or collapse selected message",
    repeat: "once",
    scope: "thread",
  },
  "thread.toggleAllMessages": {
    bindings: ["Shift+O"],
    input: "ignore",
    label: "Expand or collapse all messages",
    repeat: "once",
    scope: "thread",
  },
  "thread.nextConversation": {
    bindings: ["Shift+J"],
    input: "ignore",
    label: "Next conversation",
    repeat: "once",
    scope: "thread",
  },
  "thread.previousConversation": {
    bindings: ["Shift+K"],
    input: "ignore",
    label: "Previous conversation",
    repeat: "once",
    scope: "thread",
  },
  "thread.popout": {
    bindings: ["Mod+Enter"],
    input: "ignore",
    label: "Open in new window",
    repeat: "once",
    scope: "thread",
  },
  "thread.replyToMessage": {
    bindings: ["R", "Mod+R"],
    input: "ignore",
    label: "Reply",
    repeat: "once",
    scope: "thread",
  },
  "thread.replyAllToMessage": {
    bindings: ["A", "Shift+R", "Mod+Shift+R"],
    input: "ignore",
    label: "Reply all",
    repeat: "once",
    scope: "thread",
  },
  "thread.forwardMessage": {
    bindings: ["F", "Mod+F", "Mod+Shift+F"],
    macBindings: ["F", "Mod+Shift+F", "Mod+J"],
    input: "ignore",
    label: "Forward",
    repeat: "once",
    scope: "thread",
  },
  "thread.toggleThreadStar": {
    bindings: ["S", "Mod+Shift+L"],
    input: "ignore",
    label: "Toggle star",
    repeat: "ignore-key-repeat",
    scope: "thread",
  },
  "thread.toggleThreadRead": {
    bindings: ["M", "Mod+Shift+U"],
    input: "ignore",
    label: "Toggle read status",
    repeat: "ignore-key-repeat",
    scope: "thread",
  },
  "thread.archiveThread": {
    bindings: ["E"],
    input: "ignore",
    label: "Archive or move to inbox",
    repeat: "once",
    scope: "thread",
  },
  "thread.manageLabels": {
    bindings: ["Mod+L"],
    input: "ignore",
    label: "Manage labels",
    repeat: "once",
    scope: "thread",
  },
  "thread.markRead": {
    bindings: ["Shift+I"],
    input: "ignore",
    label: "Mark as read",
    repeat: "once",
    scope: "thread",
  },
  "thread.markUnread": {
    bindings: ["Shift+U"],
    input: "ignore",
    label: "Mark as unread",
    repeat: "once",
    scope: "thread",
  },
  "thread.reportSpam": {
    bindings: ["Mod+Shift+J"],
    input: "ignore",
    label: "Report spam",
    repeat: "once",
    scope: "thread",
  },
  "thread.notSpam": {
    bindings: ["Shift+N"],
    input: "ignore",
    label: "Not spam",
    repeat: "once",
    scope: "thread",
  },
  "thread.trashThread": {
    ...TRASH_KEYS,
    input: "ignore",
    label: "Move to trash",
    repeat: "once",
    scope: "thread",
  },
  "thread.copyMessage": {
    bindings: ["Mod+Shift+C"],
    input: "ignore",
    label: "Copy message body",
    repeat: "once",
    scope: "thread",
  },
  "thread.toggleMessageColors": {
    bindings: ["Shift+D"],
    input: "ignore",
    label: "Toggle original message colors",
    repeat: "once",
    scope: "thread",
  },
  "thread.discardDraft": {
    bindings: ["Mod+Shift+X"],
    input: "ignore",
    label: "Discard saved draft",
    repeat: "once",
    scope: "thread",
  },
  "thread.categorize": {
    bindings: [],
    input: "ignore",
    label: "Categorize with AI",
    repeat: "once",
    scope: "thread",
  },

  // New email
  "composer.send": {
    bindings: ["Mod+Enter"],
    input: "allow",
    label: "Send message",
    repeat: "once",
    scope: "composer",
  },
  "composer.schedule": {
    bindings: ["Mod+Shift+Enter"],
    input: "allow",
    label: "Schedule send",
    repeat: "once",
    scope: "composer",
  },
  "composer.clearSchedule": {
    bindings: [],
    input: "allow",
    label: "Clear selected send time",
    repeat: "once",
    scope: "composer",
  },
  "composer.attach": {
    bindings: ["Mod+Shift+A"],
    input: "allow",
    label: "Attach files",
    repeat: "once",
    scope: "composer",
  },
  "composer.clean": {
    bindings: ["Mod+Shift+E"],
    input: "allow",
    label: "Clean up draft with AI",
    repeat: "once",
    scope: "composer",
  },
  "composer.stash": {
    bindings: ["Mod+S"],
    input: "allow",
    label: "Stash draft",
    repeat: "ignore-key-repeat",
    scope: "composer",
  },
  "composer.openStash": {
    bindings: ["Mod+Shift+P"],
    input: "allow",
    label: "Open Stash",
    repeat: "once",
    scope: "composer",
  },
  "composer.close": {
    bindings: ["Escape"],
    input: "allow",
    label: "Close",
    repeat: "once",
    scope: "composer",
  },
  "composer.discard": {
    bindings: ["Mod+D"],
    input: "allow",
    label: "Discard",
    repeat: "once",
    scope: "composer",
  },
  "composer.focusTo": focusField("composer", "To"),
  "composer.focusCc": focusField("composer", "Cc"),
  "composer.focusBcc": focusField("composer", "Bcc"),
  "composer.focusSubject": focusField("composer", "Subject"),
  "composer.focusMessage": focusField("composer", "Message"),

  // Replies and forwards
  "threadComposer.send": {
    bindings: ["Mod+Enter"],
    input: "allow",
    label: "Send message",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.attach": {
    bindings: ["Mod+Shift+A"],
    input: "allow",
    label: "Add attachments",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.createReply": {
    bindings: ["Mod+Shift+G"],
    input: "allow",
    label: "Create reply with AI",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.clean": {
    bindings: ["Mod+Shift+E"],
    input: "allow",
    label: "Clean up reply with AI",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.close": {
    bindings: ["Escape"],
    input: "allow",
    label: "Close draft",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.discard": {
    bindings: ["Mod+Shift+X"],
    input: "allow",
    label: "Discard draft",
    repeat: "once",
    scope: "thread-composer",
  },
  "threadComposer.focusTo": focusField("thread-composer", "To"),
  "threadComposer.focusCc": focusField("thread-composer", "Cc"),
  "threadComposer.focusBcc": focusField("thread-composer", "Bcc"),
  "threadComposer.focusMessage": focusField("thread-composer", "Message"),

  // Scheduled
  "scheduled.next": {
    bindings: ["J", "ArrowDown"],
    input: "ignore",
    label: "Next scheduled email",
    repeat: "allow",
    scope: "scheduled",
  },
  "scheduled.previous": {
    bindings: ["K", "ArrowUp"],
    input: "ignore",
    label: "Previous scheduled email",
    repeat: "allow",
    scope: "scheduled",
  },
  "scheduled.open": {
    bindings: ["L", "Enter", "O"],
    input: "ignore",
    label: "Edit scheduled email",
    repeat: "once",
    scope: "scheduled",
  },
  "scheduled.clearActiveRow": {
    bindings: ["H", "Escape"],
    input: "ignore",
    label: "Clear active scheduled email",
    repeat: "once",
    scope: "scheduled",
  },
  "scheduled.cancel": {
    bindings: ["Mod+S"],
    input: "ignore",
    label: "Cancel schedule and move to Stash",
    repeat: "once",
    scope: "scheduled",
  },
  "scheduled.discard": {
    bindings: ["Mod+D"],
    input: "ignore",
    label: "Discard scheduled email",
    repeat: "once",
    scope: "scheduled",
  },
  "scheduled.reload": {
    bindings: ["F5"],
    input: "ignore",
    label: "Reload scheduled emails",
    repeat: "once",
    scope: "scheduled",
  },

  // Templates
  "templates.new": {
    bindings: ["Mod+Shift+N"],
    input: "allow",
    label: "New template",
    repeat: "once",
    scope: "templates",
  },
  "templates.focusSearch": {
    bindings: ["Mod+F"],
    input: "allow",
    label: "Search templates",
    repeat: "once",
    scope: "templates",
  },
  "templates.next": {
    bindings: ["Mod+Shift+]"],
    input: "allow",
    label: "Next template",
    repeat: "allow",
    scope: "templates",
  },
  "templates.previous": {
    bindings: ["Mod+Shift+["],
    input: "allow",
    label: "Previous template",
    repeat: "allow",
    scope: "templates",
  },
  "templates.save": {
    bindings: ["Mod+S"],
    input: "allow",
    label: "Save template",
    repeat: "ignore-key-repeat",
    scope: "templates",
  },
  "templates.delete": {
    bindings: ["Mod+D"],
    input: "allow",
    label: "Delete template",
    repeat: "once",
    scope: "templates",
  },
  "templates.focusTo": focusField("templates", "To"),
  "templates.focusCc": focusField("templates", "Cc"),
  "templates.focusBcc": focusField("templates", "Bcc"),
  "templates.focusSubject": focusField("templates", "Subject"),
  "templates.focusMessage": focusField("templates", "Message"),

  // Settings
  "settings.focusSearch": {
    bindings: ["/", "?"],
    input: "ignore",
    label: "Search settings",
    repeat: "once",
    scope: "settings",
  },

  // Accounts
  "app.addAccount": {
    bindings: [],
    input: "ignore",
    label: "Add account",
    repeat: "once",
    scope: "app",
  },
  "app.previousAccount": {
    bindings: ["Alt+ArrowUp"],
    input: "ignore",
    label: "Previous account",
    repeat: "once",
    scope: "app",
  },
  "app.nextAccount": {
    bindings: ["Alt+ArrowDown"],
    input: "ignore",
    label: "Next account",
    repeat: "once",
    scope: "app",
  },
  "app.openAllAccounts": {
    bindings: ["Mod+1"],
    input: "allow",
    label: "All accounts",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount1": {
    bindings: ["Mod+2"],
    input: "allow",
    label: "Open account 1",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount2": {
    bindings: ["Mod+3"],
    input: "allow",
    label: "Open account 2",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount3": {
    bindings: ["Mod+4"],
    input: "allow",
    label: "Open account 3",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount4": {
    bindings: ["Mod+5"],
    input: "allow",
    label: "Open account 4",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount5": {
    bindings: ["Mod+6"],
    input: "allow",
    label: "Open account 5",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount6": {
    bindings: ["Mod+7"],
    input: "allow",
    label: "Open account 6",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount7": {
    bindings: ["Mod+8"],
    input: "allow",
    label: "Open account 7",
    repeat: "once",
    scope: "app",
  },
  "app.openAccount8": {
    bindings: ["Mod+9"],
    input: "allow",
    label: "Open account 8",
    repeat: "once",
    scope: "app",
  },
  "composer.useAccount1": {
    bindings: ["Mod+2"],
    input: "allow",
    label: "Use account 1 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount2": {
    bindings: ["Mod+3"],
    input: "allow",
    label: "Use account 2 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount3": {
    bindings: ["Mod+4"],
    input: "allow",
    label: "Use account 3 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount4": {
    bindings: ["Mod+5"],
    input: "allow",
    label: "Use account 4 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount5": {
    bindings: ["Mod+6"],
    input: "allow",
    label: "Use account 5 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount6": {
    bindings: ["Mod+7"],
    input: "allow",
    label: "Use account 6 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount7": {
    bindings: ["Mod+8"],
    input: "allow",
    label: "Use account 7 as sender",
    repeat: "once",
    scope: "composer",
  },
  "composer.useAccount8": {
    bindings: ["Mod+9"],
    input: "allow",
    label: "Use account 8 as sender",
    repeat: "once",
    scope: "composer",
  },
} as const satisfies Record<string, HotkeyCommandDefinition>;

export type HotkeyCommandId = keyof typeof HOTKEY_COMMANDS;

export type HotkeyCommandScope =
  (typeof HOTKEY_COMMANDS)[HotkeyCommandId]["scope"];

export const isHotkeyCommandId = (id: string): id is HotkeyCommandId =>
  Object.hasOwn(HOTKEY_COMMANDS, id);

export const HOTKEY_COMMAND_IDS =
  Object.keys(HOTKEY_COMMANDS).filter(isHotkeyCommandId);

/**
 * Sidebar order: All accounts takes `Mod+1`, so the first eight accounts
 * take `Mod+2` through `Mod+9`.
 */
export const OPEN_ACCOUNT_COMMAND_IDS = [
  "app.openAccount1",
  "app.openAccount2",
  "app.openAccount3",
  "app.openAccount4",
  "app.openAccount5",
  "app.openAccount6",
  "app.openAccount7",
  "app.openAccount8",
] as const satisfies readonly HotkeyCommandId[];

/**
 * From defaults to the same positions as the sidebar, excluding All accounts.
 */
export const COMPOSER_ACCOUNT_COMMAND_IDS = [
  "composer.useAccount1",
  "composer.useAccount2",
  "composer.useAccount3",
  "composer.useAccount4",
  "composer.useAccount5",
  "composer.useAccount6",
  "composer.useAccount7",
  "composer.useAccount8",
] as const satisfies readonly HotkeyCommandId[];

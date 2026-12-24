/**
 * What the demo knows and how it changes. It follows the app: what an action
 * is called, what can be undone, and which row comes next.
 */
import { ME, NOW, accounts, mail, type Folder, type Thread } from "./mail";

export type Mailbox = "Inbox" | "Sent" | "Spam" | "Starred" | "Trash";

export type Place = { label: string } | { mailbox: Mailbox };

/** One page of the history that Back and Forward walk along. */
export interface View {
  /** `null` is all accounts. */
  account: string | null;
  isWriting?: boolean;
  place: Place;
  thread?: string;
}

export interface Letter {
  body: string;
  from: string;
  subject: string;
  to: string;
}

interface Undo {
  /** Where the conversation stood. */
  at: number;
  /** As it was, or nothing if the action made it. */
  before?: Thread;
  id: string;
  letter?: Letter;
  reply?: string;
  /** What it says once it is undone. */
  undone: string;
}

export interface Notice {
  detail?: string;
  id: number;
  isSending?: boolean;
  link?: { href: string; label: string };
  text: string;
  undo?: Undo;
}

export interface State {
  at: number;
  expanded: string[];
  hasLabelsOpen: boolean;
  hasSidebar: boolean;
  history: View[];
  letter: Letter;
  notice?: Notice;
  /** How many notices and new emails there were, which tells them apart. */
  count: number;
  query: string;
  /** The open conversation: which messages are expanded, and the current one. */
  reading: { current: number; open: number[] };
  /** Replies by conversation. They stay when their form is closed. */
  replies: Record<string, { isOpen: boolean; text: string }>;
  selected?: string;
  threads: Thread[];
  unreadOnly: boolean;
}

export type Change = "archive" | "delete" | "inbox" | "read" | "spam" | "star" | "trash";

export type Action =
  | { account: string; type: "expand" }
  | { by: -1 | 1; type: "conversation" | "history" | "message" | "step" }
  | { change: Change; id: string; type: "change" }
  | { id: number; type: "expire" }
  | { id: string; type: "copied" | "open" }
  | { index: number; type: "fold" }
  | { isOpen?: boolean; text?: string; type: "reply" }
  | { letter: Partial<Letter>; type: "letter" }
  | { notice: Omit<Notice, "id">; type: "notice" }
  | { query: string; type: "search" }
  | { to: View; type: "go" }
  | {
      type:
        | "close"
        | "discard"
        | "discardReply"
        | "labels"
        | "send"
        | "sendReply"
        | "sidebar"
        | "undo"
        | "unread"
        | "unselect"
        | "write";
    };

const first = accounts[0]!.email;

const emptyLetter = (from: string): Letter => ({ body: "", from, subject: "", to: "" });

export const initial: State = {
  at: 0,
  count: 0,
  expanded: [first],
  hasLabelsOpen: true,
  hasSidebar: true,
  history: [{ account: first, place: { mailbox: "Inbox" } }],
  letter: emptyLetter(first),
  query: "",
  reading: { current: 0, open: [] },
  replies: {},
  threads: mail,
  unreadOnly: false,
};

// ---------------------------------------------------------------- Reading

export const viewOf = (state: State) => state.history[state.at]!;

export const placeName = (place: Place) => ("label" in place ? place.label : place.mailbox);

export const isSamePlace = (one: Place, other: Place) =>
  "label" in one === "label" in other && placeName(one) === placeName(other);

export const isOwn = (email: string) => accounts.some((account) => account.email === email);

export const openThread = (state: State) => {
  const { thread } = viewOf(state);
  return state.threads.find(({ id }) => id === thread);
};

/** Whom a row names: the last person to write who is not the reader, else whom the reader wrote to. */
export const correspondent = (thread: Thread) =>
  thread.messages.findLast(({ from }) => !isOwn(from.email))?.from;

const isIn = (thread: Thread, place: Place) => {
  const isKept = thread.folder !== "Spam" && thread.folder !== "Trash";
  if ("label" in place) {
    return isKept && (thread.labels ?? []).includes(place.label);
  }
  switch (place.mailbox) {
    case "Starred":
      return isKept && thread.starred === true;
    case "Sent":
      return isKept && thread.messages.some(({ from }) => isOwn(from.email));
    default:
      return thread.folder === place.mailbox;
  }
};

const matches = (thread: Thread, query: string) => {
  const senders = thread.messages.map(({ from }) => `${from.name ?? ""} ${from.email}`).join(" ");
  const everything = [senders, thread.subject, ...thread.messages.map(({ body }) => body)].join(" ");
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) =>
      word.startsWith("from:")
        ? senders.toLowerCase().includes(word.slice(5))
        : everything.toLowerCase().includes(word)
    );
};

/** The rows on screen. A search looks through all mail of the account, as in the app. */
export const listed = (state: State) => {
  const { account, place } = viewOf(state);
  const query = state.query.trim();
  return state.threads.filter(
    (thread) =>
      (account === null || thread.account === account) &&
      (!state.unreadOnly || thread.unread) &&
      (query
        ? thread.folder !== "Spam" && thread.folder !== "Trash" && matches(thread, query)
        : isIn(thread, place))
  );
};

export const unreadIn = (threads: Thread[], account: string, label?: string) =>
  threads.filter(
    (thread) =>
      thread.account === account &&
      thread.folder === "Inbox" &&
      thread.unread &&
      (label === undefined || thread.labels?.includes(label))
  ).length;

export const canSend = ({ body, subject, to }: Letter) =>
  /^\S+@\S+\.\S+$/.test(to.trim()) && (body.trim() !== "" || subject.trim() !== "");

// ---------------------------------------------------------------- Changing

const push = (state: State, view: View): State => ({
  ...state,
  at: state.at + 1,
  history: [...state.history.slice(0, state.at + 1), view],
});

/** Back to the list a conversation or a new email covers. */
const uncover = (state: State): State => {
  const { account, isWriting, place, thread } = viewOf(state);
  if (!isWriting && thread === undefined) {
    return state;
  }
  const before = state.history[state.at - 1];
  if (
    before &&
    !before.isWriting &&
    before.thread === undefined &&
    before.account === account &&
    isSamePlace(before.place, place)
  ) {
    return { ...state, at: state.at - 1 };
  }
  return push(state, { account, place });
};

const notify = (state: State, notice: Omit<Notice, "id">): State => ({
  ...state,
  count: state.count + 1,
  notice: { ...notice, id: state.count + 1 },
});

const replace = (threads: Thread[], thread: Thread) =>
  threads.map((other) => (other.id === thread.id ? thread : other));

const read = (state: State, id: string | undefined): State => {
  const thread = state.threads.find((other) => other.id === id);
  if (!thread) {
    return state;
  }
  const last = thread.messages.length - 1;
  return {
    ...state,
    reading: { current: last, open: [last] },
    selected: thread.id,
    threads: thread.unread ? replace(state.threads, { ...thread, unread: false }) : state.threads,
  };
};

const open = (state: State, id: string) => {
  const { account, place } = viewOf(state);
  return read(push(state, { account, place, thread: id }), id);
};

/** Where an action takes a conversation, what it says, and what undoing it says. */
const move = ({ folder }: Thread, what: Change): { text: string; to?: Folder; undone?: string } => {
  switch (what) {
    case "archive":
      return {
        text: "Archived conversation",
        to: "Archive",
        undone: "Moved conversation back to the inbox",
      };
    case "spam":
      return {
        text: "Reported conversation as spam",
        to: "Spam",
        undone: "Restored the conversation",
      };
    case "trash":
      return {
        text: "Moved conversation to trash",
        to: "Trash",
        undone: "Restored the conversation",
      };
    case "inbox":
      return folder === "Spam"
        ? {
            text: "Marked conversation as not spam",
            to: "Inbox",
            undone: "Moved conversation back to spam",
          }
        : { text: "Moved conversation to the inbox", to: "Inbox" };
    default:
      return { text: "Conversation permanently deleted" };
  }
};

const change = (state: State, id: string, what: Change): State => {
  const at = state.threads.findIndex((thread) => thread.id === id);
  const thread = state.threads[at];
  if (!thread) {
    return state;
  }
  if (what === "star") {
    return {
      ...state,
      threads: replace(state.threads, { ...thread, starred: !thread.starred }),
    };
  }

  const before = listed(state);
  const { text, to, undone } = move(thread, what);
  const changed = what === "read" ? { unread: !thread.unread } : to && { folder: to };
  const threads = changed
    ? replace(state.threads, { ...thread, ...changed })
    : state.threads.filter((other) => other !== thread);
  let next: State = { ...state, threads };

  // The current row that leaves gives way to the one after it, or else before it.
  if (state.selected === id) {
    const after = new Set(listed(next).map((row) => row.id));
    const row = before.findIndex((other) => other.id === id);
    next.selected = after.has(id)
      ? id
      : [...before.slice(row + 1), ...before.slice(0, Math.max(row, 0)).reverse()].find((other) =>
          after.has(other.id)
        )?.id;
  }
  if (what === "read") {
    return next;
  }
  if (viewOf(state).thread === id) {
    next = uncover(next);
  }
  return notify(next, { text, undo: undone ? { at, before: thread, id, undone } : undefined });
};

const sendReply = (state: State): State => {
  const thread = openThread(state);
  const text = thread && state.replies[thread.id]?.text.trim();
  if (!thread || !text) {
    return state;
  }
  const to = correspondent(thread);
  const answered: Thread = {
    ...thread,
    day: "Today",
    messages: [
      ...thread.messages,
      {
        body: text,
        from: { email: thread.account, name: ME },
        to: to?.email ?? thread.messages[0]!.to,
        when: NOW,
      },
    ],
    time: NOW,
  };
  const { [thread.id]: _, ...replies } = state.replies;
  const last = answered.messages.length - 1;
  return notify(
    {
      ...state,
      reading: { current: last, open: [...state.reading.open, last] },
      replies,
      threads: [answered, ...state.threads.filter((other) => other !== thread)],
    },
    {
      detail: thread.subject,
      isSending: true,
      text: `Sending to ${to?.name ?? to?.email ?? answered.messages[last]!.to}`,
      undo: {
        at: state.threads.indexOf(thread),
        before: thread,
        id: thread.id,
        reply: text,
        undone: "Sending undone",
      },
    }
  );
};

const send = (state: State): State => {
  const { letter } = state;
  if (!canSend(letter)) {
    return state;
  }
  const id = `sent-${state.count}`;
  const subject = letter.subject.trim();
  const to = letter.to.trim();
  const thread: Thread = {
    account: letter.from,
    day: "Today",
    folder: "Sent",
    id,
    messages: [{ body: letter.body.trim(), from: { email: letter.from, name: ME }, to, when: NOW }],
    subject,
    time: NOW,
  };
  return notify(
    uncover({ ...state, letter: emptyLetter(letter.from), threads: [thread, ...state.threads] }),
    {
      detail: subject || "No subject",
      isSending: true,
      text: `Sending to ${to}`,
      undo: { at: 0, id, letter, undone: "Sending undone" },
    }
  );
};

const undo = (state: State): State => {
  const offer = state.notice?.undo;
  if (!offer) {
    return state;
  }
  const threads = state.threads.filter((thread) => thread.id !== offer.id);
  if (offer.before) {
    threads.splice(offer.at, 0, offer.before);
  }
  let next: State = { ...state, threads };
  if (offer.reply !== undefined) {
    const last = offer.before!.messages.length - 1;
    next.replies = { ...state.replies, [offer.id]: { isOpen: true, text: offer.reply } };
    if (viewOf(state).thread === offer.id) {
      next.reading = { current: last, open: [last] };
    }
  } else if (offer.letter) {
    next.letter = offer.letter;
    // A conversation that was opened meanwhile has gone from view with its email.
    if (viewOf(next).thread === offer.id) {
      next = uncover(next);
    }
    if (!viewOf(next).isWriting) {
      next = push(next, { ...viewOf(next), isWriting: true, thread: undefined });
    }
  } else {
    next.selected = offer.id;
  }
  return notify(next, { text: offer.undone });
};

/** To another row, which is opened if a conversation is on screen. */
const step = (state: State, by: -1 | 1, opens: boolean): State => {
  const rows = listed(state);
  const current = rows.findIndex(({ id }) => id === state.selected);
  const at = current === -1 ? (by === 1 ? 0 : rows.length - 1) : current + by;
  const row = rows[at];
  if (!row) {
    return state;
  }
  return opens ? open(state, row.id) : { ...state, selected: row.id };
};

const showMessage = (state: State, index: number): State =>
  openThread(state)?.messages[index]
    ? {
        ...state,
        reading: { current: index, open: [...new Set([...state.reading.open, index])] },
      }
    : state;

export const reduce = (state: State, action: Action): State => {
  const view = viewOf(state);
  switch (action.type) {
    case "go":
      if (action.to.account !== null && !state.expanded.includes(action.to.account)) {
        state = { ...state, expanded: [...state.expanded, action.to.account] };
      }
      if (
        view.thread === undefined &&
        !view.isWriting &&
        view.account === action.to.account &&
        isSamePlace(view.place, action.to.place)
      ) {
        return { ...state, query: "" };
      }
      return { ...push(state, action.to), query: "", selected: undefined };
    case "history": {
      const at = state.at + action.by;
      const next = state.history[at];
      if (!next) {
        return state;
      }
      // A conversation that has been deleted since then is no page to go back to.
      const isGone =
        next.thread !== undefined && !state.threads.some(({ id }) => id === next.thread);
      return isGone ? reduce({ ...state, at }, action) : read({ ...state, at }, next.thread);
    }
    case "open":
      return open(state, action.id);
    case "close":
      return uncover(state);
    case "step":
      return step(state, action.by, false);
    case "conversation":
      return step(state, action.by, true);
    case "unselect":
      return { ...state, selected: undefined };
    case "message":
      return showMessage(state, state.reading.current + action.by);
    case "fold": {
      const { open: opened } = state.reading;
      return {
        ...state,
        reading: {
          current: action.index,
          open: opened.includes(action.index)
            ? opened.filter((index) => index !== action.index)
            : [...opened, action.index],
        },
      };
    }
    case "change":
      return change(state, action.id, action.change);
    case "copied": {
      const thread = state.threads.find(({ id }) => id === action.id);
      return thread
        ? { ...state, threads: replace(state.threads, { ...thread, unread: false }) }
        : state;
    }
    case "reply": {
      if (view.thread === undefined) {
        return state;
      }
      const reply = state.replies[view.thread] ?? { isOpen: true, text: "" };
      const { isOpen = reply.isOpen, text = reply.text } = action;
      const { [view.thread]: _, ...others } = state.replies;
      // Closing a form with nothing in it leaves no draft behind.
      return isOpen || text.trim()
        ? { ...state, replies: { ...others, [view.thread]: { isOpen, text } } }
        : { ...state, replies: others };
    }
    case "discardReply": {
      const { [view.thread ?? ""]: _, ...replies } = state.replies;
      return { ...state, replies };
    }
    case "sendReply":
      return sendReply(state);
    case "write":
      if (view.isWriting) {
        return state;
      }
      return push(
        { ...state, letter: { ...state.letter, from: view.account ?? state.letter.from } },
        { account: view.account, isWriting: true, place: view.place }
      );
    case "letter":
      return { ...state, letter: { ...state.letter, ...action.letter } };
    case "discard":
      return uncover({ ...state, letter: emptyLetter(state.letter.from) });
    case "send":
      return send(state);
    case "search":
      return { ...uncover(state), query: action.query, selected: undefined };
    case "unread":
      return { ...uncover(state), selected: undefined, unreadOnly: !state.unreadOnly };
    case "expand": {
      const { expanded } = state;
      return {
        ...state,
        expanded: expanded.includes(action.account)
          ? expanded.filter((account) => account !== action.account)
          : [...expanded, action.account],
      };
    }
    case "labels":
      return { ...state, hasLabelsOpen: !state.hasLabelsOpen };
    case "sidebar":
      return { ...state, hasSidebar: !state.hasSidebar };
    case "notice":
      return notify(state, action.notice);
    case "undo":
      return undo(state);
    case "expire":
      if (state.notice?.id !== action.id) {
        return state;
      }
      return state.notice.isSending
        ? notify(state, {
            detail: "Only in this demo. No email left your browser.",
            text: "Message sent",
          })
        : { ...state, notice: undefined };
  }
};

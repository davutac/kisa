/**
 * Kisa's main window, to try on the home page. It looks and acts like the app
 * but is made for the page: its mail is made up and nothing leaves the browser.
 *
 * It takes the keyboard and the wheel only while the visitor is in it. Until
 * then the page scrolls past it as past a picture.
 */
import {
  ArchiveIcon,
  HouseIcon,
  PanelLeftOpenIcon,
  ShieldAlertIcon,
  SquarePenIcon,
  StarIcon,
  Trash2Icon,
} from "lucide-react";
import {
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";

import { cn } from "@/lib/utils";

import { Conversation, SendButton } from "./conversation";
import { LetterForm } from "./letter";
import { List, offers } from "./list";
import type { Thread } from "./mail";
import { IconButton, Plain, ProviderIcon, removal, type Send } from "./parts";
import { History, Sidebar } from "./sidebar";
import {
  canSend,
  initial,
  openThread,
  placeName,
  reduce,
  viewOf,
  type Action,
  type Change,
  type State,
} from "./state";
import { Toast } from "./toast";

const lights = (
  <span aria-hidden="true" className="absolute start-4.5 top-3.75 z-10 flex gap-2">
    <span className="size-3 rounded-full bg-foreground/15" />
    <span className="size-3 rounded-full bg-foreground/15" />
    <span className="size-3 rounded-full bg-foreground/15" />
  </span>
);

const ThreadActions = ({ send, thread }: { send: Send; thread: Thread }) => {
  const offer = offers(thread);
  const change = (what: Change) => () => send({ change: what, id: thread.id, type: "change" });
  const face = { className: "size-7 text-foreground", iconClassName: "size-3.5" };
  return (
    <div className="flex shrink-0 items-center gap-1">
      {offer.canArchive ? (
        <IconButton
          {...face}
          icon={ArchiveIcon}
          label="Archive"
          onClick={change("archive")}
          shortcut="E"
        />
      ) : null}
      {offer.inbox ? (
        <IconButton
          {...face}
          icon={offer.inbox.icon}
          label={offer.inbox.label}
          onClick={change("inbox")}
        />
      ) : null}
      {offer.canStar ? (
        <IconButton
          aria-pressed={thread.starred === true}
          className={cn(
            "size-7 text-foreground",
            thread.starred && "text-(--mail-star) enabled:hover:text-(--mail-star)"
          )}
          icon={StarIcon}
          iconClassName={cn("size-3.5", thread.starred && "fill-current")}
          label={offer.star}
          onClick={change("star")}
          shortcut="S"
        />
      ) : null}
      <IconButton
        {...face}
        icon={offer.read.icon}
        label={offer.read.label}
        onClick={change("read")}
        shortcut="M"
      />
      {offer.canStar && thread.folder !== "Sent" ? (
        <IconButton
          {...face}
          icon={ShieldAlertIcon}
          label="Report spam"
          onClick={change("spam")}
        />
      ) : null}
      <IconButton
        className={cn("size-7 text-foreground", removal)}
        icon={Trash2Icon}
        iconClassName="size-3.5"
        label={offer.removal.label}
        onClick={change(offer.removal.change)}
      />
    </div>
  );
};

const Titlebar = ({ send, state }: { send: Send; state: State }) => {
  const { account, isWriting, place } = viewOf(state);
  const thread = openThread(state);
  const slash = (
    <li aria-hidden="true" className="shrink-0 opacity-70">
      /
    </li>
  );
  const crumb = "min-w-0 truncate rounded-sm hover:text-foreground";

  return (
    <div
      className={cn("flex h-10.5 shrink-0 items-center gap-2 pe-4 ps-4", !state.hasSidebar && "ps-20")}
    >
      {state.hasSidebar ? null : (
        <div className="flex shrink-0 items-center gap-1">
          <IconButton
            className="size-7"
            icon={PanelLeftOpenIcon}
            label="Show sidebar"
            onClick={() => send({ type: "sidebar" })}
          />
          <History send={send} state={state} />
          <IconButton
            className="size-7 bg-primary text-primary-foreground enabled:hover:bg-primary/85 enabled:hover:text-primary-foreground"
            icon={SquarePenIcon}
            label="New email"
            onClick={() => send({ type: "write" })}
            shortcut="C"
          />
        </div>
      )}
      {isWriting ? (
        <>
          <span className="min-w-0 flex-1 truncate text-sm font-semibold">New email</span>
          <IconButton
            className={cn("size-7", removal)}
            icon={Trash2Icon}
            iconClassName="size-3.5"
            label="Discard draft"
            onClick={() => send({ type: "discard" })}
          />
          <SendButton isEnabled={canSend(state.letter)} onClick={() => send({ type: "send" })} />
        </>
      ) : (
        <>
          <ol className="flex min-w-0 flex-1 items-center gap-2 text-sm text-muted-foreground">
            <li className="flex min-w-0 shrink-0">
              <Plain
                aria-label={account ?? "All accounts"}
                className="flex min-w-0 items-center gap-2 rounded-sm hover:text-foreground"
                onClick={() => send({ to: { account, place: { mailbox: "Inbox" } }, type: "go" })}
              >
                {account ? (
                  <ProviderIcon account={account} />
                ) : (
                  <HouseIcon aria-hidden="true" className="size-4 shrink-0" />
                )}
                <span className={cn("max-w-48 truncate", thread && "hidden @2xl:inline")}>
                  {account ?? "All accounts"}
                </span>
              </Plain>
            </li>
            {slash}
            <li className="flex min-w-0 shrink-0">
              {thread ? (
                <Plain className={crumb} onClick={() => send({ type: "close" })}>
                  {placeName(place)}
                </Plain>
              ) : (
                <span aria-current="page" className="font-medium text-foreground">
                  {placeName(place)}
                </span>
              )}
            </li>
            {thread ? (
              <>
                {slash}
                <li aria-current="page" className="min-w-0 truncate font-semibold text-foreground">
                  {thread.subject || "(No subject)"}
                </li>
              </>
            ) : null}
          </ol>
          {thread ? <ThreadActions send={send} thread={thread} /> : null}
        </>
      )}
    </div>
  );
};

/** What a key does. These are the app's own: app/crates/kisa-ui/src/hotkeys/commands.rs. */
const commandOf = (state: State, key: string): Action | undefined => {
  const view = viewOf(state);
  const go = (mailbox: "Inbox" | "Sent" | "Spam" | "Starred" | "Trash"): Action => ({
    to: { account: view.account, place: { mailbox } },
    type: "go",
  });
  switch (key) {
    case "C":
      return { type: "write" };
    case "I":
      return go("Inbox");
    case "*":
      return go("Starred");
    case "Shift+S":
      return go("Sent");
    case "!":
      return go("Spam");
    case "T":
      return go("Trash");
    case "U":
      return { type: "unread" };
    case "Z":
      return state.notice?.undo && { type: "undo" };
    case "?":
      return {
        notice: {
          detail: "The app lists every shortcut, and you can change them.",
          link: { href: "#download", label: "Download" },
          text: "Not in this demo",
        },
        type: "notice",
      };
  }
  if (view.isWriting) {
    return key === "Escape" ? { type: "close" } : undefined;
  }

  const thread = openThread(state);
  const id = thread?.id ?? state.selected;
  const subject = state.threads.find((other) => other.id === id);
  if (subject) {
    const offer = offers(subject);
    const change = (what: Change): Action => ({ change: what, id: subject.id, type: "change" });
    switch (key) {
      case "E":
        return offer.canArchive ? change("archive") : undefined;
      case "M":
        return change("read");
      case "S":
        return offer.canStar ? change("star") : undefined;
      case "Backspace":
      case "Delete":
        return change(offer.removal.change);
    }
  }
  if (thread) {
    switch (key) {
      case "H":
      case "Escape":
        return { type: "close" };
      case "J":
      case "ArrowDown":
      case "N":
        return { by: 1, type: "message" };
      case "K":
      case "ArrowUp":
      case "P":
        return { by: -1, type: "message" };
      case "L":
      case "O":
        return { index: state.reading.current, type: "fold" };
      case "R":
        return { isOpen: true, type: "reply" };
      case "Shift+J":
        return { by: 1, type: "conversation" };
      case "Shift+K":
        return { by: -1, type: "conversation" };
    }
    return undefined;
  }
  switch (key) {
    case "J":
    case "ArrowDown":
      return { by: 1, type: "step" };
    case "K":
    case "ArrowUp":
      return { by: -1, type: "step" };
    case "L":
    case "O":
    case "Enter":
      return state.selected === undefined ? undefined : { id: state.selected, type: "open" };
    case "H":
    case "Escape":
      return { type: "unselect" };
  }
  return undefined;
};

const repeats = new Set(["ArrowDown", "ArrowUp", "J", "K", "N", "P", "Shift+J", "Shift+K"]);

/** `Shift+J` for a letter. Other characters already say whether Shift made them. */
const nameKey = ({ key, shiftKey }: KeyboardEvent) =>
  /^[a-z]$/i.test(key) ? `${shiftKey ? "Shift+" : ""}${key.toUpperCase()}` : key;

const isText = (element: Element | null) => element?.matches("input, textarea") ?? false;

/** Scrolls only the demo, where `scrollIntoView` would move the page as well. */
const reveal = (element: HTMLElement, page: HTMLElement) => {
  const box = element.getBoundingClientRect();
  const frame = page.getBoundingClientRect();
  const above = box.top - 32 - frame.top;
  const below = box.bottom + 48 - frame.bottom;
  page.scrollTop += above < 0 ? above : Math.min(Math.max(below, 0), Math.max(above, 0));
};

const AppDemo = () => {
  const [state, send] = useReducer(reduce, initial);
  const [isEngaged, setIsEngaged] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const shown = useRef("");
  const view = viewOf(state);
  const thread = openThread(state);

  useEffect(() => {
    const follow = ({ target }: Event) =>
      setIsEngaged(target instanceof Node && root.current?.contains(target) === true);
    document.addEventListener("pointerdown", follow);
    document.addEventListener("focusin", follow);
    return () => {
      document.removeEventListener("pointerdown", follow);
      document.removeEventListener("focusin", follow);
    };
  }, []);

  const focusCurrent = (scrolls: boolean) => {
    const current = root.current?.querySelector<HTMLElement>(
      thread
        ? `[data-message="${state.reading.current}"]`
        : `[data-row="${state.selected ?? ""}"]`
    );
    (current ?? root.current)?.focus({ preventScroll: true });
    if (current && page.current && scrolls) {
      reveal(current, page.current);
    }
  };

  // The keyboard follows what is current, and comes back when what had it is gone.
  useLayoutEffect(() => {
    const current = [
      state.at,
      state.hasSidebar,
      view.thread,
      state.selected,
      state.reading.current,
    ].join();
    const isNew = current !== shown.current;
    shown.current = current;
    const active = document.activeElement;
    if (isEngaged && !isText(active) && (isNew || active === document.body)) {
      focusCurrent(isNew);
    }
  });

  // Another page starts at its top.
  useLayoutEffect(() => {
    if (view.thread !== undefined) {
      page.current?.scrollTo({ top: 0 });
    }
  }, [view.thread]);

  const handleKey = (event: KeyboardEvent) => {
    const target = event.target as HTMLElement;
    const run = (action: Action | undefined) => {
      if (action) {
        event.preventDefault();
        send(action);
      }
    };

    if (event.metaKey || event.ctrlKey) {
      if (event.key === "Enter" && !event.repeat) {
        if (view.isWriting) {
          run({ type: "send" });
        } else if (thread && state.replies[thread.id]?.isOpen) {
          run({ type: "sendReply" });
        }
      } else if (event.key.toLowerCase() === "z" && !event.shiftKey && !isText(target)) {
        run(commandOf(state, "Z"));
      }
      return;
    }
    if (event.altKey || event.nativeEvent.isComposing) {
      return;
    }

    if (isText(target)) {
      if ("search" in target.dataset) {
        if (event.key === "Escape" && state.query) {
          run({ query: "", type: "search" });
        } else if (["ArrowDown", "Enter", "Escape"].includes(event.key)) {
          event.preventDefault();
          root.current?.focus({ preventScroll: true });
          if (event.key !== "Escape") {
            send({ by: 1, type: "step" });
          }
        }
      } else if (event.key === "Escape") {
        // The keyboard has to leave the field before it can go to what is under it.
        target.blur();
        run(view.isWriting ? { type: "close" } : { isOpen: false, type: "reply" });
      }
      return;
    }

    const key = nameKey(event);
    if (event.repeat && !repeats.has(key)) {
      return;
    }
    if (key === "/") {
      event.preventDefault();
      if (!state.hasSidebar) {
        send({ type: "sidebar" });
      }
      // After the sidebar is back: nothing hidden can take the keyboard.
      requestAnimationFrame(() =>
        root.current?.querySelector<HTMLElement>("[data-search]")?.focus({ preventScroll: true })
      );
      return;
    }
    // Enter presses the button it is on.
    if (key === "Enter" && target !== root.current) {
      return;
    }
    run(commandOf(state, key));
  };

  return (
    <div
      aria-label="Kisa, a demo with made-up mail"
      className="group/demo app-preview app-shadow relative flex h-160 select-none overflow-hidden rounded-2xl border bg-background outline-none ring-1 ring-foreground/5"
      data-engaged={isEngaged ? "" : undefined}
      onClick={() => {
        // Safari gives a button that is clicked no focus.
        if (!root.current?.contains(document.activeElement)) {
          root.current?.focus({ preventScroll: true });
        }
      }}
      onKeyDown={handleKey}
      ref={root}
      role="region"
      tabIndex={-1}
    >
      {lights}
      <Sidebar send={send} state={state} />
      <div className="@container flex min-w-0 flex-1 flex-col">
        <Titlebar send={send} state={state} />
        <div
          className={cn(
            "min-h-0 flex-1 overflow-hidden scrollbar-gutter-stable scrollbar-thin scrollbar-thumb-foreground/20 scrollbar-track-transparent group-data-engaged/demo:overflow-y-auto",
            !thread && !view.isWriting && "app-preview-list"
          )}
          data-page
          ref={page}
        >
          {view.isWriting ? (
            <LetterForm letter={state.letter} send={send} />
          ) : thread ? (
            <Conversation key={thread.id} send={send} state={state} thread={thread} />
          ) : (
            <List send={send} state={state} />
          )}
        </div>
      </div>
      <div className="absolute bottom-6 end-6 max-w-[calc(100%-3rem)]" role="status">
        {state.notice ? <Toast key={state.notice.id} notice={state.notice} send={send} /> : null}
      </div>
    </div>
  );
};

export default AppDemo;

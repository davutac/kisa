import {
  ArchiveIcon,
  ArchiveRestoreIcon,
  CheckIcon,
  CopyIcon,
  EyeIcon,
  InboxIcon,
  MailIcon,
  MailOpenIcon,
  MessagesSquareIcon,
  SearchIcon,
  SendIcon,
  ShieldCheckIcon,
  StarIcon,
  TagIcon,
  Trash2Icon,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";

import { cn } from "@/lib/utils";

import type { Thread } from "./mail";
import { IconButton, Label, Plain, ProviderIcon, removal, type Send } from "./parts";
import {
  correspondent,
  listed,
  placeName,
  viewOf,
  type Change,
  type Mailbox,
  type Place,
  type State,
} from "./state";

/** What can be done to a conversation, in the order of the app's buttons. */
export const offers = (thread: Thread) => {
  const isGone = thread.folder === "Trash" || thread.folder === "Spam";
  return {
    inbox:
      thread.folder === "Spam"
        ? { icon: InboxIcon, label: "Not spam" }
        : thread.folder === "Trash" || thread.folder === "Archive"
          ? { icon: ArchiveRestoreIcon, label: "Move to Inbox" }
          : undefined,
    canArchive: thread.folder === "Inbox",
    canStar: !isGone,
    read: thread.unread
      ? { icon: MailOpenIcon, label: "Mark as read" }
      : { icon: MailIcon, label: "Mark as unread" },
    removal: isGone
      ? { change: "delete" as const, label: "Delete forever" }
      : { change: "trash" as const, label: "Move to trash" },
    star: thread.starred ? "Remove star" : "Star",
  };
};

const CopyCode = ({ send, thread }: { send: Send; thread: Thread }) => {
  const [isCopied, setIsCopied] = useState(false);

  useEffect(() => {
    if (!isCopied) {
      return;
    }
    const timer = window.setTimeout(() => setIsCopied(false), 2000);
    return () => window.clearTimeout(timer);
  }, [isCopied]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(thread.code!);
      setIsCopied(true);
      send({ id: thread.id, type: "copied" });
    } catch {
      send({ notice: { text: "Could not copy the code" }, type: "notice" });
    }
  };

  const Icon = isCopied ? CheckIcon : CopyIcon;
  return (
    <Plain
      className={cn(
        "relative z-10 flex w-22 shrink-0 flex-col items-center justify-center gap-1.5 border-e text-xs font-medium text-muted-foreground transition-colors hover:bg-foreground/5 hover:text-foreground",
        isCopied && "text-green-700 hover:text-green-700 dark:text-green-400 dark:hover:text-green-400"
      )}
      onClick={() => void copy()}
    >
      <Icon aria-hidden="true" className="size-4 stroke-[1.8]" />
      <span aria-live="polite">{isCopied ? "Copied" : "Copy code"}</span>
    </Plain>
  );
};

const Row = ({
  isFirst,
  isSelected,
  send,
  showsAccount,
  thread,
}: {
  isFirst: boolean;
  isSelected: boolean;
  send: Send;
  showsAccount: boolean;
  thread: Thread;
}) => {
  const sender = correspondent(thread);
  const last = thread.messages.at(-1)!;
  const attachments = thread.messages.findLast((message) => message.attachments)?.attachments ?? [];
  const isAnswered = thread.messages.length > 1 && last.from.email === thread.account;
  const offer = offers(thread);
  const change = (what: Change) => () => send({ change: what, id: thread.id, type: "change" });
  const action = "h-auto w-full flex-1 rounded-none border-s border-border/60";

  return (
    <div
      className="group/row relative flex border-b border-border/60"
      data-selected={isSelected ? "" : undefined}
    >
      <Plain
        aria-label={[
          thread.subject || "No subject",
          sender ? `from ${sender.name ?? sender.email}` : `to ${last.to}`,
          thread.time,
          thread.unread && "unread",
          thread.starred && "starred",
        ]
          .filter(Boolean)
          .join(", ")}
        className="absolute inset-0 transition-colors focus-visible:ring-0 group-hover/row:bg-foreground/4 group-data-selected/row:bg-foreground/7 group-data-selected/row:shadow-[inset_2px_0_0] group-data-selected/row:shadow-foreground/65"
        data-row={thread.id}
        onClick={() => send({ id: thread.id, type: "open" })}
        tabIndex={isSelected || isFirst ? 0 : -1}
      />
      {thread.code ? <CopyCode send={send} thread={thread} /> : null}
      <div className="pointer-events-none relative flex min-w-0 flex-1 flex-col gap-1 px-4 py-3">
        <div className="flex min-w-0 items-center gap-2">
          {thread.unread ? (
            <span className="size-2 shrink-0 rounded-full bg-(--unread)" title="Unread" />
          ) : null}
          <span className="flex min-w-0 items-center gap-1.5 text-[13px] leading-snug">
            <span
              className={cn(
                "shrink-0",
                thread.unread ? "font-semibold" : "font-medium text-foreground/85"
              )}
            >
              {sender ? (sender.name ?? sender.email) : `To ${last.to}`}
            </span>
            {sender?.name ? (
              <span className="min-w-0 truncate text-muted-foreground">{sender.email}</span>
            ) : null}
          </span>
          {thread.starred ? (
            <StarIcon
              aria-hidden="true"
              className="size-3.5 shrink-0 fill-current stroke-[1.8] text-(--mail-star)"
            />
          ) : null}
          {isAnswered ? (
            <SendIcon
              aria-hidden="true"
              className="size-3 shrink-0 stroke-[1.8] text-muted-foreground"
            />
          ) : null}
          <div className="ms-auto flex shrink-0 items-center gap-3 ps-2 text-xs text-muted-foreground">
            {showsAccount ? (
              <span className="hidden items-center gap-1.5 @2xl:flex">
                <ProviderIcon account={thread.account} className="size-3" />
                {thread.account}
              </span>
            ) : null}
            <time
              className={cn(
                "shrink-0 whitespace-nowrap tabular-nums",
                thread.unread && "font-medium text-foreground"
              )}
            >
              {thread.time}
            </time>
          </div>
        </div>
        <div className="flex min-w-0 items-center gap-1.5">
          <p
            className={cn(
              "min-w-0 truncate text-sm leading-snug",
              thread.unread ? "font-semibold text-foreground" : "text-foreground/80"
            )}
          >
            {thread.subject || "(No subject)"}
          </p>
          {thread.messages.length > 1 ? (
            <span
              className="inline-flex shrink-0 items-center gap-1 text-xs tabular-nums text-muted-foreground"
              title={`${thread.messages.length} messages`}
            >
              <MessagesSquareIcon aria-hidden="true" className="size-3" />
              {thread.messages.length}
            </span>
          ) : null}
          {thread.labels?.map((name) => <Label key={name} name={name} />)}
        </div>
        <p className="truncate text-[13px] text-muted-foreground">{last.body}</p>
        {attachments.length > 0 ? (
          <div className="flex flex-wrap items-center gap-1.5 pt-1">
            {attachments.slice(0, 3).map(({ name, type }) => (
              <span
                className="flex h-6 max-w-56 items-center gap-1.5 rounded-lg border bg-card px-2 text-xs font-medium text-foreground/80"
                key={name}
              >
                <EyeIcon aria-hidden="true" className="size-3 shrink-0" />
                <span className="min-w-0 truncate">{name}</span>
                <span className="shrink-0 border-s ps-1.5 text-[0.625rem] font-semibold tracking-wide text-muted-foreground">
                  {type}
                </span>
              </span>
            ))}
            {attachments.length > 3 ? (
              <span className="flex h-5 items-center rounded-full bg-muted px-2 text-[0.625rem] font-medium text-muted-foreground">
                +{attachments.length - 3}
              </span>
            ) : null}
          </div>
        ) : null}
      </div>

      <div className="invisible relative w-0 shrink-0 overflow-hidden transition-[width] duration-150 ease-out group-hover/row:visible group-hover/row:w-24 group-data-selected/row:visible group-data-selected/row:w-24 motion-reduce:transition-none">
        <div className="absolute inset-y-0 end-0 flex w-24 bg-card *:flex *:flex-1 *:flex-col *:divide-y *:divide-border/60">
          <div>
            <IconButton
              className={action}
              icon={offer.read.icon}
              label={offer.read.label}
              onClick={change("read")}
              shortcut="M"
            />
            {offer.canStar ? (
              <IconButton
                aria-pressed={thread.starred === true}
                className={cn(action, thread.starred && "text-(--mail-star) enabled:hover:text-(--mail-star)")}
                icon={StarIcon}
                iconClassName={cn("size-4 stroke-[1.8]", thread.starred && "fill-current")}
                label={offer.star}
                onClick={change("star")}
                shortcut="S"
              />
            ) : null}
          </div>
          <div>
            {offer.canArchive ? (
              <IconButton
                className={action}
                icon={ArchiveIcon}
                label="Archive"
                onClick={change("archive")}
                shortcut="E"
              />
            ) : null}
            {offer.inbox ? (
              <IconButton
                className={action}
                icon={offer.inbox.icon}
                label={offer.inbox.label}
                onClick={change("inbox")}
              />
            ) : null}
            <IconButton
              className={cn(action, removal)}
              icon={Trash2Icon}
              label={offer.removal.label}
              onClick={change(offer.removal.change)}
            />
          </div>
        </div>
      </div>
    </div>
  );
};

/** The app's own words: app/crates/kisa-ui/src/mailbox/placeholder.rs. */
const nothing = ({ query, unreadOnly }: State, place: Place) => {
  const texts: Record<Mailbox, [LucideIcon, string, string]> = {
    Inbox: unreadOnly
      ? [MailOpenIcon, "Inbox zero, achieved", "Nothing unread. The tiny red badge has been defeated."]
      : [InboxIcon, "A rare sight: inbox zero", "No mail here yet."],
    Sent: [SendIcon, "No sent conversations yet", "Messages you send will appear here."],
    Spam: [ShieldCheckIcon, "Suspiciously quiet", "The internet is behaving. For now."],
    Starred: [StarIcon, "No starred conversations", "Star a conversation to keep it here."],
    Trash: [Trash2Icon, "Trash is empty", "Conversations you delete will appear here."],
  };
  if (query.trim()) {
    return [SearchIcon, "No mail matches", "Try a name, a subject, or from:maya."] as const;
  }
  if ("label" in place) {
    return unreadOnly
      ? ([TagIcon, "Nothing unread here", `Everything labeled ${place.label} has been read.`] as const)
      : ([
          TagIcon,
          "No conversations with this label",
          `Conversations labeled ${place.label} will appear here.`,
        ] as const);
  }
  return texts[place.mailbox];
};

export const List = ({ send, state }: { send: Send; state: State }) => {
  const { account, place } = viewOf(state);
  const rows = listed(state);

  if (rows.length === 0) {
    const [Icon, title, text] = nothing(state, place);
    return (
      <div className="flex h-full flex-col items-center justify-center px-6 pb-10 text-center">
        <span className="grid size-8 place-items-center rounded-lg bg-muted">
          <Icon aria-hidden="true" className="size-4" />
        </span>
        <p className="mt-4 text-sm font-medium">{title}</p>
        <p className="mt-1.5 text-xs text-muted-foreground">{text}</p>
      </div>
    );
  }

  return (
    <ol aria-label={placeName(place)} className="pb-10">
      {rows.map((thread, index) => (
        <li key={thread.id}>
          {thread.day === rows[index - 1]?.day ? null : (
            <div className="flex h-8 items-center border-b border-border/60 px-4 text-xs font-medium text-muted-foreground">
              {thread.day}
            </div>
          )}
          <Row
            isFirst={index === 0 && state.selected === undefined}
            isSelected={thread.id === state.selected}
            send={send}
            showsAccount={account === null}
            thread={thread}
          />
        </li>
      ))}
    </ol>
  );
};

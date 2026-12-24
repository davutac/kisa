import {
  ChevronDownIcon,
  EyeIcon,
  LoaderCircleIcon,
  MessageSquarePlusIcon,
  ReplyIcon,
  SendIcon,
  Trash2Icon,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { cn } from "@/lib/utils";

import type { Message, Thread } from "./mail";
import { IconButton, Key, Label, Plain, removal, type Send } from "./parts";
import { correspondent, isOwn, type State } from "./state";

const nameOf = ({ from }: Message) => from.name ?? from.email;

const MessageView = ({
  index,
  isCurrent,
  isOpen,
  message,
  send,
}: {
  index: number;
  isCurrent: boolean;
  isOpen: boolean;
  message: Message;
  send: Send;
}) => (
  <article className={cn("relative bg-card", isCurrent && "shadow-[inset_2px_0_0] shadow-foreground/65")}>
    <div className={cn("relative", isCurrent && "bg-foreground/7")}>
      <Plain
        aria-expanded={isOpen}
        aria-label={`${isOpen ? "Collapse" : "Expand"} message from ${nameOf(message)}, ${message.when}`}
        className={cn(
          "absolute inset-0 transition-colors hover:bg-foreground/4",
          isCurrent && "focus-visible:ring-0"
        )}
        data-message={index}
        onClick={() => send({ index, type: "fold" })}
      />
      <div className="pointer-events-none relative flex items-start gap-3 px-4 py-3 text-[13px] text-muted-foreground">
        <span
          aria-hidden="true"
          className="mt-1 grid size-8 shrink-0 place-items-center rounded-lg bg-foreground/8 text-sm font-medium text-foreground/80"
        >
          {nameOf(message).charAt(0).toUpperCase()}
        </span>
        <div className="grid min-w-0 flex-1 grid-cols-[2rem_minmax(0,1fr)] items-baseline gap-x-2 gap-y-0.5">
          <span className="text-xs">From</span>
          <span className="flex min-w-0 items-baseline gap-2">
            {message.from.name ? (
              <span className="shrink-0 text-sm font-semibold text-foreground">
                {message.from.name}
              </span>
            ) : null}
            <span className={cn("truncate", !message.from.name && "font-medium text-foreground")}>
              {message.from.email}
            </span>
          </span>
          <span className="text-xs">To</span>
          <span className="truncate">{message.to}</span>
        </div>
        <span className="flex shrink-0 items-center gap-1.5 pt-0.5 text-xs tabular-nums">
          {message.when}
          <ChevronDownIcon
            aria-hidden="true"
            className={cn("size-3 transition-transform", isOpen && "rotate-180")}
          />
        </span>
      </div>
    </div>
    {isOpen ? (
      <div className="border-t border-border/60 px-4 pb-5 pt-4">
        <p className="max-w-prose cursor-text select-text whitespace-pre-line text-sm leading-relaxed">
          {message.body}
        </p>
        {message.attachments ? (
          <ul aria-label="Attachments" className="mt-4 flex flex-wrap gap-1.5">
            {message.attachments.map(({ name, type }) => (
              <li
                className="flex h-7 items-center gap-1.5 rounded-lg border bg-background px-2 text-xs font-medium text-foreground/80"
                key={name}
              >
                <EyeIcon aria-hidden="true" className="size-3 shrink-0" />
                {name}
                <span className="border-s ps-1.5 text-[0.625rem] font-semibold tracking-wide text-muted-foreground">
                  {type}
                </span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    ) : null}
  </article>
);

/** The pace of Create reply, which writes a word at a time after a moment's thought. */
const THINKING_MS = 700;
const WORD_MS = 35;

const Reply = ({ send, text, thread }: { send: Send; text: string; thread: Thread }) => {
  const [isCreating, setIsCreating] = useState(false);
  const form = useRef<HTMLDivElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const to = correspondent(thread);
  const answered = thread.messages.findLast(({ from }) => !isOwn(from.email)) ?? thread.messages[0]!;

  useLayoutEffect(() => {
    editor.current?.focus({ preventScroll: true });
    const page = form.current?.closest("[data-page]");
    page?.scrollTo({ top: page.scrollHeight });
  }, []);

  useEffect(() => {
    if (!isCreating) {
      return;
    }
    const words = thread.draft?.split(/(?<=\s)/) ?? [];
    let count = matchMedia("(prefers-reduced-motion: reduce)").matches ? words.length : 0;
    let timer = window.setTimeout(function write() {
      count += 1;
      send({ text: words.slice(0, count).join(""), type: "reply" });
      if (count < words.length) {
        timer = window.setTimeout(write, WORD_MS);
      } else {
        setIsCreating(false);
      }
    }, THINKING_MS);
    return () => window.clearTimeout(timer);
  }, [isCreating, send, thread.draft]);

  const canCreate = thread.draft !== undefined && !text.trim() && !isCreating;
  const canSend = text.trim() !== "" && !isCreating;
  const CreateIcon = isCreating ? LoaderCircleIcon : MessageSquarePlusIcon;

  return (
    <div
      aria-label="Reply"
      className="mt-3 flex flex-col divide-y rounded-2xl border bg-card"
      ref={form}
      role="region"
    >
      <div className="flex min-h-10 min-w-0 items-center gap-1.5 pe-2 ps-4 text-xs text-muted-foreground">
        <span className="truncate">Replying to {nameOf(answered)}</span>
        <span aria-hidden="true">·</span>
        <span className="shrink-0 tabular-nums">{answered.when}</span>
        <IconButton
          className="ms-auto size-7"
          icon={ChevronDownIcon}
          iconClassName="size-3.5"
          label="Close and keep draft"
          onClick={() => send({ isOpen: false, type: "reply" })}
          shortcut="Esc"
        />
      </div>
      <div className="flex min-h-10 items-center px-4">
        <span className="w-10 shrink-0 text-xs font-medium text-muted-foreground">To</span>
        <span className="inline-flex h-6 min-w-0 items-center rounded-full bg-secondary px-2.5 text-xs font-medium">
          <span className="truncate">{to?.email ?? answered.to}</span>
        </span>
      </div>
      <textarea
        aria-label="Message"
        className="min-h-32 w-full resize-none bg-transparent px-4 py-2.5 text-sm leading-relaxed outline-none placeholder:text-muted-foreground"
        onChange={({ target }) => send({ text: target.value, type: "reply" })}
        placeholder="Write a reply"
        readOnly={isCreating}
        ref={editor}
        value={text}
      />
      <div className="flex h-12 items-center gap-2 px-2">
        <IconButton
          className={removal}
          icon={Trash2Icon}
          iconClassName="size-4"
          label="Discard draft"
          onClick={() => send({ type: "discardReply" })}
        />
        <div
          className={cn(
            "relative isolate ms-auto overflow-hidden rounded-lg p-px",
            canCreate || isCreating ? "ai-action-surface" : "bg-border"
          )}
        >
          {canCreate || isCreating ? (
            <span
              aria-hidden="true"
              className="ai-action-gradient pointer-events-none absolute left-1/2 top-1/2 aspect-square w-[200%]"
            />
          ) : null}
          <Plain
            className="relative z-10 flex h-7 items-center gap-1 rounded-[calc(var(--radius-lg)-1px)] bg-card px-2 text-xs font-medium enabled:hover:bg-muted disabled:text-muted-foreground"
            disabled={!canCreate}
            onClick={() => {
              setIsCreating(true);
              editor.current?.focus({ preventScroll: true });
            }}
          >
            <CreateIcon
              aria-hidden="true"
              className={cn("size-3.5", isCreating && "animate-spin motion-reduce:animate-none")}
            />
            {isCreating ? "Writing…" : "Create reply"}
          </Plain>
        </div>
        <SendButton isEnabled={canSend} onClick={() => send({ type: "sendReply" })} />
      </div>
    </div>
  );
};

export const SendButton = ({ isEnabled, onClick }: { isEnabled: boolean; onClick: () => void }) => (
  <Plain
    className="flex h-8 items-center gap-1.5 rounded-full bg-secondary pe-2 ps-3 text-sm font-medium text-secondary-foreground/50 transition-colors focus-visible:ring-offset-2 enabled:bg-primary enabled:text-primary-foreground enabled:hover:bg-primary/85"
    disabled={!isEnabled}
    onClick={onClick}
  >
    <SendIcon aria-hidden="true" className="size-4" />
    Send
    <span className="ms-1 inline-flex items-center gap-0.5">
      <Key isStrong={isEnabled}>⌘</Key>
      <Key isStrong={isEnabled}>↵</Key>
    </span>
  </Plain>
);

export const Conversation = ({
  send,
  state,
  thread,
}: {
  send: Send;
  state: State;
  thread: Thread;
}) => {
  const reply = state.replies[thread.id];
  const canReply = correspondent(thread) !== undefined;

  return (
    <div className="px-4 pb-4 pt-1">
      <div className="flex flex-col gap-px overflow-hidden rounded-2xl">
        <div className="flex min-h-12 flex-wrap items-center gap-1 bg-card px-4 py-2">
          <Label name={thread.folder} />
          {thread.starred ? <Label name="Starred" /> : null}
          {thread.labels?.map((name) => <Label key={name} name={name} />)}
        </div>
        {thread.messages.map((message, index) => (
          <MessageView
            index={index}
            isCurrent={thread.messages.length > 1 && index === state.reading.current}
            isOpen={state.reading.open.includes(index)}
            key={index}
            message={message}
            send={send}
          />
        ))}
      </div>
      {reply?.isOpen ? (
        <Reply key={thread.id} send={send} text={reply.text} thread={thread} />
      ) : canReply ? (
        <Plain
          className="mt-3 flex h-9 items-center gap-1.5 rounded-full border bg-secondary pe-2 ps-3 text-sm font-medium transition-colors hover:bg-foreground/10"
          onClick={() => send({ isOpen: true, type: "reply" })}
        >
          <ReplyIcon aria-hidden="true" className="size-4" />
          {reply ? "Continue reply" : "Reply"}
          <span className="ms-1">
            <Key>R</Key>
          </span>
        </Plain>
      ) : null}
    </div>
  );
};

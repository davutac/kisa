import {
  CheckIcon,
  CopyIcon,
  MessagesSquareIcon,
  SendIcon,
  StarIcon,
} from "lucide-react";
import { m, useIsPresent, useReducedMotionConfig } from "motion/react";
import { memo, useEffect, useState } from "react";

import AccountChip from "@/components/accounts/account-chip";
import { MailRowAttachments } from "@/components/mail/attachment-list";
import { DayHeading } from "@/components/mail/day-heading";
import MailLabelBadges from "@/components/mail/label-badges";
import MailDate from "@/components/mail/mail-date";
import { MailRowCell } from "@/components/mail/mail-row";
import MailThreadQuickActions, {
  getMailThreadQuickActionsWidth,
} from "@/components/mail/thread-quick-actions";
import UnreadDot from "@/components/mail/unread-dot";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { ItemDescription, ItemHeader, ItemTitle } from "@/components/ui/item";
import { useCalendar } from "@/hooks/use-calendar";
import type { Calendar } from "@/hooks/use-calendar";
import { easeInOut } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { parseMailboxAddress } from "@/mail/address";
import { hasSentLabel, hasStarredLabel } from "@/mail/label";
import { formatMailDate } from "@/mail/mail-date";
import { getThreadSelectionKey } from "@/mail/thread-selection";
import { MailListCheck, MailListRow } from "@/primitives/mail-list";
import type { MailThreadSummary } from "@/shared/ipc/mail";

interface MailThreadItemProps {
  /** The row's day heading, in a list grouped by day. */
  day?: string;
  hasCheckedThreads: boolean;
  isChecked: boolean;
  /** Draws the day heading over the first row of each day. */
  isFirstOfDay?: boolean;
  isSelected: boolean;
  /** The listed mailbox's own system label, which every row would repeat. */
  mailboxLabel?: string;
  openShortcut?: string;
  onArchive?: (thread: MailThreadSummary) => void;
  onCopyOneTimeCode: (thread: MailThreadSummary) => Promise<boolean>;
  onDeleteForever?: (thread: MailThreadSummary) => void;
  onNotSpam?: (thread: MailThreadSummary) => void;
  onToggleRead?: (thread: MailThreadSummary) => void;
  onToggleSelection: (thread: MailThreadSummary) => void;
  onToggleStar?: (thread: MailThreadSummary) => void;
  onTrash?: (thread: MailThreadSummary) => void;
  showAccount?: boolean;
  thread: MailThreadSummary;
  /** Virtual row offset, passed as a number so memoized rows compare equal. */
  top: number;
}

const getThreadRowLabel = (
  thread: MailThreadSummary,
  calendar: Calendar,
  showAccount: boolean
): string =>
  [
    thread.subject,
    `from ${thread.from}`,
    showAccount ? `in ${thread.accountId}` : undefined,
    formatMailDate(thread.latestAt, calendar, "detailed"),
    thread.isUnread ? "unread" : undefined,
    hasStarredLabel(thread.labels) ? "starred" : undefined,
    thread.messageCount > 1 ? `${thread.messageCount} messages` : undefined,
    hasSentLabel(thread.labels) ? "sent" : undefined,
  ]
    .filter((part) => part !== undefined)
    .join(", ");

// Names each row's controls apart, also across accounts that share a subject.
export const getThreadControlName = (
  thread: Pick<MailThreadSummary, "accountId" | "subject">,
  showAccount: boolean
): string => {
  const subject = thread.subject.trim() || "No subject";

  return showAccount ? `${subject} in ${thread.accountId}` : subject;
};

const copyLabelClassName =
  "col-start-1 row-start-1 flex flex-col items-center gap-1.5 transition-[opacity,translate,scale] duration-150 ease-in-out";

const CopyCodeButton = ({
  onCopyOneTimeCode,
  showAccount = false,
  thread,
}: Pick<
  MailThreadItemProps,
  "onCopyOneTimeCode" | "showAccount" | "thread"
>) => {
  const [copyCount, setCopyCount] = useState(0);
  const copied = copyCount > 0;

  // A second copy restarts the delay without replaying the transition.
  useEffect(() => {
    if (copyCount === 0) {
      return;
    }

    const timer = window.setTimeout(() => setCopyCount(0), 1000);

    return () => window.clearTimeout(timer);
  }, [copyCount]);

  const handleCopy = async () => {
    const success = await onCopyOneTimeCode(thread);
    setCopyCount((count) => (success ? count + 1 : 0));
  };

  return (
    <Button
      aria-label={`Copy one-time code for ${getThreadControlName(thread, showAccount)}${thread.isUnread ? " and mark as read" : ""}`}
      className="border-e-border/60 text-muted-foreground grid h-auto min-h-22 w-full self-stretch rounded-none border-0 border-e text-[11px] transition-colors hover:bg-transparent focus-visible:ring-inset active:not-aria-[haspopup]:scale-100 dark:hover:bg-transparent"
      data-mail-row-leading-action=""
      onClick={handleCopy}
      tabIndex={-1}
      title={
        thread.isUnread
          ? "Copy latest one-time code and mark as read"
          : "Copy latest one-time code"
      }
      type="button"
      variant="ghost"
    >
      <span
        aria-hidden="true"
        className={cn(
          copyLabelClassName,
          copied && "opacity-0 motion-safe:-translate-y-1 motion-safe:scale-95"
        )}
      >
        <CopyIcon className="size-4" />
        Copy code
      </span>
      <span
        aria-hidden="true"
        className={cn(
          copyLabelClassName,
          "text-emerald-700 dark:text-emerald-400",
          !copied && "opacity-0 motion-safe:translate-y-1 motion-safe:scale-95"
        )}
      >
        <CheckIcon className="size-4" />
        Copied
      </span>
      <span aria-live="polite" className="sr-only">
        {copied ? "Copied" : ""}
      </span>
    </Button>
  );
};

const bindThreadAction = (
  action: ((thread: MailThreadSummary) => void) | undefined,
  thread: MailThreadSummary
): (() => void) | undefined =>
  action === undefined ? undefined : () => action(thread);

type ThreadRowActions = Pick<
  MailThreadItemProps,
  | "onArchive"
  | "onDeleteForever"
  | "onNotSpam"
  | "onToggleRead"
  | "onToggleStar"
  | "onTrash"
>;

/** The row's quick actions, bound to it, and how far the row slides aside. */
const bindQuickActions = (
  actions: ThreadRowActions,
  thread: MailThreadSummary
) => {
  const bound = {
    onArchive: bindThreadAction(actions.onArchive, thread),
    onDeleteForever: bindThreadAction(actions.onDeleteForever, thread),
    onNotSpam: bindThreadAction(actions.onNotSpam, thread),
    onToggleRead: bindThreadAction(actions.onToggleRead, thread),
    onToggleStar: bindThreadAction(actions.onToggleStar, thread),
    onTrash: bindThreadAction(actions.onTrash, thread),
  };

  return {
    bound,
    width: getMailThreadQuickActionsWidth({
      hasArchive: bound.onArchive !== undefined,
      hasDestructive: (bound.onDeleteForever ?? bound.onTrash) !== undefined,
      hasSecondary: (bound.onNotSpam ?? bound.onToggleStar) !== undefined,
    }),
  };
};

// CSS responds immediately when motion is toggled on an already mounted row.
const selectionTransition =
  "duration-260 ease-[ease-in-out] motion-reduce:transition-none";

const ThreadSenderHeader = ({
  isChecked,
  isSelectionRevealed,
  onToggleSelection,
  mailboxLabel,
  showAccount,
  thread,
}: {
  isChecked: boolean;
  isSelectionRevealed: boolean;
  onToggleSelection: () => void;
  mailboxLabel?: string;
  showAccount: boolean;
  thread: MailThreadSummary;
}) => {
  const sender = parseMailboxAddress(thread.from);

  return (
    <ItemHeader className="min-w-0 basis-auto justify-start gap-2">
      {/* Move just the sender by the width of the checkbox and its gap. */}
      <div
        className={cn(
          "flex min-w-0 items-center gap-2 transition-transform",
          selectionTransition,
          !isSelectionRevealed && "-translate-x-6"
        )}
      >
        <MailListCheck
          className={cn(
            "pointer-events-auto flex shrink-0 transition-opacity",
            selectionTransition,
            !isSelectionRevealed && "opacity-0"
          )}
          inert={!isSelectionRevealed}
        >
          <Checkbox
            aria-label={`Select ${getThreadControlName(thread, showAccount)}`}
            checked={isChecked}
            className="border-muted-foreground/80 after:-inset-x-2 data-checked:border-transparent"
            onCheckedChange={() => onToggleSelection()}
            onClick={(event) => {
              event.stopPropagation();

              // Pointer-down already paints the check for drag selection.
              // Keyboard clicks (detail 0) still toggle through the checkbox.
              if (event.detail > 0) {
                event.preventDefault();
              }
            }}
          />
        </MailListCheck>
        {thread.isUnread ? <UnreadDot /> : null}
        <ItemTitle
          className="block min-w-0 truncate text-[13px]/5"
          title={thread.from}
        >
          <bdi className={thread.isUnread ? "font-semibold" : undefined}>
            {sender.name ?? sender.email}
          </bdi>
          {sender.name === undefined ? null : (
            <bdi className="text-muted-foreground ml-1.5 text-xs font-normal">
              {sender.email}
            </bdi>
          )}
        </ItemTitle>
        {hasStarredLabel(thread.labels) && mailboxLabel !== "STARRED" ? (
          <StarIcon
            aria-hidden="true"
            className="text-mail-star size-3.5 shrink-0 fill-current"
          />
        ) : null}
        {hasSentLabel(thread.labels) && mailboxLabel !== "SENT" ? (
          <SendIcon
            aria-hidden="true"
            className="text-muted-foreground size-3 shrink-0"
          />
        ) : null}
      </div>
      {showAccount ? <AccountChip accountId={thread.accountId} /> : null}
      <MailDate
        className={cn(
          "text-xs",
          showAccount ? "ml-1" : "ml-auto",
          thread.isUnread
            ? "text-foreground font-medium"
            : "text-muted-foreground"
        )}
        timestamp={thread.latestAt}
        tooltip={false}
      />
    </ItemHeader>
  );
};

const ThreadSubject = ({
  mailboxLabel,
  thread,
}: Pick<MailThreadItemProps, "mailboxLabel" | "thread">) => (
  <div className="flex min-w-0 items-center gap-2">
    <ItemTitle
      className={cn(
        "block min-w-0 truncate text-sm/5",
        thread.isUnread ? "font-semibold" : "text-foreground/85 font-normal"
      )}
    >
      {thread.subject || "(No subject)"}
    </ItemTitle>
    {thread.messageCount > 1 ? (
      // The row's label already announces the count.
      <span
        aria-hidden="true"
        className="text-muted-foreground inline-flex shrink-0 items-center gap-1 text-xs tabular-nums"
      >
        <MessagesSquareIcon className="size-3" />
        {thread.messageCount}
      </span>
    ) : null}
    <MailLabelBadges
      accountId={thread.accountId}
      labels={thread.labels}
      omitLabel={mailboxLabel}
      size="compact"
    />
  </div>
);

const MailThreadItem = ({
  day,
  hasCheckedThreads,
  isChecked,
  isFirstOfDay = false,
  isSelected,
  mailboxLabel,
  onCopyOneTimeCode,
  onToggleSelection,
  openShortcut,
  showAccount = false,
  thread,
  top,
  ...rowActions
}: MailThreadItemProps) => {
  const shouldReduceMotion = useReducedMotionConfig();
  const isPresent = useIsPresent();
  const calendar = useCalendar();
  const [isHovered, setIsHovered] = useState(false);

  const isActive = isHovered || isSelected;
  const areQuickActionsRevealed = isActive && !hasCheckedThreads;

  const { bound: quickActions, width: quickActionsWidth } = bindQuickActions(
    rowActions,
    thread
  );

  return (
    <MailListRow
      className="border-border/60 absolute left-0 w-full border-b"
      inert={!isPresent}
      render={
        <m.div
          animate={shouldReduceMotion ? undefined : { opacity: 1 }}
          exit={shouldReduceMotion ? undefined : { opacity: 0 }}
          initial={shouldReduceMotion ? false : { opacity: 0 }}
          layout={shouldReduceMotion ? false : "position"}
          layoutId={
            shouldReduceMotion
              ? undefined
              : `mail-thread:${thread.accountId}:${thread.threadId}`
          }
          transition={{
            layout: easeInOut(0.24),
            opacity: easeInOut(0.16),
          }}
        />
      }
      data-day={day}
      style={{ top }}
      value={getThreadSelectionKey(thread)}
    >
      {day !== undefined && isFirstOfDay ? <DayHeading day={day} /> : null}
      <m.div
        className="relative"
        initial={false}
        onHoverEnd={() => {
          setIsHovered(false);
        }}
        onHoverStart={() => {
          setIsHovered(true);
        }}
      >
        <MailRowCell
          actionsWidth={areQuickActionsRevealed ? quickActionsWidth : 0}
          isChecked={isChecked}
          isHovered={isHovered}
          isSelected={isSelected}
          leadingAction={
            thread.hasOneTimeCode ? (
              <CopyCodeButton
                onCopyOneTimeCode={onCopyOneTimeCode}
                showAccount={showAccount}
                thread={thread}
              />
            ) : undefined
          }
          openLabel={getThreadRowLabel(thread, calendar, showAccount)}
          openShortcut={openShortcut}
        >
          <ThreadSenderHeader
            isChecked={isChecked}
            isSelectionRevealed={isActive || isChecked}
            onToggleSelection={() => onToggleSelection(thread)}
            mailboxLabel={mailboxLabel}
            showAccount={showAccount}
            thread={thread}
          />
          <ThreadSubject mailboxLabel={mailboxLabel} thread={thread} />
          <ItemDescription className="line-clamp-1 text-[13px]/5">
            {thread.snippet}
          </ItemDescription>
          <MailRowAttachments
            accountId={thread.accountId}
            attachments={thread.attachments}
          />
        </MailRowCell>
        <MailThreadQuickActions
          hotkeysEnabled={isSelected && !hasCheckedThreads}
          isRevealed={areQuickActionsRevealed}
          isStarred={hasStarredLabel(thread.labels)}
          isUnread={thread.isUnread}
          name={getThreadControlName(thread, showAccount)}
          subject={thread.subject}
          {...quickActions}
        />
      </m.div>
    </MailListRow>
  );
};

// The list renders outside React Compiler (see thread-list.tsx), so rows are
// memoized explicitly to skip renders when only the scroll range changed.
export default memo(MailThreadItem);

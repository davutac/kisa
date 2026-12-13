import {
  AlertTriangleIcon,
  ArchiveRestoreIcon,
  LoaderCircleIcon,
  Trash2Icon,
} from "lucide-react";
import { m, useIsPresent, useReducedMotionConfig } from "motion/react";
import { useState } from "react";

import AccountChip from "@/components/accounts/account-chip";
import { MailRowAttachments } from "@/components/mail/attachment-list";
import MailDate from "@/components/mail/mail-date";
import {
  MAIL_ACTION_COLUMN_WIDTH,
  mailActionClassName,
  MailRowActions,
  MailRowCell,
} from "@/components/mail/mail-row";
import { Button } from "@/components/ui/button";
import {
  ItemActions,
  ItemDescription,
  ItemHeader,
  ItemTitle,
} from "@/components/ui/item";
import { useCalendar } from "@/hooks/use-calendar";
import type { Calendar } from "@/hooks/use-calendar";
import { useHotkey } from "@/hotkeys";
import { quietDestructiveClassName } from "@/lib/action-hierarchy";
import { easeInOut } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { formatExactMailDate, formatMailDate } from "@/mail/mail-date";
import { MailListRow } from "@/primitives/mail-list";
import {
  getScheduledMailAttentionCopy,
  getScheduledMailKey,
  getScheduledRecipientSummary,
} from "@/scheduled/scheduled-mail-view";
import type { ScheduledMailSummary } from "@/shared/ipc/scheduled-mail";

const getDeliveryNotice = (
  item: ScheduledMailSummary,
  calendar: Calendar
): string | null => {
  if (item.deliveryState === "attention") {
    return getScheduledMailAttentionCopy(item.attentionReason);
  }

  if (item.deliveryState === "retrying") {
    return item.nextAttemptAt === undefined
      ? "Retrying delivery"
      : `Retrying · next attempt: ${formatMailDate(item.nextAttemptAt, calendar, "detailed")}`;
  }

  return item.deliveryState === "sending" ? "Sending…" : null;
};

const StatusIcon = ({ item }: { readonly item: ScheduledMailSummary }) => {
  if (item.deliveryState === "attention") {
    return (
      <AlertTriangleIcon
        aria-hidden="true"
        className="text-destructive size-3.5"
      />
    );
  }

  if (item.deliveryState === "sending" || item.deliveryState === "retrying") {
    return (
      <LoaderCircleIcon
        aria-hidden="true"
        className="size-3.5 animate-spin motion-reduce:animate-none"
      />
    );
  }

  return null;
};

const ScheduledMailQuickAction = ({
  disabled,
  isRevealed,
  onCancel,
  onDiscard,
  showShortcuts,
  subject,
}: {
  readonly disabled: boolean;
  readonly isRevealed: boolean;
  readonly onCancel: () => void;
  readonly onDiscard: () => void;
  readonly showShortcuts: boolean;
  readonly subject: string;
}) => {
  const cancelDisplay = useHotkey("scheduled.cancel");
  const discardDisplay = useHotkey("scheduled.discard");

  return (
    <MailRowActions isRevealed={isRevealed}>
      <Button
        aria-keyshortcuts={showShortcuts ? cancelDisplay.aria : undefined}
        aria-label={`Cancel schedule for ${subject} and move it to Stash`}
        className={mailActionClassName}
        disabled={disabled}
        onClick={onCancel}
        size="icon"
        title={showShortcuts ? cancelDisplay.title() : cancelDisplay.label}
        type="button"
        variant="ghost"
      >
        <ArchiveRestoreIcon />
      </Button>
      <Button
        aria-keyshortcuts={showShortcuts ? discardDisplay.aria : undefined}
        aria-label={`Discard scheduled email: ${subject}`}
        className={cn(mailActionClassName, quietDestructiveClassName)}
        disabled={disabled}
        onClick={onDiscard}
        size="icon"
        title={showShortcuts ? discardDisplay.title() : discardDisplay.label}
        type="button"
        variant="ghost"
      >
        <Trash2Icon />
      </Button>
    </MailRowActions>
  );
};

interface ScheduledMailRowProps {
  readonly item: ScheduledMailSummary;
  readonly onCancel: (item: ScheduledMailSummary) => void;
  readonly onDiscard: (item: ScheduledMailSummary) => void;
  readonly onOpen: (item: ScheduledMailSummary) => void;
  readonly quickActionResetRevision: number;
  readonly selected: boolean;
  readonly top: number;
}

const ScheduledMailRow = ({
  item,
  onCancel,
  onDiscard,
  onOpen,
  quickActionResetRevision,
  selected,
  top,
}: ScheduledMailRowProps) => {
  const shouldReduceMotion = useReducedMotionConfig();
  const isPresent = useIsPresent();

  const [hoveredAtRevision, setHoveredAtRevision] = useState<number | null>(
    null
  );

  const isHovered = hoveredAtRevision === quickActionResetRevision;
  // The visible date, its tooltip, and the spoken summary all read the same
  // calendar, so a time-zone change while Scheduled is open moves them
  // together.
  const calendar = useCalendar();
  const scheduledLabel = formatExactMailDate(item.scheduledAt, calendar);
  const timeZoneLabel = calendar.timeZone ?? "local time";
  const recipientLabel = getScheduledRecipientSummary(item.recipients);
  const subject = item.subject.trim() || "No subject";
  const deliveryNotice = getDeliveryNotice(item, calendar);

  const deliverySummary =
    deliveryNotice === null
      ? `Scheduled for ${scheduledLabel}`
      : `${deliveryNotice}, scheduled for ${scheduledLabel}`;

  const canOpen = item.deliveryState !== "sending";
  const areQuickActionsRevealed = selected || isHovered;
  const showShortcuts = selected && canOpen && isPresent;
  const open = useHotkey(showShortcuts ? "scheduled.open" : undefined);

  return (
    // A row fading out after main canceled or discarded it is inert, so a
    // second press can't ask again.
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
              : `scheduled-mail:${getScheduledMailKey(item)}`
          }
          transition={{
            layout: easeInOut(0.24),
            opacity: easeInOut(0.16),
          }}
        />
      }
      style={{ top }}
      value={getScheduledMailKey(item)}
    >
      <m.div
        className="relative"
        initial={false}
        onHoverEnd={() => {
          setHoveredAtRevision(null);
        }}
        onHoverStart={() => {
          setHoveredAtRevision(quickActionResetRevision);
        }}
      >
        <MailRowCell
          actionsWidth={areQuickActionsRevealed ? MAIL_ACTION_COLUMN_WIDTH : 0}
          className={
            item.deliveryState === "attention"
              ? "bg-[color-mix(in_oklch,var(--card)_95%,var(--destructive))]"
              : undefined
          }
          disabled={!canOpen}
          isHovered={isHovered}
          isSelected={selected}
          openLabel={`Edit scheduled email: ${subject}, from ${item.accountId}, to ${recipientLabel}, ${deliverySummary}`}
          openShortcut={open.aria}
        >
          <ItemHeader className="min-w-0 basis-auto justify-start gap-2">
            <ItemTitle
              className="min-w-0 gap-1.5 overflow-hidden text-[13px]/5"
              title={`To ${recipientLabel}`}
            >
              <span className="text-muted-foreground shrink-0 font-normal">
                To
              </span>
              <bdi className="min-w-0 truncate">{recipientLabel}</bdi>
            </ItemTitle>
            <AccountChip accountId={item.accountId} />
            <ItemActions
              className="pointer-events-auto ml-1 shrink-0"
              onClick={() => {
                if (canOpen) {
                  onOpen(item);
                }
              }}
            >
              <MailDate
                className="text-muted-foreground text-xs"
                exactDateLabel={`${scheduledLabel} (${timeZoneLabel})`}
                timestamp={item.scheduledAt}
                variant="detailed"
              />
            </ItemActions>
          </ItemHeader>
          <ItemTitle className="text-foreground/85 block max-w-full min-w-0 truncate text-sm/5 font-normal">
            {subject}
          </ItemTitle>
          {item.preview.length === 0 ? null : (
            <ItemDescription className="line-clamp-1 text-[13px]/5">
              {item.preview}
            </ItemDescription>
          )}
          <MailRowAttachments attachments={item.attachments} />
          {deliveryNotice === null ? null : (
            <div
              className={cn(
                "text-muted-foreground flex items-center gap-1.5 pt-1 text-xs",
                item.deliveryState === "attention" && "text-destructive"
              )}
            >
              <StatusIcon item={item} />
              {deliveryNotice}
            </div>
          )}
        </MailRowCell>
        <ScheduledMailQuickAction
          disabled={!canOpen}
          isRevealed={areQuickActionsRevealed}
          onCancel={() => onCancel(item)}
          onDiscard={() => onDiscard(item)}
          showShortcuts={showShortcuts}
          subject={subject}
        />
      </m.div>
    </MailListRow>
  );
};

export default ScheduledMailRow;

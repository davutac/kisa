import {
  ArchiveIcon,
  InboxIcon,
  MailIcon,
  MailOpenIcon,
  StarIcon,
  Trash2Icon,
} from "lucide-react";

import {
  MAIL_ACTION_COLUMN_WIDTH,
  mailActionClassName,
  MailRowActions,
} from "@/components/mail/mail-row";
import { Button } from "@/components/ui/button";
import { Toggle } from "@/components/ui/toggle";
import { useHotkey } from "@/hotkeys";
import type { HotkeyCommandId } from "@/hotkeys";
import { quietDestructiveClassName } from "@/lib/action-hierarchy";
import { cn } from "@/lib/utils";

interface QuickActionPresence {
  readonly hasArchive: boolean;
  readonly hasDestructive: boolean;
  /** Read is always there; Not spam in Spam, or Star elsewhere, joins it. */
  readonly hasSecondary: boolean;
}

/**
 * The actions stand in two columns of two: Read with Star (or Not spam),
 * then Archive with Trash. Two actions share one column, and an action alone
 * in its column fills it.
 */
const getQuickActionColumns = ({
  hasArchive,
  hasDestructive,
  hasSecondary,
}: QuickActionPresence) => {
  const first = hasSecondary ? 2 : 1;
  const second = Number(hasArchive) + Number(hasDestructive);

  return second === 0 || first + second <= 2
    ? { count: 1, first: first + second, second: 0 }
    : { count: 2, first, second };
};

export const getMailThreadQuickActionsWidth = (
  presence: QuickActionPresence
): number => MAIL_ACTION_COLUMN_WIDTH * getQuickActionColumns(presence).count;

/** The keys a revealed row's action answers to, only while the row has focus. */
const useQuickActionHint = (
  enabled: boolean,
  command: HotkeyCommandId,
  label: string,
  alternate?: HotkeyCommandId
) => {
  const display = useHotkey(
    enabled ? command : undefined,
    enabled ? alternate : undefined
  );

  return { "aria-keyshortcuts": display.aria, title: display.title(label) };
};

const getColumnClassNames = (
  columns: ReturnType<typeof getQuickActionColumns>
) => {
  const isTwoColumns = columns.count === 2;

  return {
    first: cn(
      mailActionClassName,
      isTwoColumns && columns.first === 1 && "row-span-2"
    ),
    singleRow: Math.max(columns.first, columns.second) === 1,
    second: cn(
      mailActionClassName,
      isTwoColumns && columns.second === 1 && "row-span-2"
    ),
  };
};

/** Trash, or Delete forever in Spam and Trash, named for its row. */
const getDestructiveCopy = (
  isDeleteForever: boolean,
  name: string,
  subject: string
) => {
  const trimmedSubject = subject.trim();

  const conversation =
    trimmedSubject === "" ? "this conversation" : `“${trimmedSubject}”`;

  return isDeleteForever
    ? {
        // Delete forever asks through useConfirm, whose confirming button is
        // marked instead.
        confirmation: undefined,
        label: "Delete forever",
        name: `Permanently delete ${name}`,
      }
    : {
        confirmation: `Moves ${conversation} to Trash`,
        label: "Move to trash",
        name: `Trash ${name}`,
      };
};

/** Read's partner in the first column: Not spam in Spam, Star elsewhere. */
const QuickActionSecondary = ({
  className,
  hotkeysEnabled,
  isStarred,
  name,
  onNotSpam,
  onToggleStar,
}: {
  readonly className: string;
  readonly hotkeysEnabled: boolean;
  readonly isStarred: boolean;
  readonly name: string;
  readonly onNotSpam?: () => void;
  readonly onToggleStar?: () => void;
}) => {
  const star = useQuickActionHint(
    hotkeysEnabled,
    "mailbox.toggleThreadStar",
    isStarred ? "Remove star" : "Star"
  );

  const notSpam = useQuickActionHint(
    hotkeysEnabled,
    "mailbox.notSpam",
    "Not spam"
  );

  if (onNotSpam !== undefined) {
    return (
      <Button
        {...notSpam}
        aria-label={`Mark ${name} as not spam`}
        className={`${className} hover:text-foreground`}
        onClick={onNotSpam}
        size="icon"
        variant="ghost"
      >
        <InboxIcon />
      </Button>
    );
  }

  if (onToggleStar === undefined) {
    return null;
  }

  return (
    <Toggle
      {...star}
      aria-label={`Star ${name}`}
      className={`${className} hover:text-foreground`}
      onPressedChange={onToggleStar}
      pressed={isStarred}
      pressedVariant="ghost"
    >
      <StarIcon className="group-data-pressed/button:text-mail-star group-data-pressed/button:fill-current" />
    </Toggle>
  );
};

interface MailThreadQuickActionsProps {
  hotkeysEnabled: boolean;
  isRevealed: boolean;
  isStarred?: boolean;
  isUnread: boolean;
  name: string;
  subject: string;
  onArchive?: () => void;
  onDeleteForever?: () => void;
  onNotSpam?: () => void;
  onToggleRead?: () => void;
  onToggleStar?: () => void;
  onTrash?: () => void;
}

const MailThreadQuickActions = ({
  hotkeysEnabled,
  isRevealed,
  isStarred = false,
  isUnread,
  name,
  onArchive,
  onDeleteForever,
  onNotSpam,
  onToggleRead,
  onToggleStar,
  onTrash,
  subject,
}: MailThreadQuickActionsProps) => {
  const destructiveAction = onDeleteForever ?? onTrash;

  const destructive = getDestructiveCopy(
    onDeleteForever !== undefined,
    name,
    subject
  );

  const read = useQuickActionHint(
    hotkeysEnabled,
    "mailbox.toggleThreadRead",
    isUnread ? "Mark as read" : "Mark as unread",
    isUnread ? "mailbox.markRead" : "mailbox.markUnread"
  );

  const archive = useQuickActionHint(
    hotkeysEnabled,
    "mailbox.archiveThread",
    "Archive"
  );

  const trash = useQuickActionHint(
    hotkeysEnabled,
    "mailbox.trashThread",
    destructive.label
  );

  const columnClassNames = getColumnClassNames(
    getQuickActionColumns({
      hasArchive: onArchive !== undefined,
      hasDestructive: destructiveAction !== undefined,
      hasSecondary: (onNotSpam ?? onToggleStar) !== undefined,
    })
  );

  return (
    <MailRowActions
      isRevealed={isRevealed}
      singleRow={columnClassNames.singleRow}
    >
      <Button
        {...read}
        aria-label={`Mark ${name} as ${isUnread ? "read" : "unread"}`}
        className={`${columnClassNames.first} hover:text-foreground`}
        onClick={onToggleRead}
        size="icon"
        variant="ghost"
      >
        {isUnread ? <MailOpenIcon /> : <MailIcon />}
      </Button>
      <QuickActionSecondary
        className={columnClassNames.first}
        hotkeysEnabled={hotkeysEnabled}
        isStarred={isStarred}
        name={name}
        onNotSpam={onNotSpam}
        onToggleStar={onToggleStar}
      />
      {onArchive === undefined ? null : (
        <Button
          {...archive}
          aria-label={`Archive ${name}`}
          className={`${columnClassNames.second} hover:text-foreground`}
          onClick={onArchive}
          size="icon"
          variant="ghost"
        >
          <ArchiveIcon />
        </Button>
      )}
      {destructiveAction === undefined ? null : (
        <Button
          {...trash}
          aria-label={destructive.name}
          className={cn(columnClassNames.second, quietDestructiveClassName)}
          data-agent-confirm={destructive.confirmation}
          onClick={destructiveAction}
          size="icon"
          variant="ghost"
        >
          <Trash2Icon />
        </Button>
      )}
    </MailRowActions>
  );
};

export default MailThreadQuickActions;

import { ForwardIcon, ReplyAllIcon, ReplyIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { HotkeyHint, useHotkey } from "@/hotkeys";
import type { MailMessageAction } from "@/mail/reply-recipients";

export type { MailMessageAction } from "@/mail/reply-recipients";

const MESSAGE_ACTIONS = [
  {
    action: "reply",
    command: "thread.replyToMessage",
    icon: ReplyIcon,
  },
  {
    action: "reply-all",
    command: "thread.replyAllToMessage",
    icon: ReplyAllIcon,
  },
  {
    action: "forward",
    command: "thread.forwardMessage",
    icon: ForwardIcon,
  },
] as const;

interface MailMessageActionsProps {
  disabled?: boolean;
  onAction: (action: MailMessageAction) => void;
  showReplyAll: boolean;
  targetLabel: string;
}

const MessageActionButton = ({
  action,
  command,
  disabled,
  icon: ActionIcon,
  onAction,
}: (typeof MESSAGE_ACTIONS)[number] &
  Pick<MailMessageActionsProps, "disabled" | "onAction">) => {
  const display = useHotkey(command);

  return (
    <Button
      aria-keyshortcuts={display.aria}
      className="border-border rounded-full"
      disabled={disabled}
      onClick={() => onAction(action)}
      size="lg"
      title={display.title()}
      type="button"
      variant="secondary"
    >
      <ActionIcon data-icon="inline-start" />
      {display.label}
      <HotkeyHint className="ml-2" command={command} />
    </Button>
  );
};

const MailMessageActions = ({
  disabled = false,
  onAction,
  showReplyAll,
  targetLabel,
}: MailMessageActionsProps) => (
  <fieldset
    aria-label={`Actions for ${targetLabel}`}
    className="mt-3 flex min-w-0 flex-wrap items-center gap-2"
  >
    {MESSAGE_ACTIONS.map((item) =>
      item.action === "reply-all" && !showReplyAll ? null : (
        <MessageActionButton
          {...item}
          disabled={disabled}
          key={item.action}
          onAction={onAction}
        />
      )
    )}
  </fieldset>
);

export default MailMessageActions;

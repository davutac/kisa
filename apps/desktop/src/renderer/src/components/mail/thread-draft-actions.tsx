import { ForwardIcon, ReplyAllIcon, ReplyIcon } from "lucide-react";

import DiscardReplyButton from "@/components/mail/discard-reply-button";
import { Button } from "@/components/ui/button";
import { useHotkey, HotkeyHint } from "@/hotkeys";
import type { MailMessageAction } from "@/mail/reply-recipients";

const ACTION_COPY = {
  forward: {
    command: "thread.forwardMessage",
    icon: ForwardIcon,
    label: "Continue forwarding",
  },
  reply: {
    command: "thread.replyToMessage",
    icon: ReplyIcon,
    label: "Continue reply",
  },
  "reply-all": {
    command: "thread.replyAllToMessage",
    icon: ReplyAllIcon,
    label: "Continue reply all",
  },
} as const;

const MailThreadDraftActions = ({
  action,
  disabled,
  onContinue,
  onDiscard,
  targetAvailable = true,
}: {
  action: MailMessageAction;
  disabled: boolean;
  onContinue: () => void;
  onDiscard: () => void;
  targetAvailable?: boolean;
}) => {
  const { command, icon: ActionIcon, label } = ACTION_COPY[action];
  const display = useHotkey(command);

  return (
    <section
      aria-label="Saved draft"
      className="bg-card mt-3 flex items-center justify-between gap-2 rounded-xl border p-2"
    >
      <DiscardReplyButton
        command="thread.discardDraft"
        disabled={disabled}
        onDiscard={onDiscard}
      />
      {targetAvailable ? (
        <Button
          aria-keyshortcuts={display.aria}
          className="rounded-full"
          disabled={disabled}
          onClick={onContinue}
          size="lg"
          title={display.title()}
          type="button"
          variant="secondary"
        >
          <ActionIcon data-icon="inline-start" />
          {label}
          <HotkeyHint className="ml-2" command={command} />
        </Button>
      ) : (
        <p className="bg-card text-muted-foreground flex min-h-12 min-w-0 flex-1 items-center px-4 text-sm">
          The original message for this draft is unavailable.
        </p>
      )}
    </section>
  );
};

export default MailThreadDraftActions;

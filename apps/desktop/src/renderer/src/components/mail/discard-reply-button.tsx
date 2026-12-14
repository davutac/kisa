import { Trash2Icon } from "lucide-react";

import { useConfirm } from "@/components/confirm-dialog";
import { Button } from "@/components/ui/button";
import { useAppCommand, useHotkey } from "@/hotkeys";
import { quietDestructiveClassName } from "@/lib/action-hierarchy";
import { cn } from "@/lib/utils";

const DiscardReplyButton = ({
  command,
  disabled,
  onDiscard,
}: {
  readonly command: "thread.discardDraft" | "threadComposer.discard";
  readonly disabled: boolean;
  readonly onDiscard: () => void;
}) => {
  const confirm = useConfirm();
  const shortcut = useHotkey(command);

  const requestDiscard = async () => {
    const confirmed = await confirm({
      cancelLabel: "Keep draft",
      confirmLabel: "Discard",
      confirmVariant: "destructive",
      description: "This draft will be permanently deleted.",
      title: "Discard this draft?",
    });

    if (confirmed) {
      onDiscard();
    }
  };

  useAppCommand(command, requestDiscard, { enabled: !disabled });

  return (
    <Button
      aria-keyshortcuts={shortcut.aria}
      aria-label="Discard draft"
      className={cn("text-muted-foreground", quietDestructiveClassName)}
      data-agent-confirm="Deletes this draft and what it says"
      disabled={disabled}
      onClick={requestDiscard}
      size="icon-lg"
      title={shortcut.title()}
      type="button"
      variant="ghost"
    >
      <Trash2Icon />
    </Button>
  );
};

export default DiscardReplyButton;

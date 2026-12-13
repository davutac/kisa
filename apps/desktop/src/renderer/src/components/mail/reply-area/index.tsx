import {
  ChevronDownIcon,
  LoaderCircleIcon,
  MessageSquarePlusIcon,
  SendIcon,
  SparklesIcon,
} from "lucide-react";
import { useCallback, useRef, useState } from "react";
import type { Ref } from "react";

import DiscardReplyButton from "@/components/mail/discard-reply-button";
import EmailRecipientFields, {
  useRecipientValidation,
} from "@/components/mail/email-recipient-fields";
import MailForwardedMessage from "@/components/mail/forwarded-message";
import MailComposer from "@/components/mail/mail-composer";
import MailDate from "@/components/mail/mail-date";
import MailMessageAttachments from "@/components/mail/message-attachments";
import type { ComposerFocusHandle } from "@/components/mail/use-composer-focus";
import { Button } from "@/components/ui/button";
import {
  useHotkey,
  HotkeyHint,
  useAppCommand,
  useHotkeyLayer,
} from "@/hotkeys";
import {
  primaryFooterActionClassName,
  primaryFooterHintClassName,
} from "@/lib/action-hierarchy";
import { cn } from "@/lib/utils";
import { parseMailboxAddress } from "@/mail/address";
import type { MailMessageAction } from "@/mail/reply-recipients";
import type { ThreadMessage, MailDraftInput } from "@/shared/ipc/mail";

import CreateReplyForm from "./create-reply-form";
import { useReplyWorkspace } from "./use-reply-workspace";

interface MailReplyAreaProps {
  accountId: string;
  action: MailMessageAction;
  draft: MailDraftInput;
  message: ThreadMessage;
  onCancel: () => void;
  onClose: (draft: MailDraftInput) => void;
  onSent: () => void;
  onComposerReady?: (handle: ComposerFocusHandle | null) => void;
  sectionRef?: Ref<HTMLElement>;
  suggestedAddresses: readonly string[];
  threadId: string;
}

const MailReplyArea = ({
  accountId,
  action,
  draft,
  message,
  onCancel,
  onClose,
  onComposerReady,
  onSent,
  sectionRef,
  suggestedAddresses,
  threadId,
}: MailReplyAreaProps) => {
  const composerHandleRef = useRef<ComposerFocusHandle | null>(null);
  const replyInstructionsRef = useRef<HTMLTextAreaElement>(null);
  const [isReplyPopoverOpen, setIsReplyPopoverOpen] = useState(false);

  const replaceComposerContent = useCallback((content: string): boolean => {
    const replaceContent = composerHandleRef.current?.replaceContent;

    if (replaceContent === undefined) {
      return false;
    }

    replaceContent(content);

    return true;
  }, []);

  const workspace = useReplyWorkspace({
    accountId,
    action,
    draft,
    message,
    onCancel,
    onSent,
    replaceComposerContent,
    threadId,
  });

  const { hasInvalidRecipient, registerInvalidRecipient } =
    useRecipientValidation();

  const close = useHotkey("threadComposer.close");
  const send = useHotkey("threadComposer.send");
  const isForward = action === "forward";
  const handleDiscard = workspace.discard;
  const handleDismissCleanVersion = workspace.dismissCleanVersion;
  const handleComposerChange = workspace.setComposer;
  const handleCreateReply = workspace.createReply;
  const handleRecipientsChange = workspace.setRecipients;
  const handleSend = workspace.send;

  const canSend =
    workspace.canSend && !isReplyPopoverOpen && !hasInvalidRecipient;

  const handleSelectCleanVersion = workspace.selectCleanVersion;

  const handleComposerReady = useCallback(
    (handle: ComposerFocusHandle | null): void => {
      composerHandleRef.current = handle;
      onComposerReady?.(handle);
    },
    [onComposerReady]
  );

  const handleClose = (): void => {
    if (isReplyPopoverOpen) {
      setIsReplyPopoverOpen(false);

      return;
    }

    onClose(workspace.currentDraft);
  };

  const sender = parseMailboxAddress(message.from);
  const targetLabel = sender.name ?? sender.email;
  const { bcc, cc, to } = workspace.recipients;
  const addresses = [...to, ...cc, ...bcc].join(", ");
  const sendConfirmation = `${isForward ? "Forwards this message" : "Sends this reply"}${addresses === "" ? "" : ` to ${addresses}`}`;

  useHotkeyLayer("thread-composer", true);
  useAppCommand("threadComposer.close", handleClose, {
    enabled: !workspace.isBusy,
  });
  useAppCommand("threadComposer.clean", workspace.clean, {
    enabled: workspace.canClean,
  });
  useAppCommand(
    "threadComposer.createReply",
    () => setIsReplyPopoverOpen(true),
    {
      enabled: workspace.canCreateReply,
    }
  );
  useAppCommand("threadComposer.send", handleSend, {
    enabled: canSend,
  });

  return (
    <section
      aria-label={isForward ? "Forward message" : "Reply"}
      className="bg-card mt-3 scroll-mt-20 overflow-hidden rounded-xl border"
      ref={sectionRef}
    >
      <div className="bg-card text-muted-foreground flex min-h-10 min-w-0 items-center gap-1.5 border-b px-4 py-2 text-xs">
        <span className="truncate">
          {isForward ? "Forwarding message from" : "Replying to"} {targetLabel}
        </span>
        <span aria-hidden="true">·</span>
        <MailDate timestamp={message.sentAt} variant="detailed" />
        <Button
          aria-keyshortcuts={close.aria}
          aria-label={close.label}
          className="ms-auto -me-2"
          disabled={workspace.isBusy}
          onClick={handleClose}
          size="icon-sm"
          title={close.title("Close and keep draft")}
          type="button"
          variant="ghost"
        >
          <ChevronDownIcon />
        </Button>
      </div>
      <EmailRecipientFields
        accountId={accountId}
        disabled={workspace.isInputDisabled}
        onChange={handleRecipientsChange}
        registerInvalidRecipient={registerInvalidRecipient}
        sendCommand="threadComposer.send"
        suggestedAddresses={suggestedAddresses}
        value={workspace.recipients}
      />
      <MailComposer
        aiActionGroupLabel="AI reply actions"
        aiActions={[
          ...(isForward
            ? []
            : [
                {
                  command: "threadComposer.createReply" as const,
                  disabled: !workspace.canCreateReply,
                  icon: MessageSquarePlusIcon,
                  isWorking: workspace.isCreatingReply,
                  label: "Create reply",
                  modelLabel: workspace.aiModelLabel,
                  popover: {
                    content: (
                      <CreateReplyForm
                        onClose={() => setIsReplyPopoverOpen(false)}
                        onCreate={handleCreateReply}
                        textareaRef={replyInstructionsRef}
                      />
                    ),
                    handleOpenChange: setIsReplyPopoverOpen,
                    initialFocus: replyInstructionsRef,
                    open: isReplyPopoverOpen,
                  },
                  workingLabel: "Creating…",
                },
              ]),
          {
            command: "threadComposer.clean",
            disabled: !workspace.canClean,
            icon: SparklesIcon,
            isWorking: false,
            label: "Clean",
            modelLabel: workspace.aiModelLabel,
            onClick: () => {
              void workspace.clean();
            },
            workingLabel: "Cleaning…",
          },
        ]}
        ariaLabel="Message"
        attachments={{
          command: "threadComposer.attach",
          controller: workspace.outgoingAttachments,
        }}
        className="border-border divide-border min-h-48 border-t-0"
        sendCommand="threadComposer.send"
        contentKey={draft.id}
        defaultValue={draft.body.html}
        disabled={workspace.isInputDisabled}
        focusCommand="threadComposer.focusMessage"
        focusHandleRef={handleComposerReady}
        focusAtStart={workspace.composer.isEmpty}
        groupAiActions
        onChange={handleComposerChange}
        placeholder={isForward ? "Add a message" : "Write a reply"}
        signature={{
          canRestore: workspace.canRestoreSignature,
          onRemove: workspace.removeSignature,
          onRestore: workspace.restoreSignature,
          value: workspace.signature,
        }}
        history={{
          onDismiss: handleDismissCleanVersion,
          onSelect: handleSelectCleanVersion,
          selectedVersionId: workspace.selectedCleanVersionId,
          versions: workspace.cleanHistory,
        }}
      />
      {isForward ? (
        <>
          <MailForwardedMessage message={message} />
          <MailMessageAttachments
            accountId={accountId}
            attachments={message.attachments}
          />
        </>
      ) : null}
      <div className="flex shrink-0 items-center justify-between gap-2 p-2">
        <DiscardReplyButton
          command="threadComposer.discard"
          disabled={workspace.isBusy}
          onDiscard={handleDiscard}
        />
        <Button
          aria-keyshortcuts={send.aria}
          className={cn("rounded-full", primaryFooterActionClassName)}
          data-agent-confirm={sendConfirmation}
          disabled={!canSend}
          onClick={handleSend}
          size="lg"
          type="button"
          variant="default"
        >
          {workspace.isSending ? (
            <LoaderCircleIcon
              className="animate-spin"
              data-icon="inline-start"
            />
          ) : (
            <SendIcon data-icon="inline-start" />
          )}
          {workspace.isSending ? "Sending…" : "Send"}
          <HotkeyHint
            className={cn("ml-2", primaryFooterHintClassName)}
            command="threadComposer.send"
          />
        </Button>
      </div>
    </section>
  );
};

export default MailReplyArea;

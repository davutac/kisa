import { useMemo, useState } from "react";

import MailAttachmentPill, {
  MailAttachmentSummaryPill,
} from "@/components/mail/attachment-pill";
import type { MailAttachmentPresentation } from "@/components/mail/attachment-pill";
import { Badge } from "@/components/ui/badge";
import { toast } from "@/components/ui/toast";
import { runWithCleanup } from "@/lib/run-with-cleanup";
import { getMailApi } from "@/platform/desktop";
import { getAttachmentPreviewKind } from "@/shared/attachments";
import type { MailAttachmentSummary } from "@/shared/ipc/mail";

interface MailAttachmentListProps {
  accountId: string;
  attachments: readonly MailAttachmentSummary[];
}

type AttachmentAction = "download" | "preview";

const MailAttachmentList = ({
  accountId,
  attachments,
}: MailAttachmentListProps) => {
  const mailApi = useMemo(() => getMailApi(), []);
  const [activeAttachment, setActiveAttachment] = useState<string>();

  const open = async (
    attachment: MailAttachmentSummary,
    action: AttachmentAction
  ): Promise<void> => {
    if (mailApi === undefined || attachment.attachmentId === undefined) {
      return;
    }

    const key = `${attachment.messageId}:${attachment.attachmentId}`;

    const request = {
      accountId,
      attachmentId: attachment.attachmentId,
      messageId: attachment.messageId,
      partId: attachment.partId,
    };

    setActiveAttachment(key);

    await runWithCleanup(
      async () => {
        try {
          const reply =
            action === "download"
              ? await mailApi.saveAttachment(request)
              : await mailApi.openAttachmentPreview(request);

          if (!reply.ok) {
            toast.error(reply.error);
          }
        } catch {
          toast.error(
            action === "download"
              ? "Could not save attachment"
              : "Could not open attachment preview"
          );
        }
      },
      () => {
        setActiveAttachment(undefined);
      }
    );
  };

  return attachments.map((attachment, index) => {
    const key = `${attachment.messageId}:${attachment.attachmentId ?? attachment.filename}:${index}`;

    const action =
      getAttachmentPreviewKind(attachment.filename, attachment.mediaType) ===
      undefined
        ? "download"
        : "preview";

    return (
      <MailAttachmentPill
        action={action}
        attachment={attachment}
        disabled={
          mailApi === undefined ||
          attachment.attachmentId === undefined ||
          activeAttachment !== undefined
        }
        key={key}
        loading={
          activeAttachment ===
          `${attachment.messageId}:${attachment.attachmentId}`
        }
        onClick={() => open(attachment, action)}
      />
    );
  });
};

const VISIBLE_ATTACHMENT_COUNT = 3;

// Scheduled mail carries only names and media types. Only a mailbox row
// has the account and attachment identifiers needed to open an attachment.
type RowAttachmentsProps =
  | MailAttachmentListProps
  | {
      accountId?: undefined;
      attachments: readonly MailAttachmentPresentation[];
    };

export const MailRowAttachments = ({
  accountId,
  attachments,
}: RowAttachmentsProps) => {
  if (attachments.length === 0) {
    return null;
  }

  const hiddenCount = attachments.length - VISIBLE_ATTACHMENT_COUNT;

  return (
    <div
      aria-label="Attachments"
      className="flex min-w-0 items-center gap-1.5 pt-1 [&>button]:min-w-0 [&>button]:shrink"
    >
      {accountId === undefined ? (
        attachments
          .slice(0, VISIBLE_ATTACHMENT_COUNT)
          .map((attachment, index) => (
            <MailAttachmentSummaryPill
              attachment={attachment}
              key={`${attachment.filename}:${attachment.mediaType}:${index}`}
            />
          ))
      ) : (
        <MailAttachmentList
          accountId={accountId}
          attachments={attachments.slice(0, VISIBLE_ATTACHMENT_COUNT)}
        />
      )}
      {hiddenCount > 0 ? (
        <Badge variant="count">
          <span aria-hidden="true">+{hiddenCount}</span>
          <span className="sr-only">
            {hiddenCount} more{" "}
            {hiddenCount === 1 ? "attachment" : "attachments"}
          </span>
        </Badge>
      ) : null}
    </div>
  );
};

export default MailAttachmentList;

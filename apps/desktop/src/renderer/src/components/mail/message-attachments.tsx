import MailAttachmentList from "@/components/mail/attachment-list";
import type { MailAttachmentSummary } from "@/shared/ipc/mail";

interface MailMessageAttachmentsProps {
  accountId: string;
  attachments: readonly MailAttachmentSummary[];
}

const MailMessageAttachments = ({
  accountId,
  attachments,
}: MailMessageAttachmentsProps) => {
  if (attachments.length === 0) {
    return null;
  }

  return (
    <section
      aria-label="Attachments"
      className="bg-card flex flex-wrap gap-1.5 p-4"
    >
      <MailAttachmentList accountId={accountId} attachments={attachments} />
    </section>
  );
};

export default MailMessageAttachments;

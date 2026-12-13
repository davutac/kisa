import { DownloadIcon, EyeIcon, PaperclipIcon } from "lucide-react";

import { Button, buttonVariants } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { cn } from "@/lib/utils";
import { getAttachmentTypeLabel } from "@/shared/attachments";
import type { MailAttachmentSummary } from "@/shared/ipc/mail";

export interface MailAttachmentPresentation {
  readonly filename: string;
  readonly mediaType: string;
}

interface MailAttachmentPillProps {
  action: "download" | "preview";
  attachment: MailAttachmentSummary;
  disabled?: boolean;
  loading?: boolean;
  onClick: () => void;
}

export const attachmentPillClassName =
  "border-border bg-card text-foreground/80 h-6 max-w-64 gap-1.5 rounded-sm border px-2 text-xs font-medium [&>svg]:size-3! [&>svg]:shrink-0";

const MailAttachmentPillContent = ({
  attachment,
  icon,
}: {
  readonly attachment: MailAttachmentPresentation;
  readonly icon: React.ReactNode;
}) => {
  const typeLabel = getAttachmentTypeLabel(
    attachment.filename,
    attachment.mediaType
  );

  return (
    <>
      {icon}
      <span className="min-w-0 truncate">{attachment.filename}</span>
      <span
        aria-hidden="true"
        className="border-border text-muted-foreground shrink-0 border-l pl-1.5 text-[0.625rem] font-semibold tracking-wide"
      >
        {typeLabel}
      </span>
    </>
  );
};

export const MailAttachmentSummaryPill = ({
  attachment,
}: {
  readonly attachment: MailAttachmentPresentation;
}) => {
  const typeLabel = getAttachmentTypeLabel(
    attachment.filename,
    attachment.mediaType
  );

  const label = `${attachment.filename} (${typeLabel})`;

  // A name on a plain span is ignored, so the type is read out as text.
  return (
    <span
      className={cn(
        buttonVariants({ size: "sm", variant: "secondary" }),
        attachmentPillClassName,
        "pointer-events-none min-w-0 shrink"
      )}
      title={label}
    >
      <MailAttachmentPillContent
        attachment={attachment}
        icon={<PaperclipIcon aria-hidden="true" data-icon="inline-start" />}
      />
      <span className="sr-only"> ({typeLabel})</span>
    </span>
  );
};

const MailAttachmentPill = ({
  action,
  attachment,
  disabled,
  loading,
  onClick,
}: MailAttachmentPillProps) => {
  const typeLabel = getAttachmentTypeLabel(
    attachment.filename,
    attachment.mediaType
  );

  const label = `${action === "preview" ? "Preview" : "Download"} ${attachment.filename} (${typeLabel})`;
  const Icon = action === "preview" ? EyeIcon : DownloadIcon;

  return (
    <Button
      aria-label={label}
      className={`${attachmentPillClassName} hover:bg-muted pointer-events-auto`}
      disabled={disabled || loading}
      onClick={onClick}
      size="sm"
      title={label}
      type="button"
      variant="secondary"
    >
      <MailAttachmentPillContent
        attachment={attachment}
        icon={
          loading === true ? (
            <Spinner aria-hidden="true" data-icon="inline-start" />
          ) : (
            <Icon aria-hidden="true" data-icon="inline-start" />
          )
        }
      />
    </Button>
  );
};

export default MailAttachmentPill;

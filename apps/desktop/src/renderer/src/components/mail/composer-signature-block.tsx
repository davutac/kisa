import { PlusIcon, XIcon } from "lucide-react";

import SignaturePreviewFrame from "@/components/mail/signature-preview-frame";
import { useSignatureImagePreview } from "@/components/mail/use-signature-image-preview";
import { useTheme } from "@/components/shell/theme-provider";
import { Button } from "@/components/ui/button";
import { replaceSignatureImageSrc } from "@/shared/email-signature-render";
import type { MailDraftSignature } from "@/shared/ipc/mail";

export interface ComposerSignatureOptions {
  readonly canRestore: boolean;
  readonly onRemove: () => void;
  readonly onRestore: () => void;
  readonly value?: MailDraftSignature;
}

interface ComposerSignatureBlockProps extends ComposerSignatureOptions {
  readonly disabled?: boolean;
}

const ComposerSignatureBlock = ({
  canRestore,
  disabled = false,
  onRemove,
  onRestore,
  value,
}: ComposerSignatureBlockProps) => {
  const { resolvedTheme } = useTheme();

  const imagePreview = useSignatureImagePreview(
    value?.accountId,
    value?.imageAssetId,
    "rendered"
  );

  if (value === undefined) {
    if (!canRestore) {
      return null;
    }

    return (
      <div className="flex items-center px-4 py-1.5">
        <Button
          className="text-muted-foreground hover:text-foreground h-6 px-1.5 text-xs"
          disabled={disabled}
          onClick={onRestore}
          size="sm"
          type="button"
          variant="ghost"
        >
          <PlusIcon aria-hidden="true" className="size-3" />
          Add signature
        </Button>
      </div>
    );
  }

  const previewHtml = replaceSignatureImageSrc(
    value.html,
    value.imageContentId,
    imagePreview?.dataUrl ?? null
  );

  return (
    <section
      aria-label="Email signature"
      className="group/signature relative shrink-0 px-4 py-2.5"
    >
      <SignaturePreviewFrame
        html={previewHtml}
        surface={resolvedTheme}
        title="Draft email signature"
      />
      <Button
        aria-label="Remove signature from this email"
        className="text-muted-foreground hover:text-foreground absolute top-1.5 right-2 size-6 opacity-0 transition-opacity group-focus-within/signature:opacity-100 group-hover/signature:opacity-100 focus-visible:opacity-100"
        disabled={disabled}
        onClick={onRemove}
        size="icon"
        title="Remove signature from this email"
        type="button"
        variant="ghost"
      >
        <XIcon aria-hidden="true" className="size-3.5" />
      </Button>
    </section>
  );
};

export default ComposerSignatureBlock;

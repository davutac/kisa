import { ImagePlusIcon, LoaderCircleIcon, Trash2Icon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Field, FieldLabel } from "@/components/ui/field";
import { FileInput, FileInputTrigger } from "@/components/ui/file-input";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import {
  MAX_SIGNATURE_URL_LENGTH,
  normalizeSignatureUrl,
} from "@/shared/email-signature";
import type {
  SignatureImageFrame,
  SignatureImageSize,
} from "@/shared/email-signature";

import {
  SegmentedToggleGroup,
  signatureFieldLabelClassName,
} from "./signature-controls";
import type { SegmentOption } from "./signature-controls";

const NO_FILES: File[] = [];

const ACCEPTED_IMAGE_TYPES = [
  "image/png",
  "image/jpeg",
  "image/webp",
  "image/gif",
  "image/svg+xml",
];

const FRAME_OPTIONS: readonly SegmentOption<SignatureImageFrame>[] = [
  { label: "Circle", value: "circle" },
  { label: "Rounded", value: "rounded" },
  { label: "Logo", value: "logo" },
];

const SIZE_OPTIONS: readonly SegmentOption<SignatureImageSize>[] = [
  { ariaLabel: "Small image", label: "S", value: "sm" },
  { ariaLabel: "Medium image", label: "M", value: "md" },
  { ariaLabel: "Large image", label: "L", value: "lg" },
];

interface SignatureImageEditorProps {
  readonly disabled: boolean;
  readonly frame: SignatureImageFrame;
  readonly hasImage: boolean;
  readonly href: string;
  readonly isMinimalLayout: boolean;
  readonly isUploading: boolean;
  readonly onFrameChange: (frame: SignatureImageFrame) => void;
  readonly onHrefChange: (href: string) => void;
  readonly onPickFile: (file: File) => void;
  readonly onRemove: () => void;
  readonly onSizeChange: (size: SignatureImageSize) => void;
  readonly previewDataUrl: string | null;
  readonly size: SignatureImageSize;
}

const renderThumbnail = (
  isUploading: boolean,
  previewDataUrl: string | null,
  frame: SignatureImageFrame
) => {
  if (isUploading) {
    return (
      <LoaderCircleIcon
        aria-hidden="true"
        className="text-muted-foreground size-4 animate-spin"
      />
    );
  }

  if (previewDataUrl === null) {
    return (
      <ImagePlusIcon
        aria-hidden="true"
        className="text-muted-foreground size-4"
      />
    );
  }

  return (
    <img
      alt=""
      className={cn(
        "size-full",
        frame === "logo" ? "object-contain" : "object-cover"
      )}
      src={previewDataUrl}
    />
  );
};

const describeImage = (hasImage: boolean, isMinimalLayout: boolean): string => {
  if (isMinimalLayout) {
    return "The Minimal layout doesn't show an image.";
  }

  return hasImage
    ? "Embedded in each email you send."
    : "PNG, JPEG, WebP, GIF or SVG, embedded in each email.";
};

const SignatureImageEditor = ({
  disabled,
  frame,
  hasImage,
  href,
  isMinimalLayout,
  isUploading,
  onFrameChange,
  onHrefChange,
  onPickFile,
  onRemove,
  onSizeChange,
  previewDataUrl,
  size,
}: SignatureImageEditorProps) => {
  const isHrefInvalid =
    href.trim().length > 0 && normalizeSignatureUrl(href) === undefined;

  return (
    <div className="flex flex-col gap-3">
      <div className="bg-muted/40 flex items-center gap-3 rounded-lg border p-2.5">
        <div
          className={cn(
            "bg-background flex size-10 shrink-0 items-center justify-center overflow-hidden border",
            frame === "circle" && "rounded-full",
            frame === "rounded" && "rounded-lg",
            frame === "logo" && "rounded-md p-1"
          )}
        >
          {renderThumbnail(isUploading, previewDataUrl, frame)}
        </div>
        <div className="min-w-0 flex-1">
          <div className="text-xs font-medium">
            {hasImage ? "Signature image" : "Avatar or logo"}
          </div>
          <p className="text-muted-foreground text-xs">
            {describeImage(hasImage, isMinimalLayout)}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <FileInput
            accept={ACCEPTED_IMAGE_TYPES}
            announcement={() => null}
            className="contents"
            disabled={disabled || isUploading}
            onValueChange={(_files, details) => {
              const [file] = details.added;

              if (file !== undefined) {
                onPickFile(file);
              }
            }}
            value={NO_FILES}
          >
            <FileInputTrigger variant="secondary">
              {hasImage ? "Replace" : "Choose image"}
            </FileInputTrigger>
          </FileInput>
          {hasImage ? (
            <Button
              aria-label="Remove signature image"
              disabled={disabled || isUploading}
              onClick={onRemove}
              size="icon"
              title="Remove image"
              type="button"
              variant="ghost"
            >
              <Trash2Icon aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>

      {hasImage && !isMinimalLayout ? (
        <>
          <div className="flex flex-wrap gap-x-6 gap-y-3">
            <div className="flex flex-col gap-1.5">
              <span className={cn("text-xs", signatureFieldLabelClassName)}>
                Shape
              </span>
              <SegmentedToggleGroup
                aria-label="Image style"
                disabled={disabled}
                onValueChange={onFrameChange}
                options={FRAME_OPTIONS}
                value={frame}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <span className={cn("text-xs", signatureFieldLabelClassName)}>
                Size
              </span>
              <SegmentedToggleGroup
                aria-label="Image size"
                disabled={disabled}
                onValueChange={onSizeChange}
                options={SIZE_OPTIONS}
                value={size}
              />
            </div>
          </div>
          <Field className="gap-1.5" invalid={isHrefInvalid}>
            <FieldLabel className={signatureFieldLabelClassName}>
              Image link
            </FieldLabel>
            <Input
              disabled={disabled}
              maxLength={MAX_SIGNATURE_URL_LENGTH}
              onChange={(event) => onHrefChange(event.currentTarget.value)}
              placeholder="https://example.com"
              value={href}
            />
          </Field>
        </>
      ) : null}
    </div>
  );
};

export default SignatureImageEditor;

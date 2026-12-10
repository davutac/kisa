import { CopyIcon, MoonIcon, SunIcon } from "lucide-react";
import { useEffect, useId, useMemo, useState } from "react";

import EmailComposer from "@/components/mail/email-composer";
import SignaturePreviewFrame from "@/components/mail/signature-preview-frame";
import {
  bytesToDataUrl,
  loadCachedSignatureImagePreview,
} from "@/components/mail/use-signature-image-preview";
import { useTheme } from "@/components/shell/theme-provider";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import { Toggle, ToggleGroup } from "@/components/ui/toggle";
import { runWithCleanup } from "@/lib/run-with-cleanup";
import { cn } from "@/lib/utils";
import type { SettingsApi } from "@/platform/desktop";
import {
  copyEmailSignatureForAccount,
  EMPTY_EMAIL_SIGNATURE,
  isEmailSignatureEmpty,
  MAX_EMAIL_SIGNATURE_HTML_LENGTH,
  MAX_EMAIL_SIGNATURE_TEXT_LENGTH,
  MAX_SIGNATURE_COMPANY_LENGTH,
  MAX_SIGNATURE_NAME_LENGTH,
  MAX_SIGNATURE_NOTE_LENGTH,
  MAX_SIGNATURE_ROLE_LENGTH,
  MAX_SIGNATURE_URL_LENGTH,
  normalizeSignatureUrl,
} from "@/shared/email-signature";
import type { EmailSignature, SignatureLayout } from "@/shared/email-signature";
import { compileEmailSignature } from "@/shared/email-signature-render";
import type { Account } from "@/shared/ipc/accounts";
import type { SignatureImageSource } from "@/shared/ipc/settings";

import SignatureAccentField from "./signature-accent-field";
import {
  SegmentedToggleGroup,
  segmentTrackClassName,
  signatureFieldLabelClassName,
  SignatureSection,
  signatureSectionTitleClassName,
  tabSegmentClassName,
} from "./signature-controls";
import type { SegmentOption } from "./signature-controls";
import {
  areSignaturesEquivalent,
  createDraftFromSignature,
  getPersistedImageLookup,
  hasInvalidDraftUrls,
  toEmailSignaturePayload,
} from "./signature-dialog-state";
import type {
  CopySignatureOption,
  SignatureDialogDraft,
} from "./signature-dialog-state";
import SignatureImageEditor from "./signature-image-editor";
import SignatureItemsEditor from "./signature-items-editor";

export type { CopySignatureOption } from "./signature-dialog-state";

interface EmailSignatureDialogProps {
  readonly account: Account;
  readonly copyOptions: readonly CopySignatureOption[];
  readonly onSave: (
    signature: EmailSignature,
    imageSource?: SignatureImageSource
  ) => Promise<boolean>;
  readonly settingsApi: SettingsApi;
  readonly triggerLabel: string;
  readonly value: EmailSignature;
}

type PreviewSurface = "dark" | "light";

const LAYOUT_OPTIONS: readonly {
  readonly label: string;
  readonly value: SignatureLayout;
}[] = [
  { label: "Split", value: "split" },
  { label: "Stacked", value: "stacked" },
  { label: "Minimal", value: "minimal" },
];

const PREVIEW_SURFACE_OPTIONS: readonly SegmentOption<PreviewSurface>[] = [
  {
    ariaLabel: "Light preview",
    label: <SunIcon aria-hidden="true" />,
    title: "Light preview",
    value: "light",
  },
  {
    ariaLabel: "Dark preview",
    label: <MoonIcon aria-hidden="true" />,
    title: "Dark preview",
    value: "dark",
  },
];

// A layout tile keeps its chosen look under hover, like a segment does.
const layoutTileClassName =
  "border-border bg-muted/40 text-muted-foreground h-auto min-w-0 flex-col items-start gap-1.5 px-3 py-2.5 data-pressed:border-foreground/25 data-pressed:bg-muted data-pressed:text-foreground data-pressed:hover:bg-muted dark:data-pressed:hover:bg-muted";

const LayoutGlyphLines = () => (
  <span className="flex flex-col gap-[3px]">
    <span className="h-[3px] w-7 rounded-full bg-current opacity-80" />
    <span className="h-[3px] w-5 rounded-full bg-current opacity-40" />
    <span className="h-[3px] w-6 rounded-full bg-current opacity-40" />
  </span>
);

/** A small drawing of where a layout puts the image, the rule and the text. */
const LayoutGlyph = ({ layout }: { readonly layout: SignatureLayout }) => {
  if (layout === "split") {
    return (
      <span aria-hidden="true" className="flex h-7 items-center gap-1.5">
        <span className="size-4 rounded-full bg-current opacity-50" />
        <span className="h-5 w-px bg-current opacity-40" />
        <LayoutGlyphLines />
      </span>
    );
  }

  if (layout === "stacked") {
    return (
      <span
        aria-hidden="true"
        className="flex h-7 flex-col justify-center gap-[3px]"
      >
        <span className="size-2 rounded-full bg-current opacity-50" />
        <LayoutGlyphLines />
      </span>
    );
  }

  return (
    <span aria-hidden="true" className="flex h-7 flex-col justify-center gap-1">
      <span className="h-px w-9 bg-current opacity-40" />
      <LayoutGlyphLines />
    </span>
  );
};

/**
 * The signature as mail will carry it, beside the form on a window wide
 * enough for both and above it otherwise. The sheet scrolls sideways for a
 * line that can't wrap instead of cropping it.
 */
const SignaturePreviewPane = ({
  children,
  isEmpty,
  onSurfaceChange,
  previewHtml,
  surface,
}: {
  readonly children: React.ReactNode;
  readonly isEmpty: boolean;
  readonly onSurfaceChange: (surface: PreviewSurface) => void;
  readonly previewHtml: string;
  readonly surface: PreviewSurface;
}) => {
  const titleId = useId();

  const mutedClassName =
    surface === "dark" ? "text-neutral-400" : "text-neutral-500";

  return (
    <section
      aria-labelledby={titleId}
      className="scroll-fade-y bg-muted/40 relative flex scroll-py-12 flex-col gap-3 border-b p-4 max-md:order-first max-md:shrink-0 md:min-h-0 md:min-w-0 md:flex-1 md:overflow-y-auto md:border-b-0 md:border-l"
    >
      <div className="flex min-h-7 shrink-0 items-center justify-between gap-3">
        <h3 className={signatureSectionTitleClassName} id={titleId}>
          Preview
        </h3>
        <SegmentedToggleGroup
          aria-label="Preview background"
          onValueChange={onSurfaceChange}
          options={PREVIEW_SURFACE_OPTIONS}
          value={surface}
        />
      </div>
      <div
        className={cn(
          "min-h-36 shrink-0 overflow-x-auto rounded-lg border px-4 py-3.5 transition-colors",
          surface === "dark"
            ? "bg-[#171717] text-[#fafafa]"
            : "bg-white text-[#171717]"
        )}
      >
        {isEmpty ? (
          <p className={cn("text-xs", mutedClassName)}>
            Add your name, an image or links to see your signature here.
          </p>
        ) : (
          <>
            <p className={cn("mb-3 text-xs", mutedClassName)}>
              Thanks for the update — see you Thursday.
            </p>
            <SignaturePreviewFrame
              html={previewHtml}
              surface={surface}
              title="Email signature live preview"
              widenToContent
            />
          </>
        )}
      </div>
      {children}
    </section>
  );
};

const StructuredSignatureForm = ({
  account,
  draft,
  isSaving,
  isUploadingImage,
  onPickImage,
  setDraft,
}: {
  readonly account: Account;
  readonly draft: SignatureDialogDraft;
  readonly isSaving: boolean;
  readonly isUploadingImage: boolean;
  readonly onPickImage: (file: File) => void;
  readonly setDraft: React.Dispatch<React.SetStateAction<SignatureDialogDraft>>;
}) => {
  const isCompanyUrlInvalid =
    draft.companyUrl.trim().length > 0 &&
    normalizeSignatureUrl(draft.companyUrl) === undefined;

  return (
    <div className="flex flex-col gap-6">
      <SignatureSection title="Layout">
        <ToggleGroup
          aria-label="Signature layout"
          className="grid grid-cols-3 items-stretch gap-2"
          deselectable={false}
          disabled={isSaving}
          onValueChange={([next]) => {
            if (next !== undefined) {
              setDraft((current) => ({ ...current, layout: next }));
            }
          }}
          value={[draft.layout]}
        >
          {LAYOUT_OPTIONS.map((option) => (
            <Toggle
              className={layoutTileClassName}
              key={option.value}
              pressedVariant="ghost"
              size="default"
              value={option.value}
            >
              <LayoutGlyph layout={option.value} />
              {option.label}
            </Toggle>
          ))}
        </ToggleGroup>
        <SignatureAccentField
          disabled={isSaving}
          onValueChange={(accentColor) =>
            setDraft((current) => ({ ...current, accentColor }))
          }
          value={draft.accentColor}
        />
      </SignatureSection>

      <SignatureSection title="Image">
        <SignatureImageEditor
          disabled={isSaving}
          frame={draft.image?.frame ?? "circle"}
          hasImage={draft.image !== null}
          href={draft.image?.href ?? ""}
          isMinimalLayout={draft.layout === "minimal"}
          isUploading={isUploadingImage}
          onFrameChange={(frame) =>
            setDraft((current) =>
              current.image === null
                ? current
                : { ...current, image: { ...current.image, frame } }
            )
          }
          onHrefChange={(href) =>
            setDraft((current) =>
              current.image === null
                ? current
                : { ...current, image: { ...current.image, href } }
            )
          }
          onPickFile={onPickImage}
          onRemove={() => setDraft((current) => ({ ...current, image: null }))}
          onSizeChange={(size) =>
            setDraft((current) =>
              current.image === null
                ? current
                : { ...current, image: { ...current.image, size } }
            )
          }
          previewDataUrl={draft.image?.previewDataUrl ?? null}
          size={draft.image?.size ?? "md"}
        />
      </SignatureSection>

      <SignatureSection title="Details">
        <div className="grid grid-cols-2 gap-3">
          <Field className="gap-1.5">
            <FieldLabel className={signatureFieldLabelClassName}>
              Name
            </FieldLabel>
            <Input
              disabled={isSaving}
              maxLength={MAX_SIGNATURE_NAME_LENGTH}
              onChange={(event) => {
                const name = event.currentTarget.value;
                setDraft((current) => ({
                  ...current,
                  image:
                    current.image === null
                      ? null
                      : {
                          ...current.image,
                          alt:
                            current.image.alt === current.name
                              ? name
                              : current.image.alt,
                        },
                  name,
                }));
              }}
              placeholder={account.displayName ?? "Your name"}
              value={draft.name}
            />
          </Field>
          <Field className="gap-1.5">
            <FieldLabel className={signatureFieldLabelClassName}>
              Role
            </FieldLabel>
            <Input
              disabled={isSaving}
              maxLength={MAX_SIGNATURE_ROLE_LENGTH}
              onChange={(event) => {
                const role = event.currentTarget.value;

                setDraft((current) => ({ ...current, role }));
              }}
              placeholder="Founder"
              value={draft.role}
            />
          </Field>
          <Field className="gap-1.5">
            <FieldLabel className={signatureFieldLabelClassName}>
              Company
            </FieldLabel>
            <Input
              disabled={isSaving}
              maxLength={MAX_SIGNATURE_COMPANY_LENGTH}
              onChange={(event) => {
                const company = event.currentTarget.value;

                setDraft((current) => ({ ...current, company }));
              }}
              placeholder="Acme Inc."
              value={draft.company}
            />
          </Field>
          <Field className="gap-1.5" invalid={isCompanyUrlInvalid}>
            <FieldLabel className={signatureFieldLabelClassName}>
              Company website
            </FieldLabel>
            <Input
              disabled={isSaving}
              maxLength={MAX_SIGNATURE_URL_LENGTH}
              onChange={(event) => {
                const companyUrl = event.currentTarget.value;

                setDraft((current) => ({ ...current, companyUrl }));
              }}
              placeholder="https://example.com"
              value={draft.companyUrl}
            />
          </Field>
        </div>
      </SignatureSection>

      <SignatureItemsEditor
        accountEmail={account.email}
        disabled={isSaving}
        items={draft.items}
        onChange={(items) => setDraft((current) => ({ ...current, items }))}
      />

      <Field className="gap-2.5">
        <FieldLabel className={cn("min-h-6", signatureSectionTitleClassName)}>
          Footer note
        </FieldLabel>
        <Textarea
          disabled={isSaving}
          maxLength={MAX_SIGNATURE_NOTE_LENGTH}
          onChange={(event) => {
            const note = event.currentTarget.value;

            setDraft((current) => ({ ...current, note }));
          }}
          placeholder="A tagline, pronouns or an office address"
          rows={2}
          value={draft.note}
        />
      </Field>
    </div>
  );
};

const EmailSignatureDialog = ({
  account,
  copyOptions,
  onSave,
  settingsApi,
  triggerLabel,
  value,
}: EmailSignatureDialogProps) => {
  const { resolvedTheme } = useTheme();
  const repliesLabelId = useId();
  const [draft, setDraft] = useState(() => createDraftFromSignature(value));
  const [editorVersion, setEditorVersion] = useState(0);
  const [isOpen, setIsOpen] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isUploadingImage, setIsUploadingImage] = useState(false);

  const [previewSurface, setPreviewSurface] =
    useState<PreviewSurface>(resolvedTheme);

  const imageLookup = getPersistedImageLookup(account.email, draft.image);
  const lookupAccountId = imageLookup?.sourceAccountId;
  const lookupAssetId = imageLookup?.assetId;

  useEffect(() => {
    if (
      !isOpen ||
      lookupAccountId === undefined ||
      lookupAssetId === undefined
    ) {
      return;
    }

    let active = true;

    const loadSourceImage = async (): Promise<void> => {
      const loaded = await loadCachedSignatureImagePreview(
        settingsApi,
        lookupAccountId,
        lookupAssetId,
        "source"
      );

      if (!active || loaded === null) {
        return;
      }

      setDraft((current) => {
        if (
          current.image === null ||
          current.image.source.kind === "staged" ||
          current.image.source.assetId !== lookupAssetId
        ) {
          return current;
        }

        return {
          ...current,
          image: {
            ...current.image,
            naturalHeight: loaded.height,
            naturalWidth: loaded.width,
            previewDataUrl: loaded.dataUrl,
          },
        };
      });
    };

    void loadSourceImage();

    return () => {
      active = false;
    };
  }, [isOpen, lookupAccountId, lookupAssetId, settingsApi]);

  const { imageSource, signature: candidateSignature } = useMemo(
    () => toEmailSignaturePayload(draft),
    [draft]
  );

  const previewHtml = useMemo(
    () =>
      compileEmailSignature(candidateSignature, {
        imageSrc: draft.image?.previewDataUrl ?? undefined,
      }).html,
    [candidateSignature, draft.image?.previewDataUrl]
  );

  const isEmpty = isEmailSignatureEmpty(candidateSignature);
  const isUnchanged = areSignaturesEquivalent(draft, value);

  const isFreeformTextTooLong =
    draft.mode === "freeform" &&
    draft.freeform.text.length > MAX_EMAIL_SIGNATURE_TEXT_LENGTH;

  const isFreeformHtmlTooLong =
    draft.mode === "freeform" &&
    draft.freeform.html.length > MAX_EMAIL_SIGNATURE_HTML_LENGTH;

  const isInvalidUrl = hasInvalidDraftUrls(draft);

  const canSave = !(
    isSaving ||
    isUploadingImage ||
    isUnchanged ||
    isFreeformTextTooLong ||
    isFreeformHtmlTooLong ||
    isInvalidUrl
  );

  const handlePickImage = (file: File): void => {
    void (async () => {
      setIsUploadingImage(true);
      await runWithCleanup(
        async () => {
          try {
            const reply = await settingsApi.stageSignatureImage(file);

            if (!reply.ok) {
              toast.error(reply.error);

              return;
            }

            const previewDataUrl = bytesToDataUrl(
              Uint8Array.from(reply.data.previewBytes),
              reply.data.mediaType
            );

            setDraft((current) => ({
              ...current,
              image: {
                alt: current.image?.alt ?? current.name,
                frame: current.image?.frame ?? "circle",
                href: current.image?.href ?? "",
                naturalHeight: reply.data.naturalHeight,
                naturalWidth: reply.data.naturalWidth,
                previewDataUrl,
                size: current.image?.size ?? "md",
                source: { kind: "staged", stageId: reply.data.stageId },
              },
            }));
          } catch {
            toast.error("Could not load the selected image");
          }
        },
        () => {
          setIsUploadingImage(false);
        }
      );
    })();
  };

  const handleCopyFrom = (option: CopySignatureOption): void => {
    const copied = copyEmailSignatureForAccount(
      option.signature,
      option.account.email,
      account.email
    );

    const copyImageSource: SignatureImageSource | undefined =
      copied.mode === "structured" && copied.image !== undefined
        ? {
            assetId: copied.image.assetId,
            kind: "copy",
            sourceAccountId: option.account.email,
          }
        : undefined;

    setDraft(
      createDraftFromSignature(
        copied,
        copyImageSource === undefined
          ? undefined
          : { previewDataUrl: null, source: copyImageSource }
      )
    );
    setEditorVersion((current) => current + 1);
    toast.success(`Copied from ${option.account.email}`);
  };

  const handleClear = (): void => {
    setDraft(createDraftFromSignature(EMPTY_EMAIL_SIGNATURE));
    setEditorVersion((current) => current + 1);
  };

  const save = async (): Promise<void> => {
    setIsSaving(true);
    await runWithCleanup(
      async () => {
        if (await onSave(candidateSignature, imageSource)) {
          setIsOpen(false);
        }
      },
      () => {
        setIsSaving(false);
      }
    );
  };

  return (
    <Dialog
      onOpenChange={(open) => {
        if (isSaving) {
          return;
        }

        if (open) {
          setDraft(createDraftFromSignature(value));
          setPreviewSurface(resolvedTheme);
          setEditorVersion((current) => current + 1);
        }

        setIsOpen(open);
      }}
      open={isOpen}
    >
      <DialogTrigger
        render={
          <Button aria-label={triggerLabel} type="button" variant="secondary" />
        }
      >
        Edit
      </DialogTrigger>
      {/* Sized like Settings underneath it, and never taller. Nothing here
          clips: each scrolling pane pads its own edges, so a focus ring at
          a pane's edge stays whole, and its scroll padding is deeper than
          its edge fade, so a field that Tab scrolls into view lands clear
          of the fade. */}
      <DialogContent
        className="flex h-[40rem] max-h-[calc(100svh-2*(var(--app-titlebar-height)+0.75rem))] w-[calc(100vw-3rem)] max-w-[60rem] flex-col gap-0 p-0 sm:max-w-[60rem]"
        showCloseButton={!isSaving}
      >
        {/* The tabs root spans the header and the panes: the mode switch sits
            in the header, and the panel it shows is the form pane below. */}
        <Tabs
          className="min-h-0 flex-1 gap-0"
          onValueChange={(nextMode) => {
            if (nextMode === "freeform" || nextMode === "structured") {
              setDraft((current) => ({ ...current, mode: nextMode }));
            }
          }}
          value={draft.mode}
        >
          <DialogHeader className="shrink-0 border-b px-5 py-4">
            <div className="flex items-start justify-between gap-4 pr-6">
              <div className="grid min-w-0 gap-1">
                <DialogTitle>Email signature</DialogTitle>
                <DialogDescription>
                  Added to mail you send from {account.email}. You can remove it
                  from any draft.
                </DialogDescription>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <TabsList
                  aria-label="Signature editor mode"
                  className={segmentTrackClassName}
                >
                  <TabsTab className={tabSegmentClassName} value="structured">
                    Card
                  </TabsTab>
                  <TabsTab className={tabSegmentClassName} value="freeform">
                    Freeform
                  </TabsTab>
                </TabsList>
                {copyOptions.length > 0 ? (
                  <Menu>
                    <MenuTrigger
                      disabled={isSaving}
                      render={<Button type="button" variant="secondary" />}
                    >
                      <CopyIcon aria-hidden="true" />
                      Copy from…
                    </MenuTrigger>
                    <MenuContent align="end" className="w-60">
                      {copyOptions.map((option) => (
                        <MenuItem
                          key={option.account.email}
                          onSelect={() => handleCopyFrom(option)}
                        >
                          <span className="truncate">
                            {option.account.displayName ?? option.account.email}
                          </span>
                          {option.account.displayName === undefined ? null : (
                            <span className="text-muted-foreground ml-auto truncate text-[11px]">
                              {option.account.email}
                            </span>
                          )}
                        </MenuItem>
                      ))}
                    </MenuContent>
                  </Menu>
                ) : null}
              </div>
            </div>
          </DialogHeader>

          {/* Two panes that scroll on their own from `md` up. Below it they
            stack, preview first, and this box scrolls them together. */}
          <div className="relative flex min-h-0 flex-1 scroll-py-3 flex-col overflow-y-auto md:flex-row md:overflow-visible">
            <TabsPanel
              className="scroll-fade-y relative min-w-0 scroll-py-12 px-5 pt-4 pb-5 max-md:shrink-0 md:min-h-0 md:flex-[1.15] md:overflow-y-auto"
              value="structured"
            >
              <StructuredSignatureForm
                account={account}
                draft={draft}
                isSaving={isSaving}
                isUploadingImage={isUploadingImage}
                onPickImage={handlePickImage}
                setDraft={setDraft}
              />
            </TabsPanel>

            <TabsPanel
              className="flex min-w-0 flex-col gap-2 px-5 pt-4 pb-5 max-md:shrink-0 md:min-h-0 md:flex-[1.15] md:overflow-y-auto"
              value="freeform"
            >
              <EmailComposer
                ariaLabel="Email signature"
                className="border-border min-h-48 flex-1 rounded-lg border"
                contentKey={String(editorVersion)}
                defaultValue={draft.freeform.html}
                disabled={isSaving}
                onChange={(freeform) =>
                  setDraft((current) => ({ ...current, freeform }))
                }
                placeholder={"Best,\nYour name"}
              />
              <div
                aria-live="polite"
                className="flex shrink-0 items-center justify-between gap-3 text-xs"
              >
                <span className="text-destructive">
                  {isFreeformHtmlTooLong
                    ? "Reduce the formatting to save."
                    : null}
                </span>
                <span
                  className={
                    isFreeformTextTooLong
                      ? "text-destructive tabular-nums"
                      : "text-muted-foreground tabular-nums"
                  }
                >
                  {draft.freeform.text.length.toLocaleString()}/
                  {MAX_EMAIL_SIGNATURE_TEXT_LENGTH.toLocaleString()}
                </span>
              </div>
            </TabsPanel>

            <SignaturePreviewPane
              isEmpty={isEmpty}
              onSurfaceChange={setPreviewSurface}
              previewHtml={previewHtml}
              surface={previewSurface}
            >
              <div className="flex shrink-0 items-center justify-between gap-3">
                <span className="text-xs" id={repliesLabelId}>
                  Include on replies &amp; forwards
                </span>
                <Switch
                  aria-labelledby={repliesLabelId}
                  checked={draft.includeOnReplies}
                  disabled={isSaving}
                  onCheckedChange={(checked) =>
                    setDraft((current) => ({
                      ...current,
                      includeOnReplies: checked,
                    }))
                  }
                />
              </div>
            </SignaturePreviewPane>
          </div>
        </Tabs>

        <div className="shrink-0 border-t px-5 py-3">
          <DialogFooter>
            <div className="mr-auto flex items-center gap-3">
              {isEmpty ? null : (
                <Button
                  disabled={isSaving}
                  onClick={handleClear}
                  type="button"
                  variant="ghost"
                >
                  Clear
                </Button>
              )}
              {isInvalidUrl ? (
                <p className="text-destructive text-xs" role="alert">
                  Links need a valid http:// or https:// address.
                </p>
              ) : null}
            </div>
            <DialogClose
              disabled={isSaving}
              render={<Button type="button" variant="secondary" />}
            >
              Cancel
            </DialogClose>
            <Button
              disabled={!canSave}
              onClick={() => {
                void save();
              }}
              type="button"
            >
              {isSaving ? "Saving…" : "Save"}
            </Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
  );
};

export default EmailSignatureDialog;

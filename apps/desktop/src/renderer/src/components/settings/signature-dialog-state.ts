import type { EmailComposerValue } from "@/components/mail/email-composer";
import {
  computeSignatureImageDisplaySize,
  normalizeEmailSignature,
  normalizeSignatureUrl,
} from "@/shared/email-signature";
import type {
  EmailSignature,
  SignatureImage,
  SignatureImageFrame,
  SignatureImageSize,
  SignatureLayout,
  StructuredEmailSignature,
} from "@/shared/email-signature";
import type { Account } from "@/shared/ipc/accounts";
import type { SignatureImageSource } from "@/shared/ipc/settings";

export interface CopySignatureOption {
  readonly account: Account;
  readonly signature: EmailSignature;
}

export interface DraftImageState {
  readonly alt: string;
  readonly frame: SignatureImageFrame;
  readonly href: string;
  readonly naturalHeight: number;
  readonly naturalWidth: number;
  readonly previewDataUrl: string | null;
  readonly size: SignatureImageSize;
  readonly source: SignatureImageSource;
}

export interface SignatureDialogDraft {
  readonly accentColor: string | undefined;
  readonly company: string;
  readonly companyUrl: string;
  readonly freeform: EmailComposerValue;
  readonly image: DraftImageState | null;
  readonly includeOnReplies: boolean;
  readonly items: StructuredEmailSignature["items"];
  readonly layout: SignatureLayout;
  readonly mode: "freeform" | "structured";
  readonly name: string;
  readonly note: string;
  readonly role: string;
}

export interface EmailSignatureSavePayload {
  readonly imageSource?: SignatureImageSource;
  readonly signature: EmailSignature;
}

export interface PersistedImageLookup {
  readonly assetId: string;
  readonly sourceAccountId: string;
}

const PREVIEW_CONTENT_ID = "preview@signature.kisa.email";

export const createDraftFromSignature = (
  signature: EmailSignature,
  imageOverride?: {
    readonly previewDataUrl: string | null;
    readonly source: SignatureImageSource;
  }
): SignatureDialogDraft => {
  if (signature.mode === "freeform") {
    return {
      accentColor: undefined,
      company: "",
      companyUrl: "",
      freeform: {
        html: signature.html,
        isEmpty: signature.text.trim().length === 0,
        text: signature.text,
      },
      image: null,
      includeOnReplies: signature.includeOnReplies,
      items: [],
      layout: "split",
      mode: "freeform",
      name: "",
      note: "",
      role: "",
    };
  }

  return {
    accentColor: signature.accentColor,
    company: signature.company,
    companyUrl: signature.companyUrl ?? "",
    freeform: { html: "", isEmpty: true, text: "" },
    image:
      signature.image === undefined
        ? null
        : {
            alt: signature.image.alt,
            frame: signature.image.frame,
            href: signature.image.href ?? "",
            naturalHeight: signature.image.height,
            naturalWidth: signature.image.width,
            previewDataUrl: imageOverride?.previewDataUrl ?? null,
            size: signature.image.size,
            source: imageOverride?.source ?? {
              assetId: signature.image.assetId,
              kind: "existing",
            },
          },
    includeOnReplies: signature.includeOnReplies,
    items: signature.items,
    layout: signature.layout,
    mode: "structured",
    name: signature.name,
    note: signature.note,
    role: signature.role,
  };
};

const getDraftImageAssetId = (image: DraftImageState): string =>
  image.source.kind === "staged" ? image.source.stageId : image.source.assetId;

const buildCandidateImage = (image: DraftImageState): SignatureImage => {
  const dimensions = computeSignatureImageDisplaySize(
    image.naturalWidth,
    image.naturalHeight,
    image.frame,
    image.size
  );

  const base: SignatureImage = {
    alt: image.alt,
    assetId: getDraftImageAssetId(image),
    contentId: PREVIEW_CONTENT_ID,
    frame: image.frame,
    height: dimensions.height,
    size: image.size,
    width: dimensions.width,
  };

  const trimmedHref = image.href.trim();

  return trimmedHref.length === 0 ? base : { ...base, href: trimmedHref };
};

export const toEmailSignaturePayload = (
  draft: SignatureDialogDraft
): EmailSignatureSavePayload => {
  if (draft.mode === "freeform") {
    return {
      signature: normalizeEmailSignature({
        html: draft.freeform.html,
        includeOnReplies: draft.includeOnReplies,
        mode: "freeform",
        text: draft.freeform.text,
      }),
    };
  }

  const base: StructuredEmailSignature = {
    company: draft.company,
    includeOnReplies: draft.includeOnReplies,
    items: draft.items,
    layout: draft.layout,
    mode: "structured",
    name: draft.name,
    note: draft.note,
    role: draft.role,
  };

  const withAccent =
    draft.accentColor === undefined
      ? base
      : { ...base, accentColor: draft.accentColor };

  const trimmedCompanyUrl = draft.companyUrl.trim();

  const withCompanyUrl =
    trimmedCompanyUrl.length === 0
      ? withAccent
      : { ...withAccent, companyUrl: trimmedCompanyUrl };

  const withImage =
    draft.image === null
      ? withCompanyUrl
      : { ...withCompanyUrl, image: buildCandidateImage(draft.image) };

  const signature = normalizeEmailSignature(withImage);

  if (signature.mode !== "structured" || signature.image === undefined) {
    return { signature };
  }

  return {
    imageSource: draft.image?.source,
    signature,
  };
};

const areStructuredImagesEqual = (
  left: SignatureImage | undefined,
  right: SignatureImage | undefined
): boolean => {
  if (left === undefined || right === undefined) {
    return left === right;
  }

  return (
    left.assetId === right.assetId &&
    left.alt === right.alt &&
    left.frame === right.frame &&
    left.href === right.href &&
    left.size === right.size
  );
};

const areStructuredSignaturesEqual = (
  candidate: StructuredEmailSignature,
  saved: StructuredEmailSignature
): boolean =>
  areStructuredImagesEqual(candidate.image, saved.image) &&
  candidate.accentColor === saved.accentColor &&
  candidate.company === saved.company &&
  candidate.companyUrl === saved.companyUrl &&
  candidate.includeOnReplies === saved.includeOnReplies &&
  candidate.layout === saved.layout &&
  candidate.name === saved.name &&
  candidate.note === saved.note &&
  candidate.role === saved.role &&
  JSON.stringify(candidate.items) === JSON.stringify(saved.items);

export const areSignaturesEquivalent = (
  draft: SignatureDialogDraft,
  saved: EmailSignature
): boolean => {
  if (
    draft.image?.source.kind === "staged" ||
    draft.image?.source.kind === "copy"
  ) {
    return false;
  }

  const normalizedSaved = normalizeEmailSignature(saved);
  const { signature: candidate } = toEmailSignaturePayload(draft);

  if (candidate.mode === "freeform" && normalizedSaved.mode === "freeform") {
    return (
      candidate.html === normalizedSaved.html &&
      candidate.text === normalizedSaved.text &&
      candidate.includeOnReplies === normalizedSaved.includeOnReplies
    );
  }

  if (
    candidate.mode === "structured" &&
    normalizedSaved.mode === "structured"
  ) {
    return areStructuredSignaturesEqual(candidate, normalizedSaved);
  }

  return false;
};

export const hasInvalidDraftUrls = (draft: SignatureDialogDraft): boolean => {
  if (draft.mode !== "structured") {
    return false;
  }

  if (
    draft.companyUrl.trim().length > 0 &&
    normalizeSignatureUrl(draft.companyUrl) === undefined
  ) {
    return true;
  }

  if (
    draft.image !== null &&
    draft.layout !== "minimal" &&
    draft.image.href.trim().length > 0 &&
    normalizeSignatureUrl(draft.image.href) === undefined
  ) {
    return true;
  }

  return draft.items.some(
    (item) =>
      item.kind === "link" &&
      item.value.trim().length > 0 &&
      normalizeSignatureUrl(item.value) === undefined
  );
};

export const getPersistedImageLookup = (
  accountEmail: string,
  image: DraftImageState | null
): PersistedImageLookup | null => {
  if (image === null || image.source.kind === "staged") {
    return null;
  }

  return {
    assetId: image.source.assetId,
    sourceAccountId:
      image.source.kind === "copy"
        ? image.source.sourceAccountId
        : accountEmail,
  };
};

import { Predicate } from "effect";
import * as Schema from "effect/Schema";

export const MAX_EMAIL_SIGNATURE_TEXT_LENGTH = 10_000;
export const MAX_EMAIL_SIGNATURE_HTML_LENGTH = 100_000;
export const MAX_SIGNATURE_NAME_LENGTH = 120;
export const MAX_SIGNATURE_ROLE_LENGTH = 120;
export const MAX_SIGNATURE_COMPANY_LENGTH = 120;
export const MAX_SIGNATURE_NOTE_LENGTH = 280;
export const MAX_SIGNATURE_ALT_LENGTH = 120;
export const MAX_SIGNATURE_URL_LENGTH = 500;
export const MAX_SIGNATURE_ITEM_LABEL_LENGTH = 80;
export const MAX_SIGNATURE_ITEM_VALUE_LENGTH = 500;
export const MAX_SIGNATURE_ITEMS = 8;

const HEX_COLOR_PATTERN = /^#[\da-f]{6}$/iu;
const HAS_URL_SCHEME = /^[a-z][a-z\d+.-]*:/iu;
const HTTP_PROTOCOLS = new Set(["http:", "https:"]);
const CONTENT_ID_PATTERN = /^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+$/u;

export const SignatureLayout = Schema.Literals(["split", "stacked", "minimal"]);

export type SignatureLayout = typeof SignatureLayout.Type;

export const SignatureImageFrame = Schema.Literals([
  "circle",
  "rounded",
  "logo",
]);

export type SignatureImageFrame = typeof SignatureImageFrame.Type;

export const SignatureImageSize = Schema.Literals(["sm", "md", "lg"]);

export type SignatureImageSize = typeof SignatureImageSize.Type;

export const SignatureItemKind = Schema.Literals([
  "link",
  "email",
  "phone",
  "text",
]);

export type SignatureItemKind = typeof SignatureItemKind.Type;

export const SignatureAccentColor = Schema.String.check(
  Schema.isPattern(HEX_COLOR_PATTERN)
);

export const SignatureImage = Schema.Struct({
  alt: Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_ALT_LENGTH)),
  assetId: Schema.NonEmptyString,
  contentId: Schema.String.check(Schema.isPattern(CONTENT_ID_PATTERN)),
  frame: SignatureImageFrame,
  height: Schema.Int.check(Schema.isGreaterThan(0)),
  href: Schema.optional(
    Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_URL_LENGTH))
  ),
  size: SignatureImageSize,
  width: Schema.Int.check(Schema.isGreaterThan(0)),
});

export type SignatureImage = typeof SignatureImage.Type;

export const SignatureItem = Schema.Struct({
  id: Schema.NonEmptyString,
  kind: SignatureItemKind,
  label: Schema.String.check(
    Schema.isMaxLength(MAX_SIGNATURE_ITEM_LABEL_LENGTH)
  ),
  value: Schema.String.check(
    Schema.isMaxLength(MAX_SIGNATURE_ITEM_VALUE_LENGTH)
  ),
});

export type SignatureItem = typeof SignatureItem.Type;

export const StructuredEmailSignature = Schema.Struct({
  accentColor: Schema.optional(SignatureAccentColor),
  company: Schema.String.check(
    Schema.isMaxLength(MAX_SIGNATURE_COMPANY_LENGTH)
  ),
  companyUrl: Schema.optional(
    Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_URL_LENGTH))
  ),
  image: Schema.optional(SignatureImage),
  includeOnReplies: Schema.Boolean,
  items: Schema.Array(SignatureItem).check(
    Schema.isMaxLength(MAX_SIGNATURE_ITEMS)
  ),
  layout: SignatureLayout,
  mode: Schema.Literal("structured"),
  name: Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_NAME_LENGTH)),
  note: Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_NOTE_LENGTH)),
  role: Schema.String.check(Schema.isMaxLength(MAX_SIGNATURE_ROLE_LENGTH)),
});

export type StructuredEmailSignature = typeof StructuredEmailSignature.Type;

export const FreeformEmailSignature = Schema.Struct({
  html: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_HTML_LENGTH)
  ),
  includeOnReplies: Schema.Boolean,
  mode: Schema.Literal("freeform"),
  text: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_TEXT_LENGTH)
  ),
});

export type FreeformEmailSignature = typeof FreeformEmailSignature.Type;

export const EmailSignature = Schema.Union([
  StructuredEmailSignature,
  FreeformEmailSignature,
]);

export type EmailSignature = typeof EmailSignature.Type;

export const EmailSignatureBody = Schema.Struct({
  html: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_HTML_LENGTH)
  ),
  text: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_TEXT_LENGTH)
  ),
});

export type EmailSignatureBody = typeof EmailSignatureBody.Type;

export const EmailSignatureSnapshot = Schema.Struct({
  accountId: Schema.NonEmptyString,
  html: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_HTML_LENGTH)
  ),
  imageAssetId: Schema.optional(Schema.NonEmptyString),
  imageContentId: Schema.optional(
    Schema.String.check(Schema.isPattern(CONTENT_ID_PATTERN))
  ),
  text: Schema.String.check(
    Schema.isMaxLength(MAX_EMAIL_SIGNATURE_TEXT_LENGTH)
  ),
});

export type EmailSignatureSnapshot = typeof EmailSignatureSnapshot.Type;

export interface SignatureImageDimensions {
  readonly height: number;
  readonly width: number;
}

export const EMPTY_EMAIL_SIGNATURE: StructuredEmailSignature = {
  company: "",
  includeOnReplies: true,
  items: [],
  layout: "split",
  mode: "structured",
  name: "",
  note: "",
  role: "",
};

const AVATAR_SIZE_PX = {
  lg: 72,
  md: 56,
  sm: 40,
} as const satisfies Record<SignatureImageSize, number>;

const LOGO_BOUNDS_PX = {
  lg: { maxHeight: 56, maxWidth: 240 },
  md: { maxHeight: 44, maxWidth: 200 },
  sm: { maxHeight: 32, maxWidth: 160 },
} as const satisfies Record<
  SignatureImageSize,
  { readonly maxHeight: number; readonly maxWidth: number }
>;

export const computeSignatureImageDisplaySize = (
  naturalWidth: number,
  naturalHeight: number,
  frame: SignatureImageFrame,
  size: SignatureImageSize
): SignatureImageDimensions => {
  if (frame === "circle" || frame === "rounded") {
    const side = AVATAR_SIZE_PX[size];

    return { height: side, width: side };
  }

  const bounds = LOGO_BOUNDS_PX[size];
  const safeWidth = Math.max(1, naturalWidth);
  const safeHeight = Math.max(1, naturalHeight);

  const scale = Math.min(
    bounds.maxWidth / safeWidth,
    bounds.maxHeight / safeHeight,
    1
  );

  return {
    height: Math.max(16, Math.round(safeHeight * scale)),
    width: Math.max(16, Math.round(safeWidth * scale)),
  };
};

export const normalizeSignatureUrl = (raw: string): string | undefined => {
  const trimmed = raw.trim();

  if (trimmed.length === 0 || trimmed.length > MAX_SIGNATURE_URL_LENGTH) {
    return undefined;
  }

  const candidate = HAS_URL_SCHEME.test(trimmed)
    ? trimmed
    : `https://${trimmed}`;

  try {
    const parsed = new URL(candidate);

    return HTTP_PROTOCOLS.has(parsed.protocol) ? parsed.href : undefined;
  } catch {
    return undefined;
  }
};

export const isValidSignatureAccentColor = (value: string): boolean =>
  HEX_COLOR_PATTERN.test(value);

const normalizeLineEndings = (value: string): string =>
  value.replaceAll(/\r\n?/gu, "\n");

const normalizeStructuredItem = (
  item: SignatureItem
): SignatureItem | undefined => {
  const label = item.label.trim();
  const value = item.value.trim();

  if (item.kind === "link") {
    const normalizedUrl = normalizeSignatureUrl(value);

    if (normalizedUrl === undefined) {
      return undefined;
    }

    return {
      id: item.id,
      kind: "link",
      label,
      value: normalizedUrl,
    };
  }

  if (item.kind === "text") {
    const text = value.length > 0 ? value : label;

    return text.length === 0
      ? undefined
      : { id: item.id, kind: "text", label: "", value: text };
  }

  if (value.length === 0) {
    return undefined;
  }

  return { id: item.id, kind: item.kind, label, value };
};

const normalizeSignatureImage = (image: SignatureImage): SignatureImage => {
  const normalizedHref =
    image.href === undefined ? undefined : normalizeSignatureUrl(image.href);

  const base: SignatureImage = {
    alt: image.alt.trim(),
    assetId: image.assetId,
    contentId: image.contentId,
    frame: image.frame,
    height: image.height,
    size: image.size,
    width: image.width,
  };

  if (normalizedHref !== undefined) {
    return { ...base, href: normalizedHref };
  }

  return base;
};

export const isEmailSignatureEmpty = (signature: EmailSignature): boolean => {
  if (signature.mode === "freeform") {
    return (
      signature.text.trim().length === 0 || signature.html.trim().length === 0
    );
  }

  const hasImage =
    signature.layout !== "minimal" && signature.image !== undefined;

  return (
    !hasImage &&
    signature.name.trim().length === 0 &&
    signature.role.trim().length === 0 &&
    signature.company.trim().length === 0 &&
    signature.note.trim().length === 0 &&
    signature.items.every((item) => normalizeStructuredItem(item) === undefined)
  );
};

export const normalizeEmailSignature = (
  signature: EmailSignature
): EmailSignature => {
  if (signature.mode === "freeform") {
    const text = normalizeLineEndings(signature.text);
    const html = signature.html.trim();

    if (text.trim().length === 0 || html.length === 0) {
      return EMPTY_EMAIL_SIGNATURE;
    }

    return {
      html,
      includeOnReplies: signature.includeOnReplies,
      mode: "freeform",
      text,
    };
  }

  const companyUrl =
    signature.companyUrl === undefined
      ? undefined
      : normalizeSignatureUrl(signature.companyUrl);

  const accentColor =
    signature.accentColor !== undefined &&
    isValidSignatureAccentColor(signature.accentColor)
      ? signature.accentColor.toLowerCase()
      : undefined;

  const items = signature.items
    .flatMap((item) => {
      const normalized = normalizeStructuredItem(item);

      return normalized === undefined ? [] : [normalized];
    })
    .slice(0, MAX_SIGNATURE_ITEMS);

  const normalized: StructuredEmailSignature = {
    company: signature.company.trim(),
    includeOnReplies: signature.includeOnReplies,
    items,
    layout: signature.layout,
    mode: "structured",
    name: signature.name.trim(),
    note: normalizeLineEndings(signature.note).trim(),
    role: signature.role.trim(),
  };

  const withAccent =
    accentColor === undefined ? normalized : { ...normalized, accentColor };

  const withCompanyUrl =
    companyUrl === undefined ? withAccent : { ...withAccent, companyUrl };

  const withImage =
    signature.image === undefined
      ? withCompanyUrl
      : { ...withCompanyUrl, image: normalizeSignatureImage(signature.image) };

  return isEmailSignatureEmpty(withImage) ? EMPTY_EMAIL_SIGNATURE : withImage;
};

const LegacyEmailSignature = Schema.Struct({
  html: Schema.String,
  text: Schema.String,
});

const decodeModern = Schema.decodeUnknownOption(EmailSignature);
const decodeLegacy = Schema.decodeUnknownOption(LegacyEmailSignature);

export const decodeStoredEmailSignature = <Input>(
  raw: Input
): EmailSignature => {
  const modern = decodeModern(raw);

  if (modern._tag === "Some") {
    return normalizeEmailSignature(modern.value);
  }

  const legacy = decodeLegacy(raw);

  if (legacy._tag === "Some") {
    return normalizeEmailSignature({
      html: legacy.value.html,
      includeOnReplies: true,
      mode: "freeform",
      text: legacy.value.text,
    });
  }

  return EMPTY_EMAIL_SIGNATURE;
};

export const shouldIncludeSignatureForDraftKind = (
  signature: EmailSignature,
  kind: "forward" | "new" | "reply" | "reply-all"
): boolean =>
  !isEmailSignatureEmpty(signature) &&
  (kind === "new" || signature.includeOnReplies);

export const getSignatureImageAssetId = (
  signature: EmailSignature
): string | undefined =>
  signature.mode === "structured" ? signature.image?.assetId : undefined;

export const describeEmailSignature = (signature: EmailSignature): string => {
  if (isEmailSignatureEmpty(signature)) {
    return "Not set";
  }

  if (signature.mode === "freeform") {
    const firstLine = signature.text
      .split("\n")
      .flatMap((line) => {
        const trimmed = line.trim();

        return trimmed.length === 0 ? [] : [trimmed];
      })
      .at(0);

    return firstLine ?? "Configured";
  }

  const parts = [signature.name, signature.role, signature.company].flatMap(
    (part) => {
      const trimmed = part.trim();

      return trimmed.length === 0 ? [] : [trimmed];
    }
  );

  if (parts.length > 0) {
    return parts.slice(0, 2).join(" · ");
  }

  const [firstItem] = signature.items;

  if (firstItem !== undefined) {
    return firstItem.label.trim() || firstItem.value.trim();
  }

  if (signature.image !== undefined) {
    return "Image signature";
  }

  return "Configured";
};

export const copyEmailSignatureForAccount = (
  source: EmailSignature,
  sourceAccountEmail: string,
  targetAccountEmail: string,
  createId: () => string = () => crypto.randomUUID()
): EmailSignature => {
  if (source.mode === "freeform") {
    return { ...source };
  }

  const normalizedSource = sourceAccountEmail.trim().toLowerCase();

  return {
    ...source,
    image: source.image === undefined ? undefined : { ...source.image },
    items: source.items.map((item) => {
      if (
        item.kind === "email" &&
        item.value.trim().toLowerCase() === normalizedSource
      ) {
        const labelMatchesSource =
          item.label.trim().toLowerCase() === normalizedSource;

        return {
          ...item,
          id: createId(),
          label: labelMatchesSource ? targetAccountEmail : item.label,
          value: targetAccountEmail,
        };
      }

      return { ...item, id: createId() };
    }),
  };
};

export const hasSnapshotImage = (
  snapshot: EmailSignatureSnapshot | undefined
): snapshot is EmailSignatureSnapshot & {
  readonly imageAssetId: string;
  readonly imageContentId: string;
} =>
  snapshot !== undefined &&
  Predicate.isString(snapshot.imageAssetId) &&
  snapshot.imageAssetId.length > 0 &&
  Predicate.isString(snapshot.imageContentId) &&
  snapshot.imageContentId.length > 0;

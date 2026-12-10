import { randomUUID } from "node:crypto";
import { readFile, stat } from "node:fs/promises";
import path from "node:path";

import type { RemoteDatabaseClient } from "@repo/database/remote-client";
import {
  accountSettings,
  mailDrafts,
  scheduledMessages,
  signatureImages,
} from "@repo/database/schemas";
import { and, eq, isNull, ne, notInArray, or } from "drizzle-orm";
import { Effect } from "effect";
import sharp from "sharp";
import type { Metadata } from "sharp";

import {
  computeSignatureImageDisplaySize,
  decodeStoredEmailSignature,
  getSignatureImageAssetId,
  hasSnapshotImage,
} from "../../shared/email-signature";
import type {
  EmailSignatureSnapshot,
  SignatureImageFrame,
  SignatureImageSize,
  StructuredEmailSignature,
} from "../../shared/email-signature";
import { stitchEmailSignature } from "../../shared/email-signature-render";
import type {
  SignatureImagePreviewRequest,
  SignatureImagePreviewResult,
  SignatureImageSource,
  SignatureImageStageResult,
} from "../../shared/ipc/settings";
import { withDatabaseClient } from "../database-query";
import { sanitizeAttachmentFilename } from "../mail/attachment-filename";
import type { OutgoingAttachment } from "../mail/engine/outgoing-message";
import { SignatureImageError } from "./signature-image-error";
import { readSignatureImageForSend } from "./signature-image-lookup";

export { SignatureImageError } from "./signature-image-error";

export const MAX_SIGNATURE_UPLOAD_BYTES = 10 * 1024 * 1024;
export const MAX_SIGNATURE_SOURCE_DIMENSION = 400;
export const MAX_SIGNATURE_RENDERED_BYTES = 150 * 1024;

const MAX_INPUT_PIXELS = 16_777_216;
const STAGED_TTL_MS = 30 * 60 * 1000;
const MAX_STAGED_PER_OWNER = 12;
const SUPPORTED_INPUT_FORMATS = new Set(["gif", "jpeg", "png", "svg", "webp"]);
const ROUNDED_CORNER_RADIUS_PX = 10;

interface StagedOwnerWebContents {
  readonly id: number;
  readonly once: (event: "destroyed", listener: () => void) => void;
}

interface StagedSignatureImage {
  readonly createdAt: number;
  readonly filename: string;
  readonly height: number;
  readonly mediaType: string;
  readonly ownerId: number;
  readonly sourceBytes: Uint8Array;
  readonly width: number;
}

export interface BakedSignatureImage {
  readonly bytes: Uint8Array;
  readonly height: number;
  readonly mediaType: string;
  readonly size: number;
  readonly width: number;
}

export interface PreparedSignatureImageWrite {
  readonly assetId: string;
  readonly contentId: string;
  readonly filename: string;
  readonly height: number;
  readonly mediaType: string;
  readonly renderedData: Uint8Array;
  readonly size: number;
  readonly sourceData: Uint8Array;
  readonly width: number;
}

const makeContentId = (assetId: string): string =>
  `${assetId}@signature.kisa.email`;

const imageError = (message: string): SignatureImageError =>
  new SignatureImageError({ message });

const toImageFilename = (rawName: string, extension: string): string => {
  const safe = sanitizeAttachmentFilename(rawName);
  const stem = safe.replace(/\.[^.]+$/u, "") || "signature";

  return `${stem}.${extension}`;
};

const extensionForMediaType = (mediaType: string): string => {
  if (mediaType === "image/jpeg") {
    return "jpg";
  }

  if (mediaType === "image/webp") {
    return "webp";
  }

  return "png";
};

/**
 * Validates and normalizes an uploaded image file into an EXIF-stripped, sRGB
 * PNG capped at `MAX_SIGNATURE_SOURCE_DIMENSION`. SVGs are rasterized at high
 * density so they render reliably in Gmail, Apple Mail, and Outlook.
 */
export const normalizeSignatureSourceBytes = async (
  rawBytes: Uint8Array
): Promise<{
  readonly height: number;
  readonly mediaType: "image/png";
  readonly sourceBytes: Uint8Array;
  readonly width: number;
}> => {
  if (
    rawBytes.byteLength === 0 ||
    rawBytes.byteLength > MAX_SIGNATURE_UPLOAD_BYTES
  ) {
    throw imageError("Choose an image up to 10 MB");
  }

  let metadata: Metadata;

  try {
    metadata = await sharp(rawBytes, {
      limitInputPixels: MAX_INPUT_PIXELS,
      pages: 1,
    }).metadata();
  } catch {
    throw imageError("Use a PNG, JPEG, WebP, GIF, or SVG image");
  }

  if (
    metadata.format === undefined ||
    !SUPPORTED_INPUT_FORMATS.has(metadata.format)
  ) {
    throw imageError("Use a PNG, JPEG, WebP, GIF, or SVG image");
  }

  try {
    const pipeline =
      metadata.format === "svg"
        ? sharp(rawBytes, {
            density: 200,
            limitInputPixels: MAX_INPUT_PIXELS,
          })
        : sharp(rawBytes, {
            limitInputPixels: MAX_INPUT_PIXELS,
            pages: 1,
          });

    const { data, info } = await pipeline
      .rotate()
      .toColorspace("srgb")
      .resize({
        fit: "inside",
        height: MAX_SIGNATURE_SOURCE_DIMENSION,
        width: MAX_SIGNATURE_SOURCE_DIMENSION,
        withoutEnlargement: metadata.format !== "svg",
      })
      .png({ compressionLevel: 9 })
      .toBuffer({ resolveWithObject: true });

    if (info.width <= 0 || info.height <= 0) {
      throw imageError("Could not process that image");
    }

    return {
      height: info.height,
      mediaType: "image/png",
      sourceBytes: new Uint8Array(data),
      width: info.width,
    };
  } catch (error) {
    if (error instanceof SignatureImageError) {
      throw error;
    }

    throw imageError("Could not process that image");
  }
};

const createFrameMaskSvg = (
  pixelWidth: number,
  pixelHeight: number,
  frame: "circle" | "rounded",
  scale: number
): Buffer => {
  const radius =
    frame === "circle"
      ? pixelWidth / 2
      : Math.round(ROUNDED_CORNER_RADIUS_PX * scale);

  return Buffer.from(
    `<svg width="${pixelWidth}" height="${pixelHeight}" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="${pixelWidth}" height="${pixelHeight}" rx="${radius}" ry="${radius}" fill="#ffffff"/></svg>`
  );
};

const encodeBoundedLogo = async (
  sourceBytes: Uint8Array,
  pixelWidth: number,
  pixelHeight: number,
  hasAlpha: boolean
): Promise<{ readonly bytes: Uint8Array; readonly mediaType: string }> => {
  const base = sharp(sourceBytes, {
    limitInputPixels: MAX_INPUT_PIXELS,
  }).resize({
    fit: "inside",
    height: pixelHeight,
    width: pixelWidth,
    withoutEnlargement: true,
  });

  const png = await base.clone().png({ compressionLevel: 9 }).toBuffer();

  if (png.byteLength <= MAX_SIGNATURE_RENDERED_BYTES) {
    return { bytes: new Uint8Array(png), mediaType: "image/png" };
  }

  if (!hasAlpha) {
    const jpeg = await base
      .clone()
      .jpeg({ mozjpeg: true, quality: 86 })
      .toBuffer();

    if (jpeg.byteLength <= MAX_SIGNATURE_RENDERED_BYTES) {
      return { bytes: new Uint8Array(jpeg), mediaType: "image/jpeg" };
    }
  }

  const palettePng = await base
    .clone()
    .png({ compressionLevel: 9, palette: true, quality: 85 })
    .toBuffer();

  return { bytes: new Uint8Array(palettePng), mediaType: "image/png" };
};

const encodeBoundedMaskedAvatar = async (
  sourceBytes: Uint8Array,
  pixelWidth: number,
  pixelHeight: number,
  frame: "circle" | "rounded",
  scale: number
): Promise<{ readonly bytes: Uint8Array; readonly mediaType: string }> => {
  const mask = createFrameMaskSvg(pixelWidth, pixelHeight, frame, scale);

  const base = sharp(sourceBytes, { limitInputPixels: MAX_INPUT_PIXELS })
    .resize(pixelWidth, pixelHeight, { fit: "cover", position: "centre" })
    .ensureAlpha()
    .composite([{ blend: "dest-in", input: mask }]);

  const png = await base.clone().png({ compressionLevel: 9 }).toBuffer();

  if (png.byteLength <= MAX_SIGNATURE_RENDERED_BYTES) {
    return { bytes: new Uint8Array(png), mediaType: "image/png" };
  }

  const palettePng = await base
    .clone()
    .png({ compressionLevel: 9, palette: true, quality: 85 })
    .toBuffer();

  return { bytes: new Uint8Array(palettePng), mediaType: "image/png" };
};

const encodeSignatureAtScale = async (
  sourceBytes: Uint8Array,
  display: { readonly height: number; readonly width: number },
  frame: SignatureImageFrame,
  hasAlpha: boolean,
  scale: 1 | 2
) => {
  const pixelWidth = display.width * scale;
  const pixelHeight = display.height * scale;

  return frame === "logo"
    ? await encodeBoundedLogo(sourceBytes, pixelWidth, pixelHeight, hasAlpha)
    : await encodeBoundedMaskedAvatar(
        sourceBytes,
        pixelWidth,
        pixelHeight,
        frame,
        scale
      );
};

/**
 * Bakes the email-ready 2x Retina signature image from normalized `sourceBytes`.
 * Circle and rounded frames bake their alpha mask directly into PNG pixels so
 * clients that ignore CSS `border-radius` (such as classic Outlook) still draw
 * crisp circular or rounded avatars.
 */
export const bakeSignatureImage = async (
  sourceBytes: Uint8Array,
  frame: SignatureImageFrame,
  size: SignatureImageSize
): Promise<BakedSignatureImage> => {
  let metadata: Metadata;

  try {
    metadata = await sharp(sourceBytes, {
      limitInputPixels: MAX_INPUT_PIXELS,
    }).metadata();
  } catch {
    throw imageError("Could not prepare the signature image");
  }

  const naturalWidth = metadata.width ?? 0;
  const naturalHeight = metadata.height ?? 0;

  if (naturalWidth <= 0 || naturalHeight <= 0) {
    throw imageError("Could not prepare the signature image");
  }

  const display = computeSignatureImageDisplaySize(
    naturalWidth,
    naturalHeight,
    frame,
    size
  );

  const hasAlpha = metadata.hasAlpha === true;

  try {
    const retina = await encodeSignatureAtScale(
      sourceBytes,
      display,
      frame,
      hasAlpha,
      2
    );

    if (retina.bytes.byteLength <= MAX_SIGNATURE_RENDERED_BYTES) {
      return {
        bytes: retina.bytes,
        height: display.height,
        mediaType: retina.mediaType,
        size: retina.bytes.byteLength,
        width: display.width,
      };
    }

    const standard = await encodeSignatureAtScale(
      sourceBytes,
      display,
      frame,
      hasAlpha,
      1
    );

    if (standard.bytes.byteLength <= MAX_SIGNATURE_RENDERED_BYTES) {
      return {
        bytes: standard.bytes,
        height: display.height,
        mediaType: standard.mediaType,
        size: standard.bytes.byteLength,
        width: display.width,
      };
    }
  } catch {
    throw imageError("Could not prepare the signature image");
  }

  throw imageError("Signature image is too large even after resizing");
};

export class SignatureImageStaging {
  readonly #entries = new Map<string, StagedSignatureImage>();
  readonly #now: () => number;
  readonly #randomId: () => string;
  readonly #ttlMs: number;
  readonly #watchedOwners = new Set<number>();

  constructor(options?: {
    readonly now?: () => number;
    readonly randomId?: () => string;
    readonly ttlMs?: number;
  }) {
    this.#now = options?.now ?? Date.now;
    this.#randomId = options?.randomId ?? randomUUID;
    this.#ttlMs = options?.ttlMs ?? STAGED_TTL_MS;
  }

  bindOwner(owner: StagedOwnerWebContents): number {
    if (!this.#watchedOwners.has(owner.id)) {
      this.#watchedOwners.add(owner.id);
      owner.once("destroyed", () => {
        this.#watchedOwners.delete(owner.id);
        this.releaseOwner(owner.id);
      });
    }

    return owner.id;
  }

  async stageFile(
    ownerId: number,
    filePath: string
  ): Promise<SignatureImageStageResult> {
    this.#pruneExpired();

    let fileStats: Awaited<ReturnType<typeof stat>>;

    try {
      fileStats = await stat(filePath);
    } catch {
      throw imageError("Could not read the selected image");
    }

    if (!fileStats.isFile()) {
      throw imageError("Select an image file");
    }

    if (fileStats.size === 0 || fileStats.size > MAX_SIGNATURE_UPLOAD_BYTES) {
      throw imageError("Choose an image up to 10 MB");
    }

    let rawBytes: Buffer;

    try {
      rawBytes = await readFile(filePath);
    } catch {
      throw imageError("Could not read the selected image");
    }

    return await this.stageBytes(ownerId, rawBytes, path.basename(filePath));
  }

  async stageBytes(
    ownerId: number,
    rawBytes: Uint8Array,
    filename: string
  ): Promise<SignatureImageStageResult> {
    this.#pruneExpired();
    const normalized = await normalizeSignatureSourceBytes(rawBytes);
    const stageId = this.#randomId();
    const createdAt = this.#now();

    const ownerEntries = [...this.#entries.entries()]
      .filter(([, entry]) => entry.ownerId === ownerId)
      .toSorted((left, right) => left[1].createdAt - right[1].createdAt);

    while (ownerEntries.length >= MAX_STAGED_PER_OWNER) {
      const oldest = ownerEntries.shift();

      if (oldest !== undefined) {
        this.#entries.delete(oldest[0]);
      }
    }

    this.#entries.set(stageId, {
      createdAt,
      filename: sanitizeAttachmentFilename(filename),
      height: normalized.height,
      mediaType: normalized.mediaType,
      ownerId,
      sourceBytes: normalized.sourceBytes,
      width: normalized.width,
    });

    return {
      mediaType: normalized.mediaType,
      naturalHeight: normalized.height,
      naturalWidth: normalized.width,
      previewBytes: new Uint8Array(normalized.sourceBytes),
      stageId,
    };
  }

  get(ownerId: number, stageId: string): StagedSignatureImage | undefined {
    this.#pruneExpired();
    const entry = this.#entries.get(stageId);

    if (entry === undefined || entry.ownerId !== ownerId) {
      return undefined;
    }

    return entry;
  }

  delete(ownerId: number, stageId: string): void {
    const entry = this.#entries.get(stageId);

    if (entry !== undefined && entry.ownerId === ownerId) {
      this.#entries.delete(stageId);
    }
  }

  releaseOwner(ownerId: number): void {
    for (const [stageId, entry] of this.#entries) {
      if (entry.ownerId === ownerId) {
        this.#entries.delete(stageId);
      }
    }
  }

  clear(): void {
    this.#entries.clear();
    this.#watchedOwners.clear();
  }

  #pruneExpired(): void {
    const cutoff = this.#now() - this.#ttlMs;

    for (const [stageId, entry] of this.#entries) {
      if (entry.createdAt < cutoff) {
        this.#entries.delete(stageId);
      }
    }
  }
}

export const signatureImageStaging = new SignatureImageStaging();

export const stageSignatureImageFromPath = Effect.fn(
  "SignatureImages.stageFromPath"
)(function* stageSignatureImageFromPath(ownerId: number, filePath: string) {
  return yield* Effect.tryPromise({
    catch: (error) =>
      error instanceof SignatureImageError
        ? error
        : imageError("Could not process that image"),
    try: () => signatureImageStaging.stageFile(ownerId, filePath),
  });
});

export const loadSignatureImagePreview = Effect.fn(
  "SignatureImages.loadPreview"
)(function* loadSignatureImagePreview(request: SignatureImagePreviewRequest) {
  const row = yield* withDatabaseClient((database) =>
    database
      .select({
        height: signatureImages.height,
        mediaType: signatureImages.mediaType,
        renderedData: signatureImages.renderedData,
        sourceData: signatureImages.sourceData,
        width: signatureImages.width,
      })
      .from(signatureImages)
      .where(
        and(
          eq(signatureImages.accountEmail, request.accountId),
          eq(signatureImages.id, request.assetId)
        )
      )
      .limit(1)
      .all()
  ).pipe(
    Effect.map(([found]) => found),
    Effect.mapError(() => imageError("Could not load the signature image"))
  );

  if (row === undefined) {
    return yield* imageError("Signature image is no longer available");
  }

  if (request.variant === "rendered") {
    return {
      bytes: new Uint8Array(row.renderedData),
      height: row.height,
      mediaType: row.mediaType,
      width: row.width,
    } satisfies SignatureImagePreviewResult;
  }

  const sourceBytes = new Uint8Array(row.sourceData);

  const dimensions = yield* Effect.tryPromise({
    catch: () => imageError("Could not read the signature image"),
    try: async () => {
      const metadata = await sharp(sourceBytes, {
        limitInputPixels: MAX_INPUT_PIXELS,
      }).metadata();

      return {
        height: metadata.height ?? row.height,
        width: metadata.width ?? row.width,
      };
    },
  });

  return {
    bytes: sourceBytes,
    height: dimensions.height,
    mediaType: "image/png",
    width: dimensions.width,
  } satisfies SignatureImagePreviewResult;
});

export const loadSignatureImageForSend = Effect.fn(
  "SignatureImages.loadForSend"
)(function* loadSignatureImageForSend(
  accountId: string,
  assetId: string
): Effect.fn.Return<OutgoingAttachment | undefined, SignatureImageError> {
  return yield* withDatabaseClient((database) =>
    readSignatureImageForSend(database, accountId, assetId)
  ).pipe(
    Effect.mapError(() => imageError("Could not load the signature image"))
  );
});

export const resolveOutgoingSignature = Effect.fn(
  "SignatureImages.resolveOutgoing"
)(function* resolveOutgoingSignature(
  accountId: string,
  body: { readonly html: string; readonly text: string },
  signature: EmailSignatureSnapshot | undefined
): Effect.fn.Return<
  {
    readonly attachment?: OutgoingAttachment;
    readonly body: { readonly html: string; readonly text: string };
  },
  SignatureImageError
> {
  if (signature === undefined) {
    return { body };
  }

  if (signature.accountId !== accountId) {
    return yield* imageError("The signature does not match its account");
  }

  const stitched = stitchEmailSignature(body, signature);

  if (!hasSnapshotImage(signature)) {
    return { body: stitched };
  }

  const attachment = yield* loadSignatureImageForSend(
    accountId,
    signature.imageAssetId
  );

  if (attachment === undefined) {
    return { body: stitched };
  }

  return {
    attachment: {
      ...attachment,
      contentId: signature.imageContentId,
    },
    body: stitched,
  };
});

/**
 * Resolves and bakes the image for an incoming structured signature update
 * outside of the SQLite transaction so image encoding never holds a DB lock.
 */
export const prepareSignatureImageForSave = Effect.fn(
  "SignatureImages.prepareForSave"
)(function* prepareSignatureImageForSave(input: {
  readonly accountId: string;
  readonly imageSource?: SignatureImageSource;
  readonly ownerWebContentsId?: number;
  readonly signature: StructuredEmailSignature;
}): Effect.fn.Return<
  {
    readonly consumedStageId?: string;
    readonly signature: StructuredEmailSignature;
    readonly write?: PreparedSignatureImageWrite;
  },
  SignatureImageError
> {
  const { image } = input.signature;

  if (image === undefined) {
    return { signature: input.signature };
  }

  const source: SignatureImageSource = input.imageSource ?? {
    assetId: image.assetId,
    kind: "existing",
  };

  if (source.kind === "staged") {
    if (input.ownerWebContentsId === undefined) {
      return yield* imageError("Signature image upload is unavailable");
    }

    const staged = signatureImageStaging.get(
      input.ownerWebContentsId,
      source.stageId
    );

    if (staged === undefined) {
      return yield* imageError(
        "The selected image expired; please choose it again"
      );
    }

    const baked = yield* Effect.tryPromise({
      catch: (error) =>
        error instanceof SignatureImageError
          ? error
          : imageError("Could not prepare the signature image"),
      try: () =>
        bakeSignatureImage(staged.sourceBytes, image.frame, image.size),
    });

    const assetId = randomUUID();
    const contentId = makeContentId(assetId);

    return {
      consumedStageId: source.stageId,
      signature: {
        ...input.signature,
        image: {
          ...image,
          assetId,
          contentId,
          height: baked.height,
          width: baked.width,
        },
      },
      write: {
        assetId,
        contentId,
        filename: toImageFilename(
          staged.filename,
          extensionForMediaType(baked.mediaType)
        ),
        height: baked.height,
        mediaType: baked.mediaType,
        renderedData: baked.bytes,
        size: baked.size,
        sourceData: staged.sourceBytes,
        width: baked.width,
      },
    };
  }

  const lookupAccountId =
    source.kind === "copy" ? source.sourceAccountId : input.accountId;

  const existingRow = yield* withDatabaseClient((database) =>
    database
      .select({
        contentId: signatureImages.contentId,
        filename: signatureImages.filename,
        height: signatureImages.height,
        id: signatureImages.id,
        sourceData: signatureImages.sourceData,
        width: signatureImages.width,
      })
      .from(signatureImages)
      .where(
        and(
          eq(signatureImages.accountEmail, lookupAccountId),
          eq(signatureImages.id, source.assetId)
        )
      )
      .limit(1)
      .all()
  ).pipe(
    Effect.map(([found]) => found),
    Effect.mapError(() => imageError("Could not load the signature image"))
  );

  if (existingRow === undefined) {
    return yield* imageError("Signature image is no longer available");
  }

  if (source.kind === "existing") {
    const previousSettings = yield* withDatabaseClient((database) =>
      database.query.accountSettings.findFirst({
        columns: { emailSignature: true },
        where: { accountEmail: input.accountId },
      })
    ).pipe(
      Effect.mapError(() => imageError("Could not load account settings"))
    );

    const previousSignature = decodeStoredEmailSignature(
      previousSettings?.emailSignature
    );

    const previousImage =
      previousSignature.mode === "structured"
        ? previousSignature.image
        : undefined;

    if (
      previousImage !== undefined &&
      previousImage.assetId === existingRow.id &&
      previousImage.frame === image.frame &&
      previousImage.size === image.size
    ) {
      return {
        signature: {
          ...input.signature,
          image: {
            ...image,
            assetId: existingRow.id,
            contentId: existingRow.contentId,
            height: existingRow.height,
            width: existingRow.width,
          },
        },
      };
    }
  }

  const sourceBytes = new Uint8Array(existingRow.sourceData);

  const baked = yield* Effect.tryPromise({
    catch: (error) =>
      error instanceof SignatureImageError
        ? error
        : imageError("Could not prepare the signature image"),
    try: () => bakeSignatureImage(sourceBytes, image.frame, image.size),
  });

  // Fresh row so any stashed or scheduled draft keeping the old asset stays intact.
  const assetId = randomUUID();
  const contentId = makeContentId(assetId);

  return {
    signature: {
      ...input.signature,
      image: {
        ...image,
        assetId,
        contentId,
        height: baked.height,
        width: baked.width,
      },
    },
    write: {
      assetId,
      contentId,
      filename: toImageFilename(
        existingRow.filename,
        extensionForMediaType(baked.mediaType)
      ),
      height: baked.height,
      mediaType: baked.mediaType,
      renderedData: baked.bytes,
      size: baked.size,
      sourceData: sourceBytes,
      width: baked.width,
    },
  };
});

export const insertSignatureImage = async (
  database: Pick<RemoteDatabaseClient, "insert">,
  accountEmail: string,
  write: PreparedSignatureImageWrite,
  createdAt: number
): Promise<void> => {
  await database
    .insert(signatureImages)
    .values({
      accountEmail,
      contentId: write.contentId,
      createdAt,
      filename: write.filename,
      height: write.height,
      id: write.assetId,
      mediaType: write.mediaType,
      renderedData: Buffer.from(write.renderedData),
      size: write.size,
      sourceData: Buffer.from(write.sourceData),
      width: write.width,
    })
    .run();
};

/**
 * Deletes `signature_images` rows for an account that are referenced neither
 * by its current signature setting nor by any saved or scheduled draft.
 */
export const pruneUnreferencedSignatureImagesInTransaction = async (
  database: Pick<RemoteDatabaseClient, "delete" | "select">,
  accountEmail: string
): Promise<void> => {
  const [settingsRow] = await database
    .select({ emailSignature: accountSettings.emailSignature })
    .from(accountSettings)
    .where(eq(accountSettings.accountEmail, accountEmail))
    .limit(1)
    .all();

  const draftRows = await database
    .select({ signatureSnapshot: mailDrafts.signatureSnapshot })
    .from(mailDrafts)
    .leftJoin(scheduledMessages, eq(scheduledMessages.draftId, mailDrafts.id))
    .where(
      and(
        eq(mailDrafts.accountEmail, accountEmail),
        or(
          isNull(scheduledMessages.status),
          ne(scheduledMessages.status, "sent")
        )
      )
    )
    .all();

  const retained = new Set<string>();

  if (settingsRow !== undefined) {
    const activeAssetId = getSignatureImageAssetId(
      decodeStoredEmailSignature(settingsRow.emailSignature)
    );

    if (activeAssetId !== undefined) {
      retained.add(activeAssetId);
    }
  }

  for (const draft of draftRows) {
    const assetId = draft.signatureSnapshot?.imageAssetId;

    if (assetId !== undefined && assetId.length > 0) {
      retained.add(assetId);
    }
  }

  if (retained.size === 0) {
    await database
      .delete(signatureImages)
      .where(eq(signatureImages.accountEmail, accountEmail))
      .run();

    return;
  }

  await database
    .delete(signatureImages)
    .where(
      and(
        eq(signatureImages.accountEmail, accountEmail),
        notInArray(signatureImages.id, [...retained])
      )
    )
    .run();
};

export const pruneUnreferencedSignatureImages = Effect.fn(
  "SignatureImages.pruneUnreferenced"
)(function* pruneUnreferencedSignatureImages(accountEmail: string) {
  yield* withDatabaseClient((database) =>
    database.transaction((transaction) =>
      pruneUnreferencedSignatureImagesInTransaction(transaction, accountEmail)
    )
  ).pipe(Effect.ignore);
});

export const forgetAccountSignatureImages = Effect.fn(
  "SignatureImages.forgetAccount"
)(function* forgetAccountSignatureImages(accountEmail: string) {
  yield* withDatabaseClient((database) =>
    database
      .delete(signatureImages)
      .where(eq(signatureImages.accountEmail, accountEmail))
      .run()
  ).pipe(
    Effect.mapError(() => imageError("Could not delete signature images"))
  );
});

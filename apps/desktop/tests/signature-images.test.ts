import { fileURLToPath } from "node:url";

import {
  applyDatabaseMigrations,
  createDatabaseClient,
  openDatabaseConnection,
} from "@repo/database/client";
import type {
  RemoteDatabaseClient,
  RemoteDatabaseExecute,
} from "@repo/database/remote-client";
import { createRemoteDatabaseClient } from "@repo/database/remote-client";
import { Effect } from "effect";
import sharp from "sharp";
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

import { discardMailDraft, saveMailDraft } from "../src/main/mail/mail-drafts";
import {
  listAccountSettings,
  updateAccountSettings,
} from "../src/main/settings/account-settings";
import {
  bakeSignatureImage,
  forgetAccountSignatureImages,
  loadSignatureImagePreview,
  MAX_SIGNATURE_RENDERED_BYTES,
  normalizeSignatureSourceBytes,
  pruneUnreferencedSignatureImages,
  resolveOutgoingSignature,
  signatureImageStaging,
} from "../src/main/settings/signature-images";
import { EMPTY_EMAIL_SIGNATURE } from "../src/shared/email-signature";
import type { StructuredEmailSignature } from "../src/shared/email-signature";
import { createEmailSignatureSnapshot } from "../src/shared/email-signature-render";
import { insertGmailAccount } from "./fixtures/mail-accounts";

const connection = openDatabaseConnection(":memory:");

applyDatabaseMigrations(
  createDatabaseClient(connection),
  fileURLToPath(new URL("../../../packages/database/drizzle", import.meta.url))
);

const executeRemoteQuery: RemoteDatabaseExecute = (
  query,
  parameters,
  method
) => {
  const statement = connection.prepare<unknown[], unknown[]>(query);

  if (method === "run") {
    statement.run(...parameters);

    return Promise.resolve([]);
  }

  return Promise.resolve(statement.raw(true).all(...parameters));
};

const remoteDatabase = createRemoteDatabaseClient(executeRemoteQuery);

vi.mock(import("../src/main/database"), async () => {
  const { DatabaseError } = await import("@repo/database/runtime");
  const { Effect: EffectModule } = await import("effect");

  return {
    withDatabaseClient: <A>(
      run: (database: RemoteDatabaseClient) => Promise<A>
    ) =>
      EffectModule.tryPromise({
        catch: (cause) => DatabaseError.new({ cause, reason: "query" }),
        try: () => run(remoteDatabase),
      }),
  };
});

vi.mock(import("../src/main/database-query"), async () => {
  const { DatabaseError } = await import("@repo/database/runtime");
  const { Effect: EffectModule } = await import("effect");

  return {
    withDatabaseClient: <A>(
      run: (database: RemoteDatabaseClient) => Promise<A>
    ) =>
      EffectModule.tryPromise({
        catch: (cause) => DatabaseError.new({ cause, reason: "query" }),
        try: () => run(remoteDatabase),
      }),
  };
});

vi.mock(import("../src/main/electron/renderer-events"), () => ({
  sendRendererEvent: vi.fn<() => void>(),
  sendRendererEventToEachWindow: vi.fn<() => void>(),
}));

const makeSolidPng = async (width: number, height: number) =>
  new Uint8Array(
    await sharp({
      create: {
        background: { alpha: 1, b: 220, g: 120, r: 40 },
        channels: 4,
        height,
        width,
      },
    })
      .png()
      .toBuffer()
  );

const countSignatureImages = (accountEmail: string): number => {
  // SAFETY: SQLite `SELECT count(*) AS total` always returns one row with numeric `total`.
  const row = connection
    .prepare(
      "SELECT count(*) AS total FROM signature_images WHERE account_email = ?"
    )
    .get(accountEmail) as { readonly total: number };

  return row.total;
};

const saveStagedWorkSignature = async (
  ownerId: number
): Promise<StructuredEmailSignature> => {
  const raw = await makeSolidPng(240, 240);

  const staged = await signatureImageStaging.stageBytes(
    ownerId,
    raw,
    "avatar.png"
  );

  const saved = await Effect.runPromise(
    updateAccountSettings(
      {
        accountId: "work@example.com",
        emailSignature: {
          ...EMPTY_EMAIL_SIGNATURE,
          image: {
            alt: "Work",
            assetId: staged.stageId,
            contentId: "preview@signature.kisa.email",
            frame: "circle",
            height: 56,
            size: "md",
            width: 56,
          },
          name: "Work Name",
        },
        signatureImageSource: { kind: "staged", stageId: staged.stageId },
      },
      ownerId
    )
  );

  const signature = saved.find(
    ({ accountId }) => accountId === "work@example.com"
  )?.emailSignature;

  if (signature?.mode !== "structured" || signature.image === undefined) {
    throw new Error("Expected saved structured signature with image");
  }

  return signature;
};

describe("signature images pipeline and lifecycle", () => {
  beforeEach(() => {
    signatureImageStaging.clear();
    connection.prepare("DELETE FROM scheduled_messages").run();
    connection.prepare("DELETE FROM mail_drafts").run();
    connection.prepare("DELETE FROM account_settings").run();
    connection.prepare("DELETE FROM signature_images").run();
    connection.prepare("DELETE FROM mail_accounts").run();
    insertGmailAccount(connection, "work@example.com");
    insertGmailAccount(connection, "personal@example.com");
  });

  afterAll(() => {
    connection.close();
  });

  it("normalizes SVG uploads to PNG and rejects non-images", async () => {
    const svg = Buffer.from(
      '<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24"><rect width="48" height="24" fill="#2563eb"/></svg>'
    );

    const normalized = await normalizeSignatureSourceBytes(svg);

    expect({
      hasSize: normalized.width > 0 && normalized.height > 0,
      mediaType: normalized.mediaType,
    }).toStrictEqual({ hasSize: true, mediaType: "image/png" });

    await expect(
      normalizeSignatureSourceBytes(Buffer.from("not an image"))
    ).rejects.toThrow("Use a PNG, JPEG, WebP, GIF, or SVG image");
  });

  it("bakes 2x Retina circular PNGs with transparent corners and aspect-preserving logos", async () => {
    const raw = await makeSolidPng(300, 180);
    const normalized = await normalizeSignatureSourceBytes(raw);

    const circle = await bakeSignatureImage(
      normalized.sourceBytes,
      "circle",
      "md"
    );

    const { data, info } = await sharp(circle.bytes)
      .ensureAlpha()
      .raw()
      .toBuffer({ resolveWithObject: true });

    const centerOffset = (56 * 112 + 56) * 4;
    const logo = await bakeSignatureImage(normalized.sourceBytes, "logo", "sm");

    expect({
      centerAlpha: data[centerOffset + 3],
      circleDisplay: { height: circle.height, width: circle.width },
      circlePixels: { height: info.height, width: info.width },
      circleUnderLimit: circle.size <= MAX_SIGNATURE_RENDERED_BYTES,
      cornerAlpha: data[3],
      logoHeight: logo.height,
      logoUnderLimit: logo.size <= MAX_SIGNATURE_RENDERED_BYTES,
      logoWiderThanTall: logo.width > logo.height,
    }).toStrictEqual({
      centerAlpha: 255,
      circleDisplay: { height: 56, width: 56 },
      circlePixels: { height: 112, width: 112 },
      circleUnderLimit: true,
      cornerAlpha: 0,
      logoHeight: 32,
      logoUnderLimit: true,
      logoWiderThanTall: true,
    });
  });

  it("rejects consuming another window's staged upload", async () => {
    const raw = await makeSolidPng(200, 200);
    const staged = await signatureImageStaging.stageBytes(7, raw, "avatar.png");

    await expect(
      Effect.runPromise(
        updateAccountSettings(
          {
            accountId: "work@example.com",
            emailSignature: {
              ...EMPTY_EMAIL_SIGNATURE,
              image: {
                alt: "Work",
                assetId: staged.stageId,
                contentId: "preview@signature.kisa.email",
                frame: "circle",
                height: 56,
                size: "md",
                width: 56,
              },
              name: "Work Name",
            },
            signatureImageSource: { kind: "staged", stageId: staged.stageId },
          },
          99
        )
      )
    ).rejects.toMatchObject({
      message: "The selected image expired; please choose it again",
    });
  });

  it("preserves draft-referenced signature images across updates and prunes once discarded", async () => {
    const workSignature = await saveStagedWorkSignature(7);
    const { image: firstImage } = workSignature;

    if (firstImage === undefined) {
      throw new Error("Expected saved image");
    }

    const firstAssetId = firstImage.assetId;
    const firstContentId = firstImage.contentId;

    const draftSnapshot = createEmailSignatureSnapshot(
      "work@example.com",
      workSignature
    );

    await Effect.runPromise(
      saveMailDraft(
        {
          accountId: "work@example.com",
          attachments: [],
          bcc: [],
          body: { html: "<p>Hello</p>", text: "Hello" },
          cc: [],
          id: "draft-with-sig",
          kind: "new",
          signature: draftSnapshot,
          subject: "Hi",
          to: ["friend@example.com"],
        },
        7
      )
    );

    await Effect.runPromise(
      updateAccountSettings(
        {
          accountId: "work@example.com",
          emailSignature: {
            ...workSignature,
            image: {
              ...firstImage,
              frame: "rounded",
              size: "lg",
            },
          },
          signatureImageSource: { assetId: firstAssetId, kind: "existing" },
        },
        7
      )
    );

    const countWhileDraftAlive = countSignatureImages("work@example.com");

    const resolved = await Effect.runPromise(
      resolveOutgoingSignature(
        "work@example.com",
        { html: "<p>Hello</p>", text: "Hello" },
        draftSnapshot
      )
    );

    await Effect.runPromise(
      discardMailDraft({
        accountId: "work@example.com",
        draftId: "draft-with-sig",
      })
    );

    expect({
      afterDiscardCount: countSignatureImages("work@example.com"),
      attachedCid: resolved.attachment?.contentId,
      countWhileDraftAlive,
      hasCidHtml: resolved.body.html.includes(`src="cid:${firstContentId}"`),
    }).toStrictEqual({
      afterDiscardCount: 1,
      attachedCid: firstContentId,
      countWhileDraftAlive: 2,
      hasCidHtml: true,
    });

    await expect(
      Effect.runPromise(
        resolveOutgoingSignature(
          "personal@example.com",
          { html: "<p>Hello</p>", text: "Hello" },
          draftSnapshot
        )
      )
    ).rejects.toMatchObject({
      message: "The signature does not match its account",
    });
  });

  it("copies signature images independently across accounts and isolates cleanup", async () => {
    const workSignature = await saveStagedWorkSignature(7);
    const workAssetId = workSignature.image?.assetId ?? "";

    const copiedSettings = await Effect.runPromise(
      updateAccountSettings(
        {
          accountId: "personal@example.com",
          emailSignature: { ...workSignature, name: "Personal Name" },
          signatureImageSource: {
            assetId: workAssetId,
            kind: "copy",
            sourceAccountId: "work@example.com",
          },
        },
        7
      )
    );

    const personalSignature = copiedSettings.find(
      ({ accountId }) => accountId === "personal@example.com"
    )?.emailSignature;

    const personalAssetId =
      personalSignature?.mode === "structured"
        ? personalSignature.image?.assetId
        : undefined;

    await expect(
      Effect.runPromise(
        loadSignatureImagePreview({
          accountId: "personal@example.com",
          assetId: workAssetId,
          variant: "rendered",
        })
      )
    ).rejects.toMatchObject({
      message: "Signature image is no longer available",
    });

    await Effect.runPromise(
      updateAccountSettings({
        accountId: "work@example.com",
        emailSignature: EMPTY_EMAIL_SIGNATURE,
      })
    );

    const countsAfterWorkClear = {
      personal: countSignatureImages("personal@example.com"),
      work: countSignatureImages("work@example.com"),
    };

    await Effect.runPromise(
      forgetAccountSignatureImages("personal@example.com")
    );
    await Effect.runPromise(
      pruneUnreferencedSignatureImages("work@example.com")
    );

    const listed = await Effect.runPromise(listAccountSettings());

    expect({
      countsAfterWorkClear,
      differentAssetIds:
        personalAssetId !== undefined && personalAssetId !== workAssetId,
      personalAfterDisconnect: countSignatureImages("personal@example.com"),
      workStoredEmpty: listed.find(
        ({ accountId }) => accountId === "work@example.com"
      )?.emailSignature,
    }).toStrictEqual({
      countsAfterWorkClear: { personal: 1, work: 0 },
      differentAssetIds: true,
      personalAfterDisconnect: 0,
      workStoredEmpty: EMPTY_EMAIL_SIGNATURE,
    });
  });
});

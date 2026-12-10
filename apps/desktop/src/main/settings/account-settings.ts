import { accountSettings } from "@repo/database/schemas";
import { eq } from "drizzle-orm";
import { Effect, Schema } from "effect";

import {
  decodeStoredEmailSignature,
  normalizeEmailSignature,
} from "../../shared/email-signature";
import { SETTINGS_ACCOUNT_SETTINGS_CHANGED_CHANNEL } from "../../shared/ipc/channels";
import type {
  AccountSettings,
  AccountSettingsReply,
  AccountSettingsUpdateRequest,
} from "../../shared/ipc/settings";
import {
  AccountSettingsReply as AccountSettingsReplySchema,
  DEFAULT_ACCOUNT_SETTINGS,
} from "../../shared/ipc/settings";
import { withDatabaseClient } from "../database";
import { sendRendererEvent } from "../electron/renderer-events";
import {
  insertSignatureImage,
  prepareSignatureImageForSave,
  pruneUnreferencedSignatureImagesInTransaction,
  signatureImageStaging,
} from "./signature-images";
import type { PreparedSignatureImageWrite } from "./signature-images";

// oxlint-disable-next-line unicorn/throw-new-error
class AccountSettingsError extends Schema.TaggedError<
  AccountSettingsError,
  { readonly brand: unique symbol }
>()("AccountSettingsError", { message: Schema.String }) {}

export const notifyAccountSettingsChanged = (
  reply: AccountSettingsReply
): void => {
  sendRendererEvent(
    SETTINGS_ACCOUNT_SETTINGS_CHANGED_CHANNEL,
    AccountSettingsReplySchema,
    reply
  );
};

export const isAutomaticCategorizationEnabled = Effect.fn(
  "isAutomaticCategorizationEnabled"
)(function* isAutomaticCategorizationEnabled(accountId: string) {
  const settings = yield* withDatabaseClient((database) =>
    database.query.accountSettings.findFirst({
      columns: { categorizationEnabled: true },
      where: { accountEmail: accountId },
    })
  ).pipe(
    Effect.mapError(
      () =>
        new AccountSettingsError({
          message: "Could not load account settings",
        })
    )
  );

  return settings?.categorizationEnabled === true;
});

// Only accounts that changed a default have a row, so the renderer fills in the
// defaults for everything this list leaves out.
export const listAccountSettings = Effect.fn("listAccountSettings")(
  function* listAccountSettings() {
    const rows = yield* withDatabaseClient((database) =>
      database.query.accountSettings.findMany()
    ).pipe(
      Effect.mapError(
        () =>
          new AccountSettingsError({
            message: "Could not load account settings",
          })
      )
    );

    return rows.map(
      (row) =>
        ({
          accountId: row.accountEmail,
          categorizationEnabled: row.categorizationEnabled,
          emailSignature: decodeStoredEmailSignature(row.emailSignature),
          notificationsEnabled: row.notificationsEnabled,
          showSystemLabels: row.showSystemLabels,
        }) satisfies AccountSettings
    );
  }
);

export const updateAccountSettings = Effect.fn("updateAccountSettings")(
  function* updateAccountSettings(
    request: AccountSettingsUpdateRequest,
    ownerWebContentsId?: number
  ) {
    const now = Date.now();
    let setting;
    let imageWrite: PreparedSignatureImageWrite | undefined;
    let consumedStageId: string | undefined;
    let shouldPruneSignatureImages = false;

    if ("categorizationEnabled" in request) {
      setting = { categorizationEnabled: request.categorizationEnabled };
    } else if ("emailSignature" in request) {
      shouldPruneSignatureImages = true;
      const normalized = normalizeEmailSignature(request.emailSignature);

      if (normalized.mode === "structured" && normalized.image !== undefined) {
        const prepared = yield* prepareSignatureImageForSave({
          accountId: request.accountId,
          imageSource: request.signatureImageSource,
          ownerWebContentsId,
          signature: normalized,
        }).pipe(
          Effect.mapError(
            (error) => new AccountSettingsError({ message: error.message })
          )
        );

        const { consumedStageId: stagedId, signature, write } = prepared;
        consumedStageId = stagedId;
        imageWrite = write;
        setting = {
          emailSignature: normalizeEmailSignature(signature),
        };
      } else {
        setting = { emailSignature: normalized };
      }
    } else if ("notificationsEnabled" in request) {
      setting = { notificationsEnabled: request.notificationsEnabled };
    } else {
      setting = { showSystemLabels: request.showSystemLabels };
    }

    yield* withDatabaseClient((database) =>
      database.transaction(async (transaction) => {
        if (imageWrite !== undefined) {
          await insertSignatureImage(
            transaction,
            request.accountId,
            imageWrite,
            now
          );
        }

        await transaction
          .insert(accountSettings)
          .values({
            accountEmail: request.accountId,
            ...DEFAULT_ACCOUNT_SETTINGS,
            ...setting,
            updatedAt: now,
          })
          .onConflictDoUpdate({
            set: {
              ...setting,
              updatedAt: now,
            },
            target: accountSettings.accountEmail,
          })
          .run();

        if (shouldPruneSignatureImages) {
          await pruneUnreferencedSignatureImagesInTransaction(
            transaction,
            request.accountId
          );
        }
      })
    ).pipe(
      Effect.mapError(
        () =>
          new AccountSettingsError({
            message: "Could not save account settings",
          })
      )
    );

    if (consumedStageId !== undefined && ownerWebContentsId !== undefined) {
      signatureImageStaging.delete(ownerWebContentsId, consumedStageId);
    }

    const settings = yield* listAccountSettings();

    notifyAccountSettingsChanged({ data: settings, ok: true });

    return settings;
  }
);

export const forgetAccountSettings = Effect.fn("forgetAccountSettings")(
  function* forgetAccountSettings(accountId: string) {
    yield* withDatabaseClient((database) =>
      database
        .delete(accountSettings)
        .where(eq(accountSettings.accountEmail, accountId))
        .run()
    ).pipe(
      Effect.mapError(
        () =>
          new AccountSettingsError({
            message: "Could not delete account settings",
          })
      )
    );
  }
);

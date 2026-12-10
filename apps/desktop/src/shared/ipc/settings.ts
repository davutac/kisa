import * as Schema from "effect/Schema";

import { EmailSignature, EMPTY_EMAIL_SIGNATURE } from "../email-signature";
import { IpcReply } from "./reply";

export const AccountSettings = Schema.Struct({
  accountId: Schema.String,
  /** Whether brand-new conversations may be categorized once in the background. */
  categorizationEnabled: Schema.Boolean,
  /** Per-account email signature inserted into new messages and optionally replies. */
  emailSignature: EmailSignature,
  /** Whether newly synced unread Inbox messages may produce an OS alert. */
  notificationsEnabled: Schema.Boolean,
  /** System labels (INBOX, UNREAD, STARRED, …) shown next to threads. */
  showSystemLabels: Schema.Boolean,
});

export type AccountSettings = typeof AccountSettings.Type;

/** Accounts without a stored row behave as if they had these settings. */
export const DEFAULT_ACCOUNT_SETTINGS = {
  categorizationEnabled: false,
  emailSignature: EMPTY_EMAIL_SIGNATURE,
  notificationsEnabled: true,
  showSystemLabels: true,
} as const satisfies Omit<AccountSettings, "accountId">;

export const SignatureImageSource = Schema.Union([
  Schema.Struct({
    assetId: Schema.NonEmptyString,
    kind: Schema.Literal("existing"),
  }),
  Schema.Struct({
    kind: Schema.Literal("staged"),
    stageId: Schema.NonEmptyString,
  }),
  Schema.Struct({
    assetId: Schema.NonEmptyString,
    kind: Schema.Literal("copy"),
    sourceAccountId: Schema.NonEmptyString,
  }),
]);

export type SignatureImageSource = typeof SignatureImageSource.Type;

export const AccountSettingsUpdateRequest = Schema.Union([
  Schema.Struct({
    accountId: Schema.NonEmptyString,
    categorizationEnabled: Schema.Boolean,
  }),
  Schema.Struct({
    accountId: Schema.NonEmptyString,
    emailSignature: EmailSignature,
    signatureImageSource: Schema.optional(SignatureImageSource),
  }),
  Schema.Struct({
    accountId: Schema.NonEmptyString,
    notificationsEnabled: Schema.Boolean,
  }),
  Schema.Struct({
    accountId: Schema.NonEmptyString,
    showSystemLabels: Schema.Boolean,
  }),
]);

export type AccountSettingsUpdateRequest =
  typeof AccountSettingsUpdateRequest.Type;

export const AccountSettingsReply = IpcReply(Schema.Array(AccountSettings));

export type AccountSettingsReply = typeof AccountSettingsReply.Type;

export const SignatureImageStageRequest = Schema.Struct({
  filePath: Schema.NonEmptyString,
});

export type SignatureImageStageRequest = typeof SignatureImageStageRequest.Type;

export const SignatureImageStageResult = Schema.Struct({
  mediaType: Schema.NonEmptyString,
  naturalHeight: Schema.Int.check(Schema.isGreaterThan(0)),
  naturalWidth: Schema.Int.check(Schema.isGreaterThan(0)),
  previewBytes: Schema.Uint8Array,
  stageId: Schema.NonEmptyString,
});

export type SignatureImageStageResult = typeof SignatureImageStageResult.Type;

export const SignatureImageStageReply = IpcReply(SignatureImageStageResult);

export type SignatureImageStageReply = typeof SignatureImageStageReply.Type;

export const SignatureImagePreviewRequest = Schema.Struct({
  accountId: Schema.NonEmptyString,
  assetId: Schema.NonEmptyString,
  variant: Schema.Literals(["rendered", "source"]),
});

export type SignatureImagePreviewRequest =
  typeof SignatureImagePreviewRequest.Type;

export const SignatureImagePreviewResult = Schema.Struct({
  bytes: Schema.Uint8Array,
  height: Schema.Int.check(Schema.isGreaterThan(0)),
  mediaType: Schema.NonEmptyString,
  width: Schema.Int.check(Schema.isGreaterThan(0)),
});

export type SignatureImagePreviewResult =
  typeof SignatureImagePreviewResult.Type;

export const SignatureImagePreviewReply = IpcReply(SignatureImagePreviewResult);

export type SignatureImagePreviewReply = typeof SignatureImagePreviewReply.Type;

export const DatabaseRecoveryKeyExportOutcome = Schema.Literals([
  "cancelled",
  "saved",
]);

export type DatabaseRecoveryKeyExportOutcome =
  typeof DatabaseRecoveryKeyExportOutcome.Type;

export const DatabaseRecoveryKeyExportReply = IpcReply(
  DatabaseRecoveryKeyExportOutcome
);

export type DatabaseRecoveryKeyExportReply =
  typeof DatabaseRecoveryKeyExportReply.Type;

export const DatabaseImportOutcome = Schema.Literal("restart-pending");

export type DatabaseImportOutcome = typeof DatabaseImportOutcome.Type;

export const DatabaseImportReply = IpcReply(DatabaseImportOutcome);

export type DatabaseImportReply = typeof DatabaseImportReply.Type;

export const DatabaseImportSession = Schema.Struct({
  sessionId: Schema.NonEmptyString,
});

export type DatabaseImportSession = typeof DatabaseImportSession.Type;

export const DatabaseImportSessionReply = IpcReply(DatabaseImportSession);

export type DatabaseImportSessionReply = typeof DatabaseImportSessionReply.Type;

export const DatabaseImportFileKind = Schema.Literals([
  "database",
  "recovery-key",
]);

export type DatabaseImportFileKind = typeof DatabaseImportFileKind.Type;

export const DatabaseImportFileSelectionRequest = Schema.Struct({
  kind: DatabaseImportFileKind,
  sessionId: Schema.NonEmptyString,
});

export type DatabaseImportFileSelectionRequest =
  typeof DatabaseImportFileSelectionRequest.Type;

export const DatabaseImportDroppedFileRequest = Schema.Struct({
  filePath: Schema.NonEmptyString,
  kind: DatabaseImportFileKind,
  sessionId: Schema.NonEmptyString,
});

export type DatabaseImportDroppedFileRequest =
  typeof DatabaseImportDroppedFileRequest.Type;

export const DatabaseImportFileSelection = Schema.Struct({
  fileName: Schema.NonEmptyString,
});

export type DatabaseImportFileSelection =
  typeof DatabaseImportFileSelection.Type;

export const DatabaseImportFileSelectionReply = IpcReply(
  Schema.NullOr(DatabaseImportFileSelection)
);

export type DatabaseImportFileSelectionReply =
  typeof DatabaseImportFileSelectionReply.Type;

export const DatabaseImportCancelReply = IpcReply(Schema.Void);

export type DatabaseImportCancelReply = typeof DatabaseImportCancelReply.Type;

/**
 * Whether an import is running or waiting for a restart, and what restarting
 * will do: a development build can only quit. It carries no path or name.
 */
export const DatabaseImportStatus = Schema.Struct({
  restart: Schema.Literals(["quit", "relaunch"]),
  state: Schema.Literals(["importing", "none", "restart-pending"]),
});

export type DatabaseImportStatus = typeof DatabaseImportStatus.Type;

export const DatabaseImportStatusReply = IpcReply(DatabaseImportStatus);

export type DatabaseImportStatusReply = typeof DatabaseImportStatusReply.Type;

export const DatabaseImportDiscardReply = IpcReply(Schema.Void);

export type DatabaseImportDiscardReply = typeof DatabaseImportDiscardReply.Type;

export const DatabaseImportRestartReply = IpcReply(Schema.Void);

export type DatabaseImportRestartReply = typeof DatabaseImportRestartReply.Type;

export const DatabaseImportProgress = Schema.Literals([
  "copying",
  "validating",
  "preparing",
  "ready",
]);

export type DatabaseImportProgress = typeof DatabaseImportProgress.Type;

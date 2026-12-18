// oxlint-disable oxc/no-barrel-file
export { accountSettings } from "./account-settings";

export type {
  StoredEmailSignature,
  StoredFreeformEmailSignature,
  StoredLegacyEmailSignature,
  StoredSignatureImage,
  StoredSignatureItem,
  StoredStructuredEmailSignature,
} from "./account-settings";

export { aiSettings } from "./ai-settings";

export { composerTemplates } from "./composer-templates";

export { mailAccounts } from "./mail-accounts";

export { mailDrafts } from "./mail-drafts";

export type {
  MailDraftKind,
  StoredMailDraftAttachment,
  StoredMailDraftSignatureSnapshot,
} from "./mail-drafts";

export { mailLabels } from "./mail-labels";

export { mailInlineImages } from "./mail-inline-images";

export { mailMailboxes } from "./mail-mailboxes";

export { mailMessageLocations } from "./mail-message-locations";

export { mailBodyCodes, mailMessages } from "./mail-messages";

export type { StoredMailAttachment, StoredMailHeader } from "./mail-messages";

export { mailSenderBrands } from "./mail-sender-brands";

export { mailThreads } from "./mail-threads";

export { mailTrustedImageSenders } from "./mail-trusted-image-senders";

export { scheduledMessages } from "./scheduled-messages";

export type {
  ScheduledMessageAttentionReason,
  ScheduledMessageStatus,
} from "./scheduled-messages";

export { signatureImages } from "./signature-images";

export { test } from "./test";

import type { RemoteDatabaseClient } from "@repo/database/remote-client";
import { mailDrafts } from "@repo/database/schemas";
import type {
  StoredMailDraftAttachment,
  StoredMailDraftSignatureSnapshot,
} from "@repo/database/schemas";

import type { MailDraftInput } from "../../shared/ipc/mail";

const toStoredSignature = (
  draft: MailDraftInput
): StoredMailDraftSignatureSnapshot | null => {
  if (draft.signature === undefined) {
    return null;
  }

  const stored: StoredMailDraftSignatureSnapshot = {
    accountId: draft.signature.accountId,
    html: draft.signature.html,
    text: draft.signature.text,
  };

  if (
    draft.signature.imageAssetId !== undefined &&
    draft.signature.imageContentId !== undefined
  ) {
    return {
      ...stored,
      imageAssetId: draft.signature.imageAssetId,
      imageContentId: draft.signature.imageContentId,
    };
  }

  return stored;
};

export const toScheduledDraftValues = (
  draft: MailDraftInput,
  attachments: readonly StoredMailDraftAttachment[],
  createdAt: number,
  updatedAt: number
): typeof mailDrafts.$inferInsert => ({
  accountEmail: draft.accountId ?? null,
  attachments,
  bcc: draft.bcc,
  bodyHtml: draft.body.html,
  bodyText: draft.body.text,
  cc: draft.cc,
  createdAt,
  id: draft.id,
  kind: draft.kind,
  messageId: draft.messageId,
  signatureRemoved: draft.signatureRemoved === true,
  signatureSnapshot: toStoredSignature(draft),
  subject: draft.subject,
  threadId: draft.threadId,
  to: draft.to,
  updatedAt,
});

export const upsertScheduledDraft = async (
  database: Pick<RemoteDatabaseClient, "insert">,
  values: typeof mailDrafts.$inferInsert
): Promise<void> => {
  await database
    .insert(mailDrafts)
    .values(values)
    .onConflictDoUpdate({
      set: {
        accountEmail: values.accountEmail,
        attachments: values.attachments,
        bcc: values.bcc,
        bodyHtml: values.bodyHtml,
        bodyText: values.bodyText,
        cc: values.cc,
        kind: values.kind,
        messageId: values.messageId,
        signatureRemoved: values.signatureRemoved,
        signatureSnapshot: values.signatureSnapshot,
        subject: values.subject,
        threadId: values.threadId,
        to: values.to,
        updatedAt: values.updatedAt,
      },
      target: mailDrafts.id,
    })
    .run();
};

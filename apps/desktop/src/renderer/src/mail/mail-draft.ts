import type { EmailRecipients } from "@/components/mail/email-recipient-fields";
import {
  EMPTY_EMAIL_SIGNATURE,
  shouldIncludeSignatureForDraftKind,
} from "@/shared/email-signature";
import type { EmailSignature } from "@/shared/email-signature";
import { createEmailSignatureSnapshot } from "@/shared/email-signature-render";
import type {
  MailDraftInput,
  MailDraftKind,
  MailDraftSignature,
} from "@/shared/ipc/mail";

const toMailDraftInputSnapshot = (draft: MailDraftInput): MailDraftInput => ({
  accountId: draft.accountId,
  attachments: draft.attachments,
  bcc: draft.bcc,
  body: draft.body,
  cc: draft.cc,
  id: draft.id,
  kind: draft.kind,
  messageId: draft.messageId,
  signature: draft.signature,
  signatureRemoved: draft.signatureRemoved === true ? true : undefined,
  subject: draft.subject,
  threadId: draft.threadId,
  to: draft.to,
});

export const areMailDraftInputsEqual = (
  left: MailDraftInput,
  right: MailDraftInput
): boolean =>
  JSON.stringify(toMailDraftInputSnapshot(left)) ===
  JSON.stringify(toMailDraftInputSnapshot(right));

const sameAddresses = (
  left: readonly string[],
  right: readonly string[]
): boolean =>
  left.length === right.length &&
  left.every((address, index) => address === right[index]);

const isDraftBodyEmpty = (draft: MailDraftInput): boolean =>
  draft.body.text.trim().length === 0;

export const createDraftSignatureForKind = (
  accountId: string,
  configuredSignature: EmailSignature,
  kind: MailDraftKind
): MailDraftSignature | undefined =>
  shouldIncludeSignatureForDraftKind(configuredSignature, kind)
    ? createEmailSignatureSnapshot(accountId, configuredSignature)
    : undefined;

export const toMailDraftComposerValue = (draft: MailDraftInput) => ({
  html: draft.body.html,
  isEmpty: isDraftBodyEmpty(draft),
  text: draft.body.text,
});

export const updateMailDraftBody = (
  draft: MailDraftInput,
  body: MailDraftInput["body"]
): MailDraftInput => ({
  ...draft,
  body,
});

export const getDraftBodyPreview = (text: string): string =>
  text.trim().replaceAll(/\s+/gu, " ");

export const getDraftResumeFocusTarget = (
  draft: MailDraftInput
): "message" | "subject" | "to" => {
  if (draft.to.length === 0) {
    return "to";
  }

  if (draft.subject.trim().length === 0) {
    return "subject";
  }

  return "message";
};

export const isNewMailDraftEmpty = (draft: MailDraftInput): boolean =>
  draft.attachments.length === 0 &&
  draft.bcc.length === 0 &&
  draft.cc.length === 0 &&
  isDraftBodyEmpty(draft) &&
  draft.subject.trim().length === 0 &&
  draft.to.length === 0;

export const getNewMailStashCommandAction = (
  draft: MailDraftInput,
  hasStashes: boolean
): "none" | "open-picker" | "stash" => {
  if (!isNewMailDraftEmpty(draft)) {
    return "stash";
  }

  return hasStashes ? "open-picker" : "none";
};

export const isThreadMailDraftEmpty = (
  draft: MailDraftInput,
  initialRecipients: EmailRecipients
): boolean =>
  draft.attachments.length === 0 &&
  isDraftBodyEmpty(draft) &&
  draft.subject.trim().length === 0 &&
  sameAddresses(draft.bcc, initialRecipients.bcc) &&
  sameAddresses(draft.cc, initialRecipients.cc) &&
  sameAddresses(draft.to, initialRecipients.to);

export const createNewMailDraft = (
  accountId?: string,
  configuredSignature: EmailSignature = EMPTY_EMAIL_SIGNATURE
): MailDraftInput => {
  const signature =
    accountId === undefined
      ? undefined
      : createDraftSignatureForKind(accountId, configuredSignature, "new");

  const draft = {
    attachments: [],
    bcc: [],
    body: { html: "", text: "" },
    cc: [],
    id: crypto.randomUUID(),
    kind: "new",
    signature,
    subject: "",
    to: [],
  } as const;

  return accountId === undefined ? draft : { ...draft, accountId };
};

export const createThreadMailDraft = (input: {
  readonly accountId: string;
  readonly action: Exclude<MailDraftKind, "new">;
  readonly messageId: string;
  readonly recipients: EmailRecipients;
  readonly signature?: EmailSignature;
  readonly threadId: string;
}): MailDraftInput => {
  const signature = createDraftSignatureForKind(
    input.accountId,
    input.signature ?? EMPTY_EMAIL_SIGNATURE,
    input.action
  );

  return {
    accountId: input.accountId,
    attachments: [],
    bcc: input.recipients.bcc,
    body: { html: "", text: "" },
    cc: input.recipients.cc,
    id: crypto.randomUUID(),
    kind: input.action,
    messageId: input.messageId,
    signature,
    subject: "",
    threadId: input.threadId,
    to: input.recipients.to,
  };
};

export const changeNewMailDraftAccount = (
  draft: MailDraftInput,
  accountId: string,
  configuredSignature: EmailSignature
): MailDraftInput => {
  const signature =
    draft.signatureRemoved === true
      ? undefined
      : createDraftSignatureForKind(accountId, configuredSignature, "new");

  return {
    ...draft,
    accountId,
    signature,
  };
};

export const removeDraftSignature = (draft: MailDraftInput): MailDraftInput => {
  const { signature: _removed, ...rest } = draft;

  return {
    ...rest,
    signatureRemoved: true,
  };
};

export const restoreDraftSignature = (
  draft: MailDraftInput,
  configuredSignature: EmailSignature
): MailDraftInput => {
  if (draft.accountId === undefined) {
    return draft;
  }

  const signature = createEmailSignatureSnapshot(
    draft.accountId,
    configuredSignature
  );

  const { signatureRemoved: _cleared, ...rest } = draft;

  return {
    ...rest,
    signature,
  };
};

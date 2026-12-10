import { Effect, Schema } from "effect";

import { MailOutgoingSubject } from "../../shared/ipc/mail";
import type { MailDraftInput } from "../../shared/ipc/mail";
import type { ScheduledMailKey } from "../../shared/ipc/scheduled-mail";
import { parseMailbox } from "./mail-address";
import { scheduledMailError } from "./scheduled-mail-error";

const isOutgoingSubject = Schema.is(MailOutgoingSubject);

export const isValidScheduledDraft = (
  key: ScheduledMailKey,
  draft: MailDraftInput
): boolean =>
  draft.id === key.draftId &&
  draft.accountId === key.accountId &&
  draft.kind === "new" &&
  draft.threadId === undefined &&
  draft.messageId === undefined &&
  (draft.signature === undefined ||
    (draft.signature.accountId === key.accountId &&
      draft.signatureRemoved !== true &&
      (draft.signature.html.trim().length > 0 ||
        draft.signature.text.trim().length > 0)));

export const normalizeValidScheduledDeliveryDraft = Effect.fn(
  "ScheduledMailDraftValidation.normalize"
)(function* normalizeValidScheduledDeliveryDraft(
  key: ScheduledMailKey,
  draft: MailDraftInput
) {
  if (!isValidScheduledDraft(key, draft)) {
    return yield* scheduledMailError(
      "The scheduled draft does not match its account"
    );
  }

  const recipients = [...draft.to, ...draft.cc, ...draft.bcc];

  if (recipients.length === 0) {
    return yield* scheduledMailError(
      "Add at least one recipient before scheduling"
    );
  }

  const invalidRecipient = recipients.find(
    (recipient) => parseMailbox(recipient) === undefined
  );

  if (invalidRecipient !== undefined) {
    return yield* scheduledMailError(
      `Invalid recipient address: ${invalidRecipient}`
    );
  }

  const subject = draft.subject.trim();

  if (subject.length === 0) {
    return yield* scheduledMailError("Add a subject before scheduling");
  }

  if (!isOutgoingSubject(subject)) {
    return yield* scheduledMailError("The subject is too long");
  }

  if (draft.body.text.trim().length === 0) {
    return yield* scheduledMailError("Add a message before scheduling");
  }

  return subject === draft.subject ? draft : { ...draft, subject };
});

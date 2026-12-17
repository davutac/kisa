import { MAIL_COPY_ONE_TIME_CODE_CHANNEL } from "../../../shared/ipc/channels";
import {
  MailThreadMutationReply,
  MailThreadRequest,
} from "../../../shared/ipc/mail";
import { copyThreadCode } from "../../mail/engine/copy-thread-code";
import { inAccountEngine } from "../../mail/engine/mail-engine";
import { makeIpcMethod } from "../desktop-ipc";
import { toIpcReply } from "../reply";

const failure = "Could not copy one-time code";

export const copyOneTimeCode = makeIpcMethod({
  channel: MAIL_COPY_ONE_TIME_CODE_CHANNEL,
  handler: (request) =>
    toIpcReply(
      inAccountEngine(request.accountId, copyThreadCode(request)),
      failure
    ),
  payload: MailThreadRequest,
  result: MailThreadMutationReply,
});

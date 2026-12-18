import { Effect, Schema } from "effect";
import { clipboard } from "electron";

import type { MailThreadRequest } from "../../../shared/ipc/mail";
import { MailDatabase } from "./mail-database";
import { readThreadCode } from "./mail-reads";

// oxlint-disable-next-line unicorn/throw-new-error
class MailCodeError extends Schema.TaggedError<
  MailCodeError,
  { readonly brand: unique symbol }
>()("MailCodeError", { message: Schema.String }) {}

const failure = "Could not copy one-time code";

export const copyThreadCode = Effect.fn("Mail.copyOneTimeCode")(
  function* copyCode(request: MailThreadRequest) {
    const database = yield* MailDatabase;

    const code = yield* database.use(failure, (client) =>
      readThreadCode(client, request)
    );

    if (code === undefined) {
      return yield* new MailCodeError({
        message: "One-time code is unavailable",
      });
    }

    yield* Effect.tryPromise({
      try: () => clipboard.writeText(code),
      catch: () => new MailCodeError({ message: failure }),
    });
  }
);

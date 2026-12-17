import { mailMessages, mailThreads } from "@repo/database/schemas";
import type { MailStoreError, MailTransportError } from "@repo/mail/errors";
import { MessageId } from "@repo/mail/ids";
import type { AccountId } from "@repo/mail/ids";
import { MailEngineStore } from "@repo/mail/store";
import type { BodyCandidate, ThreadChanges } from "@repo/mail/store";
import { and, eq, inArray } from "drizzle-orm";
import { Effect } from "effect";
import { Notification } from "electron";

import { isAutomaticCategorizationEnabled } from "../../settings/account-settings";
import { showNewMailNotifications } from "../new-mail-notifications";
import type { ArrivalActions } from "../new-mail-notifications";
import { publishNewMailThreads } from "../new-thread-events";
import { getSenderBrand, hasCachedSenderBrand } from "../sender-brand";
import { MailDatabase } from "./mail-database";
import { readNotificationMessages } from "./mail-reads";
import type { NewMailNotificationMessage } from "./mail-reads";

/**
 * A logo only from the cache, checked against the message's own
 * authentication headers: a notification never contacts the sender.
 */
const resolveSenderBrand = Effect.fn("MailArrivals.resolveSenderBrand")(
  function* resolveSenderBrand(message: NewMailNotificationMessage) {
    if (!(yield* hasCachedSenderBrand(message.fromAddress))) {
      return null;
    }

    const database = yield* MailDatabase;

    const row = yield* database.use("Could not load a sender", (db) =>
      db.query.mailMessages.findFirst({
        columns: { headers: true },
        where: { accountId: message.accountId, messageId: message.messageId },
      })
    );

    return yield* getSenderBrand({
      allowDiscovery: false,
      from: message.fromAddress,
      headers: row?.headers ?? [],
    });
  }
);

/**
 * Inbox conversations that every arrived message belongs to and that had no
 * message before: the new conversations automatic categorization looks at.
 */
const newInboxThreads = Effect.fn("MailArrivals.newInboxThreads")(
  function* newInboxThreads(accountId: string, arrived: readonly MessageId[]) {
    const database = yield* MailDatabase;

    return yield* database.use("Could not load new mail", async (db) => {
      const messages = await db
        .select({ threadId: mailMessages.threadId })
        .from(mailMessages)
        .where(
          and(
            eq(mailMessages.accountId, accountId),
            inArray(mailMessages.messageId, [...arrived])
          )
        )
        .all();

      const arrivedPerThread = new Map<string, number>();

      for (const { threadId } of messages) {
        arrivedPerThread.set(
          threadId,
          (arrivedPerThread.get(threadId) ?? 0) + 1
        );
      }

      if (arrivedPerThread.size === 0) {
        return [];
      }

      const threads = await db
        .select({
          isInInbox: mailThreads.isInInbox,
          messageCount: mailThreads.messageCount,
          threadId: mailThreads.threadId,
        })
        .from(mailThreads)
        .where(
          and(
            eq(mailThreads.accountId, accountId),
            inArray(mailThreads.threadId, [...arrivedPerThread.keys()])
          )
        )
        .all();

      return threads
        .filter(
          (thread) =>
            thread.isInInbox &&
            thread.messageCount === arrivedPerThread.get(thread.threadId)
        )
        .map((thread) => thread.threadId);
    });
  }
);

interface ArrivalSource<R> {
  readonly accountId: AccountId;
  readonly fetch: (
    candidates: readonly BodyCandidate[]
  ) => Effect.Effect<
    ThreadChanges | undefined,
    MailStoreError | MailTransportError,
    R
  >;
  readonly publish: (
    accountId: string,
    changes: ThreadChanges
  ) => Effect.Effect<void, MailStoreError, MailDatabase>;
}

/** Fetch at most one alert batch, outside the cache lock. */
const notifyArrivals = Effect.fn("MailArrivals.notify")(
  function* notifyArrivals<R>(
    accountId: string,
    arrived: readonly MessageId[],
    actions: ArrivalActions,
    source?: ArrivalSource<R>
  ) {
    if (!Notification.isSupported()) {
      return;
    }

    const database = yield* MailDatabase;

    const read = (ids: readonly string[]) =>
      database.use("Could not load new email notifications", (db) =>
        readNotificationMessages(db, accountId, ids)
      );

    const messages = yield* read(arrived);

    const show = (rows: readonly NewMailNotificationMessage[]) =>
      showNewMailNotifications(rows, resolveSenderBrand, actions);

    // A failed sync can still announce saved mail, but its connection is gone.
    if (!source || source.accountId !== accountId) {
      yield* show(messages);

      return;
    }

    yield* show(messages.filter((message) => !message.needsBody));

    const pending = messages
      .filter((message) => message.needsBody)
      .map((message) => MessageId.make(message.messageId));

    if (pending.length === 0) {
      return;
    }

    const store = yield* MailEngineStore;

    const fetched = yield* store
      .bodyCandidates(source.accountId, {
        limit: pending.length,
        messageIds: pending,
      })
      .pipe(
        Effect.flatMap((candidates) =>
          candidates.length === 0 ? Effect.undefined : source.fetch(candidates)
        ),
        Effect.flatMap((changes) =>
          changes === undefined
            ? Effect.void
            : source.publish(accountId, changes)
        ),
        Effect.result
      );

    // Recheck eligibility even after a failed download. The session owner
    // still needs the original failure to drop a bad connection or back off.
    yield* read(pending).pipe(Effect.flatMap(show), Effect.ignore);
    yield* Effect.fromResult(fetched);
  }
);

/**
 * Tells the user about mail an incremental sync found: a notification for
 * unread Inbox mail, and new conversations for automatic categorization.
 */
export const announceArrivals = Effect.fn("MailArrivals.announce")(
  function* announceArrivals<R = never>(
    accountId: string,
    arrived: readonly MessageId[],
    actions: ArrivalActions,
    source?: ArrivalSource<R>
  ) {
    if (arrived.length === 0) {
      return;
    }

    const delivery = yield* notifyArrivals(
      accountId,
      arrived,
      actions,
      source
    ).pipe(
      Effect.catchTag("MailStoreError", () => Effect.void),
      Effect.result
    );

    if (
      yield* isAutomaticCategorizationEnabled(accountId).pipe(
        Effect.orElseSucceed(() => false)
      )
    ) {
      const threadIds = yield* newInboxThreads(accountId, arrived).pipe(
        Effect.orElseSucceed(() => [])
      );

      if (threadIds.length > 0) {
        yield* Effect.sync(() =>
          publishNewMailThreads({ accountId, threadIds })
        );
      }
    }

    yield* Effect.fromResult(delivery);
  }
);

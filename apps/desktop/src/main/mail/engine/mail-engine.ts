import { mailMailboxes, mailMessages } from "@repo/database/schemas";
import { fetchAttachment } from "@repo/mail/attachments";
import { dialects } from "@repo/mail/dialects";
import { MailProtocolError } from "@repo/mail/errors";
import type { MailStoreError, MailTransportError } from "@repo/mail/errors";
import { AccountId, LabelId, MessageId, ThreadId } from "@repo/mail/ids";
import { createLabel, deleteLabel, renameLabel } from "@repo/mail/labels";
import {
  applyThreadAction,
  partitionReportableThreads,
} from "@repo/mail/mutations";
import type { ThreadAction } from "@repo/mail/mutations";
import type { ImapConnector, ImapSession } from "@repo/mail/session";
import type { SmtpTransport } from "@repo/mail/smtp";
import { MailEngineStore } from "@repo/mail/store";
import type {
  BodyCandidate,
  MailAccount,
  ThreadChanges,
} from "@repo/mail/store";
import {
  NO_THREAD_CHANGES,
  bodyStep,
  fetchBodies,
  loadThreadBodies,
  makeDriftMemory,
  mergeThreadChanges,
  relabelStep,
  skeletonStep,
  syncAccount,
} from "@repo/mail/sync";
import type { DriftMemory, SyncScope } from "@repo/mail/sync";
import { watchForNews, watchTargets, watchTogether } from "@repo/mail/watch";
import type { MailboxWatchOutcome, WatchTarget } from "@repo/mail/watch";
import { and, eq, sql } from "drizzle-orm";
import type { Deferred } from "effect";
import {
  Clock,
  Effect,
  Exit,
  Layer,
  ManagedRuntime,
  Option,
  Predicate,
  Schema,
  Semaphore,
} from "effect";

import {
  MAIL_INDEX_PROGRESS_CHANNEL,
  MAIL_LABEL_CATALOG_CHANGED_CHANNEL,
  MAIL_SYNC_STATUS_CHANNEL,
  MAIL_THREAD_LIST_UPDATED_CHANNEL,
} from "../../../shared/ipc/channels";
import {
  MailIndexProgressList,
  MailLabelCatalogChanged,
  MailSyncStatus,
  MailThreadListUpdated,
} from "../../../shared/ipc/mail";
import type {
  MailIndexProgress,
  MailThread,
  MailThreadListChange,
  MailThreadLoadRequest,
  ThreadMessage,
  MailThreadRequest,
} from "../../../shared/ipc/mail";
import { canApplySenderTrust } from "../../../shared/sender-trust";
import { onAccountConnected } from "../../auth/account-events";
import { isDemoMode } from "../../demo/demo-mode";
import {
  DemoImapConnectorLive,
  DemoSmtpTransportLive,
} from "../../demo/demo-transport";
import { sendRendererEvent } from "../../electron/renderer-events";
import { getCurrentAppSettings } from "../../settings/app-settings";
import { accountMailWorkSupervisor } from "../account-mail-work-supervisor";
import {
  inlineImageDataUrls,
  isInlineImageMediaType,
  normalizeContentId,
  selectInlineImages,
  toImageDataUrl,
} from "../inline-images";
import { dismissInactiveThreadNotifications } from "../new-mail-notifications";
import type { ArrivalActions } from "../new-mail-notifications";
import { getSenderBrand } from "../sender-brand";
import { loadTrustedImageSenderCheck } from "../trusted-image-senders";
import { refreshUnreadBadge } from "../unread-badge";
import { createAccountWorker, toCycleOutcome } from "./account-worker";
import type {
  AccountWatchOutcome,
  AccountWorker,
  SyncRequestSource,
} from "./account-worker";
import { copyThreadCode } from "./copy-thread-code";
import { ImapFlowConnectorLive } from "./imap-session";
import {
  DAY_MS,
  clearUnusedInlineImages,
  isInlineImageClearingDue,
  isInlineImageUseStale,
  markInlineImagesUsed,
  readCachedInlineImages,
  saveInlineImages,
  toInlineImageKey,
} from "./inline-image-cache";
import type {
  CachedInlineImage,
  InlineImageClearing,
  InlineImagePart,
  KeptInlineImage,
} from "./inline-image-cache";
import { announceArrivals } from "./mail-arrivals";
import { MailDatabase } from "./mail-database";
import { MailDatabaseLive } from "./mail-database-live";
import { readConversation, readThreadSummaries } from "./mail-reads";
import type { ConversationMessage } from "./mail-reads";
import {
  closeAccountSessions,
  closeAllSessions,
  withAccountSession,
} from "./mail-sessions";
import { MailEngineStoreLive } from "./mail-store";
import { SmtpTransportLive } from "./smtp-transport";

// oxlint-disable-next-line unicorn/throw-new-error
export class MailEngineError extends Schema.TaggedError<
  MailEngineError,
  { readonly brand: unique symbol }
>()("MailEngineError", { message: Schema.String }) {}

// Demo mode runs the same engine against mail servers held in memory: see
// docs/architecture/demo-mode.md.
const EngineLayer = Layer.mergeAll(
  MailEngineStoreLive,
  isDemoMode ? DemoImapConnectorLive : ImapFlowConnectorLive,
  isDemoMode ? DemoSmtpTransportLive : SmtpTransportLive
).pipe(Layer.provideMerge(MailDatabaseLive));

const engineRuntime = ManagedRuntime.make(EngineLayer);

export type EngineServices =
  | ImapConnector
  | MailDatabase
  | MailEngineStore
  | SmtpTransport;

export const runEngine = <A, E>(
  effect: Effect.Effect<A, E, EngineServices>,
  options?: { readonly signal?: AbortSignal }
): Promise<A> => engineRuntime.runPromise(effect, options);

/** Like `runEngine`, keeping a typed failure in the exit. */
export const runEngineExit = <A, E>(
  effect: Effect.Effect<A, E, EngineServices>,
  options?: { readonly signal?: AbortSignal }
): Promise<Exit.Exit<A, E>> => engineRuntime.runPromiseExit(effect, options);

/**
 * Runs an engine effect from code outside the engine (IPC handlers), keeping
 * its typed failure and interrupting it if the caller is interrupted.
 */
export const inEngine = <A, E>(
  effect: Effect.Effect<A, E, EngineServices>
): Effect.Effect<A, E> =>
  Effect.flatten(
    Effect.promise((signal) => engineRuntime.runPromiseExit(effect, { signal }))
  );

/**
 * Runs foreground work for one account under its work supervisor, so
 * disconnecting cancels it and waits for it before the account's mail is
 * deleted. Work for an account being disconnected does not start.
 */
export const inAccountEngine = <A, E>(
  accountId: string,
  effect: Effect.Effect<A, E, EngineServices>
): Effect.Effect<A, E | MailEngineError> =>
  Effect.flatMap(
    Effect.promise(async (signal) => {
      let exit: Exit.Exit<A, E> | undefined;
      await accountMailWorkSupervisor.run(
        accountId,
        async (workSignal) => {
          exit = await engineRuntime.runPromiseExit(effect, {
            signal: workSignal,
          });
        },
        signal
      );

      return exit;
    }),
    (exit): Effect.Effect<A, E | MailEngineError> =>
      exit ??
      Effect.fail(
        new MailEngineError({ message: "This account is being disconnected" })
      )
  );

/**
 * Starts account work that the caller does not wait for, with the caller's
 * services. It runs under the account's work supervisor, so disconnecting the
 * account cancels it and waits for it, and it does not start while the
 * account is being disconnected. It handles its own failures.
 */
export const forkAccountWork = <R>(
  accountId: string,
  effect: Effect.Effect<void, never, R>
): Effect.Effect<void, never, R> =>
  Effect.flatMap(Effect.context<R>(), (context) =>
    Effect.sync(() => {
      void accountMailWorkSupervisor.run(accountId, async (signal) => {
        await Effect.runPromiseExitWith(context)(effect, { signal });
      });
    })
  );

/** Between cycles for an account whose server cannot be waited on. */
const POLL_INTERVAL_MS = 2 * 60_000;

/**
 * How long one wait on the server lasts. The cycle after it reads what the
 * wait does not report, which is everything outside the Inbox, and is how a
 * connection that died without a word is replaced.
 */
const WATCH_SPAN_MS = 5 * 60_000;

/**
 * Cycles that new mail starts begin at least this far apart, so a server
 * that reports mail on every wait cannot keep an account syncing.
 */
const WATCH_SPACING_MS = 5000;

/**
 * Refreshes that other reports start (mail gone, a flag changed) begin at
 * least this far apart. The first is immediate; a burst after it is read
 * together.
 */
const WATCH_REFRESH_SPACING_MS = 2000;

/**
 * The same for the second mailbox an account waits on. It is paced more
 * slowly: on Gmail that mailbox is All Mail, where a draft being written on
 * another device arrives again with every save and removes its last version,
 * and finding what was removed means listing the whole mailbox.
 */
const EXTRA_WATCH_REFRESH_SPACING_MS = 10_000;

/** How long one background cycle works before syncing new mail again. */
const CYCLE_BUDGET_MS = 20_000;

/** Bodies inside this window download first, before older mail. */
const RECENT_BODY_WINDOW_MS = 365 * 24 * 60 * 60 * 1000;
const RETRY_DELAYS_MS = [5000, 15_000, 60_000, 5 * 60_000] as const;

/** Renderer upserts per event; deeper threads arrive through paging. */
const MAX_UPSERTS = 200;
const PROGRESS_INTERVAL_MS = 1000;

/**
 * What engine work on one connection runs with. Mail that a pass, a refresh
 * or a change had saved when it failed is shown and announced from here, for
 * every lane alike: see `SyncScope.salvage`.
 */
const scopeOf = Effect.fnUntraced(function* scopeOf(
  account: MailAccount,
  session: ImapSession
) {
  const context = yield* Effect.context<MailDatabase | MailEngineStore>();

  return {
    accountId: account.accountId,
    dialect: dialects[account.dialect],
    salvage: (saved) =>
      publishRefreshed(account.accountId, saved).pipe(
        Effect.provideContext(context),
        Effect.ignore
      ),
    session,
  } satisfies SyncScope;
});

export const requireAccount = Effect.fn("MailEngine.requireAccount")(
  function* requireAccount(accountId: string) {
    const store = yield* MailEngineStore;
    const account = yield* store.getAccount(AccountId.make(accountId));

    if (Option.isNone(account)) {
      return yield* new MailEngineError({
        message: "This account is not connected",
      });
    }

    return account.value;
  }
);

/**
 * Background sync and foreground actions both rewrite an account's cached
 * copies from what they last saw on the server. Taking turns keeps a view
 * read before an action from undoing what the action just cached.
 */
const cacheLocks = new Map<string, Semaphore.Semaphore>();

export const withCacheLock = <A, E, R>(
  accountId: string,
  effect: Effect.Effect<A, E, R>
): Effect.Effect<A, E, R> => {
  let lock = cacheLocks.get(accountId);

  if (lock === undefined) {
    lock = Semaphore.makeUnsafe(1);
    cacheLocks.set(accountId, lock);
  }

  return lock.withPermit(effect);
};

// ----------------------------------------------------------------- events

/**
 * Upserts for the newest changed threads and removals for every removed
 * one. A reload is never sent: it would put a scrolled list back at the top,
 * and threads past the loaded pages arrive through ordinary paging.
 *
 * The threads a user acted on come first: the renderer stops showing its
 * optimistic copy of them once the action answers, so theirs are the upserts
 * that must not be cut.
 */
const publishLabelCatalogChanged = (accountId: string) =>
  Effect.sync(() => {
    sendRendererEvent(
      MAIL_LABEL_CATALOG_CHANGED_CHANNEL,
      MailLabelCatalogChanged,
      { accountId }
    );
  });

export const publishChanges = Effect.fn("MailEngine.publishChanges")(
  function* publishChanges(
    accountId: string,
    changes: ThreadChanges,
    actedOn: readonly string[] = []
  ) {
    if (changes.changed.length === 0 && changes.removed.length === 0) {
      return;
    }

    const database = yield* MailDatabase;

    const summaries = yield* database.use("Could not load updated mail", (db) =>
      readThreadSummaries(db, accountId, changes.changed)
    );

    const isActedOn = new Set(actedOn);

    const list: MailThreadListChange[] = [
      ...summaries
        .toSorted(
          (left, right) =>
            Number(isActedOn.has(right.threadId)) -
              Number(isActedOn.has(left.threadId)) ||
            right.latestAt - left.latestAt
        )
        .slice(0, MAX_UPSERTS)
        .map((thread) => ({ kind: "upsert" as const, thread })),
      ...changes.removed.map((threadId) => ({
        accountId,
        kind: "remove" as const,
        threadId,
      })),
    ];

    yield* Effect.sync(() => {
      dismissInactiveThreadNotifications(list);
      sendRendererEvent(
        MAIL_THREAD_LIST_UPDATED_CHANNEL,
        MailThreadListUpdated,
        {
          changes: list,
        }
      );
    });
    yield* refreshUnreadBadge().pipe(Effect.ignore);
  }
);

/**
 * One background loop per connected account. A worker's phase is the only
 * record of what its loop is doing: the syncing list and the index status
 * the windows receive are both derived from it.
 */
const workers = new Map<string, AccountWorker<EngineServices>>();

/** The accounts whose loop is in its catch-up pass right now. */
export const getMailEngineSyncStatus = (): MailSyncStatus => ({
  accountIds: [...workers].flatMap(([accountId, worker]) =>
    worker.phase().kind === "syncing" ? [accountId] : []
  ),
});

const sendSyncStatus = (): void => {
  sendRendererEvent(
    MAIL_SYNC_STATUS_CHANNEL,
    MailSyncStatus,
    getMailEngineSyncStatus()
  );
};

/**
 * An account's index progress from its counts. A body the background gave up
 * on (`failed`) counts as done: only opening its conversation tries it again,
 * so counting it as pending would leave the index running forever.
 */
export const toMailIndexProgress = (
  accountId: string,
  counts: {
    readonly estimatedMessages: number;
    readonly oldestIndexedAt: number | undefined;
    readonly pendingBodies: number;
    readonly totalMessages: number;
    readonly unfinishedMailboxes: number;
  }
): MailIndexProgress => ({
  accountId,
  estimatedMessages: Math.max(counts.estimatedMessages, counts.totalMessages),
  indexedMessages: counts.totalMessages - counts.pendingBodies,
  indexedThreads: 0,
  oldestIndexedAt: counts.oldestIndexedAt,
  status:
    counts.unfinishedMailboxes === 0 && counts.pendingBodies === 0
      ? "complete"
      : "running",
});

const readIndexProgress = Effect.fn("MailEngine.readIndexProgress")(
  function* readIndexProgress(accountId: string) {
    const database = yield* MailDatabase;

    return yield* database.use(
      "Could not read indexing progress",
      async (db) => {
        const [messages] = await db
          .select({
            oldest: sql<number | null>`min(${mailMessages.receivedAt})`,
            pending: sql<number>`coalesce(sum(${mailMessages.bodyState} = 'none'), 0)`,
            total: sql<number>`count(*)`,
          })
          .from(mailMessages)
          .where(eq(mailMessages.accountId, accountId))
          .all();

        const [mailboxes] = await db
          .select({
            estimated: sql<number>`coalesce(sum(${mailMailboxes.messageCount}), 0)`,
            unfinished: sql<number>`coalesce(sum(${mailMailboxes.skeletonFloor} is null or ${mailMailboxes.skeletonFloor} > 1), 0)`,
          })
          .from(mailMailboxes)
          .where(
            and(
              eq(mailMailboxes.accountId, accountId),
              eq(mailMailboxes.synced, true)
            )
          )
          .all();

        return toMailIndexProgress(accountId, {
          estimatedMessages: mailboxes?.estimated ?? 0,
          oldestIndexedAt: messages?.oldest ?? undefined,
          pendingBodies: messages?.pending ?? 0,
          totalMessages: messages?.total ?? 0,
          unfinishedMailboxes: mailboxes?.unfinished ?? 1,
        });
      }
    );
  }
);

const progressPublishedAt = new Map<string, number>();
const latestProgress = new Map<string, MailIndexProgress>();

export const getMailEngineIndexProgress = (): readonly MailIndexProgress[] => [
  ...latestProgress.values(),
];

/**
 * Every account's progress in one event: the renderer replaces its list with
 * what arrives, so an event naming one account would drop the others.
 */
const sendIndexProgress = (): void => {
  sendRendererEvent(MAIL_INDEX_PROGRESS_CHANNEL, MailIndexProgressList, {
    accounts: getMailEngineIndexProgress(),
  });
};

const publishProgress = Effect.fn("MailEngine.publishProgress")(
  function* publishProgress(accountId: string, force = false) {
    const now = yield* Clock.currentTimeMillis;

    if (
      !force &&
      now - (progressPublishedAt.get(accountId) ?? 0) < PROGRESS_INTERVAL_MS
    ) {
      return;
    }

    progressPublishedAt.set(accountId, now);
    const progress = yield* readIndexProgress(accountId);
    // Read at write time: the account may have been disconnected, or its
    // loop may have moved on, while the counts were being read.
    const worker = workers.get(accountId);

    if (worker === undefined) {
      return;
    }

    latestProgress.set(accountId, {
      ...progress,
      status: worker.indexStatus() ?? progress.status,
    });
    yield* Effect.sync(sendIndexProgress);
  }
);

// --------------------------------------------------------------- background

/**
 * A notification's buttons act on the conversation under the account's work
 * supervisor, so disconnecting the account cancels them.
 */
const actFromNotification =
  (action: ThreadAction): ArrivalActions["markRead"] =>
  (request) =>
    inAccountEngine(
      request.accountId,
      applyThreadActions(request.accountId, [request.threadId], action)
    );

const notificationActions: ArrivalActions = {
  copyCode: (request) =>
    inAccountEngine(request.accountId, copyThreadCode(request)),
  markRead: actFromNotification({ kind: "setRead", read: true }),
  trash: actFromNotification({ kind: "trash" }),
};

const arrivalSource = (scope: SyncScope) => ({
  accountId: scope.accountId,
  fetch: (candidates: readonly BodyCandidate[]) =>
    fetchBodies(scope, candidates),
  publish: publishChanges,
});

/** Each account's last clearing of unused inline images. */
const inlineImageClearings = new Map<string, InlineImageClearing>();

/**
 * Clears the account's inline images not shown for as long as the user keeps
 * them, at most once a day. Failing only leaves them for the next cycle.
 */
const clearUnusedInlineImagesWhenDue = Effect.fn(
  "MailEngine.clearUnusedInlineImagesWhenDue"
)(function* clearUnusedInlineImagesWhenDue(accountId: string) {
  const { inlineImageRetentionDays } = getCurrentAppSettings();
  const now = yield* Clock.currentTimeMillis;

  if (
    !isInlineImageClearingDue(
      inlineImageClearings.get(accountId),
      inlineImageRetentionDays,
      now
    )
  ) {
    return;
  }

  const database = yield* MailDatabase;
  yield* database
    .use("Could not clear unused inline images", (db) =>
      clearUnusedInlineImages(
        db,
        accountId,
        now - inlineImageRetentionDays * DAY_MS
      )
    )
    .pipe(
      Effect.tap(() =>
        Effect.sync(() => {
          inlineImageClearings.set(accountId, {
            at: now,
            retentionDays: inlineImageRetentionDays,
          });
        })
      ),
      Effect.catch(() =>
        Effect.logWarning("Could not clear unused inline images")
      )
    );
});

/**
 * One background cycle: catch up with the server, then spend the budget on
 * the skeleton walk and on bodies, newest first. Reports whether background
 * work is left, so the loop knows whether to continue at once or wait.
 */
/**
 * What each account's passes remember about drift, for as long as the app
 * runs: a count that could not be reconciled is compared again after a
 * restart.
 */
const driftMemories = new Map<string, DriftMemory>();

const driftMemoryOf = (accountId: string): DriftMemory => {
  const existing = driftMemories.get(accountId) ?? makeDriftMemory();
  driftMemories.set(accountId, existing);

  return existing;
};

const backgroundCycle = Effect.fn("MailEngine.backgroundCycle")(
  function* backgroundCycle(
    accountId: string,
    cycle: { readonly syncPassEnded: (caughtUp: boolean) => void }
  ) {
    const account = yield* requireAccount(accountId);

    return yield* withAccountSession(account, "background", (session) =>
      Effect.gen(function* runCycle() {
        const scope = yield* scopeOf(account, session);
        const context = yield* Effect.context<MailDatabase>();

        const synced = yield* syncAccount({
          ...scope,
          drift: driftMemoryOf(accountId),
          // Announced once saved: a later mailbox may fail the pass, and the
          // next pass finds nothing new to announce.
          discovered: ({ changes, labelsChanged }) =>
            Effect.gen(function* announceDiscovery() {
              if (labelsChanged) {
                // A folder or label added, renamed or deleted elsewhere.
                yield* publishLabelCatalogChanged(accountId);
              }

              yield* publishChanges(accountId, changes);
            }).pipe(
              Effect.provideContext(context),
              Effect.catch(() =>
                Effect.logWarning("Could not announce changed mailboxes")
              )
            ),
          // Taken per mailbox, so a change the user makes waits for one
          // mailbox at most rather than the whole pass.
          exclusive: (effect) => withCacheLock(accountId, effect),
        }).pipe(
          Effect.onExit((exit) =>
            Effect.sync(() => {
              cycle.syncPassEnded(Exit.isSuccess(exit));
            })
          )
        );

        yield* publishChanges(accountId, synced);
        yield* announceArrivals(
          accountId,
          synced.arrived ?? [],
          notificationActions,
          arrivalSource(scope)
        );
        yield* publishProgress(accountId, true);
        yield* clearUnusedInlineImagesWhenDue(accountId);

        const deadline = (yield* Clock.currentTimeMillis) + CYCLE_BUDGET_MS;

        while ((yield* Clock.currentTimeMillis) < deadline) {
          // Labels of mail already shown come before older mail.
          const relabeled = yield* withCacheLock(accountId, relabelStep(scope));
          const skeleton = yield* withCacheLock(accountId, skeletonStep(scope));

          const recent = yield* bodyStep(scope, {
            receivedAfter:
              (yield* Clock.currentTimeMillis) - RECENT_BODY_WINDOW_MS,
          });

          const older =
            skeleton === undefined && recent === undefined
              ? yield* bodyStep(scope)
              : undefined;

          if (
            relabeled === undefined &&
            skeleton === undefined &&
            recent === undefined &&
            older === undefined
          ) {
            yield* publishProgress(accountId, true);

            return { moreWork: false };
          }

          yield* publishChanges(
            accountId,
            mergeThreadChanges(
              relabeled ?? NO_THREAD_CHANGES,
              skeleton ?? NO_THREAD_CHANGES,
              recent ?? NO_THREAD_CHANGES,
              older ?? NO_THREAD_CHANGES
            )
          );
          yield* publishProgress(accountId);
        }

        return { moreWork: true };
      })
    );
  }
);

/**
 * Shows what a refresh during a wait changed, or what failed work had saved,
 * and announces mail it was the first to see: the pass that follows takes
 * that mail as known.
 */
const publishRefreshed = (
  accountId: string,
  changes: ThreadChanges,
  scope?: SyncScope
) =>
  publishChanges(accountId, changes).pipe(
    Effect.catch(() => Effect.logWarning("Could not announce changed mail")),
    Effect.andThen(
      announceArrivals(
        accountId,
        changes.arrived ?? [],
        notificationActions,
        scope && arrivalSource(scope)
      )
    )
  );

/**
 * Waits for news of the account: of its Inbox on the background connection,
 * which a cycle would use next, so the loop ends this wait before it starts
 * one; and of a second mailbox beside it, on a connection of its own, where
 * the server can be waited on at all. A refresh inside either wait takes the
 * cache's turn like a step of a pass does.
 */
const watchAccount = Effect.fn("MailEngine.watchAccount")(
  function* watchAccount(
    accountId: string,
    options: {
      readonly compare: boolean;
      readonly stop: Deferred.Deferred<void>;
    }
  ): Effect.fn.Return<
    MailboxWatchOutcome,
    MailEngineError | MailStoreError | MailTransportError,
    EngineServices
  > {
    const account = yield* requireAccount(accountId);
    const store = yield* MailEngineStore;
    const targets = watchTargets(yield* store.getMailboxes(account.accountId));

    if (targets === undefined) {
      return "unavailable";
    }

    const watchOn = (
      session: ImapSession,
      target: WatchTarget,
      refreshSpacingMs: number,
      stop: Deferred.Deferred<void>
    ) =>
      Effect.flatMap(scopeOf(account, session), (scope) =>
        watchForNews(
          {
            ...scope,
            exclusive: (effect) => withCacheLock(accountId, effect),
          },
          target,
          {
            compare: options.compare,
            maxMs: WATCH_SPAN_MS,
            refreshSpacingMs,
            refreshed: (changes) => publishRefreshed(accountId, changes, scope),
            stop,
          }
        )
      );

    const { extra } = targets;

    return yield* withAccountSession(account, "background", (session) =>
      session.capabilities.has("IDLE")
        ? watchTogether(
            (stop) =>
              watchOn(session, targets.primary, WATCH_REFRESH_SPACING_MS, stop),
            extra === undefined
              ? []
              : [
                  (stop) =>
                    withAccountSession(account, "watch", (beside) =>
                      watchOn(
                        beside,
                        extra,
                        EXTRA_WATCH_REFRESH_SPACING_MS,
                        stop
                      )
                    ),
                ],
            options.stop
          )
        : Effect.succeed<MailboxWatchOutcome>("unavailable")
    );
  }
);

let isEngineRunning = false;

/**
 * Starts an account's loop under its work supervisor, so disconnecting
 * aborts it and waits for it. A refused sign-in parks the loop until the
 * account is connected again or the user asks to sync; only a missing
 * account ends it.
 */
const startAccountWorker = (accountId: string): void => {
  if (!isEngineRunning || workers.has(accountId)) {
    return;
  }

  let isSyncing = false;
  let indexStatus: ReturnType<AccountWorker["indexStatus"]>;
  let wasServerAhead = false;

  const worker: AccountWorker<EngineServices> = createAccountWorker({
    onPhaseChange: (phase) => {
      if (workers.get(accountId) !== worker) {
        return;
      }

      if (isSyncing !== (phase.kind === "syncing")) {
        isSyncing = phase.kind === "syncing";
        sendSyncStatus();
      }

      // The worker changes its phase whenever its trouble begins or ends.
      const nextIndexStatus = worker.indexStatus();

      if (indexStatus !== nextIndexStatus) {
        indexStatus = nextIndexStatus;
        // A cycle publishes progress only after a sync pass that worked, so
        // an account refused from the start would otherwise have no entry.
        void runEngineExit(publishProgress(accountId, true));
      }
    },
    pollIntervalMs: POLL_INTERVAL_MS,
    retryDelaysMs: RETRY_DELAYS_MS,
    runCycle: (cycle) =>
      backgroundCycle(accountId, cycle).pipe(
        Effect.exit,
        Effect.map(toCycleOutcome)
      ),
    // A failed wait is left failed: the loop polls then, and compares again.
    watch: (stop) =>
      Effect.suspend(() =>
        watchAccount(accountId, { compare: !wasServerAhead, stop })
      ).pipe(
        Effect.onExit((exit) =>
          Effect.sync(() => {
            wasServerAhead = Exit.isSuccess(exit) && exit.value === "ahead";
          })
        ),
        Effect.map((outcome): AccountWatchOutcome =>
          outcome === "unavailable" ? "unavailable" : "sync"
        )
      ),
    watchSpacingMs: WATCH_SPACING_MS,
  });

  workers.set(accountId, worker);

  const runWorker = async (): Promise<void> => {
    try {
      await accountMailWorkSupervisor.run(accountId, async (signal) => {
        await engineRuntime.runPromiseExit(worker.run, { signal });
      });
    } catch {
      // The loop handles its own failures; it only ends on purpose.
    } finally {
      if (workers.get(accountId) === worker) {
        workers.delete(accountId);
      }
    }
  };

  void runWorker();
};

/**
 * Asks an account's loop, or every loop, to sync: when a window gains focus,
 * after a send or a failed change, on Sync now, or once an account is
 * connected again. The loop decides what the request does in its phase.
 */
export const requestMailSync = (
  accountId?: string,
  source: SyncRequestSource = "automatic"
): void => {
  const targets =
    accountId === undefined ? [...workers.values()] : [workers.get(accountId)];

  for (const worker of targets) {
    worker?.requestSync(source);
  }
};

/**
 * Lists again what an earlier build filed under Trash or Spam although it
 * has mail that belongs in the Inbox. Best effort: a row it misses is
 * rebuilt when its mail changes.
 */
const relistHidden = (accountId: string) =>
  withCacheLock(
    accountId,
    Effect.gen(function* relist() {
      const store = yield* MailEngineStore;
      yield* publishChanges(
        accountId,
        yield* store.relistHidden(AccountId.make(accountId))
      );
    })
  ).pipe(
    Effect.catch(() =>
      Effect.logWarning("Could not list hidden conversations again")
    )
  );

let stopListeningForAccounts: (() => void) | undefined;

/** Coming back to Kisa checks for mail, at most this often. */
const FOCUS_SYNC_INTERVAL_MS = 30_000;
let lastFocusSyncAt = 0;

/**
 * The server reports on the Inbox only, and some servers on nothing at all,
 * so mail changed in other folders could look stale when the user returns.
 */
export const syncOnFocus = (): void => {
  const now = Date.now();

  if (now - lastFocusSyncAt >= FOCUS_SYNC_INTERVAL_MS) {
    lastFocusSyncAt = now;
    requestMailSync();
  }
};

export const startMailEngine = async (): Promise<void> => {
  if (isEngineRunning) {
    return;
  }

  isEngineRunning = true;
  stopListeningForAccounts = onAccountConnected((accountId) => {
    if (workers.has(accountId)) {
      requestMailSync(accountId, "account-connected");
    } else {
      startAccountWorker(accountId);
    }
  });

  const accountIds = await runEngine(
    Effect.gen(function* listAccountIds() {
      const database = yield* MailDatabase;

      return yield* database.use("Could not load mail accounts", (db) =>
        db.query.mailAccounts.findMany({ columns: { accountId: true } })
      );
    })
  ).catch(() => []);

  await runEngineExit(
    Effect.forEach(accountIds, ({ accountId }) => relistHidden(accountId), {
      discard: true,
    })
  );

  for (const { accountId } of accountIds) {
    startAccountWorker(accountId);
  }
};

export const stopMailEngine = async (): Promise<void> => {
  isEngineRunning = false;
  stopListeningForAccounts?.();
  stopListeningForAccounts = undefined;

  // Work forked for an account, such as a Sent copy still being waited for,
  // can outlive the account's background loop, so both are stopped.
  const accountIds = new Set([
    ...workers.keys(),
    ...accountMailWorkSupervisor.activeAccountIds(),
  ]);

  await Promise.allSettled(
    [...accountIds].map((accountId) =>
      Effect.runPromise(accountMailWorkSupervisor.suspend(accountId)).finally(
        () => {
          accountMailWorkSupervisor.resume(accountId);
        }
      )
    )
  );

  try {
    await runEngine(closeAllSessions);
  } catch {
    // Closing connections on quit is best effort.
  }
};

/**
 * Deletes everything cached for an account. The caller has suspended the
 * account's work first, so nothing writes to it meanwhile.
 */
export const forgetMailEngineAccount = Effect.fn("MailEngine.forgetAccount")(
  function* forgetMailEngineAccount(accountId: string) {
    const wasSyncing = workers.get(accountId)?.phase().kind === "syncing";
    workers.delete(accountId);
    cacheLocks.delete(accountId);
    driftMemories.delete(accountId);
    inlineImageClearings.delete(accountId);
    latestProgress.delete(accountId);
    progressPublishedAt.delete(accountId);
    sendIndexProgress();

    if (wasSyncing) {
      sendSyncStatus();
    }

    // Disconnect interrupts its caller; the goodbyes still finish.
    yield* Effect.uninterruptible(closeAccountSessions(accountId));
    yield* Effect.tryPromise({
      catch: () =>
        new MailEngineError({ message: "Could not remove the account's mail" }),
      try: () =>
        runEngine(
          Effect.gen(function* clearCachedAccount() {
            const store = yield* MailEngineStore;
            yield* store.clearAccount(AccountId.make(accountId));
          })
        ),
    });
    yield* refreshUnreadBadge().pipe(Effect.ignore);
  }
);

// --------------------------------------------------------------- foreground

export const withForeground = <A, E>(
  account: MailAccount,
  use: (scope: SyncScope) => Effect.Effect<A, E, EngineServices>
): Effect.Effect<A, E | MailTransportError, EngineServices> =>
  withAccountSession(account, "foreground", (session) =>
    Effect.flatMap(scopeOf(account, session), use)
  );

/**
 * A foreground read of cached mail by UID: its bodies, or an attachment. One
 * refused because the mailbox was rebuilt since it was cached asks for a
 * sync. Only a pass starts that mailbox over, and until one does the same
 * read is refused each time.
 */
const withForegroundRead = <A, E>(
  account: MailAccount,
  use: (scope: SyncScope) => Effect.Effect<A, E, EngineServices>
) =>
  withForeground(account, use).pipe(
    Effect.tapError((failure) =>
      Predicate.isTagged(failure, "MailboxMissingError")
        ? Effect.sync(() => requestMailSync(account.accountId))
        : Effect.void
    )
  );

const INLINE_IMAGE_CONCURRENCY = 3;

/** The image parts the messages' bodies point at with `cid:` urls. */
const selectThreadInlineImages = (
  sources: readonly ConversationMessage[],
  messages: readonly ThreadMessage[]
) =>
  sources.flatMap((source, index) => {
    const html = messages[index]?.body.html;

    return html === undefined
      ? []
      : selectInlineImages(html, source.attachments).map((attachment) => ({
          attachment,
          index,
        }));
  });

interface ResolvedInlineImage {
  readonly contentId: string;
  readonly dataUrl: string;
  readonly index: number;
  readonly section: string;
}

/** Fetched images that show; one that does not is not kept, and is retried. */
const fetchInlineImages = (
  account: MailAccount,
  parts: readonly InlineImagePart[]
) =>
  withForeground(account, (scope) =>
    Effect.forEach(
      parts,
      (part) =>
        fetchAttachment(
          scope,
          MessageId.make(part.messageId),
          part.section
        ).pipe(
          Effect.map((image): readonly CachedInlineImage[] =>
            image === undefined || !isInlineImageMediaType(image.mediaType)
              ? []
              : [{ ...part, bytes: image.bytes, mediaType: image.mediaType }]
          ),
          Effect.orElseSucceed(() => [])
        ),
      { concurrency: INLINE_IMAGE_CONCURRENCY }
    )
  ).pipe(
    Effect.map((images) => images.flat()),
    Effect.orElseSucceed((): readonly CachedInlineImage[] => [])
  );

/**
 * Replaces `cid:` references with the image parts they name: kept ones from
 * the cache, and with `fetchMissing` the rest from the server, which are then
 * kept. `missing` counts the images the cache lacked. An image that cannot be
 * fetched keeps its dead reference rather than failing the thread, and the
 * cache failing only costs a fetch.
 */
const withInlineImages = Effect.fn("MailEngine.withInlineImages")(
  function* withInlineImages(
    account: MailAccount,
    sources: readonly ConversationMessage[],
    messages: readonly ThreadMessage[],
    fetchMissing: boolean
  ) {
    const wanted = selectThreadInlineImages(sources, messages).map(
      ({ attachment, index }) => ({
        contentId: normalizeContentId(attachment.contentId),
        index,
        part: {
          messageId: messages[index]?.id ?? "",
          section: attachment.section,
        },
      })
    );

    if (wanted.length === 0) {
      return { messages, missing: 0 };
    }

    const database = yield* MailDatabase;

    const cached = yield* database
      .use("Could not read kept inline images", (db) =>
        readCachedInlineImages(
          db,
          account.accountId,
          wanted.map(({ part }) => part.messageId)
        )
      )
      .pipe(
        Effect.orElseSucceed(
          (): ReadonlyMap<string, KeptInlineImage> => new Map()
        )
      );

    const now = yield* Clock.currentTimeMillis;

    if (
      [...cached.values()].some((image) =>
        isInlineImageUseStale(image.usedAt, now)
      )
    ) {
      yield* database
        .use("Could not record shown inline images", (db) =>
          markInlineImagesUsed(
            db,
            account.accountId,
            wanted.map(({ part }) => part.messageId),
            now
          )
        )
        .pipe(Effect.ignore);
    }

    const missing = wanted.filter(
      ({ part }) => !cached.has(toInlineImageKey(part))
    );

    const fetched =
      fetchMissing && missing.length > 0
        ? yield* fetchInlineImages(
            account,
            missing.map(({ part }) => part)
          )
        : [];

    if (fetched.length > 0) {
      yield* database
        .use("Could not keep inline images", (db) =>
          saveInlineImages(db, account.accountId, fetched, now)
        )
        .pipe(
          Effect.catch(() => Effect.logWarning("Could not keep inline images"))
        );
    }

    const images = new Map<string, CachedInlineImage>(cached);

    for (const image of fetched) {
      images.set(toInlineImageKey(image), image);
    }

    const resolved = wanted.flatMap(
      ({ contentId, index, part }): readonly ResolvedInlineImage[] => {
        const image = images.get(toInlineImageKey(part));

        const dataUrl =
          image === undefined
            ? undefined
            : toImageDataUrl(image.mediaType, image.bytes);

        return dataUrl === undefined
          ? []
          : [{ contentId, dataUrl, index, section: part.section }];
      }
    );

    return {
      messages: messages.map((message, index) => {
        const shown = resolved.filter((image) => image.index === index);

        if (shown.length === 0 || message.body.html === undefined) {
          return message;
        }

        const sections = new Set(shown.map((image) => image.section));

        return {
          ...message,
          attachments: message.attachments.filter(
            (attachment) =>
              attachment.partId === undefined ||
              !sections.has(attachment.partId)
          ),
          body: {
            ...message.body,
            html: inlineImageDataUrls(
              message.body.html,
              new Map(shown.map((image) => [image.contentId, image.dataUrl]))
            ),
          },
        };
      }),
      missing: missing.length,
    };
  }
);

const withSenderBrands = Effect.fn("MailEngine.withSenderBrands")(
  function* withSenderBrands(
    accountId: string,
    sources: readonly ConversationMessage[]
  ) {
    // Looking up a logo the cache lacks contacts the sender's DNS and web
    // servers, so it needs the same consent as remote images.
    const isTrusted = yield* loadTrustedImageSenderCheck(accountId).pipe(
      Effect.orElseSucceed(() => () => false)
    );

    return yield* Effect.forEach(
      sources,
      (source) =>
        getSenderBrand({
          allowDiscovery:
            canApplySenderTrust(source.message) &&
            isTrusted(source.fromAddress),
          from: source.fromAddress,
          headers: source.headers,
        }).pipe(
          Effect.orElseSucceed(() => null),
          Effect.map((brand): ThreadMessage =>
            brand === null
              ? source.message
              : { ...source.message, senderBrand: brand }
          )
        ),
      { concurrency: 3 }
    );
  }
);

/**
 * An action on the account's foreground connection with the cache lock
 * held. What changed is published; a failure may have reached the server
 * part way, so the account is synced to bring the cache back in line.
 */
const runAction = <A, E>(
  account: MailAccount,
  action: (scope: SyncScope) => Effect.Effect<A, E, EngineServices>,
  changesOf: (result: A) => ThreadChanges,
  actedOn: readonly string[] = []
) =>
  withForeground(account, (scope) =>
    withCacheLock(account.accountId, action(scope))
  ).pipe(
    Effect.tap((result) =>
      Effect.gen(function* publishAction() {
        const changes = changesOf(result);
        const arrived = changes.arrived ?? [];

        yield* publishChanges(account.accountId, changes, actedOn).pipe(
          Effect.tapError(() =>
            Effect.sync(() => requestMailSync(account.accountId))
          ),
          Effect.ignore
        );

        // A refresh after the action can discover new mail. Release the
        // connection and let the action finish before fetching alert bodies.
        if (arrived.length > 0) {
          yield* forkAccountWork(
            account.accountId,
            announceArrivals(account.accountId, arrived, notificationActions, {
              accountId: account.accountId,
              fetch: (candidates) =>
                withForeground(account, (scope) =>
                  fetchBodies(scope, candidates)
                ),
              publish: publishChanges,
            }).pipe(Effect.ignore)
          );
        }
      })
    ),
    Effect.onError(() => Effect.sync(() => requestMailSync(account.accountId)))
  );

const markRead = (account: MailAccount, threadId: string, read: boolean) =>
  runAction(
    account,
    (scope) =>
      applyThreadAction(scope, [ThreadId.make(threadId)], {
        kind: "setRead",
        read,
      }),
    (changes) => changes,
    [threadId]
  );

/** Applies one action to conversations of one account. */
export const applyThreadActions = Effect.fn("MailEngine.applyThreadActions")(
  function* applyThreadActions(
    accountId: string,
    threadIds: readonly string[],
    action: ThreadAction
  ) {
    const account = yield* requireAccount(accountId);
    yield* runAction(
      account,
      (scope) =>
        applyThreadAction(
          scope,
          threadIds.map((threadId) => ThreadId.make(threadId)),
          action
        ),
      (changes) => changes,
      threadIds
    );
  }
);

/**
 * Which conversations Report spam can act on, read from the cache alone, so
 * no server is asked: see `partitionReportableThreads`.
 */
export const partitionReportable = (
  accountId: string,
  threadIds: readonly string[]
) =>
  partitionReportableThreads(
    AccountId.make(accountId),
    threadIds.map((threadId) => ThreadId.make(threadId))
  );

export const createAccountLabel = Effect.fn("MailEngine.createAccountLabel")(
  function* createAccountLabel(accountId: string, name: string) {
    const account = yield* requireAccount(accountId);

    const created = yield* runAction(
      account,
      (scope) => createLabel(scope, name),
      (result) => result.changes
    );

    yield* publishLabelCatalogChanged(accountId);

    return created.label;
  }
);

export const renameAccountLabel = Effect.fn("MailEngine.renameAccountLabel")(
  function* renameAccountLabel(
    accountId: string,
    labelId: string,
    name: string
  ) {
    const account = yield* requireAccount(accountId);

    const renamed = yield* runAction(
      account,
      (scope) => renameLabel(scope, LabelId.make(labelId), name),
      (result) => result.changes
    );

    yield* publishLabelCatalogChanged(accountId);

    if (account.dialect === "gmail") {
      // The rename leaves the labels of cached mail to be read again, which
      // the background cycle does.
      yield* Effect.sync(() => requestMailSync(accountId));
    }

    return renamed.label;
  }
);

export const deleteAccountLabel = Effect.fn("MailEngine.deleteAccountLabel")(
  function* deleteAccountLabel(accountId: string, labelId: string) {
    const account = yield* requireAccount(accountId);
    yield* runAction(
      account,
      (scope) => deleteLabel(scope, LabelId.make(labelId)),
      (changes) => changes
    );
    yield* publishLabelCatalogChanged(accountId);
  }
);

/**
 * Opens a conversation from the cache, first downloading any bodies the
 * background has not reached. Offline, what is cached is shown. Opening an
 * unread conversation marks it read, as Gmail does.
 *
 * Inline images are not cached and marking read is a server round trip, so a
 * `cachedOnly` load leaves both out and says whether they are owed: the
 * interface shows the conversation at once and loads it in full after.
 */
export const loadThread = Effect.fn("MailEngine.loadThread")(
  function* loadThread(request: MailThreadLoadRequest) {
    const database = yield* MailDatabase;

    const read = () =>
      database.use("Could not load email", (db) =>
        readConversation(db, request.accountId, request.threadId)
      );

    let conversation = yield* read();

    if (conversation === undefined) {
      return yield* new MailEngineError({
        message: "This conversation is no longer available",
      });
    }

    const account = yield* requireAccount(request.accountId);

    if (conversation.missingBodies) {
      const fetched = yield* withForegroundRead(account, (scope) =>
        loadThreadBodies(scope, ThreadId.make(request.threadId))
      ).pipe(Effect.orElseSucceed(() => NO_THREAD_CHANGES));

      yield* publishChanges(request.accountId, fetched);
      conversation = (yield* read()) ?? conversation;
    }

    const branded = yield* withSenderBrands(
      request.accountId,
      conversation.messages
    );

    const shown = {
      accountId: request.accountId,
      labels: conversation.labels,
      places: conversation.places,
      subject: conversation.subject,
      threadId: request.threadId,
    };

    const inline = yield* withInlineImages(
      account,
      conversation.messages,
      branded,
      request.cachedOnly !== true
    );

    if (request.cachedOnly === true) {
      return {
        ...shown,
        awaitsServer: conversation.isUnread || inline.missing > 0,
        messages: inline.messages,
      } satisfies MailThread;
    }

    if (conversation.isUnread) {
      yield* markRead(account, request.threadId, true).pipe(
        Effect.catch(() =>
          Effect.logWarning("Could not mark a conversation read")
        )
      );
    }

    return {
      ...shown,
      awaitsServer: false,
      messages: inline.messages,
    } satisfies MailThread;
  }
);

/** Downloads the bodies of a conversation the background has not reached. */
export const ensureThreadBodies = Effect.fn("MailEngine.ensureThreadBodies")(
  function* ensureThreadBodies(accountId: string, threadId: string) {
    const account = yield* requireAccount(accountId);

    const fetched = yield* withForegroundRead(account, (scope) =>
      loadThreadBodies(scope, ThreadId.make(threadId))
    );

    yield* publishChanges(accountId, fetched);
  }
);

export const setThreadReadState = Effect.fn("MailEngine.setThreadReadState")(
  function* setThreadReadState(
    request: MailThreadRequest & { readonly isRead: boolean }
  ) {
    const account = yield* requireAccount(request.accountId);
    yield* markRead(account, request.threadId, request.isRead);
  }
);

/** One attachment's bytes, downloaded on demand over the foreground lane. */
export const loadAttachment = Effect.fn("MailEngine.loadAttachment")(
  function* loadAttachment(request: {
    readonly accountId: string;
    readonly messageId: string;
    readonly section: string;
  }) {
    const account = yield* requireAccount(request.accountId);

    const attachment = yield* withForegroundRead(account, (scope) =>
      fetchAttachment(scope, MessageId.make(request.messageId), request.section)
    );

    if (attachment === undefined) {
      return yield* new MailProtocolError({
        accountId: account.accountId,
        message: "The attachment is no longer on the server",
      });
    }

    return attachment;
  }
);

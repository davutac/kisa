import { gmailDialect } from "@repo/mail/dialects";
import { ThreadId } from "@repo/mail/ids";
import { setThreadRead } from "@repo/mail/mutations";
import { fetchBodies, syncAccount } from "@repo/mail/sync";
import { Effect, Layer } from "effect";
import type * as Electron from "electron";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { copyThreadCode } from "../src/main/mail/engine/copy-thread-code";
import { announceArrivals } from "../src/main/mail/engine/mail-arrivals";
import { readNotificationMessages } from "../src/main/mail/engine/mail-reads";
import type { NewMailNotificationMessage } from "../src/main/mail/engine/mail-reads";
import {
  dismissInactiveThreadNotifications,
  dismissThreadNotifications,
  showNewMailNotifications,
  toNewMailNotificationCopy,
} from "../src/main/mail/new-mail-notifications";
import type {
  ArrivalActions,
  NewMailNotificationDependencies,
} from "../src/main/mail/new-mail-notifications";
import type { MailThreadRequest } from "../src/shared/ipc/mail";
import { FakeImapServer, envelope } from "./fixtures/fake-imap-server";
import {
  ALL_MAIL,
  GMAIL_MAILBOXES,
  TestDatabase,
  TestStore,
  accountId as demoAccountId,
  gmailMessage,
  insertAccount,
  messageRow,
  remoteDatabase,
  resetDatabase,
  run,
  scopeFor,
  syncFully,
  threadRow,
} from "./fixtures/mail-engine-harness";

interface TestWindow {
  readonly focus: ReturnType<typeof vi.fn<() => void>>;
  readonly isDestroyed: () => boolean;
  readonly isMinimized?: () => boolean;
  readonly restore?: ReturnType<typeof vi.fn<() => void>>;
  readonly show: ReturnType<typeof vi.fn<() => void>>;
}

// SAFETY: each assertion in this object only widens an empty starting value,
// `[]` or `undefined`, to the type the tests fill it with.
const mocks = vi.hoisted(() => ({
  appFocus: vi.fn<typeof Electron.app.focus>(),
  brandIcon: { isEmpty: () => false },
  closedNotificationIds: [] as string[],
  copyCode: vi.fn<ArrivalActions["copyCode"]>(),
  createdNotifications: [] as Electron.NotificationConstructorOptions[],
  mainWindow: {
    focus: vi.fn<() => void>(),
    isDestroyed: () => false,
    isMinimized: () => false,
    restore: vi.fn<() => void>(),
    show: vi.fn<() => void>(),
  },
  markThreadRead: vi.fn<ArrivalActions["markRead"]>(),
  messages: [] as Omit<NewMailNotificationMessage, "accountId">[],
  notificationListeners: [] as Map<string, (...arguments_: never[]) => void>[],
  openThreadWindow:
    vi.fn<(request: MailThreadRequest) => Promise<TestWindow>>(),
  trashThread: vi.fn<ArrivalActions["trash"]>(),
  writeText: vi.fn<typeof Electron.clipboard.writeText>(),
}));

vi.mock(import("electron"), async (importOriginal) => {
  const original = await importOriginal();

  class TestNotification {
    static isSupported = (): boolean => true;
    readonly id: string;
    readonly listeners = new Map<string, () => void>();

    constructor(options: Electron.NotificationConstructorOptions) {
      this.id = options.id ?? "";
      mocks.createdNotifications.push(options);
      mocks.notificationListeners.push(this.listeners);
    }

    once<Listener extends (...arguments_: never[]) => void>(
      event: string,
      listener: Listener
    ): this {
      this.listeners.set(event, listener);

      return this;
    }

    readonly close = vi.fn<() => void>(() => {
      mocks.closedNotificationIds.push(this.id);
      this.listeners.get("close")?.();
    });

    readonly show = vi.fn<() => void>();
  }

  return {
    ...original,
    BrowserWindow: Object.assign(vi.fn(), original.BrowserWindow, {
      getAllWindows: vi.fn<() => never[]>(() => []),
    }),
    Notification: Object.assign(TestNotification, original.Notification, {
      isSupported: TestNotification.isSupported,
    }),
    app: {
      ...original.app,
      focus: mocks.appFocus,
    },
    clipboard: Object.assign(vi.fn(), original.clipboard, {
      writeText: mocks.writeText,
    }),
    nativeImage: Object.assign(vi.fn(), original.nativeImage, {
      createFromBuffer: vi.fn<() => typeof mocks.brandIcon>(
        () => mocks.brandIcon
      ),
    }),
  };
});

vi.mock(import("../src/main/window/create-window"), () => ({
  createWindow: () => {
    throw new Error("Unexpected live notification window creation");
  },
  getMainWindow: () => {
    throw new Error("Unexpected live notification window lookup");
  },
  openThreadWindow: () =>
    Promise.reject(new Error("Unexpected live notification thread open")),
}));

vi.mock(import("../src/main/mail/sender-brand"), () => ({
  hasCachedSenderBrand: () => Effect.succeed(false),
}));

vi.mock(import("../src/main/settings/account-settings"), () => ({
  isAutomaticCategorizationEnabled: () => Effect.succeed(false),
}));

const notificationDependencies = {
  createWindow: () => {
    throw new Error("Unexpected window creation");
  },
  focusApplication: () => {
    mocks.appFocus({ steal: true });
  },
  getMainWindow: () => mocks.mainWindow,
  openThreadWindow: mocks.openThreadWindow,
} satisfies NewMailNotificationDependencies;

const makeMessage = (messageId: string) => ({
  fromAddress: "sender@example.com",
  fromName: "Sender",
  hasOneTimeCode: false,
  messageId,
  snippet: "A short preview",
  subject: "A subject",
  threadId: `thread-${messageId}`,
});

const codeMessage = {
  ...makeMessage("code"),
  hasOneTimeCode: true,
  snippet: "Your code is 042817",
  subject: "Your code is 042817",
};

const showNotifications = (
  accountId: string,
  resolveSenderBrand: Parameters<typeof showNewMailNotifications>[1] = () =>
    Effect.succeed(null)
) =>
  showNewMailNotifications(
    mocks.messages.map((message) => ({ ...message, accountId })),
    resolveSenderBrand,
    {
      copyCode: mocks.copyCode,
      markRead: mocks.markThreadRead,
      trash: mocks.trashThread,
    },
    notificationDependencies
  ).pipe(Effect.provide(TestDatabase));

const emitNotification = (
  notificationIndex: number,
  event: string,
  details?: { readonly actionIndex: number }
): void => {
  const listener = mocks.notificationListeners[notificationIndex]?.get(event);

  if (listener === undefined) {
    return;
  }

  // oxlint-disable-next-line anti-slop/no-reflect-apply -- Listeners are kept as Notification registered them, each with its own parameters, so no single call signature fits them.
  Reflect.apply(listener, undefined, details === undefined ? [] : [details]);
};

describe(showNewMailNotifications, () => {
  beforeEach(() => {
    for (const listeners of mocks.notificationListeners) {
      listeners.get("close")?.();
    }

    mocks.appFocus.mockClear();
    mocks.closedNotificationIds.length = 0;
    mocks.createdNotifications.length = 0;
    mocks.copyCode.mockReset().mockReturnValue(Effect.void);
    mocks.notificationListeners.length = 0;
    mocks.messages = [];
    mocks.mainWindow.focus.mockClear();
    mocks.mainWindow.restore.mockClear();
    mocks.mainWindow.show.mockClear();
    mocks.markThreadRead.mockReset().mockReturnValue(Effect.void);
    mocks.openThreadWindow.mockReset();
    mocks.openThreadWindow.mockResolvedValue({
      focus: vi.fn<() => void>(),
      isDestroyed: () => false,
      show: vi.fn<() => void>(),
    });
    mocks.trashThread.mockReset().mockReturnValue(Effect.void);
  });

  it("bounds and strips control characters from sender-owned text", () => {
    const copy = toNewMailNotificationCopy({
      hasOneTimeCode: false,
      accountId: "user@example.com",
      fromAddress: "sender@example.com",
      fromName: `Trusted\u0000\u202Eevil${"🙂".repeat(40)}`,
      messageId: "new",
      snippet: "Preview",
      subject: "Subject",
      threadId: "thread-new",
    });

    expect(copy.title).not.toContain("\u0000");
    expect(copy.title).not.toContain("\u202E");
    expect(Buffer.byteLength(copy.title, "utf-8")).toBeLessThanOrEqual(64);
  });

  it("does no notification or brand work when no messages qualify", async () => {
    const resolveBrand = vi.fn<() => Effect.Effect<null>>(() =>
      Effect.succeed(null)
    );

    await Effect.runPromise(
      showNotifications("user@example.com", resolveBrand)
    );

    expect(resolveBrand).not.toHaveBeenCalled();
    expect(mocks.createdNotifications).toStrictEqual([]);
  });

  it("escapes the decoded body back to text only for Linux markup servers", () => {
    const message = {
      hasOneTimeCode: false,
      fromName: null,
      accountId: "user@example.com",
      fromAddress: "sender@example.com",
      messageId: "new",
      snippet: "Davut <davut@example.com> wrote: a & b",
      subject: "Subject",
      threadId: "thread-new",
    };

    expect({
      linux: toNewMailNotificationCopy(message, "linux").body,
      macOS: toNewMailNotificationCopy(message, "darwin").body,
      windows: toNewMailNotificationCopy(message, "win32").body,
    }).toStrictEqual({
      linux: "Davut &lt;davut@example.com&gt; wrote: a &amp; b",
      macOS: "Davut <davut@example.com> wrote: a & b",
      windows: "Davut <davut@example.com> wrote: a & b",
    });
  });

  it("shows the ordinary alert and its actions", async () => {
    mocks.messages = [makeMessage("new")];

    const resolveBrand = vi.fn<() => Effect.Effect<null>>(() =>
      Effect.succeed(null)
    );

    await Effect.runPromise(
      showNotifications("user@example.com", resolveBrand)
    );

    expect(resolveBrand).toHaveBeenCalledOnce();
    expect(mocks.createdNotifications).toHaveLength(1);
    expect(mocks.createdNotifications[0]).toMatchObject({
      actions: [
        { text: "Open", type: "button" },
        { text: "Mark as read", type: "button" },
        { text: "Trash", type: "button" },
      ],
      body: "A short preview",
      subtitle: "A subject",
      title: "Sender <sender@example.com>",
    });
  });

  it.each(["direct dismissal", "saved removal"])(
    "dismisses only the matching account and thread via %s",
    async (source) => {
      mocks.messages = [
        { ...makeMessage("first"), threadId: "shared" },
        { ...makeMessage("second"), threadId: "shared" },
        makeMessage("other"),
      ];
      await Promise.all(
        ["user@example.com", "other@example.com"].map((accountId) =>
          Effect.runPromise(showNotifications(accountId))
        )
      );

      if (source === "direct dismissal") {
        dismissThreadNotifications("user@example.com", "shared");
      } else {
        const removal = {
          accountId: "user@example.com",
          kind: "remove" as const,
          threadId: "shared",
        };

        dismissInactiveThreadNotifications([removal, removal]);
      }

      expect(mocks.closedNotificationIds).toStrictEqual([
        "user@example.com:first",
        "user@example.com:second",
      ]);
    }
  );

  it.each([
    { isUnread: false, labels: ["INBOX"], places: ["inbox"], state: "read" },
    { isUnread: true, labels: [], places: [], state: "archived" },
    { isUnread: true, labels: ["TRASH"], places: ["trash"], state: "trashed" },
    { isUnread: true, labels: ["SPAM"], places: ["spam"], state: "spam" },
    {
      isUnread: true,
      labels: ["INBOX", "TRASH"],
      places: ["trash"],
      state: "trashed with Inbox label",
    },
    {
      isUnread: true,
      labels: ["INBOX", "SPAM"],
      places: ["spam"],
      state: "spam with Inbox label",
    },
  ])(
    "dismisses $state threads while preserving unread Inbox and other-account alerts",
    async ({ isUnread, labels, places }) => {
      mocks.messages = [makeMessage("new")];
      await Promise.all(
        ["user@example.com", "other@example.com"].map((accountId) =>
          Effect.runPromise(showNotifications(accountId))
        )
      );

      const thread = {
        accountId: "user@example.com",
        attachments: [],
        from: "sender@example.com",
        hasAttachments: false,
        hasOneTimeCode: false,
        isUnread: true,
        labels: ["INBOX"],
        latestAt: 1,
        messageCount: 1,
        places: ["inbox"],
        snippet: "Preview",
        subject: "Subject",
        threadId: "thread-new",
      };

      dismissInactiveThreadNotifications([{ kind: "upsert", thread }]);
      // Unread and in the Inbox, though also in a folder a server calls
      // Trash: where it is listed is what main sent, not what a label reads.
      dismissInactiveThreadNotifications([
        {
          kind: "upsert",
          thread: {
            ...thread,
            labels: ["INBOX", "TRASH"],
            places: ["inbox", "label:trash"],
          },
        },
      ]);
      expect(mocks.closedNotificationIds).toStrictEqual([]);

      dismissInactiveThreadNotifications([
        { kind: "upsert", thread: { ...thread, isUnread, labels, places } },
      ]);
      expect(mocks.closedNotificationIds).toStrictEqual([
        "user@example.com:new",
      ]);

      // Replayed sync results must not close an already dismissed alert again.
      dismissInactiveThreadNotifications([
        { kind: "upsert", thread: { ...thread, isUnread, labels, places } },
      ]);
      expect(mocks.closedNotificationIds).toStrictEqual([
        "user@example.com:new",
      ]);
    }
  );

  it.each([
    ["Open action", "action", { actionIndex: 0 }],
    ["notification click", "click", undefined],
  ])(
    "opens the account-scoped thread when the notification receives %s",
    async (_activation, event, details) => {
      mocks.messages = [makeMessage("new")];
      const focused = Promise.withResolvers<null>();
      mocks.openThreadWindow.mockResolvedValueOnce({
        focus: vi.fn<() => void>(() => focused.resolve(null)),
        isDestroyed: () => false,
        show: vi.fn<() => void>(),
      });

      await Effect.runPromise(showNotifications("user@example.com"));

      emitNotification(0, event, details);

      await focused.promise;
      expect(mocks.openThreadWindow).toHaveBeenCalledWith({
        accountId: "user@example.com",
        threadId: "thread-new",
      });
      expect(mocks.appFocus).toHaveBeenCalledWith({ steal: true });
    }
  );

  it("hides the code in notification text and waits for an explicit click", async () => {
    mocks.messages = [codeMessage];
    await Effect.runPromise(showNotifications("second@example.com"));

    expect(mocks.createdNotifications).toHaveLength(1);
    expect(mocks.createdNotifications[0]).toMatchObject({
      title: "One-time code from sender@example.com",
      body: "Click to copy the latest code and mark as read.",
    });
    expect(JSON.stringify(mocks.createdNotifications)).not.toContain("042817");
    expect(mocks.copyCode).not.toHaveBeenCalled();
  });

  it("keeps the alert private and returns a dropped fetch to the session owner", async () => {
    resetDatabase();
    insertAccount("gmail");
    const server = new FakeImapServer(GMAIL_MAILBOXES);
    const scope = scopeFor(server, gmailDialect);
    await syncFully(scope);
    server.deliver(
      ALL_MAIL,
      gmailMessage("501", "501", {
        envelope: envelope({ subject: "Sign in with 001379" }),
        flags: [],
        sections: { "1": "<p>Login code</p><h2>001379</h2>" },
      })
    );
    const changes = await run(syncAccount(scope));
    server.dropFetch = () => true;

    const failure = await Effect.runPromise(
      announceArrivals(
        demoAccountId,
        changes.arrived ?? [],
        {
          copyCode: mocks.copyCode,
          markRead: mocks.markThreadRead,
          trash: mocks.trashThread,
        },
        {
          accountId: scope.accountId,
          fetch: (candidates) => fetchBodies(scope, candidates),
          publish: () => Effect.void,
        }
      ).pipe(Effect.provide(Layer.merge(TestDatabase, TestStore)), Effect.flip)
    );

    expect(failure._tag).toBe("MailConnectionError");
    expect(messageRow("501")?.body_state).toBe("none");
    expect(mocks.createdNotifications).toMatchObject([
      { id: `${demoAccountId}:501`, body: "", subtitle: "(No subject)" },
    ]);
    expect(JSON.stringify(mocks.createdNotifications)).not.toContain("001379");
  });

  it("skips oversized downloads and rechecks unread state after fetching alert bodies", async () => {
    resetDatabase();
    insertAccount("gmail");
    const server = new FakeImapServer(GMAIL_MAILBOXES);
    const scope = scopeFor(server, gmailDialect);
    await syncFully(scope);
    server.deliver(
      ALL_MAIL,
      gmailMessage("501", "501", {
        flags: [],
        size: 128 * 1024 + 1,
      })
    );
    server.deliver(
      ALL_MAIL,
      gmailMessage("502", "502", {
        flags: [],
        sections: { "1": "<p>Login code</p><h2>001379</h2>" },
      })
    );
    const changes = await run(syncAccount(scope));

    await Effect.runPromise(
      announceArrivals(
        demoAccountId,
        changes.arrived ?? [],
        {
          copyCode: mocks.copyCode,
          markRead: mocks.markThreadRead,
          trash: mocks.trashThread,
        },
        {
          accountId: scope.accountId,
          fetch: (candidates) =>
            fetchBodies(scope, candidates).pipe(
              Effect.tap(() => setThreadRead(scope, ThreadId.make("502"), true))
            ),
          publish: () => Effect.void,
        }
      ).pipe(Effect.provide(Layer.merge(TestDatabase, TestStore)))
    );

    expect(messageRow("501")?.body_state).toBe("none");
    expect(messageRow("502")).toMatchObject({
      body_state: "ready",
      is_unread: 0,
    });
    expect(mocks.createdNotifications).toMatchObject([
      { id: `${demoAccountId}:501` },
    ]);
  });

  it.each([
    ["labeled", "<p>Your sign-in code is <span>001379</span>.</p>"],
    [
      "isolated",
      "<p>Confirmez votre identité</p><h2>001379</h2><p>Valable dix minutes.</p>",
    ],
  ])(
    "checks only pending alert bodies and copies the latest %s code from an older alert",
    async (_kind, html) => {
      resetDatabase();
      insertAccount("gmail");
      const server = new FakeImapServer(GMAIL_MAILBOXES);
      const scope = scopeFor(server, gmailDialect);
      await syncFully(scope);
      server.deliver(ALL_MAIL, gmailMessage("999", "999"));
      server.deliver(
        ALL_MAIL,
        gmailMessage("501", "501", {
          flags: [],
          headers: { "OTP-Token": '"old"; origin="https://example.com"' },
        })
      );
      server.deliver(
        ALL_MAIL,
        gmailMessage("502", "501", {
          flags: [],
          sections: { "1": html },
        })
      );
      const changes = await run(syncAccount(scope));
      const marked = Promise.withResolvers<null>();
      const publish = vi.fn<() => Effect.Effect<void>>(() => Effect.void);
      mocks.writeText.mockResolvedValueOnce();

      await Effect.runPromise(
        announceArrivals(
          demoAccountId,
          changes.arrived ?? [],
          {
            copyCode: (request) =>
              copyThreadCode(request).pipe(Effect.provide(TestDatabase)),
            markRead: () =>
              Effect.sync(() => {
                marked.resolve(null);
              }),
            trash: mocks.trashThread,
          },
          {
            accountId: scope.accountId,
            fetch: (candidates) => fetchBodies(scope, candidates),
            publish,
          }
        ).pipe(Effect.provide(Layer.merge(TestDatabase, TestStore)))
      );

      expect(
        ["999", "501", "502"].map((id) => messageRow(id)?.body_state)
      ).toStrictEqual(["none", "none", "ready"]);
      expect(publish).toHaveBeenCalledOnce();
      expect(mocks.createdNotifications).toMatchObject([
        {
          id: `${demoAccountId}:501`,
          body: "Click to copy the latest code and mark as read.",
        },
        {
          id: `${demoAccountId}:502`,
          body: "Click to copy the latest code and mark as read.",
        },
      ]);
      expect(JSON.stringify(mocks.createdNotifications)).not.toContain(
        "001379"
      );
      emitNotification(0, "click");
      await marked.promise;
      expect(mocks.writeText).toHaveBeenCalledExactlyOnceWith("001379");
    }
  );

  it("copies the newer arrival when clicking an older alert before either body downloads", async () => {
    resetDatabase();
    insertAccount("gmail");
    const server = new FakeImapServer(GMAIL_MAILBOXES);
    const scope = scopeFor(server, gmailDialect);
    await syncFully(scope);

    const deliver = (id: string, code: string) =>
      server.deliver(
        ALL_MAIL,
        gmailMessage(id, "501", {
          flags: [],
          headers: { "OTP-Token": `"${code}"; origin="https://example.com"` },
        })
      );

    deliver("501", "first");
    const changes = await run(syncAccount(scope));

    const messages = await readNotificationMessages(
      remoteDatabase,
      demoAccountId,
      changes.arrived ?? []
    );

    const marked = Promise.withResolvers<null>();
    mocks.writeText.mockResolvedValueOnce();

    await Effect.runPromise(
      showNewMailNotifications(
        messages,
        () => Effect.succeed(null),
        {
          copyCode: (request) =>
            copyThreadCode(request).pipe(Effect.provide(TestDatabase)),
          markRead: (request) =>
            setThreadRead(scope, ThreadId.make(request.threadId), true).pipe(
              Effect.provide(TestStore),
              Effect.tap(() => Effect.sync(() => marked.resolve(null))),
              Effect.asVoid
            ),
          trash: mocks.trashThread,
        },
        notificationDependencies
      ).pipe(Effect.provide(TestDatabase))
    );

    expect(mocks.createdNotifications).toHaveLength(1);
    deliver("502", "042817");
    await run(syncAccount(scope));
    emitNotification(0, "click");
    await marked.promise;

    expect(mocks.writeText).toHaveBeenCalledExactlyOnceWith("042817");
    expect(threadRow("501")?.is_unread).toBe(0);
    expect(mocks.openThreadWindow).not.toHaveBeenCalled();
  });

  it("copies once and marks only the matching thread read after success", async () => {
    mocks.messages = [codeMessage];

    const copied = Promise.withResolvers<null>();
    const marked = Promise.withResolvers<null>();
    mocks.copyCode.mockReturnValueOnce(
      Effect.promise(() => copied.promise).pipe(Effect.asVoid)
    );
    mocks.markThreadRead.mockReturnValueOnce(
      Effect.sync(() => marked.resolve(null))
    );

    await Effect.runPromise(showNotifications("second@example.com"));

    emitNotification(0, "click");
    emitNotification(0, "action", { actionIndex: 0 });

    const target = {
      accountId: "second@example.com",
      threadId: codeMessage.threadId,
    };

    expect(mocks.copyCode).toHaveBeenCalledExactlyOnceWith(target);
    expect(mocks.markThreadRead).not.toHaveBeenCalled();
    copied.resolve(null);
    await marked.promise;
    expect(mocks.markThreadRead).toHaveBeenCalledExactlyOnceWith(target);
    expect(mocks.openThreadWindow).not.toHaveBeenCalled();
    expect(mocks.appFocus).not.toHaveBeenCalled();
  });

  it("leaves a code unread and reports a private copy failure without exposing it", async () => {
    mocks.messages = [codeMessage];
    mocks.copyCode.mockReturnValueOnce(Effect.fail("private error 042817"));
    await Effect.runPromise(showNotifications("user@example.com"));

    emitNotification(0, "click");
    expect(mocks.createdNotifications[1]?.title).toBe(
      "Could not copy one-time code"
    );
    expect(JSON.stringify(mocks.createdNotifications)).not.toContain("042817");
    expect(mocks.markThreadRead).not.toHaveBeenCalled();
    expect(mocks.openThreadWindow).not.toHaveBeenCalled();
  });

  it("keeps Open explicit for codes and opens an ordinary reply to a code normally", async () => {
    mocks.messages = [
      codeMessage,
      {
        ...makeMessage("reply"),
        threadId: codeMessage.threadId,
        subject: "Follow-up",
        snippet: "",
      },
    ];
    await Effect.runPromise(showNotifications("user@example.com"));

    expect(mocks.createdNotifications[1]).toMatchObject({
      body: "",
      subtitle: "Follow-up",
    });
    emitNotification(0, "action", { actionIndex: 0 });
    emitNotification(0, "click");
    emitNotification(1, "click");
    expect(mocks.openThreadWindow).toHaveBeenCalledTimes(2);
    expect(mocks.copyCode).not.toHaveBeenCalled();
  });

  it("marks the account-scoped thread as read from the notification action", async () => {
    mocks.messages = [makeMessage("new")];

    await Effect.runPromise(showNotifications("user@example.com"));

    emitNotification(0, "action", { actionIndex: 1 });

    expect(mocks.markThreadRead).toHaveBeenCalledWith({
      accountId: "user@example.com",
      threadId: "thread-new",
    });
    expect(mocks.openThreadWindow).not.toHaveBeenCalled();
  });

  it("moves the account-scoped thread to trash from the notification action", async () => {
    mocks.messages = [makeMessage("new")];

    await Effect.runPromise(showNotifications("user@example.com"));

    emitNotification(0, "action", { actionIndex: 2 });

    expect(mocks.trashThread).toHaveBeenCalledWith({
      accountId: "user@example.com",
      threadId: "thread-new",
    });
    expect(mocks.markThreadRead).not.toHaveBeenCalled();
    expect(mocks.openThreadWindow).not.toHaveBeenCalled();
  });

  it("focuses the main window when the notification thread cannot open", async () => {
    mocks.messages = [makeMessage("new")];
    mocks.openThreadWindow.mockRejectedValue(new Error("load failed"));
    const focused = Promise.withResolvers<null>();
    mocks.mainWindow.focus.mockImplementationOnce(() => {
      focused.resolve(null);
    });

    await Effect.runPromise(showNotifications("user@example.com"));

    mocks.notificationListeners[0]?.get("click")?.();

    await focused.promise;
    expect(mocks.mainWindow.focus).toHaveBeenCalledOnce();
  });

  it("rasterizes an authenticated BIMI logo for the native icon", async () => {
    mocks.messages = [makeMessage("branded")];

    const svg = Buffer.from(
      '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>'
    ).toString("base64");

    await Effect.runPromise(
      showNotifications("user@example.com", () =>
        Effect.succeed({
          domain: "example.com",
          imageDataUrl: `data:image/svg+xml;base64,${svg}`,
          source: "bimi" as const,
        })
      )
    );

    expect(mocks.createdNotifications).toHaveLength(1);
    expect(mocks.createdNotifications[0]).toMatchObject({
      icon: mocks.brandIcon,
    });
  });
});

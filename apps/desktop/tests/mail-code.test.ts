import { accountSettings } from "@repo/database/schemas";
import { genericDialect, gmailDialect } from "@repo/mail/dialects";
import { parseHeaderBlock } from "@repo/mail/headers";
import { AccountId, MessageId } from "@repo/mail/ids";
import { MailEngineStore } from "@repo/mail/store";
import { bodyStep } from "@repo/mail/sync";
import { Effect, Schema } from "effect";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { copyOneTimeCode } from "../src/main/ipc/methods/mail-code";
import { findBodyCode, readBodyCode } from "../src/main/mail/engine/body-code";
import type { MailDatabase } from "../src/main/mail/engine/mail-database";
import {
  readNotificationMessages,
  readThreadCode,
  readThreadPage,
  readThreadSummaries,
} from "../src/main/mail/engine/mail-reads";
import { readOtpToken } from "../src/main/mail/engine/otp-token";
import { toIndexText } from "../src/main/mail/message-text";
import { mailApi } from "../src/preload/mail-api";
import { MailThreadMutationReply } from "../src/shared/ipc/mail";
import type { MailThreadRequest } from "../src/shared/ipc/mail";
import { FakeImapServer, envelope } from "./fixtures/fake-imap-server";
import {
  accountId,
  ALL_MAIL,
  connection,
  genericMessage,
  GMAIL_MAILBOXES,
  gmailMessage,
  ICLOUD_MAILBOXES,
  insertAccount,
  messageRow,
  remoteDatabase,
  resetDatabase,
  run,
  scopeFor,
  syncFully,
  TestDatabase,
  TRASH,
} from "./fixtures/mail-engine-harness";
import { found } from "./fixtures/rows";

const writeText = vi.hoisted(() => vi.fn<(text: string) => Promise<void>>());

const invoke = vi.hoisted(() =>
  vi.fn<
    (
      channel: string,
      input: MailThreadRequest
    ) => Promise<MailThreadMutationReply>
  >()
);

// oxlint-disable-next-line vitest/prefer-import-in-mock
vi.mock("electron", () => ({
  clipboard: { writeText },
  ipcRenderer: { invoke },
}));

// oxlint-disable-next-line vitest/prefer-import-in-mock
vi.mock("../src/main/mail/engine/mail-engine", () => ({
  inAccountEngine: <A, E>(
    _account: string,
    operation: Effect.Effect<A, E, MailDatabase>
  ) => Effect.provide(operation, TestDatabase),
}));

const request = { accountId, threadId: "501" };
const token = (code: string) => `"${code}"; origin="https://example.com"`;

const read = (block: string) =>
  readOtpToken(parseHeaderBlock(Buffer.from(block)));

const detectHtmlCode = (html: string) =>
  findBodyCode("Sign in", toIndexText(html), html);

const replaceBody = (
  headers: { name: string; value: string }[],
  text: string
) =>
  run(
    Effect.gen(function* replace() {
      const store = yield* MailEngineStore;

      return yield* store.saveBodies(accountId, [
        { headers, messageId: MessageId.make("501"), text },
      ]);
    })
  );

const seedCode = async (id = accountId, code = "old-code") => {
  insertAccount("gmail", "gmail", id);
  const server = new FakeImapServer(GMAIL_MAILBOXES);
  const scope = { ...scopeFor(server, gmailDialect), accountId: id };

  const deliver = (messageId: string, received: number, value: string) =>
    server.deliver(
      ALL_MAIL,
      gmailMessage(messageId, request.threadId, {
        flags: [],
        headers: { "OTP-Token": token(value) },
        internalDate: received,
      })
    );

  deliver("501", 1000, code);
  await syncFully(scope);
  await run(bodyStep(scope));

  return { deliver, scope, server };
};

describe("copy one-time code", () => {
  beforeEach(() => {
    resetDatabase();
    writeText.mockReset().mockResolvedValue();
  });

  it("uses only one structured, top-level header with a canonical HTTPS origin", () => {
    expect(
      read('OtP-ToKeN: "00A-1b";\r\n origin="https://example.com"; other=?1')
    ).toBe("00A-1b");

    for (const invalid of [
      `Subject: Your code is 123456\r\n\r\nOTP-Token: ${token("123456")}`,
      `X-OTP: ${token("123456")}`,
      `OTP-Token: ${token("123456")}\r\notp-token: ${token("123456")}`,
      `OTP-Token: ${token("123456")}\n${"List-Id: x\n".repeat(999)}OTP-Token: ${token("654321")}`,
      'OTP-Token: "123456"',
      'OTP-Token: "=?UTF-8?Q?123456?="; origin="https://example.com"',
      'OTP-Token: 123456; origin="https://example.com"',
      'OTP-Token: "123456"; origin="http://example.com"',
      'OTP-Token: "123456"; origin="https://example.com/path"',
      `OTP-Token: ${token("")}`,
      `OTP-Token: ${token("a".repeat(65))}`,
      `OTP-Token: ${token("abc;xyz")}`,
      `OTP-Token: ${token("123456")}, "654321"`,
    ]) {
      expect(read(invalid)).toBeUndefined();
    }
  });

  it("uses received order for incremental arrivals before the body download", async () => {
    const { deliver, scope } = await seedCode();

    const page = await readThreadPage(remoteDatabase, {
      accountIds: [accountId],
    });

    expect(page.threads[0]?.hasOneTimeCode).toBeTruthy();
    expect(JSON.stringify(page)).not.toContain("old-code");

    deliver("502", 3000, "00A-1b");
    deliver("503", 2000, "middle-code");
    await syncFully(scope);
    expect(messageRow("502")?.body_state).toBe("none");
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "00A-1b"
    );
    await run(bodyStep(scope));
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "00A-1b"
    );
  });

  it.each([
    ["Your sign-in code", "Enter 002347 to continue.", "002347"],
    ["Welcome", "Your verification code is: 002347.", "002347"],
    ["Welcome", "002347 is your login code.", "002347"],
    ["Sign in", "Device 987654. Security code: 002347.", "002347"],
    ["Welcome", "Postal code 987654. Login code: 002347.", "002347"],
    ["Welcome", "Your OTP is 002347. It expires in 10 minutes.", "002347"],
    ["Giriş", "Merhaba\n\n002347\n\nSüre: 5 dakika", "002347"],
    ["الدخول", "رمز الدخول\n٠١٢٣٤٥\n", "٠١٢٣٤٥"],
    ["認証 ０４２８１７", "番号は ０４２８１７ です。", "０４２８１７"],
    ["Bestätigung 072314", "Nutze 072314 zum Anmelden.", "072314"],
  ])("recognizes verification language in %s", (subject, body, code) => {
    const offset = findBodyCode(subject, body);
    expect(offset).toBe(body.indexOf(code));
    expect(readBodyCode(body, body.indexOf(code))).toBe(code);
  });

  it.each([
    ["Fjordrad · ०१२३४५", "इसे दर्ज करें: ०१२३४५।", "०१२३४५"],
    [
      "Välkommen",
      "Ange följande nummer\n\n005872\n\nGäller i tio minuter.",
      "005872",
    ],
    ["Είσοδος", "Πληκτρολογήστε\r\n002315\r\nΜην το κοινοποιήσετε.", "002315"],
  ])(
    "recognizes a code without a language hint in %s",
    (subject, body, code) => {
      const offset = findBodyCode(subject, body);
      expect(offset).toBe(body.indexOf(code));
      expect(readBodyCode(body, body.indexOf(code))).toBe(code);
    }
  );

  it("uses the visible layout when no sign-in words are recognized", () => {
    for (const html of [
      "<p>Confirmez votre identité</p><h2>042817</h2><p>Valable dix minutes.</p>",
      "请输入<br>042817<br>请勿与他人分享",
      '<p>Accedi</p><span style="letter-spacing: 6px">042817</span>',
      "<p>Masukkan <code>042817</code></p>",
    ]) {
      const text = toIndexText(html);
      expect(findBodyCode("Fjordrad", text, html)).toBe(text.indexOf("042817"));
    }
  });

  it("does not mistake HTML source whitespace, quoted history or competing numbers for layout evidence", () => {
    for (const html of [
      "<p>Artikel\n042817\nist verfügbar.</p>",
      "<p>Artikel</p><span hidden>042817</span><p>Verfügbar</p>",
      "<p>Artikel</p><blockquote><code>042817</code></blockquote><p>Verfügbar</p>",
      "<p>Artikel</p><code>042817</code><p>931256</p>",
      "<p>Artikel</p><p>€ 042817</p><p>Verfügbar</p>",
      "<p>Artikel</p><p><a href='https://example.com'>042817</a></p><p>Verfügbar</p>",
    ]) {
      expect(findBodyCode("Fjordrad", toIndexText(html), html)).toBeUndefined();
    }
  });

  it("uses visible text regardless of HTML styling and ignores links, quotes and hidden content", () => {
    for (const html of [
      "<p>Enter <span>042817</span> to continue.</p>",
      "<p>Confirmer</p><div><span>042817</span></div>",
      "登入<br>042817<br>謝謝",
      '<table><tr><td style="font-size: 32px">042817</td></tr></table>',
      "<p>確認</p><h2>04&#50;817</h2>",
    ]) {
      expect(detectHtmlCode(html)).toBe(toIndexText(html).indexOf("042817"));
    }

    for (const html of [
      '<div style="display: none"><h1>042817</h1></div>',
      '<div aria-hidden="true"><p>042817</p></div>',
      '<div class="gmail_quote"><p>042817</p></div>',
      "<blockquote><strong>042817</strong></blockquote>",
      '<a href="https://example.com"><b>042817</b></a>',
      "<p>042817</p><p>921356</p>",
      "<p>Hi</p><script>042817</script><!-- <p>042817</p> -->",
    ]) {
      expect(detectHtmlCode(html)).toBeUndefined();
    }
  });

  it("rejects ambiguous numbers, receipts, URLs, quoted history and overlong messages", () => {
    for (const [subject, body] of [
      ["Order confirmation", "Your order number is 042817"],
      ["Order number", "042817"],
      ["Discount code", "Use 042817 to save today."],
      ["Sign in", "Verification code: 042817. Login code: 123456."],
      ["Sign in", "https://example.com/pay/042817"],
      ["Sign in", "€ 042817"],
      ["Sign in", "> Verification code: 042817"],
      ["Invoice #042817", "Invoice #042817"],
      ["042817", "https://example.com/pay/042817"],
      ["042817", "€ 042817"],
      ["Tickets", "Reference 042817 for your booking."],
      ["912345", "042817"],
      ["Login", "123456\n987654"],
      ["Login", "123456789012345"],
      ["Login", "20261217"],
      ["Login", "2026-12-17"],
      ["Login", "1234"],
      ["042817", "> 042817"],
      ["Login", `042817\n${"x".repeat(2000)}`],
    ] as const) {
      expect(findBodyCode(subject, body)).toBeUndefined();
    }
  });

  it("does not promote a styled order number or a hidden keyword to a code", () => {
    for (const html of [
      "<p>Order number</p><h2>456789</h2>",
      "<p>Order <span>042817</span></p>",
      "<p>Order number 456789. Sign in to track it.</p>",
      "<div hidden>Verification code</div><b>456789</b>",
      "<blockquote>Login code</blockquote><p>456789</p>",
    ]) {
      expect(
        findBodyCode("Your order number", toIndexText(html), html)
      ).toBeUndefined();
    }
  });

  it("keeps an inline code out of the first alert and leaves order alerts alone", async () => {
    const { scope, server } = await seedCode();
    server.deliver(
      ALL_MAIL,
      gmailMessage("502", "502", {
        flags: [],
        sections: { "1": "<p>Your sign-in code is 654321.</p>" },
      })
    );
    server.deliver(
      ALL_MAIL,
      gmailMessage("503", "503", {
        envelope: envelope({ subject: "Your order number" }),
        flags: [],
        sections: { "1": "<p>Order number</p><h2>456789</h2>" },
      })
    );
    await syncFully(scope);
    await run(bodyStep(scope));

    const alerts = await readNotificationMessages(remoteDatabase, accountId, [
      "502",
      "503",
    ]);

    expect(alerts).toMatchObject([
      {
        messageId: "503",
        hasOneTimeCode: false,
        snippet: "Order number 456789",
      },
      { messageId: "502", hasOneTimeCode: true, subject: "", snippet: "" },
    ]);
    expect(JSON.stringify(alerts)).not.toContain("654321");
    await expect(
      readThreadCode(remoteDatabase, { accountId, threadId: "503" })
    ).resolves.toBeUndefined();
  });

  it("keeps conflicting codes private without offering to copy either one", async () => {
    const { scope, server } = await seedCode();
    server.deliver(
      ALL_MAIL,
      gmailMessage("502", "502", {
        flags: [],
        envelope: envelope({ subject: "Login code: 123456" }),
        sections: { "1": "<p>Login code: 654321</p>" },
      })
    );
    await syncFully(scope);
    await run(bodyStep(scope));

    await expect(
      readNotificationMessages(remoteDatabase, accountId, ["502"])
    ).resolves.toMatchObject([
      { hasOneTimeCode: false, subject: "", snippet: "" },
    ]);
  });

  it("replaces an older header code with a newer body code without exposing it in alerts", async () => {
    const { scope, server } = await seedCode();
    server.deliver(
      ALL_MAIL,
      gmailMessage("502", request.threadId, {
        flags: [],
        sections: { "1": "<p>Your sign-in code is 006173.</p>" },
      })
    );
    await syncFully(scope);
    await expect(
      readThreadCode(remoteDatabase, request)
    ).resolves.toBeUndefined();
    await run(bodyStep(scope));
    await Effect.runPromise(copyOneTimeCode.handler(request));
    expect(writeText).toHaveBeenCalledExactlyOnceWith("006173");

    const alerts = await readNotificationMessages(remoteDatabase, accountId, [
      "502",
    ]);

    expect(alerts).toMatchObject([
      { hasOneTimeCode: true, subject: "", snippet: "" },
    ]);
    expect(JSON.stringify(alerts)).not.toContain("006173");
  });

  it("prefers an explicit header and skips fallback on malformed fields and list mail", async () => {
    await seedCode();

    const text = "Your verification code is\n006173\nKeep this number private.";
    await replaceBody([{ name: "OTP-Token", value: token("00A-1b") }], text);
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "00A-1b"
    );
    await replaceBody([{ name: "OTP-Token", value: "invalid" }], text);
    await expect(
      readThreadCode(remoteDatabase, request)
    ).resolves.toBeUndefined();
    await replaceBody(
      [{ name: "List-Unsubscribe", value: "<https://example.com>" }],
      text
    );
    await expect(
      readThreadCode(remoteDatabase, request)
    ).resolves.toBeUndefined();
  });

  it("does not guess from the body when the header limit hides a duplicate", async () => {
    const { scope, server } = await seedCode();
    server.deliver(
      ALL_MAIL,
      gmailMessage("502", "502", {
        headers: {
          "OTP-Token": `${token("first")}\r\n${"References: <x@example.com>\r\n".repeat(999)}OTP-Token: ${token("second")}`,
        },
        sections: { "1": "<p>Verification code</p><h2>006173</h2>" },
      })
    );
    await syncFully(scope);
    await run(bodyStep(scope));
    expect(messageRow("502")?.body_state).toBe("ready");
    await expect(
      readThreadCode(remoteDatabase, { accountId, threadId: "502" })
    ).resolves.toBeUndefined();
  });

  it("removes the old position when a body is replaced or deleted", async () => {
    await seedCode();
    await replaceBody([], "Login code: 012345");
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "012345"
    );
    await replaceBody([], "Nothing to copy.");
    await expect(
      readThreadCode(remoteDatabase, request)
    ).resolves.toBeUndefined();
    await replaceBody([], "Login code: 012345");
    connection
      .prepare(
        "DELETE FROM mail_messages WHERE account_id = ? AND message_id = ?"
      )
      .run(accountId, "501");
    expect(
      connection.prepare("SELECT * FROM mail_body_codes").all()
    ).toStrictEqual([]);
  });

  it("withholds the previous code only until a newer reply is checked", async () => {
    const { scope, server } = await seedCode();

    server.deliver(ALL_MAIL, gmailMessage("504", request.threadId));
    await syncFully(scope);
    await expect(
      readThreadCode(remoteDatabase, request)
    ).resolves.toBeUndefined();
    await run(bodyStep(scope));
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "old-code"
    );
  });

  it("keeps a code and its preview off alerts, even for an ordinary reply in the same thread", async () => {
    const { scope, server } = await seedCode();

    server.deliver(
      ALL_MAIL,
      gmailMessage("502", request.threadId, {
        envelope: envelope({ subject: "Use 042817" }),
        flags: [],
        headers: { "oTp-ToKeN": token("042817") },
        sections: { "1": "Your code is 042817" },
      })
    );
    await syncFully(scope);

    const alerts = await readNotificationMessages(remoteDatabase, accountId, [
      "502",
    ]);

    expect(alerts).toMatchObject([
      { hasOneTimeCode: true, subject: "", snippet: "" },
    ]);
    expect(JSON.stringify(alerts)).not.toContain("042817");
    await run(bodyStep(scope));
    expect(messageRow("502")?.snippet).toContain("042817");

    server.deliver(
      ALL_MAIL,
      gmailMessage("503", request.threadId, { flags: [] })
    );
    await syncFully(scope);

    await expect(
      readNotificationMessages(remoteDatabase, accountId, ["503"])
    ).resolves.toMatchObject([
      { hasOneTimeCode: false, snippet: "", subject: "Subject 501" },
    ]);
  });

  it("selects only unread Inbox arrivals and respects per-account notification preferences", async () => {
    const { scope, server } = await seedCode();
    const other = AccountId.make("alerts@example.com");
    await seedCode(other, "another-code");
    await remoteDatabase
      .insert(accountSettings)
      .values({
        accountEmail: other,
        notificationsEnabled: false,
        updatedAt: 1,
      })
      .run();

    server.deliver(ALL_MAIL, gmailMessage("502", "502"));
    server.deliver(
      ALL_MAIL,
      gmailMessage("503", "503", { flags: [], gmailLabels: [] })
    );
    server.deliver(
      ALL_MAIL,
      gmailMessage("504", "504", {
        flags: [],
        headers: { "List-Id": "mention OTP-Token in a different field" },
        sections: { "1": "it's &lt;here&gt; &amp; now" },
      })
    );
    await syncFully(scope);
    await run(bodyStep(scope));

    const ids = ["501", "502", "503", "504"];
    await expect(
      readNotificationMessages(remoteDatabase, other, ids)
    ).resolves.toStrictEqual([]);
    await expect(
      readNotificationMessages(remoteDatabase, accountId, ids)
    ).resolves.toMatchObject([
      {
        accountId,
        messageId: "504",
        hasOneTimeCode: false,
        snippet: "it's <here> & now",
      },
      { accountId, messageId: "501", hasOneTimeCode: true },
    ]);
  });

  it("copies through the bridge without opening the message or returning the code", async () => {
    const { deliver, scope } = await seedCode();

    invoke.mockImplementationOnce(async (channel, input) => {
      expect(channel).toBe(copyOneTimeCode.channel);

      const reply = await Effect.runPromise(copyOneTimeCode.handler(input));

      return Schema.decodeUnknownSync(MailThreadMutationReply)(reply);
    });

    // The row was rendered before a newer code arrived for the same thread.
    deliver("502", 2000, "new-code");
    await syncFully(scope);

    expect(copyOneTimeCode.channel).toBe("desktop:mail:copy-one-time-code");
    await expect(mailApi.copyOneTimeCode(request)).resolves.toStrictEqual({
      data: undefined,
      ok: true,
    });
    expect(writeText).toHaveBeenCalledExactlyOnceWith("new-code");
    expect(messageRow("502")?.is_unread).toBe(1);
  });

  it("excludes a newer code in Trash from an Inbox conversation", async () => {
    const { scope, server } = await seedCode();

    server.deliver(
      TRASH,
      gmailMessage("502", request.threadId, {
        gmailLabels: ["\\Trash"],
        headers: { "OTP-Token": token("hidden-code") },
      })
    );
    await syncFully(scope);
    await run(bodyStep(scope));

    expect(messageRow("502")?.body_state).toBe("ready");
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "old-code"
    );
  });

  it("redacts a failed clipboard write", async () => {
    await seedCode();
    writeText.mockRejectedValueOnce(new Error("private clipboard error"));
    await expect(
      Effect.runPromise(copyOneTimeCode.handler(request))
    ).resolves.toStrictEqual({
      error: "Could not copy one-time code",
      ok: false,
    });
  });

  it("keeps matching thread and message ids separate in All Accounts", async () => {
    const otherId = AccountId.make("other@example.com");

    await seedCode(accountId, "first");
    await seedCode(otherId, "second");
    await replaceBody([], "🔑 OTP\n012378");

    const page = await readThreadPage(remoteDatabase, {
      accountIds: [accountId, otherId],
    });

    expect(page.threads.map((t) => t.hasOneTimeCode)).toStrictEqual([
      true,
      true,
    ]);
    await Effect.runPromise(
      copyOneTimeCode.handler({ ...request, accountId: otherId })
    );
    expect(writeText).toHaveBeenCalledExactlyOnceWith("second");
    await expect(readThreadCode(remoteDatabase, request)).resolves.toBe(
      "012378"
    );
  });

  it("rejects malformed requests and never writes when no code is available", async () => {
    const error = await Effect.runPromise(
      Effect.flip(copyOneTimeCode.handler({ ...request, accountId: "" }))
    );

    expect(Schema.isSchemaError(error)).toBeTruthy();
    await expect(
      Effect.runPromise(copyOneTimeCode.handler(request))
    ).resolves.toMatchObject({ ok: false });
    expect(writeText).not.toHaveBeenCalled();
  });

  it("keeps IMAP References when requesting a code for an arriving reply", async () => {
    insertAccount("generic");
    const server = new FakeImapServer(ICLOUD_MAILBOXES, ["IDLE"]);
    const scope = scopeFor(server, genericDialect);
    server.deliver("INBOX", genericMessage("first"));
    await syncFully(scope);
    server.deliver(
      "INBOX",
      genericMessage("reply", {
        flags: [],
        headers: {
          references: "<first@example.com>",
          "otp-token": token("042817"),
        },
        internalDate: 1_700_000_001_000,
      })
    );
    await syncFully(scope);

    const { threads } = await readThreadPage(remoteDatabase, {
      accountIds: [accountId],
    });

    expect(threads).toHaveLength(1);
    const thread = found(threads[0]);
    expect(thread).toMatchObject({ hasOneTimeCode: true, messageCount: 2 });
    await expect(readThreadCode(remoteDatabase, thread)).resolves.toBe(
      "042817"
    );
  });

  it("publishes availability for ordinary IMAP and ignores duplicate fields", async () => {
    insertAccount("generic");
    const server = new FakeImapServer(ICLOUD_MAILBOXES, ["IDLE"]);

    for (const id of ["one", "two"]) {
      server.deliver(
        "INBOX",
        genericMessage(id, {
          headers:
            id === "two"
              ? { "otp-token": token("000042"), "OTP-Token": token("000043") }
              : { "otp-token": token("000042") },
          sections: { "1": "Your verification code is 111111" },
          structure: { size: 32, type: "text/plain" },
        })
      );
    }

    const scope = scopeFor(server, genericDialect);
    await syncFully(scope);
    await run(bodyStep(scope));

    const { threads } = await readThreadPage(remoteDatabase, {
      accountIds: [accountId],
    });

    const summaries = await readThreadSummaries(
      remoteDatabase,
      accountId,
      threads.map((t) => t.threadId)
    );

    const withCode = summaries.filter((t) => t.hasOneTimeCode);
    expect(withCode.map((t) => t.subject)).toStrictEqual(["one"]);
    await expect(
      readThreadCode(remoteDatabase, found(withCode[0]))
    ).resolves.toBe("000042");
  });
});

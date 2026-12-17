import type { MailStoreError } from "@repo/mail/errors";
import { Effect, Schema } from "effect";
import { app, nativeImage, Notification } from "electron";
import type { NativeImage } from "electron";
import sharp from "sharp";

import type {
  MailSenderBrand,
  MailThreadListChange,
  MailThreadRequest,
} from "../../shared/ipc/mail";
import { isListedIn } from "../../shared/mailbox-places";
import {
  createWindow,
  getMainWindow,
  openThreadWindow,
} from "../window/create-window";
import type { MailDatabase } from "./engine/mail-database";
import type { NewMailNotificationMessage } from "./engine/mail-reads";

const MAX_NOTIFICATION_BODY_BYTES = 128;
const MAX_NOTIFICATION_HEADING_BYTES = 64;
const MAX_CACHED_BRAND_ICONS = 50;
const MAX_ACTIVE_NOTIFICATIONS = 50;
const BRAND_ICON_SIZE = 128;

const UNSAFE_RASTER_SVG_PATTERN =
  /<image|<style|@import|\b(?:href|src)\s*=|url\(/iu;

type ArrivalAction = (
  request: MailThreadRequest
) => Effect.Effect<void, unknown>;

export interface ArrivalActions {
  readonly copyCode: ArrivalAction;
  readonly markRead: ArrivalAction;
  readonly trash: ArrivalAction;
}

export interface NewMailNotificationCopy {
  readonly body: string;
  readonly subtitle: string;
  readonly title: string;
}

interface NewMailNotificationWindow {
  readonly focus: () => void;
  readonly isDestroyed: () => boolean;
  readonly show: () => void;
}

interface NewMailNotificationMainWindow extends NewMailNotificationWindow {
  readonly isMinimized: () => boolean;
  readonly restore: () => void;
}

export interface NewMailNotificationDependencies {
  readonly createWindow: () => NewMailNotificationMainWindow;
  readonly focusApplication: () => void;
  readonly getMainWindow: () => NewMailNotificationMainWindow | undefined;
  readonly openThreadWindow: (
    request: MailThreadRequest
  ) => Promise<NewMailNotificationWindow>;
}

// oxlint-disable-next-line unicorn/throw-new-error
class NewMailNotificationError extends Schema.TaggedError<
  NewMailNotificationError,
  { readonly brand: unique symbol }
>()("NewMailNotificationError", { message: Schema.String }) {}

const cleanNotificationText = (value: string): string =>
  [...value]
    .map((character) => {
      const codePoint = character.codePointAt(0) ?? 0;

      const isControl =
        codePoint <= 31 || (codePoint >= 127 && codePoint <= 159);

      const isBidirectionalControl =
        (character >= "\u202A" && character <= "\u202E") ||
        (character >= "\u2066" && character <= "\u2069");

      return isControl || isBidirectionalControl ? " " : character;
    })
    .join("")
    .replaceAll(/\s+/gu, " ")
    .trim();

const truncateNotificationText = (value: string, maxBytes: number): string => {
  const clean = cleanNotificationText(value);

  if (Buffer.byteLength(clean, "utf-8") <= maxBytes) {
    return clean;
  }

  const ellipsis = "…";
  const contentBytes = maxBytes - Buffer.byteLength(ellipsis, "utf-8");
  let bytes = 0;
  let truncated = "";

  for (const character of clean) {
    const characterBytes = Buffer.byteLength(character, "utf-8");

    if (bytes + characterBytes > contentBytes) {
      break;
    }

    truncated += character;
    bytes += characterBytes;
  }

  return `${truncated.trimEnd()}${ellipsis}`;
};

// Linux notification servers that advertise `body-markup` (GNOME, KDE, Xfce,
// mako, dunst) read the body as a markup subset, and Electron hands it to
// libnotify unescaped. The snippet is sender-controlled, so there it is
// escaped back to text after truncation, which can never split an entity.
// The summary (title) is plain text by specification; macOS and Windows show
// the body as plain text too.
const escapeNotificationMarkup = (value: string): string =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");

export const toNewMailNotificationCopy = (
  message: NewMailNotificationMessage,
  platform: NodeJS.Platform = process.platform
): NewMailNotificationCopy => {
  if (message.hasOneTimeCode) {
    return {
      body: "Click to copy the latest code and mark as read.",
      subtitle: "",
      title: truncateNotificationText(
        `One-time code from ${message.fromAddress}`,
        MAX_NOTIFICATION_HEADING_BYTES
      ),
    };
  }

  const senderName = cleanNotificationText(message.fromName ?? "");
  const senderAddress = cleanNotificationText(message.fromAddress);
  const subject = cleanNotificationText(message.subject) || "(No subject)";
  const snippet = cleanNotificationText(message.snippet);

  const sender =
    senderName.length === 0 || senderName === senderAddress
      ? senderAddress
      : `${senderName} <${senderAddress}>`;

  return {
    body:
      platform === "linux"
        ? escapeNotificationMarkup(
            truncateNotificationText(snippet, MAX_NOTIFICATION_BODY_BYTES)
          )
        : truncateNotificationText(snippet, MAX_NOTIFICATION_BODY_BYTES),
    subtitle: truncateNotificationText(subject, MAX_NOTIFICATION_HEADING_BYTES),
    title: truncateNotificationText(
      sender.length === 0 ? message.fromAddress : sender,
      MAX_NOTIFICATION_HEADING_BYTES
    ),
  };
};

const focusMainWindow = (
  dependencies: NewMailNotificationDependencies
): void => {
  const window = dependencies.getMainWindow() ?? dependencies.createWindow();

  if (window.isDestroyed()) {
    return;
  }

  if (window.isMinimized()) {
    window.restore();
  }

  window.show();
  dependencies.focusApplication();
  window.focus();
};

const openNotificationThread = Effect.fn("openNotificationThread")(
  function* openNotificationThread(
    request: MailThreadRequest,
    dependencies: NewMailNotificationDependencies
  ) {
    const window = yield* Effect.tryPromise({
      catch: () =>
        new NewMailNotificationError({
          message: "Could not open a notification conversation",
        }),
      try: () => dependencies.openThreadWindow(request),
    });

    if (window.isDestroyed()) {
      return yield* new NewMailNotificationError({
        message: "Notification conversation window was closed",
      });
    }

    window.show();
    dependencies.focusApplication();
    window.focus();
  },
  (effect, _request, dependencies) =>
    effect.pipe(
      Effect.catchTag("NewMailNotificationError", () =>
        Effect.try(() => focusMainWindow(dependencies)).pipe(Effect.ignore)
      )
    )
);

const activeNotifications = new Map<Notification, MailThreadRequest>();

const brandIcons = new Map<string, NativeImage>();

export const dismissThreadNotifications = (
  accountId: string,
  threadId: string
): void => {
  for (const [notification, message] of activeNotifications) {
    if (message.accountId !== accountId || message.threadId !== threadId) {
      continue;
    }

    activeNotifications.delete(notification);

    try {
      notification.close();
    } catch {
      // Notification dismissal is best-effort after the mail mutation succeeds.
    }
  }
};

export const dismissInactiveThreadNotifications = (
  changes: readonly MailThreadListChange[]
): void => {
  for (const change of changes) {
    if (change.kind === "remove") {
      dismissThreadNotifications(change.accountId, change.threadId);
    } else if (
      change.kind === "upsert" &&
      // The Inbox lists nothing that is in Spam or Trash.
      (!change.thread.isUnread || !isListedIn(change.thread.places, "inbox"))
    ) {
      dismissThreadNotifications(
        change.thread.accountId,
        change.thread.threadId
      );
    }
  }
};

const toBrandIcon = Effect.fn("toBrandIcon")(function* toBrandIcon(
  brand: MailSenderBrand
) {
  const cached = brandIcons.get(brand.imageDataUrl);

  if (cached !== undefined) {
    return cached;
  }

  const separatorIndex = brand.imageDataUrl.indexOf(",");

  if (separatorIndex === -1) {
    return null;
  }

  const svg = Buffer.from(
    brand.imageDataUrl.slice(separatorIndex + 1),
    "base64"
  );

  // The BIMI validator protects the renderer. Rasterization adds a local-file
  // surface in librsvg, so notification icons accept only self-contained SVG.
  if (UNSAFE_RASTER_SVG_PATTERN.test(svg.toString("utf-8"))) {
    return null;
  }

  const png = yield* Effect.tryPromise({
    catch: () =>
      new NewMailNotificationError({
        message: "Could not rasterize a sender brand",
      }),
    try: () =>
      sharp(svg)
        .resize(BRAND_ICON_SIZE, BRAND_ICON_SIZE, {
          fit: "contain",
        })
        .png()
        .toBuffer(),
  });

  const icon = nativeImage.createFromBuffer(png);

  if (icon.isEmpty()) {
    return null;
  }

  if (brandIcons.size >= MAX_CACHED_BRAND_ICONS) {
    const oldest = brandIcons.keys().next().value;

    if (oldest !== undefined) {
      brandIcons.delete(oldest);
    }
  }

  brandIcons.set(brand.imageDataUrl, icon);

  return icon;
});

const copyNotificationCode = Effect.fn("copyNotificationCode")(
  function* copyNotificationCode(
    request: MailThreadRequest,
    actions: ArrivalActions
  ) {
    const copied = yield* Effect.isSuccess(actions.copyCode(request));

    if (copied) {
      return yield* actions.markRead(request);
    }

    yield* Effect.try(() =>
      new Notification({
        title: "Could not copy one-time code",
        body: "Open Kisa to check the latest message.",
        silent: true,
      }).show()
    ).pipe(Effect.ignore);
  }
);

const showNotification = (
  message: NewMailNotificationMessage,
  brandIcon: NativeImage | null,
  actions: ArrivalActions,
  dependencies: NewMailNotificationDependencies
): void => {
  const copy = toNewMailNotificationCopy(message);

  const accountTitle = truncateNotificationText(
    message.accountId,
    MAX_NOTIFICATION_HEADING_BYTES
  );

  const request = { accountId: message.accountId, threadId: message.threadId };

  const open = () => openNotificationThread(request, dependencies);
  const copyCode = () => copyNotificationCode(request, actions);

  const buttons = [
    { text: "Open", activate: open },
    { text: "Mark as read", activate: () => actions.markRead(request) },
    { text: "Trash", activate: () => actions.trash(request) },
  ];

  const notification = new Notification({
    actions: buttons.map(({ text }) => ({ text, type: "button" })),
    body: copy.body,
    groupId: message.accountId,
    groupTitle: accountTitle,
    icon: brandIcon ?? undefined,
    id: `${message.accountId}:${message.messageId}`,
    subtitle: copy.subtitle,
    title: copy.title,
  });

  const release = (): void => {
    activeNotifications.delete(notification);
  };

  let wasActivated = false;

  // Electron can deliver both an action and a click for a single activation.
  const runOnce = (action: () => Effect.Effect<void, unknown>): void => {
    if (wasActivated) {
      return;
    }

    wasActivated = true;
    release();
    void Effect.runPromiseExit(action());
  };

  notification.once("action", ({ actionIndex }) => {
    const button = buttons[actionIndex];

    if (button !== undefined) {
      runOnce(button.activate);
    }
  });
  notification.once("click", () =>
    runOnce(message.hasOneTimeCode ? copyCode : open)
  );
  notification.once("close", release);
  notification.once("failed", release);

  if (activeNotifications.size >= MAX_ACTIVE_NOTIFICATIONS) {
    const oldest = activeNotifications.keys().next().value;

    if (oldest !== undefined) {
      activeNotifications.delete(oldest);
      oldest.close();
    }
  }

  activeNotifications.set(notification, request);
  notification.show();
};

const liveNotificationDependencies: NewMailNotificationDependencies = {
  createWindow,
  focusApplication: () => app.focus({ steal: true }),
  getMainWindow,
  openThreadWindow,
};

type ResolveSenderBrand = (
  message: NewMailNotificationMessage
) => Effect.Effect<MailSenderBrand | null, unknown, MailDatabase>;

export const showNewMailNotifications = Effect.fn("showNewMailNotifications")(
  function* showNewMailNotifications(
    loadMessages: Effect.Effect<
      readonly NewMailNotificationMessage[],
      MailStoreError,
      MailDatabase
    >,
    resolveSenderBrand: ResolveSenderBrand,
    actions: ArrivalActions,
    dependencies: NewMailNotificationDependencies = liveNotificationDependencies
  ) {
    if (!Notification.isSupported()) {
      return;
    }

    const messages = yield* loadMessages;

    for (const message of messages) {
      const brand = yield* resolveSenderBrand(message).pipe(
        Effect.orElseSucceed(() => null)
      );

      const brandIcon = yield* brand === null
        ? Effect.succeed(null)
        : toBrandIcon(brand).pipe(Effect.orElseSucceed(() => null));

      yield* Effect.try({
        catch: () =>
          new NewMailNotificationError({
            message: "Could not show a new email notification",
          }),
        try: () => showNotification(message, brandIcon, actions, dependencies),
      }).pipe(Effect.ignore);
    }
  }
);

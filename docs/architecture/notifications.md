# New email notifications

Kisa shows native Electron notifications from the main process. Notification preferences are account-scoped in `account_settings`; a missing row defaults to enabled, and disconnecting an account deletes its preference with the rest of that account's local state.

## Delivery boundary

Only the incremental part of a sync can produce notifications. When it caches a message for the first time, the store reports it as arrived; the skeleton walk of older mail drops those reports, and a known message that moved between mailboxes was not new. An account-scoped query checks notification preferences and selects unread Inbox arrivals with their own previews. It returns code availability without loading the raw headers into the notification. Sender branding may separately check authentication headers on a cache hit.

The first sync of an account, a mailbox started over after a `UIDVALIDITY` change, the skeleton walk, flag and label changes, sent mail, read mail, and archived mail do not produce notifications. Work is bounded to the last 25 added-message candidates and at most five alerts per account per sync, preventing a long-offline mailbox from flooding the OS.

## One-time codes

An unread Inbox message with a [one-time code](mail-engine.md#one-time-codes) gets the title **One-time code from …** and the instruction **Click to copy the latest code and mark as read.** Kisa omits the subject and preview from that alert. If the subject or preview suggests a sign-in code and contains six consecutive digits, Kisa hides both fields even when it cannot safely choose a code. In that case clicking still opens the conversation. An ordinary reply in the same conversation keeps its normal click behavior and omits the preview while the thread has a code.

A valid `OTP-Token` header lets Kisa show the alert immediately. For arrivals still awaiting a code check, Kisa fetches missing bodies only for eligible alerts with a reported message size of at most 128 KiB. It uses the normal IMAP body fetch outside the cache lock and publishes any changes to the mailbox. Sync and mailbox watches reuse their session. When a foreground action discovers mail, the account supervisor handles the alerts separately so the action can finish.

After the fetch, Kisa rechecks notification preferences, read state and Inbox membership before showing the remaining alerts. If a body is unavailable, the ordinary alert omits the preview and suppresses a subject containing six consecutive digits. A failed sync can still announce mail already saved, without a new fetch. Later indexing can make **Copy code** available in the mailbox without sending another alert.

Clicking the alert copies the latest available code in that account and thread without opening a window. Kisa looks it up at click time, so even an older alert copies the newest code. Only a successful clipboard write triggers **Mark as read**. If the code is unavailable or the clipboard write fails, a silent alert reports the failure and the thread stays unread. The separate **Open**, **Mark as read** and **Trash** actions keep their normal behavior.

## Sender brands

A notification may use a BIMI sender logo only when Kisa already has a valid, unexpired brand candidate. That cache hit is only a hint: the new message's own cached authentication headers still go through the normal sender-brand validation, so a message whose headers are not cached yet gets no logo. It then rasterizes the validated SVG to PNG for Electron's `NativeImage` API. It never applies a cached logo based on the sender-controlled `From` address alone, and it never looks up a logo that is not already cached: that lookup would tell the sender a message arrived before the reader opened it.

If the logo cannot be validated or converted to a native image, the notification falls back to the normal app presentation. Clicking an ordinary alert or choosing **Open** on any mail alert opens and focuses the exact account-scoped conversation in a thread window. The Mark as read and Trash actions run the same account-scoped engine change as the mailbox, under the account's work supervisor, without opening a window. If a conversation window cannot be created, Kisa restores and focuses the main window instead.

Kisa closes active notifications when a thread is marked as read, leaves Inbox (including archive, Trash, or Spam), or is removed. Dismissal follows successful mutations and saved thread updates, including bulk actions and external changes discovered by sync. Unread Inbox threads and reload events leave alerts alone. Dismissal matches both the account and the thread id, so another account's alerts stay visible. Moving a thread back to Inbox does not recreate dismissed alerts.

## Platform behavior

An ordinary alert uses the arriving message's snippet, stripped of control and bidirectional characters, and bounded in bytes. Electron hands the body to libnotify unescaped, and Linux notification servers that advertise `body-markup` read it as a markup subset, so on Linux the bounded body is escaped back to text; sender-controlled text never becomes notification markup. The title is plain text by the notification specification, and macOS and Windows show the body as plain text.

Electron's main-process `Notification` API owns delivery. macOS requires a code-signed app for notifications to appear; Windows packaged notifications use Kisa's configured AppUserModelID; Linux delivery depends on the desktop's notification service. OS-level permission or focus settings remain controlled by the user.

# Scheduled mail

**Kisa must be running and online to deliver scheduled mail.** A message that comes
due while the app is closed waits for the next run. Schedules live in this device's
database. Another device connected to the same account cannot deliver them.

## Scheduling and editing

Only a new message can be scheduled. It needs a connected sender, valid recipients,
a subject and body text beyond the signature. Picking a time changes the composer.
**Schedule** saves the message and delivery instant. The custom picker rejects past
times and local times skipped or repeated during a time change. Changing time zones
later changes the displayed time.

Scheduled lists the selected accounts' messages with attention items first. Its
badge counts items needing attention. Opening a message does **not** pause delivery.
The last saved version remains queued, with its sender fixed.

| Action | Effect |
| --- | --- |
| Save in the editor | Update the content and keep the delivery time |
| Reschedule | Save the edits and a new future time |
| Send now | Submit the message for delivery now |
| Cancel schedule on the list | Return the saved draft and files to [Stash](mail-drafts.md) |
| Discard | Permanently remove the schedule and draft after confirmation |

Once the worker claims a message the user can no longer edit or cancel that attempt.
Leaving an editor with unsaved changes asks before dropping them.

## Delivery and recovery

One [worker](../../app/crates/kisa-send/src/scheduled/worker.rs) processes due messages
in order. [Store operations](../../app/crates/kisa-store/src/scheduled) check the account,
draft and current state. An attempt ID ties each claim to its outcome.

| Stored state | Meaning on restart |
| --- | --- |
| `scheduled` | Wait until the next attempt is due and the device is online |
| `preparing` | Release the interrupted claim. Nothing has reached SMTP yet |
| `sending` | Delivery may have happened. Look for the message before taking further action |
| `attention` | Keep the item available for the user to resolve |
| `sent` | Report the outcome and finish cleanup |

Before handing a message to SMTP, Kisa commits `sending` with `Db::write_durably`.
If that write fails, the worker cannot send. Failures known to precede delivery,
including connection failures and throttling, can be retried. The delay starts at
one minute and doubles up to an hour, taking a server retry interval into account.
A failed attempt at or beyond 24 hours from the first deferral requires attention.
Time spent offline alone cannot exhaust the last attempt.

**An unknown outcome never triggers an automatic resend.** After 30 seconds, or on
restart, the worker searches Sent (All Mail on Gmail) for the stable `Message-ID`.
A match confirms delivery. An unavailable server delays the lookup. A miss leaves
the item needing attention because the provider may have accepted it without keeping
that ID. Outlook can assign a different ID. Check Sent before retrying. The service
requires explicit confirmation of duplicate risk for Send now or Reschedule in this state.

## Attachments

Scheduling copies verified files into `attachments/drafts` under the profile. These are
private files outside the encrypted database. Moving the original does not change the
scheduled copy. The worker checks ownership, identity and size before sending. A missing
or changed attachment requires attention and cannot be silently omitted.

Cancelling keeps the copies with the draft. Discard, completed delivery and account
removal release them. Startup removes unreferenced copies left after interruption.

## Outcomes

Kisa records the result before presenting it in a ready window or through a generic
system notification. The notification text omits recipients, subject, body and files.
Success leads to Sent. Attention leads to the scheduled item in its account.
If neither presentation path is available, the outcome remains pending across restarts.
Acknowledging presentation of the current sent revision removes its draft and schedule.

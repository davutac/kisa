# 09. Kisa services and contracts: Rust port plan

Scope: everything in `src/main` outside `src/main/mail`, all of `src/preload`, all of `src/shared`. The mail engine's insides, the UI's views and message HTML rendering are other specs; this one fixes the seam between them.

Path abbreviations:

- `D/` = `apps/desktop/src/`
- `T/` = `apps/desktop/tests/`
- `R/` = `crates/` in the Rune checkout, rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`
- `DESK` = `docs/architecture/desktop.md`

Status words: **verified** = read in source for this spec. **unverified** = not proven; check before relying on it. Nothing here was built or run.

## 1. Decisions

1. **One seam.** `trait KisaService` replaces `DesktopBridge` (`D/shared/ipc/bridge.ts:142-377`). Every method keeps its meaning, limits and exact user-visible error string. Events become one `KisaEvent` enum. The UI crate depends only on `kisa-contracts`, never on an implementation. A `FakeKisaService` is the UI test seam.
2. **Callback completion, not blocking or `async` methods.** Each method takes a `Done<T>`. The UI's callback calls `AppHandle::update`. This lets a send wait out its Undo delay without holding a Rune pool thread, and lets the fake hold a reply to show loading states.
3. **The app password never enters `KisaService`.** The Add account window gets its own `AccountSetupService`; the attachment preview window gets its own `AttachmentPreviewService`. Same split as the three preload bundles.
4. **New profile, new app identity until cut-over.** The Rust app uses its own bundle id, data directory and Keychain item. It never opens the Electron app's database, settings or Keychain item in place.
5. **Sealing.** One random 32-byte sealing key lives in the OS credential store; Kisa seals the database key file and each `mail_accounts.credentials` blob with it (AEAD, context-bound). Windows' 2,560-byte credential limit makes storing refresh tokens there directly unsafe (section 6).
6. **Migration = the feature that already exists.** Export the recovery key in the Electron app, import the database in the Rust app. Imported sign-ins cannot be opened; the account keeps its mail and Settings offers Sign in again, which is today's documented path for an unreadable blob (`D/main/mail/engine/account-credentials.ts:21-103`). Do not decrypt Electron blobs in v1. Their macOS layout is known (section 6.3) if the owner wants it later.
7. **AI keeps the user's own CLIs.** Codex is already pure CLI. Claude generation is already pure CLI; only its status probe uses the Agent SDK, and that is one `initialize` control request over stream-json. OpenCode is a loopback HTTP service with a discovery file.
8. **Updates: separate feed.** Publishing Rust builds to the current `latest-mac.yml` would update Electron users into the Rust app. Use a separate feed until the owner approves the cut-over.

## 2. The seam

### 2.1 Primitives

Today every reply is `{ok:true,data} | {ok:false,error:string}`; `error` is the failure's `message` when it is an `Error`, otherwise the method's fixed fallback (`D/main/ipc/reply.ts:5-17`, `D/shared/ipc/reply.ts`). Keep that rule.

```rust
/// Text already safe to show. Never holds a password, token, message body or server reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserError(pub String);

pub type Reply<T> = Result<T, UserError>;

/// Called once, on any thread.
pub type Done<T> = Box<dyn FnOnce(Reply<T>) + Send + 'static>;
/// For the few methods that have no error reply today.
pub type DoneBare<T> = Box<dyn FnOnce(T) + Send + 'static>;

/// Milliseconds since the Unix epoch.
pub type EpochMs = i64;

/// The window a request comes from. Replaces `webContents.id` as the owner of attachment
/// authorizations, staged signature images, held sends and scheduled edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

// Newtypes over String, non-empty where the schema says NonEmptyString.
pub struct AccountId(String); pub struct ThreadId(String); pub struct MessageId(String);
pub struct DraftId(String);   pub struct LabelId(String);  pub struct ReferenceId(String);
```

`AccountId` is the account's address as stored. Every cache key, event and request carries it (AGENTS.md "Correctness across accounts").

UI side (Rune signature verified at `R/rune-host/src/app/handle.rs:260`):

```rust
// pub fn update(&self, f: impl FnOnce(&mut S, &mut Tx) + Send + 'static)
fn done<T: Send + 'static>(app: AppHandle<Ui>, f: impl FnOnce(&mut Ui, &mut Tx, Reply<T>) + Send + 'static) -> Done<T> {
    Box::new(move |r| app.update(move |s, tx| f(s, tx, r)))
}
```

A reply can arrive after the user moved on. The renderer checks for that itself today; the UI must keep the check (compare account, thread and a request counter before applying).

Runtime rule: no method may block the caller. Rune's short off-thread jobs use `rune::task::spawn(name, work) -> io::Result<()>` (`R/rune-core/src/task.rs:173`) and `spawn_after(name, delay, work)` (`:211`). Long-lived work (IMAP connections, the 10-minute browser sign-in, held sends) belongs on the engine's own runtime, not on that shared pool.

### 2.2 Owner binding

Attachment authorizations, prepared capabilities, staged signature images and scheduled edits belong to one window and die with it. Methods marked **W** below take `WindowId` first. `WindowClosed(WindowId)` must be sent to the service from `SharedWindowSpec`'s `on_close` so those are released. Today's failure without an owner is "Could not identify this window" (`D/main/ipc/methods/mail.ts:391`, `scheduled-mail.ts:46`) "Signature image upload is unavailable" (`settings.ts`), or, in `mail.ts`, "Attachment selection is unavailable" (`:151`), "Attachment preparation is unavailable" (`:179`), "Inline image preview is unavailable" (`:207`) and "Attachment preview is unavailable" (`:259`, `:275`). In Rust the owner is a parameter, so these errors only remain for a window that has already closed.

### 2.3 Validation

There is no IPC boundary left, but limits still protect the engine. Put them in constructors or `fn validate(&self) -> Result<(), ()>` in `kisa-contracts`, called once at the top of each real service method; on failure answer the method's fallback string. The fake calls the same function, so UI tests cannot pass with requests the real service refuses.

## 3. Complete catalogue

Every row: Rust method, arguments, result, fallback error. "Src" is the handler in `D/main/ipc/methods/`. Installed list: `D/main/ipc/desktop-ipc-handlers.ts:109-197`.

Shape of a row in the trait, all methods alike (`&self`, optional owner, arguments, completion):

```rust
pub trait KisaService: Send + Sync + 'static {
    fn load_thread(&self, request: ThreadLoadRequest, done: Done<MailThread>);
    fn save_draft(&self, owner: WindowId, input: DraftInput, done: Done<Draft>);   // W
    fn sync_status(&self, done: DoneBare<Vec<AccountId>>);                         // bare
    fn app_info(&self) -> AppInfo;                                                 // sync
    // ...
}
```

Checked by script: all 98 members of `DesktopBridge` (`bridge.ts:142-377`) are covered. Names are the snake_case of the bridge's, except these shortened ones: `get*` loses `get_`; `getMailIndexProgress` = `index_progress`; `getMailSyncStatus` = `sync_status`; `getScheduledMailAttentionCount` = `scheduled_mail_attention_count`; `getVersions` = `app_info`; `listComposerTemplates`, `saveComposerTemplate`, `deleteComposerTemplate` = `list_templates`, `save_template`, `delete_template`; `saveMailDraft`, `discardMailDraft` = `save_draft`, `discard_draft`; the `on*` subscriptions are section 3.11.

### 3.1 App, windows, theme

| Method | Arguments | Result | Fallback error | Src |
| --- | --- | --- | --- | --- |
| `start_app` | none | `StartupReply` (not `Reply`) | "Application startup failed" (`D/main/app/startup.ts:133`) | `app.ts:38` |
| `set_app_settings` | `AppSettings` | `AppSettings` | Could not save app settings | `app.ts:64` |
| `set_app_theme` | `AppTheme` | `()` | Could not apply the theme | `app-theme.ts:11` |
| `open_thread_window` | `ThreadKey` | `()` | Could not open the conversation in a new window | `app.ts:45` |
| `login_item_settings` | none | `LoginItemSettings` | Could not read login item settings | `login-item-settings.ts:22` |
| `set_login_item_settings` | `open_at_login: bool` | `LoginItemSettings` | Could not update login item settings | `login-item-settings.ts:36` |
| `app_info` (sync) | none | `AppInfo` | none | `D/preload/index.ts:23-28` |
| `launch_at_login_supported` (sync) | none | `bool` | none | `D/preload/app-api.ts:29-30` |

- `start_app` is idempotent and shared: concurrent callers get one run, a failed run may be retried (`startup.ts:101-105`, `:57`).
- `set_app_settings` also creates or destroys the tray when `run_in_background` changes.
- `app_info`: today four versions, `app`, `chrome`, `electron`, `node` (`bridge.ts:135-140`). Rust has only the app version plus the Rune revision. See gap G12.
- `launch_at_login_supported` is macOS and Windows only. Rune supports Linux too; keep it false there for sameness.

### 3.2 Accounts

| Method | Arguments | Result | Fallback error | Src |
| --- | --- | --- | --- | --- |
| `list_accounts` | none | `Vec<Account>` | Could not load accounts | `accounts.ts:33` |
| `disconnect_account` | `email` | `Vec<Account>` | Could not disconnect the account | `:40` |
| `reorder_accounts` | `emails: Vec<String>` | `()` | Could not save account order | `:51` |
| `update_account_name` | `email, name: DisplayName` | `Vec<Account>` | Could not save the name | `:62` |
| `open_account_setup` | none | `()` | Could not open account setup | `:73` |
| `open_account_sign_in` | `email` | `()` | Could not open sign-in | `:81` |

### 3.3 Add account window (`AccountSetupService`, separate trait)

Source: `D/shared/ipc/account-setup.ts:89-103`, `methods/account-setup.ts:29-70`.

| Method | Arguments | Result | Fallback error |
| --- | --- | --- | --- |
| `submit` | `PasswordAccountSetup` (by value, consumed) | `()` | Could not add the account |
| `sign_in_with_microsoft` | `MicrosoftAccountSetup` | `()` | Could not add the account |
| `cancel_microsoft_sign_in` | none | none | none |
| `close` | none | none | none |
| `target` (sync) | none | `SetupTarget` | none |

`target` replaces the query string main puts on the window's URL: which account is being signed in again and how, and whether this build can use Microsoft sign-in.

### 3.4 Attachment preview window (`AttachmentPreviewService`, separate trait)

Source: `D/shared/ipc/attachment-preview.ts:6-9`, `methods/mail.ts:254-284`.

| Method | Result              | Fallback error            |
| ------ | ------------------- | ------------------------- |
| `load` | `AttachmentPreview` | Could not load attachment |
| `save` | `SaveOutcome`       | Could not save attachment |

### 3.5 Mail reads

All in `methods/mail.ts` unless noted.

| Method | Arguments | Result | Fallback error | Line |
| --- | --- | --- | --- | --- |
| `list_cached_thread_page` | `ThreadPageRequest` | `ThreadPage` | Could not load email | 309 |
| `load_thread` | `ThreadLoadRequest` | `MailThread` | Could not load email | 379 |
| `search_mail` | `SearchRequest` | `SearchResults` | Could not search your email | 363 |
| `list_senders` | `SenderSuggestionRequest` | `Vec<SenderSuggestion>` | Could not load senders | 371 |
| `unread_counts` | `account_ids` | `UnreadCounts` | Could not count unread email | 293 |
| `unread_labels` | `account_ids` | `UnreadLabels` | Could not check labels | 301 |
| `list_labels` | `account_id` | `LabelCatalog` | Could not load labels | 317 |
| `sync_labels` | `account_id` | `LabelCatalog` | Could not sync labels | 355 |
| `sync_status` (bare) | none | `Vec<AccountId>` now syncing | none | 286 |
| `index_progress` (bare) | none | `Vec<IndexProgress>` | none | `mail-index.ts:20` |
| `list_trusted_image_senders` | none | `Vec<TrustedImageSender>` | Could not load the senders you trust with images | 568 |

### 3.6 Mail changes

| Method | Arguments | Result | Fallback error | Line |
| --- | --- | --- | --- | --- |
| `set_thread_read_state` | `ThreadKey, is_unread` (the state to move to) | `()` | Could not update email | 449 |
| `set_thread_label` | `ThreadKey, label_id, applied` | `()` | Could not update email labels | 465 |
| `bulk_mutate_threads` | `BulkRequest` | `BulkResult` | Could not update selected emails | 457 |
| `trash_thread` | `ThreadKey` | `()` | Could not move email to trash | 530 |
| `delete_thread_forever` | `ThreadKey` | `()` | Could not permanently delete email | 538 |
| `mark_thread_not_spam` | `ThreadKey` | `()` | Could not mark email as not spam | 549 |
| `report_thread_spam` | `ThreadKey` | `()` | Could not report email as spam | 560 |
| `create_label` | `account_id, name, color?` | `Label` | Could not create label | 325 |
| `update_label` | `account_id, label_id, name, color?` | `Label` | Could not update label | 347 |
| `delete_label` | `account_id, label_id` | `()` | Could not delete label | 336 |
| `trust_image_sender` | `account_id, sender_email` | `Vec<TrustedImageSender>` | Could not remember this sender | 579 |
| `copy_one_time_code` | `ThreadKey` | `()`, never the code | Could not copy one-time code | `mail-code.ts:13` |
| `reindex_mail` | `account_id` | `()` | Could not check for new mail | `mail-index.ts:28` |

### 3.7 Attachments, drafts, sending

| Method | Arguments | Result | Fallback error | Line |
| --- | --- | --- | --- | --- |
| `authorize_outgoing_attachments` **W** | `files: Vec<UserFile>` (max 100) | `Vec<DraftAttachment>` | Could not authorize attachments | 146 |
| `prepare_outgoing_attachments` **W** | `Vec<PrepareAttachment>` (max 100) | `Vec<AttachmentCapability>` | Could not prepare attachments | 174 |
| `load_outgoing_inline_image_preview` **W** | `reference_id` | `ImageBytes` | Could not load inline image preview | 202 |
| `open_attachment_preview` | `AttachmentRequest` | `()` | Could not open attachment preview | 221 |
| `save_attachment` | `AttachmentRequest` | `SaveOutcome` | Could not save attachment | 232 |
| `list_stashed_drafts` **W** | `account_ids` | `Vec<Draft>` | Could not load stashed drafts | 386 |
| `load_thread_draft` **W** | `ThreadKey` | `Option<Draft>` | Could not load saved reply | 405 |
| `save_draft` **W** | `DraftInput` | `Draft` | Could not save draft | 425 |
| `discard_draft` | `DraftDiscard` | `()` | Could not discard draft | 441 |
| `send_message` **W** | `NewMessage` | `SendResult` | Could not send message | 473 |
| `send_thread_message` **W** | `ThreadReply` | `SendResult` | Could not send message | 511 |
| `cancel_send` **W** | `account_id, draft_id` | `CancelOutcome` | Could not undo sending | 492 |

`save_attachment` with no window to attach the dialog to answers "Could not open the save dialog" (`mail.ts:242`).

`UserFile { path, media_type }` may only be built from a file the user picked, dropped or pasted. Preload enforces this today because a page-made `File` has no path (`D/preload/mail-api.ts:101-109`). In Rust give `UserFile` a private constructor in the platform crate, reachable only from the file dialog, `El::on_drop_files` and clipboard-paste adapters.

A send with a `draft_id` stays pending for `undo_send_seconds`; its reply comes when the message left or was taken back (`D/shared/ipc/mail.ts:313-318`, `:401-406`, DESK:127-129).

### 3.8 Scheduled mail (`methods/scheduled-mail.ts`)

| Method | Arguments | Result | Fallback error | Line |
| --- | --- | --- | --- | --- |
| `list_scheduled_mail_page` | `account_ids` (max 1000), `cursor?` | `ScheduledPage` (max 50) | Could not load scheduled email | 50 |
| `scheduled_mail_attention_count` | `account_ids` (max 1000) | `ScheduledAttention` | Could not check scheduled email | 61 |
| `schedule_mail` **W** | `ScheduleRequest` | `ScheduledSummary` | Could not schedule email | 72 |
| `begin_scheduled_mail_edit` **W** | `ScheduledKey` | `ScheduledEditSession` | Could not open scheduled email | 88 |
| `finish_scheduled_mail_edit` **W** | `ScheduledKey, ScheduledEditAction` | `ScheduledEditResult` | Could not update scheduled email | 104 |
| `cancel_scheduled_mail_to_stash` | `ScheduledKey` | `()` | Could not cancel scheduled email | 120 |
| `discard_scheduled_mail` | `ScheduledKey` | `()` | Could not discard scheduled email | 131 |
| `send_scheduled_mail_now` | `ScheduledKey, allow_possible_duplicate` | `()` | Could not send scheduled email | 142 |
| `set_scheduled_outcome_readiness` **W** | `bool` | none | Could not register scheduled mail feedback | 153 |

Readiness is true exactly while the main window listens for `ScheduledOutcome` (`D/preload/scheduled-mail-api.ts:58-71`). Until then outcomes stay in the database and go to OS notifications.

### 3.9 Settings, signatures, database (`methods/settings.ts`)

| Method | Arguments | Result | Fallback error | Line |
| --- | --- | --- | --- | --- |
| `list_account_settings` | none | `Vec<AccountSettings>` | Could not load account settings | 61 |
| `update_account_settings` **W** | `AccountSettingsUpdate` | `Vec<AccountSettings>` | Could not save the account settings | 126 |
| `stage_signature_image` **W** | `UserFile` | `StagedSignatureImage` | Could not process the signature image | 142 |
| `load_signature_image_preview` | `account_id, asset_id, SignatureVariant` | `SignaturePreview` | Could not load the signature image | 161 |
| `export_database_recovery_key` | none | `SaveOutcome` | Could not export the database recovery key | 69 |
| `begin_database_import` | none | `ImportSessionId` | Could not start the database import | 80 |
| `cancel_database_import` | `ImportSessionId` | `()` | Could not cancel the import | 88 |
| `select_database_import_file` | `ImportSessionId, ImportFileKind` | `Option<String>` display name | Could not select the import file | 96 |
| `drop_database_import_file` | `ImportSessionId, ImportFileKind, UserFile` | `Option<String>` display name | Could not use the dropped import file | 107 |
| `import_database` | `ImportSessionId` | `()` meaning restart pending | Could not import the database | 118 |
| `database_import_status` | none | `ImportStatus` | Could not check for a waiting database import | 172 |
| `discard_database_import` | none | `()` | Could not discard the import | 183 |
| `restart_for_database_import` | none | `()` | Could not restart to finish the import | 191 |

### 3.10 Templates (`methods/templates.ts`), AI (`methods/ai.ts`), updates (`methods/updates.ts`)

| Method | Arguments | Result | Fallback error | Src |
| --- | --- | --- | --- | --- |
| `list_templates` | none | `Vec<Template>` | Could not load templates | `templates.ts:23` |
| `save_template` | `TemplateInput` | `Template` | Could not save template | `:31` |
| `delete_template` | `template_id` | `()` | Could not delete template | `:39` |
| `list_ai_providers` | none | `Vec<AiProviderStatus>` | Could not inspect AI providers | `ai.ts:45` |
| `ai_settings` | none | `AiSettings` | Could not load AI settings | `:53` |
| `update_ai_settings` | `AiSettings` | `AiSettings` | Could not save AI settings | `:60` |
| `generate_email_reply` | `AiReplyRequest` | `body: String` | Could not generate an email reply | `:68` |
| `cleanup_email_draft` | `AiCleanupRequest` | `AiCleanedDraft` | Could not clean up the email draft | `:79` |
| `categorize_thread` | `ThreadKey` | `Vec<LabelId>` | Could not categorize this conversation | `:90` |
| `update_status` (bare) | none | `UpdateStatus` | none | `updates.ts:19` |
| `check_for_updates` (bare) | none | `UpdateStatus` | none | `:26` |
| `download_update` (bare) | none | `UpdateStatus` | none | `:33` |
| `install_update` (bare) | none | none | none | `:40` |

### 3.11 Events

Today payloads are encoded in `D/main/electron/renderer-events.ts:12-45` and decoded in `D/preload/subscribe.ts:4-21`; every subscription returns an exact unsubscribe.

```rust
pub enum KisaEvent {
    AppClosing,                                          // quit has begun: show the closing overlay
    AccountsChanged(Reply<Vec<Account>>),
    AccountSettingsChanged(Reply<Vec<AccountSettings>>),
    TemplateChanged(TemplateChange),
    DatabaseImportProgress(ImportProgress),
    DraftChanged { to: WindowId, change: DraftChange },  // built per window, see below
    IndexProgressChanged(Vec<IndexProgress>),
    LabelCatalogChanged { account_id: AccountId },
    SyncStatusChanged { account_ids: Vec<AccountId> },
    ThreadListUpdated { changes: Vec<ThreadListChange> },// ordered; one completed operation
    ScheduledMailChanged { key: ScheduledKey, kind: ScheduledChangeKind },
    ScheduledOutcome { key: ScheduledKey, intent: OutcomeIntent, kind: OutcomeKind }, // main window only
    TrustedImageSendersChanged(Reply<Vec<TrustedImageSender>>),
    UpdateStatus(UpdateStatus),
}

pub trait EventSink: Send + Sync { fn send(&self, event: KisaEvent); }
/// Dropping it unsubscribes.
pub struct Subscription(Box<dyn FnOnce() + Send>);
fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription;
```

`KisaEvent` also needs the shell-directed requests the engine makes of the UI (open or focus a thread window, focus the main window). Keep those out of this enum: they go through `ShellPort` (section 8.1), so a fake service cannot open windows.

- `DraftChanged` is per window because attachment `reference_id`s are window-bound (`sendRendererEventToEachWindow`, `renderer-events.ts:29-44`). With one shared `S` the UI could keep one copy of the draft and route by `to`.
- All Rune windows share one state, so one subscription serves every window (`R/rune-host/src/window/spec/shared.rs:13-15`). Events must be delivered in the order the service sent them; `AppHandle::update` closures drain in order, one queue.
- Index progress has its own event so it does not cause list reloads (`D/shared/ipc/mail.ts:691-696`). Batch thread-list changes per completed operation, as now.

## 4. Data types

Copied from the schemas; `?` optional becomes `Option`. Numbers declared `Finite` that hold times are `EpochMs`, sizes `u64`. Tagged unions keep the listed variants only.

### 4.1 Mail (`D/shared/ipc/mail.ts`)

```rust
pub struct ThreadKey { pub account_id: AccountId, pub thread_id: ThreadId }                 // :186

pub struct AttachmentSummary { pub attachment_id: Option<String>, pub filename: String,      // :8
    pub media_type: String, pub message_id: String, pub part_id: Option<String>, pub size: u64 }
pub struct AttachmentRequest { pub account_id: AccountId, pub attachment_id: String,         // :19
    pub message_id: String, pub part_id: Option<String> }
pub enum SaveOutcome { Cancelled, Saved }                                                    // :28
pub enum PreviewKind { Image, Pdf }
pub struct AttachmentPreview { pub bytes: Arc<[u8]>, pub filename: String,                   // :35
    pub kind: PreviewKind, pub media_type: String }

pub struct ThreadSummary { pub account_id: AccountId, pub attachments: Vec<AttachmentSummary>, // :44
    pub from: String, pub has_attachments: bool, pub has_one_time_code: bool, pub is_unread: bool,
    pub labels: Vec<String>, pub latest_at: EpochMs, pub message_count: u32,
    pub places: Vec<String>,        // decided by the engine; the UI never derives them from labels
    pub snippet: String, pub subject: String, pub thread_id: ThreadId }
pub struct MessageBody { pub html: Option<String>, pub text: Option<String> }                // :66
pub struct SenderBrand { pub domain: String, pub image_data_url: String }                    // :73 (source is always "bimi")
pub struct ThreadMessage { pub attachments: Vec<AttachmentSummary>, pub bcc: Option<String>, // :81
    pub body: MessageBody, pub cc: Option<String>, pub from: String, pub id: String,
    pub label_ids: Vec<String>, pub reply_to: Option<String>, pub sender_authenticated: bool,
    pub sender_brand: Option<SenderBrand>, pub sent_at: EpochMs, pub snippet: String,
    pub subject: String, pub to: Option<String> }
pub struct MailThread { pub account_id: AccountId, pub awaits_server: bool, pub labels: Vec<String>, // :101
    pub messages: Vec<ThreadMessage>, pub places: Vec<String>, pub subject: String, pub thread_id: ThreadId }
pub struct ThreadLoadRequest { pub key: ThreadKey, pub cached_only: bool }                   // :193

pub struct LabelColor { pub background: String, pub text: String }                           // :118
pub struct Label { pub color: Option<LabelColor>, pub id: LabelId, pub name: String,         // :132
    pub thread_count: Option<u32>, pub kind: Option<String> /* "system" | "user" */ }
pub struct LabelCatalog { pub labels: Vec<Label>, pub synced_at: Option<EpochMs> }           // :143

pub enum ThreadListChange { Upsert(ThreadSummary), Remove(ThreadKey) }                       // :205

pub const MAX_BULK_THREADS: usize = 5000;                                                    // :261
pub enum BulkOperation { SetReadState { is_unread: bool }, SetLabel { applied: bool, label_id: LabelId }, // :241
    Trash, MoveToInbox, MoveToSpam, DeleteForever }
pub struct BulkRequest { pub operation: BulkOperation, pub threads: Vec<ThreadKey> /* 1..=5000 */ }
pub struct BulkResult { pub failed: Vec<ThreadKey>, pub succeeded: Vec<ThreadKey> }          // :273

pub const MAX_OUTGOING_ATTACHMENT_BYTES: u64 = 25_000_000;                                   // :288
pub const MAX_OUTGOING_ATTACHMENT_COUNT: usize = 100;                                        // :289
pub const MAX_SUBJECT_LENGTH: usize = 998;                                                   // D/shared/mail-subject.ts
pub struct AttachmentCapability(String);                                                     // :281 opaque, non-empty
pub struct PrepareAttachment { pub content_id: Option<ContentId>, pub reference_id: ReferenceId } // :336
// ContentId: ^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+$                                             // :332
pub struct ImageBytes { pub bytes: Arc<[u8]>, pub media_type: String }                       // :367

pub struct HtmlAndText { pub html: String, pub text: String }
pub enum ReplyAction { Forward, Reply, ReplyAll }                                            // :295
pub struct ThreadReply { pub account_id: AccountId, pub action: ReplyAction,                 // :303
    pub attachments: Vec<AttachmentCapability>, pub bcc: Vec<String>, pub body: HtmlAndText,
    pub cc: Vec<String>, pub draft_id: Option<DraftId>, pub message_id: MessageId,
    pub signature: Option<SignatureSnapshot>, pub thread_id: ThreadId, pub to: Vec<String> }
pub struct NewMessage { pub account_id: AccountId, pub attachments: Vec<AttachmentCapability>, // :375
    pub bcc: Vec<String>, pub body: HtmlAndText, pub cc: Vec<String>, pub draft_id: Option<DraftId>,
    pub signature: Option<SignatureSnapshot>, pub subject: String, pub to: Vec<String> }
pub enum SendResult { Sent { refused_recipients: Vec<String> }, Canceled }                   // :799
pub enum CancelOutcome { Canceled, TooLate }                                                 // :406

pub enum DraftKind { Forward, New, Reply, ReplyAll }                                         // :410
pub struct DraftAttachment { pub content_id: Option<ContentId>, pub filename: String, pub id: String, // :419
    pub media_type: String, pub reference_id: ReferenceId, pub size: u64 }
pub struct DraftInput { pub account_id: Option<AccountId>, pub attachments: Vec<DraftAttachment>, // :434
    pub bcc: Vec<String>, pub body: HtmlAndText, pub cc: Vec<String>, pub id: DraftId, pub kind: DraftKind,
    pub message_id: Option<MessageId>, pub signature: Option<SignatureSnapshot>,
    pub signature_removed: Option<bool>, pub subject: String, pub thread_id: Option<ThreadId>, pub to: Vec<String> }
pub struct Draft { pub input: DraftInput, pub created_at: EpochMs, pub updated_at: EpochMs } // :454
pub struct DraftDiscard { pub account_id: Option<AccountId>, pub draft_id: DraftId, pub preserve_attachments: bool } // :468
pub enum DraftChange { Upsert(Draft), Remove { account_id: Option<AccountId>, draft_id: DraftId, thread_id: Option<ThreadId> } } // :476

pub struct TrustedImageSender { pub account_id: AccountId, pub sender_email: String }        // :489

pub enum Mailbox { Inbox, Sent, Spam, Starred, Trash }                                       // :512
/// Label: full `/`-separated name, matched without regard to case, so one place spans accounts.
pub enum MailboxPlace { System(Mailbox), Label(String) }                                     // :536
pub struct ThreadCursor { pub account_id: AccountId, pub latest_at: EpochMs, pub thread_id: ThreadId } // :504
pub struct ThreadPageRequest { pub account_ids: Vec<AccountId>, pub cursor: Option<ThreadCursor>, // :540
    pub mailbox: Option<MailboxPlace>, pub unread_only: bool }
pub struct ThreadPage { pub next_cursor: Option<ThreadCursor>, pub threads: Vec<ThreadSummary> } // :595
pub struct UnreadCounts { pub inbox: u32, pub spam: u32 }                                    // :563
pub struct UnreadLabels { pub accounts: Vec<AccountCount>, pub labels: Vec<LabelCount> }     // :580
pub struct AccountCount { pub account_id: AccountId, pub count: u32 }
pub struct LabelCount { pub account_id: AccountId, pub count: u32, pub label: String }

pub enum SearchField { From, Has, Is, Label, Subject, To }                                   // :612
pub struct SearchFilter { pub field: SearchField, pub value: String }
pub struct SearchRequest { pub account_ids: Vec<AccountId>, pub filters: Vec<SearchFilter>,  // :630
    pub limit: Option<u32>, pub text: Option<String> }
pub struct SearchResults { pub has_more: bool, pub threads: Vec<ThreadSummary> }             // :639
pub enum AddressRole { Correspondent, Recipient, Sender }                                    // :656
pub struct SenderSuggestionRequest { pub account_ids: Vec<AccountId>, pub limit: Option<u32>, // :664
    pub query: Option<String>, pub role: Option<AddressRole> }
pub struct SenderSuggestion { pub address: String, pub message_count: u32, pub name: Option<String> } // :647

pub enum IndexStatus { Complete, Failed, Hidden, Idle, Paused, Running }                     // :680
pub struct IndexProgress { pub account_id: AccountId, pub error: Option<String>,             // :697
    pub estimated_messages: Option<u64>, pub estimated_threads: Option<u64>,
    pub indexed_messages: u64, pub indexed_threads: u64, pub oldest_indexed_at: Option<EpochMs>,
    pub status: IndexStatus }
```

### 4.2 Scheduled mail (`D/shared/ipc/scheduled-mail.ts`)

```rust
pub const SCHEDULED_PAGE_SIZE: usize = 50;            // :11
pub const MAX_SCHEDULED_PREVIEW_LENGTH: usize = 240;  // :12, JavaScript string length (UTF-16 units)
pub const MAX_SCHEDULED_SCOPE_ACCOUNTS: usize = 1000; // :15
pub struct ScheduledKey { pub account_id: AccountId, pub draft_id: DraftId }                 // :43
pub enum AttentionReason { AccountActionRequired, AttachmentChanged, AttachmentInvalid,      // :19
    AttachmentMissing, AttachmentTooLarge, DeliveryRejected, MessageInvalid, OutcomeUnknown, RateLimitExhausted }
pub enum DeliveryState { Attention, Retrying, Scheduled, Sending }                           // :34
pub struct ScheduledAttachment { pub filename: String, pub media_type: String }              // :58
pub struct ScheduledSummary { pub key: ScheduledKey, pub attachments: Vec<ScheduledAttachment>, // :66
    pub attention_reason: Option<AttentionReason>, pub delivery_state: DeliveryState,
    pub next_attempt_at: Option<EpochMs>, pub preview: String, pub recipients: Vec<String>,
    pub revision: NonZeroU32, pub scheduled_at: EpochMs, pub subject: String }
pub struct ScheduledPage { pub items: Vec<ScheduledSummary>, pub next_cursor: Option<String> } // :92, cursor is opaque
pub struct ScheduledAttention { pub count: u32, pub has_scheduled_mail: bool }               // :101
pub struct ScheduleRequest { pub key: ScheduledKey, pub draft: DraftInput, pub scheduled_at: EpochMs } // :109
pub struct ScheduledEditSession { pub draft: Draft, pub item: ScheduledSummary }             // :118
pub enum ScheduledEditAction { Save { draft: DraftInput },                                   // :129
    Reschedule { allow_possible_duplicate: bool, draft: DraftInput, scheduled_at: EpochMs },
    SendNow { allow_possible_duplicate: bool, draft: DraftInput }, Discard }
pub enum ScheduledEditResult { Finished, PossibleDuplicate, Saved(ScheduledEditSession) }    // :164
pub enum ScheduledChangeKind { Remove, Upsert }                                              // :184
pub enum OutcomeIntent { Feedback, Open }  pub enum OutcomeKind { Attention, Sent }          // :191
```

`PossibleDuplicate` changed nothing: the UI must ask, then repeat with the flag (`:158-163`).

### 4.3 App, accounts, settings, templates, AI, updates

```rust
// D/shared/ipc/app.ts
pub enum InlineImageRetention { Days30, Days90, Days365, Forever /* null */ }  // :9, default Days90
pub enum UndoSendSeconds { S0, S5, S10, S20, S30 }                              // :21, default S10
pub struct AppSettings { pub animations_enabled: bool, pub inline_image_retention: InlineImageRetention,
    pub open_threads_in_new_windows: bool, pub run_in_background: bool, pub undo_send: UndoSendSeconds } // :27
pub struct LoginItemSettings { pub open_at_login: bool, pub requires_approval: bool }   // :57
pub enum StartupReply { Ready { app_settings: AppSettings, legacy_database_notice: bool },
    Failed { message: String, reason: Option<String>, tag: Option<String> } }           // :75-94
pub enum AppTheme { Dark, Light, System }                                               // :115

// D/shared/ipc/accounts.ts
pub struct DisplayName(String);      // :7, max 128 UTF-16 units, no Unicode Cc
pub enum AccountProvider { Gmail, Icloud, Imap, Outlook }                               // :17
pub struct Account { pub display_name: Option<String>, pub email: String, pub provider: AccountProvider } // :27

// D/shared/ipc/account-setup.ts. No Debug, no Clone, no Serialize on the password type.
pub struct AppPassword(Zeroizing<String>);  // :20, 1..=1024 units, no NUL, CR or LF
pub enum ServerSecurity { StartTls, Tls }
pub struct MailServer { pub host: String, pub port: u16 /* 1..=65535 */, pub security: ServerSecurity } // :30
pub struct PasswordAccountSetup { pub email: String, pub name: Option<DisplayName>, pub password: AppPassword,
    pub servers: Option<(MailServer /*imap*/, MailServer /*smtp*/)> }                   // :45
pub struct MicrosoftAccountSetup { pub email: String, pub name: Option<DisplayName> }   // :71

// D/shared/ipc/settings.ts
pub struct AccountSettings { pub account_id: AccountId, pub categorization_enabled: bool, pub email_signature: EmailSignature,
    pub notifications_enabled: bool, pub show_system_labels: bool }  // :6, defaults false, EMPTY, true, true (:21)
pub enum SignatureImageSource { Existing { asset_id: String }, Staged { stage_id: String },
    Copy { asset_id: String, source_account_id: AccountId } }                           // :28
pub enum AccountSettingsUpdate { Categorization { account_id: AccountId, enabled: bool },
    Signature { account_id: AccountId, signature: EmailSignature, image: Option<SignatureImageSource> },
    Notifications { account_id: AccountId, enabled: bool },
    SystemLabels { account_id: AccountId, show: bool } }                                // :46
pub struct StagedSignatureImage { pub media_type: String, pub natural_height: NonZeroU32, pub natural_width: NonZeroU32,
    pub preview_bytes: Arc<[u8]>, pub stage_id: String }                                // :79
pub enum SignatureVariant { Rendered, Source }                                          // :93
pub struct SignaturePreview { pub bytes: Arc<[u8]>, pub height: NonZeroU32, pub media_type: String, pub width: NonZeroU32 } // :102
pub struct ImportSessionId(String);                                                     // :139
pub enum ImportFileKind { Database, RecoveryKey }                                       // :149
pub enum RestartKind { Quit, Relaunch }  pub enum ImportState { Importing, None, RestartPending }
pub struct ImportStatus { pub restart: RestartKind, pub state: ImportState }            // :195, no path or name in it
pub enum ImportProgress { Copying, Validating, Preparing, Ready }                       // :214

// D/shared/ipc/templates.ts
pub struct TemplateInput { pub account_id: Option<AccountId>, pub bcc: Vec<String>, pub body: HtmlAndText, pub cc: Vec<String>,
    pub id: String, pub name: String /* non-empty */, pub subject: String, pub to: Vec<String> } // :12
pub struct Template { pub input: TemplateInput, pub created_at: EpochMs, pub updated_at: EpochMs } // :25
pub enum TemplateChange { Upsert(Template), Remove { template_id: String } }            // :40

// D/shared/ipc/ai.ts
pub enum AiProvider { Codex, Claude, Opencode }                                         // :6, this order in lists
pub struct AiModelSelection { pub model: String, pub provider: AiProvider, pub reasoning: Option<String> } // :10
pub struct AiProviderModels { pub claude: String, pub codex: String, pub opencode: Option<String> } // :18
//   defaults "claude-sonnet-5", "gpt-5.6-luna", None                                    // :26
pub struct AiProviderReasoning { pub claude: Option<String>, pub codex: Option<String>, pub opencode: Option<String> } // :32
//   defaults None, Some("low"), None                                                    // :40
pub struct AiReasoningOption { pub description: Option<String>, pub id: String, pub is_default: bool, pub label: Option<String> } // :46
pub struct AiModel { pub id: String, pub is_default: bool, pub name: String, pub option_label: Option<String>,
    pub reasoning_options: Vec<AiReasoningOption> }                                     // :55
pub enum AiAuthentication { Authenticated, Unauthenticated, Unknown }                   // :65
pub struct AiProviderStatus { pub auth_email: Option<String>, pub auth_label: Option<String>, pub authentication: AiAuthentication,
    pub error: Option<String>, pub installed: bool, pub message: Option<String>, pub models: Vec<AiModel>,
    pub provider: AiProvider, pub version: Option<String> }                             // :73
pub const MAX_AI_INSTRUCTIONS_LENGTH: usize = 10_000;           // :93
pub const MAX_AI_OPERATION_INSTRUCTIONS_LENGTH: usize = 4_000;  // :94
pub const MAX_AI_DRAFT_BODY_LENGTH: usize = 200_000;            // :95
pub struct AiSettings { pub active_provider: Option<AiProvider>, pub cleanup_user_instructions: String,
    pub provider_models: AiProviderModels, pub provider_reasoning: AiProviderReasoning, pub reply_user_instructions: String } // :101
pub struct AiReplyRequest { pub key: ThreadKey, pub instructions: Option<String>, pub model: Option<AiModelSelection> } // :123
pub struct AiCleanupRequest { pub body: String, pub instructions: Option<String>, pub model: Option<AiModelSelection>, pub subject: String } // :159
pub struct AiCleanedDraft { pub body: String, pub subject: String }                     // :168

// D/shared/update-status.ts:3-33. percent is rounded, then clamped to 0..=100.
pub enum UpdateStatus { Idle, Checking, Available { version: String }, Downloading { percent: u8, version: String },
    Ready { version: String }, Unsupported }
```

Length checks today count UTF-16 code units (`Schema.isMaxLength` on a JavaScript string). Use `s.encode_utf16().count()` so a limit neither tightens nor loosens for non-ASCII text.

### 4.4 Signatures (`D/shared/email-signature.ts`)

Types at `:78-145`: `EmailSignature = Structured | Freeform`; `SignatureSnapshot { account_id, html, image_asset_id?, image_content_id?, text }`. Limits at `:4-14`: text 10,000; html 100,000; name, role, company 120 each; note 280; alt 120; url 500; item label 80; item value 500; 8 items. Accent `^#[\da-f]{6}$` ignoring case. Empty signature `:152-161` (`includeOnReplies: true`, layout `split`). Display sizes `:163-204`: avatar 72/56/40; logo bounds 240x56, 200x44, 160x32, never below 16. Links accept only http and https, adding `https://` when no scheme (`:206-224`). Stored rows from before structured signatures are `{html, text}` and must decode as freeform.

`D/shared/email-signature-render.ts` (485 lines) produces the HTML and text that recipients see. Port it as exact strings and compare against fixtures generated from the TypeScript.

### 4.5 Shared helpers to port exactly

| Source | What |
| --- | --- |
| `D/shared/attachments.ts` | inline image 2 MiB, per message 8 MiB, preview kind, type label (extension first) |
| `D/shared/address-match.ts` | ranking tiers 0 to 5 for recipient suggestions |
| `D/shared/label-color.ts` | FNV-1a hash to HSL, text colour by luminance 0.179, pattern `^#[0-9a-f]{6}$` |
| `D/shared/mailbox-places.ts` | place keys, `label:` prefix, ASCII-only case fold |
| `D/shared/mail-index-progress.ts` | progress ratio |
| `D/shared/sender-trust.ts` | authenticated and not in Spam |
| `D/shared/window-chrome.ts` | title bar height 42, traffic lights at (18, 14) |
| `D/shared/ai-instructions.ts` | default instruction texts |
| `D/shared/mail-account-presets.ts` | servers, address and host patterns, help URL allowlist (`:33-128`, `:163-180`) |
| `D/shared/template-variables/*` | six variables, order as `registry.ts:14-21`, messages `registry.ts:91,97` and `variables/datetime.ts:25-35` |

Template dates: `{{datetime:pattern}}` accepts any date-fns pattern up to 64 units; without a pattern it uses `Intl` medium date and short time in the user's locale. No Rust crate reproduces date-fns. Gap G9.

`shared/database-rpc.ts` and `shared/database-unlock.ts` disappear with the utility process. SQLite work still must not run on the UI thread, and a transaction must stay serialized against other calls (AGENTS.md "Database Rules").

## 5. Accounts and sign-in

### 5.1 Password accounts (`D/main/auth/password-account.ts`)

Flow: plan servers, require secure storage, refuse an address already connected (before contacting a server), IMAP login and list, Gmail dialect when the server advertises `X-GM-EXT-1` whatever its host, refuse Gmail with All Mail hidden, verify SMTP, seal, insert, start the account. The insert re-checks for a duplicate address and runs uninterruptibly. Gmail passwords have whitespace removed. Presets override typed servers. Microsoft addresses and hosts are refused.

Signing in again uses the stored servers and user name, replaces only the credentials, and refuses if the server's dialect changed. The account to sign in is fixed by main; the window cannot name another ("This window signs in to another account.", `account-setup-window.ts:59`).

All 22 user messages: `password-account.ts:32-64`. Use them verbatim. A server's own text never reaches the user or a log (`:28-31`).

### 5.2 Add account window (`D/main/auth/account-setup-window.ts`)

- 440 x 600, not resizable (`:43`). On macOS a sheet on the main window at y offset 42; elsewhere modal; its own window when there is no main window.
- One per app. Asking again focuses it, except that opening a sign-in replaces an Add account window that is not signing in.
- One submission at a time ("Already signing in", `:319`, `:428`). Closing the window cancels verification and saves nothing.
- Links open only the URLs in `ACCOUNT_SETUP_HELP_URLS`, in the system browser.
- Demo mode refuses to open it with the text in section 13.

In Rust the password travels from the text field to `AccountSetupService::submit` by value. Use Rune's secure text field, take its text out and clear the field at submit, keep it out of shared state `S` (window-local state only), and implement no `Debug`, `Clone` or `Serialize`. Rune can write headless scripts, snapshots and inspector dumps; confirm the secure field is masked in all of them.

### 5.3 Microsoft sign-in (`D/main/auth/microsoft-oauth.ts`)

Constants, `:16-43`:

- Authorize `https://login.microsoftonline.com/common/oauth2/v2.0/authorize`, token `.../token`
- Mail scope `https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access`; first sign-in adds `openid email`
- Sign-in timeout 10 min; token request 15 s; expiry margin 60 s; token lifetime clamped 60 to 86,400 s, default 3,600

Listener, `:303-421`:

- Bind `127.0.0.1:0`; redirect URI is `http://localhost:<port>` (Microsoft ignores the port only for `localhost`).
- `state` = 32 random bytes base64url; verifier = 48 random bytes base64url; challenge S256.
- Query: `client_id, code_challenge, code_challenge_method=S256, login_hint, redirect_uri, response_type=code, scope, state`.
- Only `GET /` with this attempt's `state` counts. Everything else gets 404 with `content-length: 0` and does not end the wait.
- Answer 200, or 400 on failure, with the headers at `:283-290` and the page from `sign-in-callback-page.ts` (230 lines of fixed HTML; include it as a string and keep the test that hostile redirect text is never echoed).
- Close after the page is written. Success, failure, timeout and cancel all close it.
- `access_denied` = cancelled; any other error = refused.

Rust: `std::net::TcpListener` on a dedicated thread, non-blocking accept with a cancel flag, a small request-head reader (cap 16 KiB, 5 s per connection, connections handled so a silent pre-connect cannot block the real one). Browser opening: `Tx::open_url` (`R/rune-el/src/el/tx/window.rs:341`).

Token requests are form POSTs with no redirects. `rune-update`'s `Transport` is GET only (`R/rune-update/src/transport/mod.rs:111-113`), so this needs its own HTTPS client: gap G8.

Error rule (`:123-150`, `:200-260`): "refused" only if Microsoft said so and it is not transient (5xx, 429, `server_error`, `temporarily_unavailable`). Everything else is `unavailable`, a connection failure that never asks the user to sign in again. Logs hold only the error name matching `^[a-z_]{1,64}$` and AADSTS numbers.

Account rules (`microsoft-account.ts`): messages `:29-50` verbatim. The mailbox is opened with the new token to prove it is the entered address; a browser signed in to another account gives `differentAccount`-style text (`:33`).

Tokens (`microsoft-access-tokens.ts:27`): access tokens in memory only, renewed with less than 5 min left, one renewal shared by concurrent connections, dropped and renewed after a server refuses one. A rotated refresh token is written with an update that never re-inserts a removed account.

Client id: build-time `MAIN_VITE_MICROSOFT_CLIENT_ID`, GUID checked (`microsoft-client.ts:13-45`), from a CI secret (`.github/workflows/release.yml:65-70`). Rust: `option_env!` in the platform crate. Missing means "This build of Kisa can't sign in to Microsoft accounts." The Entra registration is shared; `http://localhost` already works for any app using it.

### 5.4 Disconnect order (`D/main/auth/disconnect-account.ts:50-98`)

Cancel categorization, suspend and await the account's mail work, delete the account row, forget the in-memory sign-in, engine data, scheduled mail, settings, signature images, drafts, trusted senders, announce templates, broadcast accounts, resume the supervisor in every case. Revokes nothing at the provider.

### 5.5 Listing and order

`mail_accounts` ordered by `sort_order, created_at, account_id`; a reorder must name exactly the connected accounts (`D/main/auth/accounts.ts`). The provider icon also depends on the host (`mail-account-presets.ts:139-157`).

## 6. Sealed credentials

### 6.1 Today

- Account blob plaintext is JSON: `{"kind":"password","password":"..."}` or `{"kind":"microsoft-oauth","refreshToken":"..."}` (`D/main/auth/sealed-credentials.ts:13-24`), sealed with `safeStorage.encryptStringAsync` (`:47`), stored in `mail_accounts.credentials`.
- Database key file `<database>.key`: `safeStorage` over the base64 of 32 random bytes; written to a 0600 temp file, fsync, rename; an unreadable key is an error and is never replaced (`D/main/database-key.ts:36-97`).
- Linux refuses `basic_text` (`credential-storage.ts:29-34`, `app/linux-secret-storage.ts`).

### 6.2 In Rust

```rust
pub trait Sealer: Send + Sync {
    fn seal(&self, context: SealContext<'_>, plaintext: &[u8]) -> Result<Vec<u8>, SealError>;
    fn open(&self, context: SealContext<'_>, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealError>;
}
pub enum SealContext<'a> { DatabaseKey, Account(&'a AccountId) }   // authenticated as associated data
pub enum SealError { Unavailable, Unreadable }                     // never quotes input
```

- Sealing key: 32 random bytes, `Credentials::system().write_account(service, "sealing-key-v1", &key)` (`R/rune-shell/src/credentials.rs:159`, `:230`), read with `read_account` (`:253`). Service = the app's bundle id; a different one for development builds.
- Blob: `b"KISA1" || 24-byte nonce || XChaCha20-Poly1305 ciphertext+tag`. Binding the account as associated data makes a blob copied to another account's row unreadable.
- Keep the two JSON plaintexts and `kind` tags unchanged, so a later importer can convert blobs one for one.
- First start only: create the sealing key only when neither a `.key` file nor a database exists. If the store answers "not found" but a `.key` file exists, fail startup as the current code does for an unreadable key. Creating a fresh key there would lock the user out of the database for good.
- `Denied` and `Failed` from the store map to `Unavailable`, a retryable failure. Only an authentication failure on the blob is `Unreadable`.
- These calls block and may show a Keychain prompt: never on the UI thread. Rune's own note: the macOS Keychain and Linux Secret Service backends are compiled and unit-tested **without live calls** (`credentials.rs:50-53`). Kisa must test them on real machines first. Gap G2.
- Linux needs Rune's `dbus` feature (on by default) and a Secret Service. There is no plaintext fallback in Rune's store, so `basic_text` cannot happen, but the KWallet and Secret Service guidance texts in `linux-secret-storage.ts` still apply to the failure.
- Tests: `Credentials::memory()` or `RUNE_CREDENTIALS=memory`. Never the real Keychain.

Why not one Keychain item per account: the Windows limit is 2,560 bytes and Microsoft refresh tokens can approach it; it would also split one transaction (row plus credential) across two stores.

### 6.3 Electron's macOS layout, for reference

Read from Chromium's and Electron's `main` branches on 2026-12-22, through a page summarizer, not from the exact revisions inside Electron 45.7. Confirm against those revisions before writing any code on it.

- Blob = `"v10"` followed by AES-128-CBC ciphertext, IV = 16 space bytes (0x20), no nonce, no tag stored (`components/os_crypt/async/common/encryptor.cc`).
- Key = PBKDF2-HMAC-SHA1(password, salt `"saltysalt"`, 1003 iterations, 16 bytes) (`components/os_crypt/async/browser/keychain_key_provider.mm`).
- Password = the Keychain generic password with service `<app name> Safe Storage` and account `<app name>` (`shell/browser/electron_browser_main_parts.cc`).
- Electron's typings say data from the older `encryptString` opens with `decryptStringAsync` (electron.d.ts 45.7.0, lines 12864-12953).
- `<app name>` is **unverified**. `apps/desktop/package.json:2` says `kisa` and has no `productName`; `electron-builder.yml` sets `productName: Kisa` elsewhere. Probably `kisa Safe Storage`.

### 6.4 Read them or ask again?

**Ask again.** Reasons:

1. That Keychain item's access list names the Electron app, so macOS would show the user a password prompt for another app's secret.
2. The database key is sealed the same way, so reading in place also means two programs with one live database.
3. The recovery-key export and import already move all mail without touching the Keychain, and the refused sign-in state already exists for the accounts.

Cost to the user: one export, one import, then one sign-in per account. Scheduled messages in an imported database will need attention until their account is signed in again; do not send any of them on first start after an import without the user having signed in.

If the owner wants silent migration, make it a separate, user-started action that reads the one Keychain item after a macOS prompt, and works on a **copy** of the database.

## 7. Files and settings

Data root: `rune_core::dirs::AppDirs::new(app_id)` (`R/rune-core/src/dirs.rs:195`), `~/Library/Application Support/<id>` on macOS. `RUNE_DIRS_ROOT` redirects everything, which demo mode and tests must use.

| File | Format | Notes |
| --- | --- | --- |
| `app-settings.json` | camelCase keys as section 4.3, 2-space JSON + newline | temp file + rename, 250 ms debounce, flushed at quit, unreadable = defaults; a missing `inlineImageRetentionDays` or `undoSendSeconds` takes its default (`D/main/settings/app-settings.ts`, `shared/ipc/app.ts:30-43`) |
| `window-state.json` | `{height,width,x?,y?,isMaximized?}` | main, default 900x670, min 860x560 |
| `thread-window-state.json` | same | 760x720, min 520x420 |
| `attachment-preview-window-state.json` | same | 920x760, min 520x420 |
| `database/mail.sqlite`, `mail.dev.sqlite` | encrypted SQLite | `.key` beside it (`D/main/database-path.ts:8-19`) |
| `database/<db>.pending-import.json` and staged files | section 11 |  |
| `ui-preferences.json` | **new** | below |

Window state rules (`D/main/window/window-state.ts`): a position is kept only if at least 100 px overlaps a display's work area; nothing is written while minimized or full screen. Rune has its own `WindowPlacement`; use its geometry but keep these rules and files.

`ui-preferences.json` replaces Chromium's `localStorage`. Use `rune_core::prefs::Prefs::at(path)` (`R/rune-core/src/prefs.rs:168`) or the same writer as app settings. Keys and rules:

| Today's key | Meaning | Source |
| --- | --- | --- |
| `vite-ui-theme` | dark, light or system; default **dark** | `D/renderer/src/components/shell/theme-provider.tsx:22-26` |
| `kisa.sidebar.open` | default open | `.../sidebar/sidebar-preferences.ts:11,50` |
| `kisa.sidebar.width` | 264, clamped 160 to 360 | `:12,78-108` |
| `kisa.sidebar.expandedScopes`, `.expandedLabelScopes` | account ids; dropped when the account goes | `:13-14,71-75` |
| `kisa.sidebar.favoriteLabels` | favorite labels | `:15` |
| `kisa.mailbox.unreadOnly` | Unread filter | `D/renderer/src/state/unread-filter-preference.ts:7` |
| `kisa.shortcuts.v1` | custom shortcuts JSON | `D/renderer/src/hotkeys/preferences.ts:16` |

Old values sit in Chromium's LevelDB and are not carried over (G11). Prefs writes are synchronous file work; do them off the UI thread.

Database-backed settings: `account_settings`, `ai_settings` (one row, id 1), `composer_templates`, `signature_images`, `mail_accounts` in `packages/database/src/schemas/`.

## 8. Desktop shell

### 8.1 Ports

The services need the shell; the shell must stay replaceable in tests.

```rust
pub trait ShellPort: Send + Sync {
    fn open_thread_window(&self, key: ThreadKey, done: Done<()>);
    fn focus_main_window(&self);
    fn is_main_window_visible(&self) -> bool;
    fn set_unread_badge(&self, count: u32);
    fn set_index_progress(&self, progress: NativeProgress);
    fn copy_text(&self, text: Zeroizing<String>, done: Done<()>);
    fn open_external(&self, url: &str) -> bool;       // http and https only
    fn show_startup_notice(&self, message: &str, detail: &str);
    fn relaunch(&self); fn quit(&self);
}
pub trait NotificationPort: Send + Sync { fn show(&self, n: OsNotification); fn close(&self, ids: &[String]); }
```

### 8.2 Windows (`D/main/window/create-window.ts`, `browser-window.ts:25-64`)

- All: background `#121212`, hidden title bar, controls overlay height 42 with `#f5f5f5` symbols, shown only when ready to draw.
- Main: closing hides it when `runInBackground` and no quit is running (`create-window.ts:127-136`); otherwise it closes.
- Thread: one per (account, thread); opening again restores, shows and focuses it (`:162-173`); title "Conversation — Kisa".
- Rune: `SharedWindowSpec::new(key, title, size, view)` (`R/rune-host/src/window/spec/shared.rs:167-171`), opened by `Tx::open_shared_window` (`R/rune-el/src/el/tx/window.rs:793`). Use key `thread:<account>\0<thread>`. The main window needs `App::keep_running` and `on_close_request`.
- Dock (macOS) and taskbar hide when no window is visible (`window-visibility.ts`): `AppHandle::set_dock_icon(visible)` (`R/rune-host/src/app/handle.rs:160`). The 1,100 ms recheck works around Electron; add it only if Rune shows the same fault.
- Reopening from the Dock restores, shows and focuses the main window: `App::on_reopen` (`R/rune-host/src/app/hooks.rs`). Return true from the hook, because Rune's default may bring back the last hidden window instead.
- Text context menu: Undo, Redo, Cut, Copy, Paste, Paste and Match Style, Delete, Select All when editable; Copy and Select All on a selection (`native-context-menu.ts:14-34`). `Tx::popup_menu` is native on macOS and Windows; Linux needs a drawn menu.
- App menu: app, File, Edit, View (Actual Size, Zoom In, Zoom Out, Full Screen; developer tools on F12 in development), Window. No Reload (`app/application-menu.ts`). Rune has a zoom factor clamped 0.1 to 10 (`R/rune-el/src/runtime/cx.rs:354`) but its public entry needs checking by the UI spec.

**Add account sheet.** Rune has no NSWindow sheet, and its transient parent is documented as unsupported off Linux (`R/rune-host/src/window/spec/transient.rs`, `TransientOutcome::Unsupported`). Draw the sheet inside the main window: same 440x600 content, sliding from under the 42 px title bar, main window inert behind it. When there is no main window open it as its own window. The password still goes only through `AccountSetupService`. Gap G5.

### 8.3 Badge and index progress

- Badge = unread inbox conversations over connected accounts. macOS and Linux show the number; Windows a drawn 16 px overlay, up to 99 (`app/unread-badge.ts:1-18, 43-90`).
- Rune: `rune::taskbar::set_app_badge(Option<u32>) -> Result<(), AppBadgeError>` (`R/rune-shell/src/taskbar.rs:148`) on the main thread. On Windows `Taskbar::badge` draws "9+" above 9, so it differs from today's 99.
- Index progress on the Dock or taskbar: hidden, indeterminate or a ratio (`app/mail-index-progress.ts:4-15`). Rune draws none on the macOS Dock and has **no ratio on any platform**: `TaskbarProgress` is `None | Busy | Paused | Error` (`R/rune-host/src/window/types/taskbar_types.rs:10-20`). Gap G6.

### 8.4 Tray

Present only while `runInBackground` is on. Tooltip "Kisa"; items "Open Kisa" and "Quit"; image from `apps/desktop/build/tray-icon.png` at height 14 as a template on macOS, 16 elsewhere (`window/tray.ts:25-63`). Rune: `TraySpec::new(id, title, icon).tooltip(..).menu(..)` and `Tray::new(spec, callback)`, built in `App::on_ready` on the main thread. A click must open the menu, so set `menu_on_primary_click(true)` on macOS.

### 8.5 Login item

`rune::login_item::status()` and `set_enabled(bool)` (`R/rune-shell/src/login_item.rs:226, 289`), off the UI thread. Map `Enabled` to `{true,false}`, `RequiresApproval` to `{false,true}`, all others to `{false,false}` (`settings/login-item-settings.ts:5-22`). Linux: always false and hidden. Needs a signed bundle on macOS; tests use `RUNE_LOGIN_ITEM=memory`.

### 8.6 Notifications

Copy rules (`D/main/mail/new-mail-notifications.ts:20-26, 95-165`): body at most 128 bytes, headings 64 bytes with an ellipsis; control and bidi characters become spaces; whitespace collapsed. On Linux the body alone is escaped for `& < >` after truncation.

- Ordinary: title `Name <address>`, subtitle the subject or "(No subject)", body the snippet, buttons Open, Mark as read, Trash.
- One-time code: title "One-time code from <address>", no subtitle, body "Click to copy the latest code and mark as read." The code is never in the text. Click copies, then marks read. On failure: silent "Could not copy one-time code" / "Open Kisa to check the latest message."
- Id `<account>:<message id>`, grouped by account. At most 50 active, the oldest closed. One activation per notification (`:379-388`).
- Closed when the thread is read, leaves the inbox or is removed, matched by account **and** thread.
- Only from incremental sync, among the last 25 candidates, at most 5 per account per sync, honouring the account's setting.
- Brand icon only from cached BIMI logos, rasterized to 128 px, refusing SVGs that match `UNSAFE_RASTER_SVG_PATTERN`.
- Scheduled mail: "Scheduled email sent" / "A scheduled email was sent." and "Scheduled email needs attention" / "Open Kisa to review it." (`scheduled-mail-notifications.ts:282-287`). With the main window visible and ready it becomes an in-app `ScheduledOutcome` instead.

Rune (`R/rune-notify/src/model.rs:66-207`, `lib.rs`):

- `Notification::new(id, title).body().info(k, v).action(id, label).sound(bool).group().avatar()`, `post`, `remove`, `remove_group`, `on_click`.
- Sound is off by default; Electron's default is on. Set `.sound(true)` except for the failure notice.
- **No subtitle and no group title.** Put the subject on the body's first line on every platform and keep each part's own byte limit. Visible difference, gap G7.
- Clicks can arrive after a restart, since macOS keeps notifications; carry only account id and thread id in `info`, and drop a click for an account that is gone.
- No dismissed callback was found. Removing an already dismissed id is harmless; the 50 cap still bounds the list.
- Install `on_click` before `App::run`; the callback runs on another thread (`lib.rs:421-440`).
- macOS brings the app forward on a click. Check in a bundled build that copying a code does not reveal the hidden main window.
- Needs a bundled `.app` on macOS. Tests go through `NotificationPort`.

### 8.7 Startup, single instance, quit

Start: demo profile first, then the instance lock, then windows (`D/main/index.ts:44-105`). A second launch shows the main window. Rune: `rune::single_instance(id: &str) -> bool` (`R/rune-shell/src/open_url/instance.rs:73`); false means exit. On macOS a bundled app is always first because Launch Services does it. Development builds use a different id.

`start_app` order (`D/main/app/startup.ts:40-96`): open the database (activating a pending import), show the import notice once, attachment store, adopt legacy scheduled attachments, reconcile drafts, badge, demo accounts, categorization, mail engine, sync on window focus and on wake, scheduled mail, correspondent cache 1,000 ms later. Wake: `App::on_power` with `PowerEvent::DidWake { user }` (`R/rune-host/src/app/shell_hooks.rs:58-66`).

Quit (`D/main/app/shutdown.ts`, `index.ts:107-151`): first request is held; begin once: mark quitting, send `AppClosing`, remove the tray. Then stages in order, at most **10,000 ms each**, steps within a stage together, a failed step never stopping the next:

1. stop categorization, stop a running import, release held sends (they go out now)
2. stop scheduled mail
3. stop the mail engine
4. flush app settings, close the database

Rune: `App::on_quit_cleanup(timeout: Duration, f: fn(&mut S, QuitCleanup, &mut Tx))` (`R/rune-host/src/app/quit_request.rs:202-209`) with a 45 s timeout and `cleanup.finish()` after stage 4, plus `keep_visible_during_quit_cleanup(true)` (`:222`) so the closing overlay stays on screen (DESK:162). Port the stage runner as a pure struct with an injected clock.

`on_quit_cleanup` is skipped when the OS session ends. In `App::on_quit`, synchronously flush settings, UI preferences and window state and close the database within a second or two. Gap G10 covers held sends.

All windows closed: quit, except on macOS with `runInBackground` (`index.ts:160-169`).

## 9. AI

What leaves the machine, disclosure and sandbox rules: `docs/architecture/ai-writing.md`. Prompts are exact text in `D/main/ai/prompts.ts`; copy them verbatim, as constants.

### 9.1 Process runner (`D/main/ai/process.ts`)

Output capped at 1 MiB; terminate, then kill after 2 s; login-shell PATH captured once with `$SHELL -ilc` and markers `__KISA_AI_PATH_START__` / `__KISA_AI_PATH_END__`, 5 s limit, merged with the inherited PATH; Windows `.cmd` quoting. Errors: failed, not-installed, output-limit, timeout. Generation 180 s, probes 15 s; temp directory `kisa-ai-*` always removed (`providers/shared.ts:16-17, 70-81`). Rust: `std::process` with reader threads. Put the child in its own process group so a kill also reaches CLIs started through a wrapper.

Failure texts: `providers/shared.ts:47-68`. Provider stderr never reaches the UI. Development logging prints only the structured code, message, parameter and status (`development-logging.ts`).

Output schemas must set `additionalProperties: false` (Codex requires it, `shared.ts:83-93`). Write the four JSON schemas by hand as constants and compare them with the TypeScript output once.

### 9.2 Providers

**Codex** (`providers/codex.ts:182-496`). Status: `codex app-server`, JSON lines `{id, method, params}`: `initialize` (client `kisa_desktop`, "Kisa Desktop", version, `experimentalApi: true`), notification `initialized`, `account/read`, `model/list` page by page. Generation: the `codex exec` arguments at `:453-469`, prompt on stdin, result read from the output file. Direct port.

**Claude** (`providers/claude.ts`). Generation is already `claude --print ...` (`:435-470`); port the argument list exactly, including the empty `--tools` value and `{"mcpServers":{}}`. Read `structured_output` from the JSON envelope. Status replaces the SDK's `query().initializationResult()` (`:241-303`):

1. Spawn `claude --output-format stream-json --verbose --input-format stream-json --setting-sources=user,project,local --strict-mcp-config --no-session-persistence` with `ENABLE_CLAUDEAI_MCP_SERVERS=false`.
2. Write one line: `{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}`.
3. Read lines until `{"type":"control_response","response":{"subtype":"success","request_id":"1","response":{...}}}`; take `account` and `models`; kill the process. Never send a user message.

Argument names and message shapes were read from SDK 0.3.346 (`sdk.mjs`; `sdk.d.ts:25-35, 483-496, 1585-1626, 5188-5190, 5311-5323, 5889-5949`). The exact spelling `--setting-sources=` versus two arguments, and whether the CLI needs more fields, are **unverified**: run it once against an installed CLI before merging. If it fails or times out, status is "unknown" authentication with the built-in model list, exactly as today, so the feature degrades safely.

**OpenCode** (`providers/opencode*.ts`, `@opencode/client` 2.5.1). Small loopback HTTP/1.1 client:

- Discovery: read `${XDG_STATE_HOME:-~/.local/state}/opencode/service.json` with `url`, `pid`, `version?`, `id?`, `password?`. `GET /api/info`; accept only when `pid` (and `version` if recorded) match and the version is 2.x with minor at least 2. Auth: `Basic opencode:<password>`.
- Not found: `opencode --version`, then `opencode service start`, then discover again. Kisa never stops the service.
- Generate: `POST /api/experimental/generate/text`, body `{prompt, model:{id, providerID, variant?}}`; the text is in `data.text`. A `ProviderRequestError` body has `providerID`, `reason`, `retryAfterMs?`; map to the texts at `opencode.ts:62-113`, never its `message`.
- Catalogue: `GET /api/event` (SSE) first; on `server.connected` call `GET /api/location`; wait for `plugin.updated` for that directory; then `GET /api/model` and `GET /api/provider`; finally `DELETE /api/debug/location`. `location` is a structured query parameter: copy the client's `appendQuery` encoding, not read here.
- Refuse a discovery `url` whose host is not loopback. The current client does not check; prompts contain email text and the check costs nothing.

### 9.3 Categorization

At most 3 labels, none unknown, empty or duplicated (`thread-categorization-core.ts:19-43`). One at a time, each conversation attempted once per process, cancellable per account, stopped in quit stage 1. Context limits: 50 messages, 12,000 per message, 60,000 in all (`thread-context.ts`).

## 10. Updates

Behaviour (`D/main/updates/update-lifecycle.ts`, `updater.ts`): check 3,000 ms after the first window is ready and every hour, only from `Idle`. The user starts the download. A failed download returns to `Available`; a failed check returns silently to `Idle`. Install only from `Ready`. Unsupported in development, in demo mode and on Linux without `APPIMAGE`. `KISA_SIMULATE_UPDATE=1` in development plays 99.0.0 in 10% steps of 300 ms.

Port `update-lifecycle.ts` as is, over `trait UpdaterBackend { check, download, install }`.

Rune's `UpdaterService` downloads as soon as a check finds something: its states are Idle, Checking, Downloading, UpToDate, Ready, Installing with no "available" (`R/rune-update/src/machine/mod.rs:33-50`). Recommended adapter, keeping Rune's staging and restart handoff:

- Wrap the OS `Platform` (`R/rune-update/src/platform/mod.rs:49-190`) in a `GatedPlatform`. Until the user presses Download, `check()` records the offered version and returns `Ok(None)`. After, it returns the real target and `stage()` runs. Every other method must delegate, including those with defaults.
- `UpdaterConfig`: `auto_check = false`, `auto_install_on_ready = false`, `install_on_quit = false`, explicit `bundle_id` (default is `app.<slug>`, `config.rs:85-90`). Kisa owns the 3 s and hourly timers.
- Percent comes from `Snapshot.progress` while the step is `Downloading`.
- `QuitRequester` runs the full quit stages before the restart.

Unproven design: build it against the stub platform in Rune's tests before committing to it.

Feed: `ElectronYamlFeed::new(base_url)` reads `latest-mac.yml`, `latest.yml`, `latest-linux.yml` with sha512 (`R/rune-update/src/feed/electron_yaml.rs:49-190`), so today's release shape is readable. But:

- `SignatureMode` defaults to `Required` (`R/rune-update/src/trust.rs:14-23`) and that feed has no signature. Prefer Rune's `StaticJsonFeed` with Ed25519-signed manifests for the new app. If the YAML feed is used, `Disabled` is acceptable only on macOS with a pinned Team ID; Windows and Linux builds are unsigned, so nothing but TLS would protect them, as today.
- The same feed would push the Rust app to Electron users. New bundle id and a separate release repository or tag path until the cut-over is approved.
- At cut-over the first Rust release through the old feed must be a signed `.zip` with bundle id `com.kisa.app` and the same Team ID, or electron-updater will refuse it; and those users then arrive with an Electron profile, so the import path of section 6.4 must be reachable from the first screen.

## 11. Database export and import

DESK:66 is the full contract; port `D/main/database-import.ts` (1,085 lines) as a state machine over a filesystem port, because its tests simulate failures at each step.

- Cipher (`packages/database/src/client.ts:46-141`): SQLite3MultipleCiphers with `cipher='chacha20'`, `legacy=0`, `kdf_iter=64007`, `plaintext_header_size=0`, then the 32-byte key; `foreign_keys=ON`, WAL, `synchronous=NORMAL`, `busy_timeout=5000`, `cache_size=-131072`. SQLCipher builds cannot read it. The Rust app must compile the sqlite3mc amalgamation and pass the key through `sqlite3_key` with the raw 32 bytes. Prove it first with a database made by the TypeScript package in a temp directory. Gap G3.
- Migrations: 12 folders in `packages/database/drizzle`, tracked in Drizzle's own table. The Rust runner must read and write that same table, so an imported database continues correctly.
- Recovery file: `{"format":"kisa-database-recovery-key","key":"<base64 of 32 bytes>","version":1}`, 2-space JSON + newline, mode 0600, `.kisa-key`. Warning dialog and default names verbatim: `D/main/database-recovery-key.ts:67-97`.
- Import: sessions hold paths; the UI sees display names only. Extensions `.db`, `.sqlite`, `.sqlite3`. Staged file `<db>.import-<uuid>` with `-wal`, `-shm`, `.key`. Manifest `<db>.pending-import.json`: `{backupDirectory:"before-import-<id>", databaseFile, format:"kisa-database-import", keyFile, step?: "pending"|"swapping"|"restoring", version:1}`.
- Validation: open with the key, run migrations, checkpoint.
- Rust difference: the staged `.key` must be sealed with **this** app's sealing key.
- An import from Electron carries Electron-sealed credential blobs. They do not start with `KISA1`, so `open` gives `Unreadable` and the account shows Sign in again.
- Notices after a dropped or restored import: `D/main/app/import-activation-notice.ts:8-19`.
- `restart` is `Relaunch` when packaged, `Quit` in development.

Legacy `app.sqlite`: only its existence is checked, for the sign-in screen's notice. In the Rust app's own profile it never exists, so `legacy_database_notice` is false. Keep the field.

Signature images (`D/main/settings/signature-images.ts:44-52`, messages `:131-436`, `:703`): upload up to 10 MiB, 16,777,216 input pixels, source kept at 400 px, rendered up to 150 KiB, staged 30 min, 12 per window; gif, jpeg, png, svg, webp. Bake at 2x, falling back to 1x; rounded corners 10 px, circle by alpha mask; content id `<assetId>@signature.kisa.email`. A changed image gets a new row, so unsent drafts keep theirs; pruning keeps every asset the current signature or an unsent draft uses (`:889-953`). `sharp` becomes: Rune decoders, `encode_png_rgba8` and `encode_jpeg_rgb8` (`R/rune/src/lib.rs:555`; JPEG needs the `jpeg-encode` feature, 4:4:4, no mozjpeg). Rune has no palette PNG encoder, so sizes will differ; check the 150 KiB fallback on real logos and add a quantizer crate if needed. Apply EXIF rotation and drop metadata: a photo's location must not reach recipients.

## 12. Privacy rules that must hold

From AGENTS.md and DESK:131-162. Each needs an owner in review.

1. Passwords and refresh tokens are sealed at rest; never in a URL, log, error, shared UI state, fixture, crash report or Rune snapshot. Access tokens in memory only.
2. The password crosses from the Add account window once, write-only. No other service method takes or returns a credential.
3. Microsoft sign-in in the system browser, PKCE, checked `state`, listener on 127.0.0.1 on an OS-chosen port, closed however it ends. Least scopes. Unreachable or busy is a connection failure.
4. No plaintext credential store on Linux.
5. Remote images blocked until the reader shows them for the message, or always for a sender Gmail authenticated and not in Spam. `sender_authenticated` comes only from the topmost `Authentication-Results` naming `mx.google.com`.
6. Shown images: HTTPS only, `http:` upgraded; no cookies sent or stored; no `Referer` (`D/main/window/message-frame-requests.ts:34-39`).
7. No DNS lookup or request of any kind from an unopened or image-blocked message, whatever its markup. With no Chromium the current markup defences do not apply; the rule does. It needs a network-log check of the new renderer (DESK:156).
8. BIMI looked up only when images would show anyway, only from the domain's own record; notifications use cached logos only.
9. Links open only http and https, in the browser (`D/main/electron/shell.ts:3-25`). `Tx::open_url` also accepts `mailto:`, so filter first.
10. No scripts, no navigation, no local files or network shares from message content.
11. Matching over message HTML and headers stays linear. Rust's `regex` crate guarantees this; `fancy-regex` does not, so do not use it on mail.
12. Safe filenames, attachments fetched on demand, opaque capabilities bound to a window.
13. One-time codes: never in a reply, event, log or notification text. Today it is a plain clipboard write (`D/main/mail/engine/copy-thread-code.ts:31`). Rune's `Tx::copy_secret(text, clear_after)` (`R/rune-el/src/clipboard/tx.rs:358`) would also keep it out of clipboard histories and clear it later; that is a behaviour change, so use plain `copy` unless the owner asks for it.
14. Provider stderr and server replies never reach the UI. Logs hold counts and codes, not content.
15. Every key, event and cache entry carries the account.
16. Typed failures stay distinct inside; the UI sees the fixed strings.
17. One process now holds hostile message parsing, credentials and the UI. The sandbox that separated them is gone. Gap G1.

## 13. Demo mode and the fake

`--demo` uses a temporary profile, taken before the instance lock, and refuses to start without one; only that directory is removed at exit. Add account and import are refused with "Demo mode shows sample mail only. Start Kisa without --demo to use your own accounts." Updates off. Four accounts, one per provider (`D/main/demo/demo-accounts.ts`; `docs/architecture/demo-mode.md`).

Two different things, both needed:

- **Demo mode**: real engine against in-memory servers (`demo-mailbox.ts`, 1,695 lines of sample mail). Ported with the mail engine.
- **`FakeKisaService`**: no engine. A `FakeWorld` with accounts, threads, labels, drafts; methods answer from it and emit the matching events. Test controls: `hold(method)`, `release()`, `fail_next(method, UserError)`, `calls()`, `emit(event)`. Fixed clock. Sample content copied from the demo mailbox so screenshots of both apps compare.

## 14. Tests that pin behaviour

In `T/`. Port the assertions, not the mocks.

| Behaviour | Tests |
| --- | --- |
| Opening credentials, token renewal, single flight, rotation, removed account | `account-credentials` |
| Add account window: one at a time, close cancels, fixed error, target fixed, links | `account-setup-ipc` |
| Password sign-in, presets, Gmail rules, fixed messages, sign-in again | `password-account`, `mail-account-presets` |
| PKCE, listener lifetime, foreign requests, timeout, no token in a failure | `microsoft-oauth`, `sign-in-callback-page` |
| Microsoft account rules | `microsoft-account` |
| Disconnect removes everything | `disconnect-account` |
| Linux secret storage | `linux-secret-storage` |
| Database key, path, cipher | `database-key`, `database-path`, `database-encryption`, `database-migrations` |
| Recovery key, import and every crash point | `database-recovery-key`, `database-import` (31 cases) |
| App settings, theme, login item | `app-settings-ipc`, `app-theme-ipc`, `login-item-settings-ipc` |
| Account settings and signature staging boundary | `settings-ipc`, `signature-images`, `email-signature` |
| Templates | `composer-template-ipc`, `composer-account` |
| AI boundary and log redaction | `ai-ipc`, `ai-development-logging` |
| Notifications | `new-mail-notifications`, `mail-code` |
| Scheduled mail boundary | `scheduled-mail-ipc`, `scheduled-mail-methods`, `scheduled-mail-preload` |
| Undo send and quit | `held-sends`, `mail-send-undo` |
| Thread windows | `thread-window`, `thread-window-ipc` |
| Message requests, trust | `message-frame-requests`, `email-frame`, `sender-trust` |
| Demo profile | `demo-mode` |
| Update methods | `update-ipc` |
| General request and reply rules | `desktop-ipc`, `mail-index-ipc` |

No test exists today for: quit stages, update lifecycle, window state, template dates, AI process runner and provider probes, unread badge. The Rust versions are pure enough to test cheaply; the quit stages and update lifecycle should be, since a mistake there loses mail or strands an install.

Tests that only prove IPC encoding (channel names, structured clone, unregister) have no Rust equivalent.

## 15. Work packages

Proposed Cargo workspace `apps/rune/`, one crate per package so agents never share a file. The coordinator owns the workspace `Cargo.toml`, `Cargo.lock` and dependency versions; packages request dependencies from it. If another spec proposes a different root, only the paths change.

| WP | Crate | Contents | Needs |
| --- | --- | --- | --- |
| A | `kisa-contracts` | sections 2 to 4: types, limits, traits, events, ports. No I/O | none |
| B | `kisa-shared` | section 4.5 helpers, signature rendering, template variables, with fixtures generated from TypeScript | A |
| C | `kisa-fake` | `FakeKisaService`, `FakeWorld` | A |
| D | `kisa-secrets` | `Sealer`, sealing key, database key file, Linux guidance | A |
| E | `kisa-net` | HTTPS client (GET, POST), loopback HTTP client, timeouts, no redirects by default | A |
| F | `kisa-accounts` | password and Microsoft sign-in, tokens, presets, listing, disconnect; database and mail server behind ports | A, B, D, E |
| G | `kisa-settings` | app settings, UI preferences, window state, account and AI settings, templates, signature images | A, B |
| H | `kisa-import` | recovery key, import state machine over a filesystem port | A, D |
| I | `kisa-ai` | process runner, three providers, prompts, categorization | A, E |
| J | `kisa-updates` | lifecycle, simulation, Rune adapter | A |
| K | `kisa-shell` | Rune windows, tray, badge, notifications, login item, menus, dialogs, instance lock, quit stages; implements the ports | A |
| L | `kisa-app` | composition root: implements `KisaService` by delegating, startup order, event fan-out, `main.rs` | all, and the mail engine |

Order: **A first and frozen**. Then B, C, D, E, J, K in parallel; the UI starts against C at the same time. Then F, G, H, I. L last. A change to A after freezing goes through the coordinator.

Two proofs should run beside A, before anything depends on them: opening a TypeScript-made encrypted database from Rust (G3), and a real Keychain write, read and re-read from a signed bundle (G2).

Definition of done for each: `cargo fmt`, `cargo clippy -D warnings`, the ported tests of section 14, no network or Keychain in tests, no `unwrap` on external data.

## 16. Gaps and risks

| # | Gap | Severity | Proposed answer |
| --- | --- | --- | --- |
| G1 | Process isolation is lost: a memory error while parsing hostile mail now runs beside credentials | major | Safe-Rust parsers for MIME, HTML and images; zeroize secrets; fuzz the parsers. Owner should accept this explicitly, since "no sidecar" rules out a sandboxed parser process |
| G2 | Rune's macOS Keychain backend was never run against a real Keychain | major | Early proof in a signed bundle; if it fails, call `security-framework` directly behind `Sealer` |
| G3 | The database uses SQLite3MultipleCiphers ChaCha20, which common Rust SQLite builds cannot open | blocker for migration | Compile the sqlite3mc amalgamation; prove with a temp database first |
| G4 | Rust releases in the current feed would replace the Electron app on users' machines | blocker for releasing, not for building | Separate bundle id and feed; owner approves the cut-over |
| G5 | No native sheet in Rune | minor | Draw the sheet in the main window |
| G6 | No Dock progress on macOS and no ratio on any platform | minor | Small AppKit call behind `ShellPort` on macOS, `ITaskbarList3` on Windows; otherwise indeterminate only. In-app progress is unaffected |
| G7 | Notifications have no subtitle or group title | minor | Subject as the first body line; file an issue with Rune |
| G8 | HTTPS POST client: Rune's transport is GET only and reads proxies from the environment, while Electron uses the system proxy | major | One client crate with OS trust roots; document that system proxies are not followed in v1 |
| G9 | date-fns patterns and `Intl` formats have no exact Rust equivalent | minor | Port the date-fns token table in English (its default locale) and use ICU4X for the two localized formats; test against fixtures |
| G10 | On logout or shutdown Rune skips the long quit cleanup, so messages in their Undo delay may not leave | major | Keep the draft in the database until the server accepts the message, so it returns as a draft; try the send only if it fits in a short limit; never mark it sent |
| G11 | Theme, sidebar, favorites and custom shortcuts are not carried over | minor | Accept; the user sets them once |
| G12 | About shows Chromium, Electron and Node versions | minor | Show the Kisa version and the Rune revision |
| G13 | Claude status protocol and OpenCode `location` encoding not tested | minor | Test against installed CLIs before merging; failure degrades to "unknown" |
| G14 | Rune is pre-release, pinned by revision, and takes no outside pull requests | major | Pin the revision; keep Rune calls inside `kisa-shell`, `kisa-updates` and the UI |
| G15 | "Quit" during sign-in, import or send must behave as today | minor | Covered by the stage runner's tests |

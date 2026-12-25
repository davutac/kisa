//! The seam between the UI and everything else.

use crate::accounts::{
    Account, DisplayName, MicrosoftAccountSetup, PasswordAccountSetup, SetupTarget,
};
use crate::ai::{
    AiAnswer, AiCleanupRequest, AiEmailRequest, AiProviderStatus, AiQuestion, AiQuestionId,
    AiReplyRequest, AiSettings, AiWrittenDraft, AiWrittenReply,
};
use crate::app::{AppInfo, AppSettings, AppTheme, LoginItemSettings, StartupReply};
use crate::events::{EventSink, Subscription};
use crate::ids::{
    AccountId, AttachmentCapability, DraftId, ImportSessionId, LabelId, ReferenceId,
    SignatureAssetId, TemplateId, WindowId, WritingStyleId,
};
use crate::mail::{
    AttachmentPreview, AttachmentRequest, BulkRequest, BulkResult, CancelOutcome, Draft,
    DraftAttachment, DraftDiscard, DraftInput, ImageBytes, IndexProgress, Label, LabelCatalog,
    LabelUpdate, MailThread, NewLabel, NewMessage, PrepareAttachment, SaveOutcome, SearchRequest,
    SearchResults, SendResult, SenderSuggestion, SenderSuggestionRequest, ThreadKey,
    ThreadLoadRequest, ThreadPage, ThreadPageRequest, ThreadReply, TrustedImageSender,
    UnreadCounts, UnreadLabels, UserFile,
};
use crate::reply::{Done, DoneBare};
use crate::scheduled::{
    ScheduleRequest, ScheduledAttention, ScheduledEditAction, ScheduledEditResult,
    ScheduledEditSession, ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary,
};
use crate::settings::{
    AccountSettings, AccountSettingsUpdate, ImportFileKind, ImportStatus, SignaturePreview,
    SignatureVariant, StagedSignatureImage,
};
use crate::templates::{Template, TemplateInput};
use crate::updates::UpdateStatus;
use crate::writing_styles::{
    LearnStylesRequest, SentMailCount, StyleLessonId, WritingStyle, WritingStyleInput,
};
use std::sync::Arc;

/// Everything the UI can ask for.
///
/// - No method blocks its caller. Each answers through its completion, once, on any thread.
/// - A request with a `validate` is checked before anything else. When that or an unforeseen
///   failure ends a method, it answers the constant of the same name in
///   [`fallback`](crate::fallback).
/// - Methods taking `owner` bind what they hand out to that window: attachment references and
///   capabilities, staged signature images, held sends and scheduled edits. [`window_closed`]
///   releases them. For a window already closed they answer the texts at the end of
///   [`fallback`](crate::fallback).
/// - No method takes or returns a credential. The app password goes only through
///   [`AccountSetupService`].
///
/// [`window_closed`]: KisaService::window_closed
pub trait KisaService: Send + Sync + 'static {
    /// Events from now on, in the order they happen.
    fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription;

    /// Every window reports its closing, so what it owned is released.
    fn window_closed(&self, window: WindowId);

    // ------------------------------------------------------------ App

    /// Opens the database and starts the engine. Concurrent callers share one run, and a failed
    /// run may be tried again.
    fn start_app(&self, done: DoneBare<StartupReply>);
    fn app_info(&self) -> AppInfo;
    fn launch_at_login_supported(&self) -> bool;
    /// Also shows or removes the tray icon when `run_in_background` changes.
    fn set_app_settings(&self, settings: AppSettings, done: Done<AppSettings>);
    fn set_app_theme(&self, theme: AppTheme, done: Done<()>);
    fn open_thread_window(&self, key: ThreadKey, done: Done<()>);
    fn login_item_settings(&self, done: Done<LoginItemSettings>);
    fn set_login_item_settings(&self, open_at_login: bool, done: Done<LoginItemSettings>);

    // ------------------------------------------------------------ Accounts

    /// In the user's order.
    fn list_accounts(&self, done: Done<Vec<Account>>);
    /// Stops the account's work, then deletes its sign-in and everything stored for it.
    fn disconnect_account(&self, account_id: AccountId, done: Done<Vec<Account>>);
    /// The list must name every connected account exactly once.
    fn reorder_accounts(&self, account_ids: Vec<AccountId>, done: Done<()>);
    /// A blank name sends with the bare address.
    fn update_account_name(
        &self,
        account_id: AccountId,
        name: DisplayName,
        done: Done<Vec<Account>>,
    );
    fn open_account_setup(&self, done: Done<()>);
    /// Opens the setup window to sign a connected account in again.
    fn open_account_sign_in(&self, account_id: AccountId, done: Done<()>);

    // ------------------------------------------------------------ Reading mail

    fn list_cached_thread_page(&self, request: ThreadPageRequest, done: Done<ThreadPage>);
    fn load_thread(&self, request: ThreadLoadRequest, done: Done<MailThread>);
    /// What the cache holds of a conversation the user has not opened yet, but may be about to. It
    /// contacts nobody and marks nothing as read. `None` when opening it would download its text.
    fn peek_thread(&self, key: ThreadKey, done: Done<Option<MailThread>>);
    fn search_mail(&self, request: SearchRequest, done: Done<SearchResults>);
    fn list_senders(&self, request: SenderSuggestionRequest, done: Done<Vec<SenderSuggestion>>);
    fn unread_counts(&self, account_ids: Vec<AccountId>, done: Done<UnreadCounts>);
    fn unread_labels(&self, account_ids: Vec<AccountId>, done: Done<UnreadLabels>);
    /// From the cache.
    fn list_labels(&self, account_id: AccountId, done: Done<LabelCatalog>);
    /// From the server.
    fn sync_labels(&self, account_id: AccountId, done: Done<LabelCatalog>);
    /// The accounts syncing now.
    fn sync_status(&self, done: DoneBare<Vec<AccountId>>);
    fn index_progress(&self, done: DoneBare<Vec<IndexProgress>>);
    fn list_trusted_image_senders(&self, done: Done<Vec<TrustedImageSender>>);

    // ------------------------------------------------------------ Changing mail

    /// `is_unread` is the state to move to, not the state the thread is in.
    fn set_thread_read_state(&self, key: ThreadKey, is_unread: bool, done: Done<()>);
    fn set_thread_label(&self, key: ThreadKey, label_id: LabelId, applied: bool, done: Done<()>);
    fn bulk_mutate_threads(&self, request: BulkRequest, done: Done<BulkResult>);
    fn trash_thread(&self, key: ThreadKey, done: Done<()>);
    fn delete_thread_forever(&self, key: ThreadKey, done: Done<()>);
    fn mark_thread_not_spam(&self, key: ThreadKey, done: Done<()>);
    fn report_thread_spam(&self, key: ThreadKey, done: Done<()>);
    fn create_label(&self, label: NewLabel, done: Done<Label>);
    fn update_label(&self, update: LabelUpdate, done: Done<Label>);
    fn delete_label(&self, account_id: AccountId, label_id: LabelId, done: Done<()>);
    /// Always shows this sender's remote images, for this account only.
    fn trust_image_sender(&self, sender: TrustedImageSender, done: Done<Vec<TrustedImageSender>>);
    /// Copies the latest code in the conversation. The code itself is never answered.
    fn copy_one_time_code(&self, key: ThreadKey, done: Done<()>);
    /// Checks the account for new mail now.
    fn reindex_mail(&self, account_id: AccountId, done: Done<()>);

    // ------------------------------------------------------------ Attachments

    /// At most [`MAX_OUTGOING_ATTACHMENT_COUNT`](crate::MAX_OUTGOING_ATTACHMENT_COUNT) files;
    /// check with [`validate_attachment_count`](crate::validate_attachment_count).
    fn authorize_outgoing_attachments(
        &self,
        owner: WindowId,
        files: Vec<UserFile>,
        done: Done<Vec<DraftAttachment>>,
    );
    /// The capabilities to send with, in the order asked. Same limit as authorizing.
    fn prepare_outgoing_attachments(
        &self,
        owner: WindowId,
        attachments: Vec<PrepareAttachment>,
        done: Done<Vec<AttachmentCapability>>,
    );
    fn load_outgoing_inline_image_preview(
        &self,
        owner: WindowId,
        reference_id: ReferenceId,
        done: Done<ImageBytes>,
    );
    fn open_attachment_preview(&self, request: AttachmentRequest, done: Done<()>);
    /// Asks in a dialog over `owner`, then saves.
    fn save_attachment(&self, owner: WindowId, request: AttachmentRequest, done: Done<SaveOutcome>);

    // ------------------------------------------------------------ Drafts and sending

    fn list_stashed_drafts(
        &self,
        owner: WindowId,
        account_ids: Vec<AccountId>,
        done: Done<Vec<Draft>>,
    );
    fn load_thread_draft(&self, owner: WindowId, key: ThreadKey, done: Done<Option<Draft>>);
    fn save_draft(&self, owner: WindowId, input: DraftInput, done: Done<Draft>);
    fn discard_draft(&self, request: DraftDiscard, done: Done<()>);
    /// With a draft id the message waits out the Undo send delay; the answer comes when it left
    /// or was taken back.
    fn send_message(&self, owner: WindowId, message: NewMessage, done: Done<SendResult>);
    /// See [`send_message`](KisaService::send_message).
    fn send_thread_message(&self, owner: WindowId, reply: ThreadReply, done: Done<SendResult>);
    /// Undo for a message still waiting.
    fn cancel_send(
        &self,
        owner: WindowId,
        account_id: AccountId,
        draft_id: DraftId,
        done: Done<CancelOutcome>,
    );

    // ------------------------------------------------------------ Scheduled mail

    fn list_scheduled_mail_page(&self, request: ScheduledPageRequest, done: Done<ScheduledPage>);
    /// At most [`MAX_SCHEDULED_SCOPE_ACCOUNTS`](crate::MAX_SCHEDULED_SCOPE_ACCOUNTS); check with
    /// [`validate_scheduled_scope`](crate::validate_scheduled_scope).
    fn scheduled_mail_attention_count(
        &self,
        account_ids: Vec<AccountId>,
        done: Done<ScheduledAttention>,
    );
    fn schedule_mail(
        &self,
        owner: WindowId,
        request: ScheduleRequest,
        done: Done<ScheduledSummary>,
    );
    fn begin_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        done: Done<ScheduledEditSession>,
    );
    fn finish_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        action: ScheduledEditAction,
        done: Done<ScheduledEditResult>,
    );
    fn cancel_scheduled_mail_to_stash(&self, key: ScheduledKey, done: Done<()>);
    fn discard_scheduled_mail(&self, key: ScheduledKey, done: Done<()>);
    /// See [`ScheduledEditResult::PossibleDuplicate`] for `allow_possible_duplicate`.
    fn send_scheduled_mail_now(
        &self,
        key: ScheduledKey,
        allow_possible_duplicate: bool,
        done: Done<()>,
    );
    /// True exactly while the main window shows
    /// [`ScheduledOutcome`](crate::KisaEvent::ScheduledOutcome) events. Until then outcomes stay
    /// in the database and go to OS notifications.
    fn set_scheduled_outcome_readiness(&self, owner: WindowId, ready: bool, done: Done<()>);

    // ------------------------------------------------------------ Account settings, signatures

    fn list_account_settings(&self, done: Done<Vec<AccountSettings>>);
    fn update_account_settings(
        &self,
        owner: WindowId,
        update: AccountSettingsUpdate,
        done: Done<Vec<AccountSettings>>,
    );
    fn stage_signature_image(
        &self,
        owner: WindowId,
        file: UserFile,
        done: Done<StagedSignatureImage>,
    );
    fn load_signature_image_preview(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
        variant: SignatureVariant,
        done: Done<SignaturePreview>,
    );

    // ------------------------------------------------------------ Database key and import

    fn export_database_recovery_key(&self, done: Done<SaveOutcome>);
    fn begin_database_import(&self, done: Done<ImportSessionId>);
    fn cancel_database_import(&self, session: ImportSessionId, done: Done<()>);
    /// Asks for a file. Answers its name to show, or `None` when cancelled.
    fn select_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        done: Done<Option<String>>,
    );
    /// Answers the file's name to show, or `None` when it was not taken.
    fn drop_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        file: UserFile,
        done: Done<Option<String>>,
    );
    /// Succeeds when the import is ready and waits for a restart.
    fn import_database(&self, session: ImportSessionId, done: Done<()>);
    fn database_import_status(&self, done: Done<ImportStatus>);
    /// Drops an import that waits for a restart.
    fn discard_database_import(&self, done: Done<()>);
    fn restart_for_database_import(&self, done: Done<()>);

    // ------------------------------------------------------------ Templates

    fn list_templates(&self, done: Done<Vec<Template>>);
    fn save_template(&self, input: TemplateInput, done: Done<Template>);
    fn delete_template(&self, template_id: TemplateId, done: Done<()>);

    // ------------------------------------------------------------ AI

    fn list_ai_providers(&self, done: Done<Vec<AiProviderStatus>>);
    fn ai_settings(&self, done: Done<AiSettings>);
    fn update_ai_settings(&self, settings: AiSettings, done: Done<AiSettings>);
    fn generate_email_reply(&self, request: AiReplyRequest, done: Done<AiWrittenReply>);
    /// Writes a new email from the user's notes.
    fn generate_email(&self, request: AiEmailRequest, done: Done<AiWrittenDraft>);
    fn cleanup_email_draft(&self, request: AiCleanupRequest, done: Done<AiWrittenDraft>);
    /// Lets a model search and read the accounts' mail to answer a question, or say which mail the
    /// user wants listed. It tells what it does
    /// with [`AiQuestionProgress`](crate::KisaEvent::AiQuestionProgress).
    fn ask_mailbox(&self, question: AiQuestion, done: Done<AiAnswer>);
    /// Ends the question, which is then refused. One that is over is none.
    fn stop_question(&self, id: AiQuestionId, done: Done<()>);
    /// The styles to write in, in their order.
    fn list_writing_styles(&self, done: Done<Vec<WritingStyle>>);
    /// Adds the style or changes the one with its id.
    fn save_writing_style(&self, input: WritingStyleInput, done: Done<WritingStyle>);
    fn delete_writing_style(&self, style_id: WritingStyleId, done: Done<()>);
    /// For every connected account.
    fn count_sent_mail(&self, done: Done<Vec<SentMailCount>>);
    /// Lets a model read mail that the user sent. Answers the styles it wrote, which are saved.
    fn learn_writing_styles(&self, request: LearnStylesRequest, done: Done<Vec<WritingStyle>>);
    /// Ends that learning, which is then refused and saves nothing. One that is over is none.
    fn stop_learning_styles(&self, id: StyleLessonId, done: Done<()>);
    /// Answers the labels it applied.
    fn categorize_thread(&self, key: ThreadKey, done: Done<Vec<LabelId>>);

    // ------------------------------------------------------------ Updates

    fn update_status(&self, done: DoneBare<UpdateStatus>);
    fn check_for_updates(&self, done: Done<UpdateStatus>);
    /// Answers when the download is over. Its progress arrives as events.
    fn download_update(&self, done: Done<UpdateStatus>);
    /// Quits and installs a downloaded update. Answers once that has begun or the user, asked about
    /// unsaved work, stays.
    fn install_update(&self, done: Done<()>);
}

/// All one Add account window can do. Each window gets its own, through
/// [`ShellPort::open_account_setup`](crate::ShellPort::open_account_setup), and the password goes
/// nowhere else.
pub trait AccountSetupService: Send + Sync {
    fn target(&self) -> SetupTarget;

    /// Signs in with an app password, by value so that no copy stays behind. One submission runs
    /// at a time.
    fn submit(&self, setup: PasswordAccountSetup, done: Done<()>);

    /// Opens Microsoft's page in the system browser. Answers once the account is added, the
    /// sign-in fails or it is cancelled.
    fn sign_in_with_microsoft(&self, setup: MicrosoftAccountSetup, done: Done<()>);

    /// Stops a Microsoft sign-in that waits for the browser.
    fn cancel_microsoft_sign_in(&self);

    /// The window closed or the user dismissed it. Stops a verification in progress and saves
    /// nothing, unless the servers have already accepted the sign-in. Safe to call twice.
    fn close(&self);
}

/// All one attachment preview window can do. It is bound to one attachment.
pub trait AttachmentPreviewService: Send + Sync {
    fn load(&self, done: Done<AttachmentPreview>);
    fn save(&self, owner: WindowId, done: Done<SaveOutcome>);
}

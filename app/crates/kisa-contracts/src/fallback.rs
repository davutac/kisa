//! What each method answers when a failure has no words of its own, or its request was refused.
//!
//! A constant is named after its [`KisaService`](crate::KisaService) method. Methods without one
//! cannot fail.

// App
pub const START_APP: &str = "Application startup failed";
pub const LOGIN_ITEM_SETTINGS: &str = "Could not read login item settings";
pub const SET_LOGIN_ITEM_SETTINGS: &str = "Could not update login item settings";

// Accounts
pub const LIST_ACCOUNTS: &str = "Could not load accounts";
pub const DISCONNECT_ACCOUNT: &str = "Could not disconnect the account";
pub const REORDER_ACCOUNTS: &str = "Could not save account order";
pub const UPDATE_ACCOUNT_NAME: &str = "Could not save the name";
pub const OPEN_ACCOUNT_SETUP: &str = "Could not open account setup";
pub const OPEN_ACCOUNT_SIGN_IN: &str = "Could not open sign-in";

// Reading mail
pub const LIST_CACHED_THREAD_PAGE: &str = "Could not load email";
pub const LOAD_THREAD: &str = "Could not load email";
pub const SEARCH_MAIL: &str = "Could not search your email";
pub const LIST_SENDERS: &str = "Could not load senders";
pub const UNREAD_COUNTS: &str = "Could not count unread email";
pub const UNREAD_LABELS: &str = "Could not check labels";
pub const LIST_LABELS: &str = "Could not load labels";
pub const SYNC_LABELS: &str = "Could not sync labels";
pub const LIST_TRUSTED_IMAGE_SENDERS: &str = "Could not load the senders you trust with images";

// Changing mail
pub const SET_THREAD_READ_STATE: &str = "Could not update email";
pub const SET_THREAD_LABEL: &str = "Could not update email labels";
pub const BULK_MUTATE_THREADS: &str = "Could not update selected emails";
pub const TRASH_THREAD: &str = "Could not move email to trash";
pub const DELETE_THREAD_FOREVER: &str = "Could not permanently delete email";
pub const MARK_THREAD_NOT_SPAM: &str = "Could not mark email as not spam";
pub const REPORT_THREAD_SPAM: &str = "Could not report email as spam";
pub const CREATE_LABEL: &str = "Could not create label";
pub const UPDATE_LABEL: &str = "Could not update label";
pub const DELETE_LABEL: &str = "Could not delete label";
pub const TRUST_IMAGE_SENDER: &str = "Could not remember this sender";
pub const COPY_ONE_TIME_CODE: &str = "Could not copy one-time code";
pub const REINDEX_MAIL: &str = "Could not check for new mail";

// Attachments
pub const AUTHORIZE_OUTGOING_ATTACHMENTS: &str = "Could not authorize attachments";
pub const PREPARE_OUTGOING_ATTACHMENTS: &str = "Could not prepare attachments";
pub const LOAD_OUTGOING_INLINE_IMAGE_PREVIEW: &str = "Could not load inline image preview";
pub const OPEN_ATTACHMENT_PREVIEW: &str = "Could not open attachment preview";
pub const SAVE_ATTACHMENT: &str = "Could not save attachment";

// Drafts and sending
pub const LIST_STASHED_DRAFTS: &str = "Could not load stashed drafts";
pub const LOAD_THREAD_DRAFT: &str = "Could not load saved reply";
pub const SAVE_DRAFT: &str = "Could not save draft";
pub const DISCARD_DRAFT: &str = "Could not discard draft";
pub const SEND_MESSAGE: &str = "Could not send message";
pub const SEND_THREAD_MESSAGE: &str = "Could not send message";
pub const CANCEL_SEND: &str = "Could not undo sending";

// Scheduled mail
pub const LIST_SCHEDULED_MAIL_PAGE: &str = "Could not load scheduled email";
pub const SCHEDULED_MAIL_ATTENTION_COUNT: &str = "Could not check scheduled email";
pub const SCHEDULE_MAIL: &str = "Could not schedule email";
pub const BEGIN_SCHEDULED_MAIL_EDIT: &str = "Could not open scheduled email";
pub const FINISH_SCHEDULED_MAIL_EDIT: &str = "Could not update scheduled email";
pub const CANCEL_SCHEDULED_MAIL_TO_STASH: &str = "Could not cancel scheduled email";
pub const DISCARD_SCHEDULED_MAIL: &str = "Could not discard scheduled email";
pub const SEND_SCHEDULED_MAIL_NOW: &str = "Could not send scheduled email";
pub const SET_SCHEDULED_OUTCOME_READINESS: &str = "Could not register scheduled mail feedback";

// Account settings, signatures
pub const LIST_ACCOUNT_SETTINGS: &str = "Could not load account settings";
pub const UPDATE_ACCOUNT_SETTINGS: &str = "Could not save the account settings";
pub const STAGE_SIGNATURE_IMAGE: &str = "Could not process the signature image";
pub const LOAD_SIGNATURE_IMAGE_PREVIEW: &str = "Could not load the signature image";

// Database key and import
pub const EXPORT_DATABASE_RECOVERY_KEY: &str = "Could not export the database recovery key";
pub const BEGIN_DATABASE_IMPORT: &str = "Could not start the database import";
pub const CANCEL_DATABASE_IMPORT: &str = "Could not cancel the import";
pub const SELECT_DATABASE_IMPORT_FILE: &str = "Could not select the import file";
pub const DROP_DATABASE_IMPORT_FILE: &str = "Could not use the dropped import file";
pub const IMPORT_DATABASE: &str = "Could not import the database";
pub const DATABASE_IMPORT_STATUS: &str = "Could not check for a waiting database import";
pub const DISCARD_DATABASE_IMPORT: &str = "Could not discard the import";
pub const RESTART_FOR_DATABASE_IMPORT: &str = "Could not restart to finish the import";

// Templates
pub const LIST_TEMPLATES: &str = "Could not load templates";
pub const SAVE_TEMPLATE: &str = "Could not save template";
pub const DELETE_TEMPLATE: &str = "Could not delete template";

// AI
pub const LIST_AI_PROVIDERS: &str = "Could not inspect AI providers";
pub const AI_SETTINGS: &str = "Could not load AI settings";
pub const UPDATE_AI_SETTINGS: &str = "Could not save AI settings";
pub const GENERATE_EMAIL_REPLY: &str = "Could not generate an email reply";
pub const GENERATE_EMAIL: &str = "Could not write the email";
pub const CLEANUP_EMAIL_DRAFT: &str = "Could not clean up the email draft";
pub const ASK_MAILBOX: &str = "Could not answer the question";
pub const LIST_WRITING_STYLES: &str = "Could not load writing styles";
pub const SAVE_WRITING_STYLE: &str = "Could not save the writing style";
pub const DELETE_WRITING_STYLE: &str = "Could not delete the writing style";
pub const COUNT_SENT_MAIL: &str = "Could not look for sent emails";
pub const LEARN_STYLES: &str = "Could not learn from your sent emails";
pub const CATEGORIZE_THREAD: &str = "Could not categorize this conversation";

// Updates
pub const CHECK_FOR_UPDATES: &str = "Could not check for updates";
pub const DOWNLOAD_UPDATE: &str = "Could not download the update";
pub const INSTALL_UPDATE: &str = "Could not install the update";

// `AccountSetupService`
pub const ACCOUNT_SETUP_SUBMIT: &str = "Could not add the account";
pub const ACCOUNT_SETUP_SIGN_IN_WITH_MICROSOFT: &str = "Could not add the account";

// `AttachmentPreviewService`
pub const ATTACHMENT_PREVIEW_LOAD: &str = "Could not load attachment";
pub const ATTACHMENT_PREVIEW_SAVE: &str = "Could not save attachment";

// For a window that has closed: its requests can no longer be answered or owned.

/// Drafts, sending and scheduled mail.
pub const WINDOW_UNKNOWN: &str = "Could not identify this window";
/// `authorize_outgoing_attachments`
pub const ATTACHMENT_SELECTION_UNAVAILABLE: &str = "Attachment selection is unavailable";
/// `prepare_outgoing_attachments`
pub const ATTACHMENT_PREPARATION_UNAVAILABLE: &str = "Attachment preparation is unavailable";
/// `load_outgoing_inline_image_preview`
pub const INLINE_IMAGE_PREVIEW_UNAVAILABLE: &str = "Inline image preview is unavailable";
/// `save_attachment`
pub const SAVE_DIALOG_UNAVAILABLE: &str = "Could not open the save dialog";
/// `stage_signature_image`
pub const SIGNATURE_IMAGE_UPLOAD_UNAVAILABLE: &str = "Signature image upload is unavailable";

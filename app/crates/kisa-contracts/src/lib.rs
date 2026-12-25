//! Types, limits, events, errors and service traits every other crate talks through. No I/O.
//!
//! The UI depends on this crate and never on an implementation. Rules that hold throughout:
//!
//! - An account is named by [`AccountId`], a thread by [`ThreadKey`]; every request and event
//!   that concerns mail carries the account.
//! - Ids are never empty: a value that exists is valid. Other limits are checked by `validate`,
//!   which a service calls first, answering the method's string from [`fallback`] when it fails.
//!   The fake service calls the same functions, so the UI cannot rely on a request the real
//!   service refuses.
//! - Lengths count UTF-16 code units, as the stored data and the TypeScript app do.
//! - `Debug` never prints message content, file names, search text or secrets. A type holding
//!   any of those shows its ids and an ellipsis; see [`redacted_debug!`].

#[macro_use]
mod macros;

mod accounts;
mod ai;
mod app;
mod events;
pub mod fallback;
mod ids;
mod mail;
mod ports;
mod reply;
mod scheduled;
mod service;
mod settings;
mod signature;
mod templates;
mod updates;
mod validation;
mod writing_styles;

pub use accounts::{
    Account, AccountProvider, AppPassword, DisplayName, MAX_ADDRESS_LENGTH,
    MAX_DISPLAY_NAME_LENGTH, MAX_HOST_LENGTH, MAX_PASSWORD_LENGTH, MailServer, MailServers,
    MicrosoftAccountSetup, PasswordAccountSetup, ServerSecurity, SetupTarget, SignInAgain,
    SignInMethod, is_mail_address, is_mail_host,
};
pub use ai::{
    AiAnswer, AiAuthentication, AiCleanupRequest, AiEmailRequest, AiModel, AiModelSelection,
    AiProvider, AiProviderModels, AiProviderReasoning, AiProviderStatus, AiQuestion, AiQuestionId,
    AiQuestionStep, AiReasoningOption, AiReplyRequest, AiSearch, AiSettings, AiWrittenDraft,
    AiWrittenReply, MAX_AI_DRAFT_BODY_LENGTH, MAX_AI_INSTRUCTIONS_LENGTH,
    MAX_AI_OPERATION_INSTRUCTIONS_LENGTH, MAX_AI_QUESTION_LENGTH, MAX_AI_SEARCH_LENGTH,
};
pub use app::{
    AppInfo, AppSettings, AppTheme, DEMO_MODE_REFUSAL, InlineImageRetention, LoginItemSettings,
    StartupReply, UndoSendSeconds,
};
pub use events::{EventSink, KisaEvent, Subscription};
pub use ids::{
    AccountId, AttachmentCapability, AttachmentId, ContentId, DraftId, EpochMs, ImportSessionId,
    LabelId, MessageId, ReferenceId, SignatureAssetId, SignatureStageId, TemplateId, ThreadId,
    WindowId, WritingStyleId,
};
pub use mail::{
    AccountCount, AddressRole, AttachmentPreview, AttachmentRequest, AttachmentSummary,
    BulkOperation, BulkRequest, BulkResult, CancelOutcome, Draft, DraftAttachment, DraftChange,
    DraftDiscard, DraftInput, DraftKind, HtmlAndText, ImageBytes, IndexProgress, IndexStatus,
    Label, LabelBackground, LabelCatalog, LabelColor, LabelCount, LabelKind, LabelUpdate,
    MAX_BULK_THREADS, MAX_OUTGOING_ATTACHMENT_BYTES, MAX_OUTGOING_ATTACHMENT_COUNT,
    MAX_SUBJECT_LENGTH, MailThread, Mailbox, MailboxPlace, MessageBody, NewLabel, NewMessage,
    PrepareAttachment, PreviewKind, ReplyAction, SaveOutcome, SearchField, SearchFilter,
    SearchRequest, SearchResults, SendResult, SenderBrand, SenderSuggestion,
    SenderSuggestionRequest, ThreadCursor, ThreadKey, ThreadListChange, ThreadLoadRequest,
    ThreadMessage, ThreadPage, ThreadPageRequest, ThreadReply, ThreadSummary, TrustedImageSender,
    UnreadCounts, UnreadLabels, UserFile, validate_attachment_count,
};
pub use ports::{
    ConfirmDialog, FileFilter, NativeProgress, NotificationActivation, NotificationChoice,
    NotificationListener, NotificationPort, NotificationTarget, OpenFileDialog, OsNotification,
    SaveFileDialog, SealContext, SealError, Sealer, ShellPort,
};
pub use reply::{Done, DoneBare, Reply, UserError};
pub use scheduled::{
    AttentionReason, DeliveryState, MAX_SCHEDULED_PREVIEW_LENGTH, MAX_SCHEDULED_SCOPE_ACCOUNTS,
    OutcomeIntent, OutcomeKind, SCHEDULED_PAGE_SIZE, ScheduleRequest, ScheduledAttachment,
    ScheduledAttention, ScheduledChangeKind, ScheduledEditAction, ScheduledEditResult,
    ScheduledEditSession, ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary,
    validate_scheduled_scope,
};
pub use service::{AccountSetupService, AttachmentPreviewService, KisaService};
pub use settings::{
    AccountSettings, AccountSettingsUpdate, ImportFileKind, ImportProgress, ImportState,
    ImportStatus, RestartKind, SignatureImageSource, SignaturePreview, SignatureVariant,
    StagedSignatureImage,
};
pub use signature::{
    EmailSignature, FreeformSignature, MAX_SIGNATURE_ALT_LENGTH, MAX_SIGNATURE_COMPANY_LENGTH,
    MAX_SIGNATURE_HTML_LENGTH, MAX_SIGNATURE_ITEM_LABEL_LENGTH, MAX_SIGNATURE_ITEM_VALUE_LENGTH,
    MAX_SIGNATURE_ITEMS, MAX_SIGNATURE_NAME_LENGTH, MAX_SIGNATURE_NOTE_LENGTH,
    MAX_SIGNATURE_ROLE_LENGTH, MAX_SIGNATURE_TEXT_LENGTH, MAX_SIGNATURE_URL_LENGTH, SignatureImage,
    SignatureImageFrame, SignatureImageSize, SignatureItem, SignatureItemKind, SignatureLayout,
    SignatureSnapshot, StructuredSignature,
};
pub use templates::{Template, TemplateChange, TemplateInput};
pub use updates::UpdateStatus;
pub use validation::{InvalidRequest, utf16_len};
pub use writing_styles::{
    LearnStylesRequest, MAX_STYLE_DESCRIPTION_LENGTH, MAX_STYLE_EMAILS, MAX_STYLE_EXAMPLES,
    MAX_STYLE_INSTRUCTIONS_LENGTH, MAX_STYLE_NAME_LENGTH, MAX_WRITING_STYLES, SentMailCount,
    StyleExample, StyleExampleId, StyleLesson, StyleLessonId, WritingStyle, WritingStyleInput,
};
pub use zeroize::Zeroizing;

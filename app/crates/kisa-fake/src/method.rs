//! The methods a test can hold, delay, fail or look for, by name.

use kisa_contracts::named_enum;

named_enum! {
    /// Every method of the three services that answers through a completion.
    /// The last four belong to one Add account window or one attachment preview window.
    pub enum Method {
        StartApp = "start_app",
        SetAppSettings = "set_app_settings",
        SetAppTheme = "set_app_theme",
        OpenThreadWindow = "open_thread_window",
        LoginItemSettings = "login_item_settings",
        SetLoginItemSettings = "set_login_item_settings",
        ListAccounts = "list_accounts",
        DisconnectAccount = "disconnect_account",
        ReorderAccounts = "reorder_accounts",
        UpdateAccountName = "update_account_name",
        OpenAccountSetup = "open_account_setup",
        OpenAccountSignIn = "open_account_sign_in",
        ListCachedThreadPage = "list_cached_thread_page",
        LoadThread = "load_thread",
        PeekThread = "peek_thread",
        SearchMail = "search_mail",
        ListSenders = "list_senders",
        UnreadCounts = "unread_counts",
        UnreadLabels = "unread_labels",
        ListLabels = "list_labels",
        SyncLabels = "sync_labels",
        SyncStatus = "sync_status",
        IndexProgress = "index_progress",
        ListTrustedImageSenders = "list_trusted_image_senders",
        SetThreadReadState = "set_thread_read_state",
        SetThreadLabel = "set_thread_label",
        BulkMutateThreads = "bulk_mutate_threads",
        TrashThread = "trash_thread",
        DeleteThreadForever = "delete_thread_forever",
        MarkThreadNotSpam = "mark_thread_not_spam",
        ReportThreadSpam = "report_thread_spam",
        CreateLabel = "create_label",
        UpdateLabel = "update_label",
        DeleteLabel = "delete_label",
        TrustImageSender = "trust_image_sender",
        CopyOneTimeCode = "copy_one_time_code",
        ReindexMail = "reindex_mail",
        AuthorizeOutgoingAttachments = "authorize_outgoing_attachments",
        PrepareOutgoingAttachments = "prepare_outgoing_attachments",
        LoadOutgoingInlineImagePreview = "load_outgoing_inline_image_preview",
        OpenAttachmentPreview = "open_attachment_preview",
        SaveAttachment = "save_attachment",
        ListStashedDrafts = "list_stashed_drafts",
        LoadThreadDraft = "load_thread_draft",
        SaveDraft = "save_draft",
        DiscardDraft = "discard_draft",
        SendMessage = "send_message",
        SendThreadMessage = "send_thread_message",
        CancelSend = "cancel_send",
        ListScheduledMailPage = "list_scheduled_mail_page",
        ScheduledMailAttentionCount = "scheduled_mail_attention_count",
        ScheduleMail = "schedule_mail",
        BeginScheduledMailEdit = "begin_scheduled_mail_edit",
        FinishScheduledMailEdit = "finish_scheduled_mail_edit",
        CancelScheduledMailToStash = "cancel_scheduled_mail_to_stash",
        DiscardScheduledMail = "discard_scheduled_mail",
        SendScheduledMailNow = "send_scheduled_mail_now",
        SetScheduledOutcomeReadiness = "set_scheduled_outcome_readiness",
        ListAccountSettings = "list_account_settings",
        UpdateAccountSettings = "update_account_settings",
        StageSignatureImage = "stage_signature_image",
        LoadSignatureImagePreview = "load_signature_image_preview",
        ExportDatabaseRecoveryKey = "export_database_recovery_key",
        BeginDatabaseImport = "begin_database_import",
        CancelDatabaseImport = "cancel_database_import",
        SelectDatabaseImportFile = "select_database_import_file",
        DropDatabaseImportFile = "drop_database_import_file",
        ImportDatabase = "import_database",
        DatabaseImportStatus = "database_import_status",
        DiscardDatabaseImport = "discard_database_import",
        RestartForDatabaseImport = "restart_for_database_import",
        ListTemplates = "list_templates",
        SaveTemplate = "save_template",
        DeleteTemplate = "delete_template",
        ListAiProviders = "list_ai_providers",
        AiSettings = "ai_settings",
        UpdateAiSettings = "update_ai_settings",
        GenerateEmailReply = "generate_email_reply",
        GenerateEmail = "generate_email",
        CleanupEmailDraft = "cleanup_email_draft",
        AskMailbox = "ask_mailbox",
        StopQuestion = "stop_question",
        ListWritingStyles = "list_writing_styles",
        SaveWritingStyle = "save_writing_style",
        DeleteWritingStyle = "delete_writing_style",
        CountSentMail = "count_sent_mail",
        LearnWritingStyles = "learn_writing_styles",
        StopLearningStyles = "stop_learning_styles",
        CategorizeThread = "categorize_thread",
        UpdateStatus = "update_status",
        CheckForUpdates = "check_for_updates",
        DownloadUpdate = "download_update",
        InstallUpdate = "install_update",
        AccountSetupSubmit = "account_setup_submit",
        AccountSetupSignInWithMicrosoft = "account_setup_sign_in_with_microsoft",
        AttachmentPreviewLoad = "attachment_preview_load",
        AttachmentPreviewSave = "attachment_preview_save",
    }
}

impl Method {
    /// Whether the method has a way to answer an error.
    pub const fn can_fail(self) -> bool {
        !matches!(
            self,
            Self::SyncStatus
                | Self::IndexProgress
                | Self::UpdateStatus
                | Self::CheckForUpdates
                | Self::DownloadUpdate
                | Self::InstallUpdate
        )
    }
}

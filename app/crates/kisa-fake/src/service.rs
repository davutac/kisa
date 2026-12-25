//! [`KisaService`] over the fake world: each method names its call for the log, checks its
//! request and hands the rest to the world.

use std::sync::Arc;

use kisa_contracts::{
    Account, AccountId, AccountSettings, AccountSettingsUpdate, AiAnswer, AiCleanupRequest,
    AiEmailRequest, AiProviderStatus, AiQuestion, AiQuestionId, AiReplyRequest, AiSettings,
    AiWrittenDraft, AiWrittenReply, AppInfo, AppSettings, AppTheme, AttachmentCapability,
    AttachmentRequest, BulkOperation, BulkRequest, BulkResult, CancelOutcome, DisplayName, Done,
    DoneBare, Draft, DraftAttachment, DraftDiscard, DraftId, DraftInput, EventSink, FileFilter,
    ImageBytes, ImportFileKind, ImportSessionId, ImportStatus, IndexProgress, KisaService, Label,
    LabelCatalog, LabelId, LabelUpdate, LearnStylesRequest, LoginItemSettings, MailThread,
    NewLabel, NewMessage, OpenFileDialog, PrepareAttachment, ReferenceId, Reply, SaveFileDialog,
    SaveOutcome, ScheduleRequest, ScheduledAttention, ScheduledEditAction, ScheduledEditResult,
    ScheduledEditSession, ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary,
    SearchRequest, SearchResults, SendResult, SenderSuggestion, SenderSuggestionRequest,
    SentMailCount, SignatureAssetId, SignaturePreview, SignatureVariant, StagedSignatureImage,
    StartupReply, StyleLessonId, Subscription, Template, TemplateId, TemplateInput, ThreadKey,
    ThreadLoadRequest, ThreadPage, ThreadPageRequest, ThreadReply, TrustedImageSender,
    UnreadCounts, UnreadLabels, UpdateStatus, UserFile, WindowId, WritingStyle, WritingStyleId,
    WritingStyleInput, fallback, validate_attachment_count, validate_scheduled_scope,
};

use crate::FakeKisaService;
use crate::method::Method;
use crate::preview::{FakePreview, save_attachment};
use crate::setup::open_setup;
use crate::world::FakeWorld;

/// A request with nothing worth naming in the log.
const NO_DETAILS: String = String::new();

impl FakeKisaService {
    /// Runs a call that answers what the world says.
    pub(crate) fn ask<T: Send + 'static>(
        &self,
        method: Method,
        request: String,
        done: Done<T>,
        work: impl FnOnce(&mut FakeWorld) -> Reply<T> + Send + 'static,
    ) {
        self.start(method, request, done, |world, done| {
            let reply = work(world);
            world.answer(done, reply);
        });
    }

    /// Runs a call whose work answers by itself, possibly later.
    pub(crate) fn start<T: Send + 'static>(
        &self,
        method: Method,
        request: String,
        done: Done<T>,
        work: impl FnOnce(&mut FakeWorld, Done<T>) + Send + 'static,
    ) {
        self.runtime.call(
            method,
            request,
            Box::new(move |world, failure| match failure {
                Some(error) => world.answer(done, Err(error)),
                None => work(world, done),
            }),
        );
    }

    /// Runs a call that cannot fail.
    fn tell<T: Send + 'static>(
        &self,
        method: Method,
        done: DoneBare<T>,
        work: impl FnOnce(&mut FakeWorld) -> T + Send + 'static,
    ) {
        self.runtime.call(
            method,
            NO_DETAILS,
            Box::new(move |world, _| {
                let reply = work(world);
                world.answer_bare(done, reply);
            }),
        );
    }

    fn act(&self, method: Method, key: ThreadKey, action: BulkOperation, done: Done<()>) {
        self.ask(method, format!("{key:?} {action:?}"), done, move |world| {
            world.act_on_thread(&key, &action)
        });
    }
}

impl KisaService for FakeKisaService {
    fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription {
        self.runtime.subscribe(sink)
    }

    fn window_closed(&self, window: WindowId) {
        self.runtime.change(|world| world.close_window(window));
    }

    // ------------------------------------------------------------ App

    fn start_app(&self, done: DoneBare<StartupReply>) {
        self.runtime.call(
            Method::StartApp,
            NO_DETAILS,
            Box::new(move |world, failure| {
                let reply = match (failure, world.app.startup_failure.clone()) {
                    (Some(error), _) => StartupReply::Failed {
                        message: fallback::START_APP.into(),
                        reason: Some(error.message().into()),
                        tag: None,
                    },
                    (None, Some(failure)) => failure,
                    (None, None) => StartupReply::Ready {
                        app_settings: world.app.settings.clone(),
                        legacy_database_notice: world.app.legacy_database_notice,
                    },
                };
                world.answer_bare(done, reply);
            }),
        );
    }

    fn app_info(&self) -> AppInfo {
        self.runtime.read(|world| world.app.info.clone())
    }

    fn launch_at_login_supported(&self) -> bool {
        self.runtime.read(|world| world.app.login_item_supported)
    }

    fn set_app_settings(&self, settings: AppSettings, done: Done<AppSettings>) {
        let request = format!("{settings:?}");
        self.ask(Method::SetAppSettings, request, done, move |world| {
            if settings.run_in_background != world.app.settings.run_in_background {
                let is_visible = settings.run_in_background;
                world.tell_shell(move |shell| shell.set_tray(is_visible));
            }

            world.app.settings.clone_from(&settings);
            Ok(settings)
        });
    }

    fn set_app_theme(&self, theme: AppTheme, done: Done<()>) {
        self.ask(
            Method::SetAppTheme,
            theme.as_str().to_owned(),
            done,
            move |world| {
                world.app.theme = theme;
                world.tell_shell(move |shell| shell.set_theme(theme));
                Ok(())
            },
        );
    }

    fn open_thread_window(&self, key: ThreadKey, done: Done<()>) {
        let request = format!("{key:?}");
        self.start(
            Method::OpenThreadWindow,
            request,
            done,
            move |world, done| {
                world.ask_shell(done, move |shell, done| shell.open_thread_window(key, done));
            },
        );
    }

    fn login_item_settings(&self, done: Done<LoginItemSettings>) {
        self.ask(Method::LoginItemSettings, NO_DETAILS, done, |world| {
            Ok(world.app.login_item)
        });
    }

    fn set_login_item_settings(&self, open_at_login: bool, done: Done<LoginItemSettings>) {
        let request = format!("open_at_login: {open_at_login}");
        self.ask(Method::SetLoginItemSettings, request, done, move |world| {
            world.app.login_item.open_at_login = open_at_login;
            Ok(world.app.login_item)
        });
    }

    // ------------------------------------------------------------ Accounts

    fn list_accounts(&self, done: Done<Vec<Account>>) {
        self.ask(Method::ListAccounts, NO_DETAILS, done, |world| {
            Ok(world.accounts.clone())
        });
    }

    fn open_account_setup(&self, done: Done<()>) {
        let runtime = Arc::clone(&self.runtime);
        self.start(Method::OpenAccountSetup, NO_DETAILS, done, |world, done| {
            open_setup(world, runtime, None, done);
        });
    }

    fn open_account_sign_in(&self, account_id: AccountId, done: Done<()>) {
        let runtime = Arc::clone(&self.runtime);
        let request = account_id.to_string();
        self.start(
            Method::OpenAccountSignIn,
            request,
            done,
            move |world, done| {
                open_setup(world, runtime, Some(&account_id), done);
            },
        );
    }

    fn disconnect_account(&self, account_id: AccountId, done: Done<Vec<Account>>) {
        let request = account_id.to_string();
        self.ask(Method::DisconnectAccount, request, done, move |world| {
            Ok(world.disconnect(&account_id))
        });
    }

    fn reorder_accounts(&self, account_ids: Vec<AccountId>, done: Done<()>) {
        let request = format!("{account_ids:?}");
        self.ask(Method::ReorderAccounts, request, done, move |world| {
            world.reorder_accounts(&account_ids)
        });
    }

    fn update_account_name(
        &self,
        account_id: AccountId,
        name: DisplayName,
        done: Done<Vec<Account>>,
    ) {
        let request = account_id.to_string();
        self.ask(Method::UpdateAccountName, request, done, move |world| {
            world.rename_account(&account_id, &name)
        });
    }

    // ------------------------------------------------------------ Reading mail

    fn list_cached_thread_page(&self, request: ThreadPageRequest, done: Done<ThreadPage>) {
        let named = format!("{request:?}");
        self.ask(Method::ListCachedThreadPage, named, done, move |world| {
            request
                .validate()
                .map_err(|_| fallback::LIST_CACHED_THREAD_PAGE)?;
            Ok(world.thread_page(&request))
        });
    }

    fn load_thread(&self, request: ThreadLoadRequest, done: Done<MailThread>) {
        let named = format!("{request:?}");
        self.ask(Method::LoadThread, named, done, move |world| {
            world.load_thread(&request)
        });
    }

    fn peek_thread(&self, key: ThreadKey, done: Done<Option<MailThread>>) {
        let named = format!("{key:?}");
        self.ask(Method::PeekThread, named, done, move |world| {
            world.peek_thread(&key)
        });
    }

    fn search_mail(&self, request: SearchRequest, done: Done<SearchResults>) {
        let named = format!("{request:?}");
        self.ask(Method::SearchMail, named, done, move |world| {
            request.validate().map_err(|_| fallback::SEARCH_MAIL)?;
            world.search(&request)
        });
    }

    fn list_senders(&self, request: SenderSuggestionRequest, done: Done<Vec<SenderSuggestion>>) {
        let named = format!("{request:?}");
        self.ask(Method::ListSenders, named, done, move |world| {
            Ok(world.suggest_senders(&request))
        });
    }

    fn unread_counts(&self, account_ids: Vec<AccountId>, done: Done<UnreadCounts>) {
        let request = format!("{account_ids:?}");
        self.ask(Method::UnreadCounts, request, done, move |world| {
            Ok(world.unread_counts(&account_ids))
        });
    }

    fn unread_labels(&self, account_ids: Vec<AccountId>, done: Done<UnreadLabels>) {
        let request = format!("{account_ids:?}");
        self.ask(Method::UnreadLabels, request, done, move |world| {
            Ok(world.unread_labels(&account_ids))
        });
    }

    fn list_labels(&self, account_id: AccountId, done: Done<LabelCatalog>) {
        let request = account_id.to_string();
        self.ask(Method::ListLabels, request, done, move |world| {
            world.list_labels(&account_id)
        });
    }

    fn sync_labels(&self, account_id: AccountId, done: Done<LabelCatalog>) {
        let request = account_id.to_string();
        self.ask(Method::SyncLabels, request, done, move |world| {
            world.list_labels(&account_id)
        });
    }

    fn sync_status(&self, done: DoneBare<Vec<AccountId>>) {
        self.tell(Method::SyncStatus, done, |world| world.syncing.clone());
    }

    fn index_progress(&self, done: DoneBare<Vec<IndexProgress>>) {
        self.tell(Method::IndexProgress, done, |world| world.progress.clone());
    }

    fn list_trusted_image_senders(&self, done: Done<Vec<TrustedImageSender>>) {
        self.ask(Method::ListTrustedImageSenders, NO_DETAILS, done, |world| {
            Ok(world.trusted.clone())
        });
    }

    // ------------------------------------------------------------ Changing mail

    fn set_thread_read_state(&self, key: ThreadKey, is_unread: bool, done: Done<()>) {
        let action = BulkOperation::SetReadState { is_unread };
        self.act(Method::SetThreadReadState, key, action, done);
    }

    fn set_thread_label(&self, key: ThreadKey, label_id: LabelId, applied: bool, done: Done<()>) {
        let action = BulkOperation::SetLabel { applied, label_id };
        self.act(Method::SetThreadLabel, key, action, done);
    }

    fn bulk_mutate_threads(&self, request: BulkRequest, done: Done<BulkResult>) {
        let named = format!("{request:?}");
        self.ask(Method::BulkMutateThreads, named, done, move |world| {
            request
                .validate()
                .map_err(|_| fallback::BULK_MUTATE_THREADS)?;
            Ok(world.bulk_mutate(&request))
        });
    }

    fn trash_thread(&self, key: ThreadKey, done: Done<()>) {
        self.act(Method::TrashThread, key, BulkOperation::Trash, done);
    }

    fn delete_thread_forever(&self, key: ThreadKey, done: Done<()>) {
        self.act(
            Method::DeleteThreadForever,
            key,
            BulkOperation::DeleteForever,
            done,
        );
    }

    fn mark_thread_not_spam(&self, key: ThreadKey, done: Done<()>) {
        self.act(
            Method::MarkThreadNotSpam,
            key,
            BulkOperation::MoveToInbox,
            done,
        );
    }

    fn report_thread_spam(&self, key: ThreadKey, done: Done<()>) {
        self.act(
            Method::ReportThreadSpam,
            key,
            BulkOperation::MoveToSpam,
            done,
        );
    }

    fn create_label(&self, label: NewLabel, done: Done<Label>) {
        let request = label.account_id.to_string();
        self.ask(Method::CreateLabel, request, done, move |world| {
            label.validate().map_err(|_| fallback::CREATE_LABEL)?;
            world.create_label(&label)
        });
    }

    fn update_label(&self, update: LabelUpdate, done: Done<Label>) {
        let request = format!("{} {}", update.account_id, update.label_id);
        self.ask(Method::UpdateLabel, request, done, move |world| {
            update.validate().map_err(|_| fallback::UPDATE_LABEL)?;
            world.update_label(&update)
        });
    }

    fn delete_label(&self, account_id: AccountId, label_id: LabelId, done: Done<()>) {
        let request = format!("{account_id} {label_id}");
        self.ask(Method::DeleteLabel, request, done, move |world| {
            world.delete_label(&account_id, &label_id)
        });
    }

    fn trust_image_sender(&self, sender: TrustedImageSender, done: Done<Vec<TrustedImageSender>>) {
        let request = sender.account_id.to_string();
        self.ask(Method::TrustImageSender, request, done, move |world| {
            world.trust_sender(&sender)
        });
    }

    fn copy_one_time_code(&self, key: ThreadKey, done: Done<()>) {
        let request = format!("{key:?}");
        self.start(
            Method::CopyOneTimeCode,
            request,
            done,
            move |world, done| match world.one_time_code(&key) {
                Ok(code) => world.ask_shell(done, |shell, done| shell.copy_text(code, done)),
                Err(error) => world.answer(done, Err(error)),
            },
        );
    }

    fn reindex_mail(&self, account_id: AccountId, done: Done<()>) {
        let request = account_id.to_string();
        self.ask(Method::ReindexMail, request, done, move |world| {
            world.reindex(&account_id)
        });
    }

    // ------------------------------------------------------------ Attachments

    fn authorize_outgoing_attachments(
        &self,
        owner: WindowId,
        files: Vec<UserFile>,
        done: Done<Vec<DraftAttachment>>,
    ) {
        let request = format!("{owner:?} {} files", files.len());
        self.ask(
            Method::AuthorizeOutgoingAttachments,
            request,
            done,
            move |world| {
                validate_attachment_count(files.len())
                    .map_err(|_| fallback::AUTHORIZE_OUTGOING_ATTACHMENTS)?;
                world.authorize_attachments(owner, &files)
            },
        );
    }

    fn prepare_outgoing_attachments(
        &self,
        owner: WindowId,
        attachments: Vec<PrepareAttachment>,
        done: Done<Vec<AttachmentCapability>>,
    ) {
        let request = format!("{owner:?} {} files", attachments.len());
        self.ask(
            Method::PrepareOutgoingAttachments,
            request,
            done,
            move |world| {
                validate_attachment_count(attachments.len())
                    .map_err(|_| fallback::PREPARE_OUTGOING_ATTACHMENTS)?;
                world.prepare_attachments(owner, &attachments)
            },
        );
    }

    fn load_outgoing_inline_image_preview(
        &self,
        owner: WindowId,
        reference_id: ReferenceId,
        done: Done<ImageBytes>,
    ) {
        let request = format!("{owner:?} {reference_id}");
        self.ask(
            Method::LoadOutgoingInlineImagePreview,
            request,
            done,
            move |world| world.inline_image(owner, &reference_id),
        );
    }

    fn open_attachment_preview(&self, request: AttachmentRequest, done: Done<()>) {
        let named = format!("{request:?}");
        let service = self.clone();
        self.start(
            Method::OpenAttachmentPreview,
            named,
            done,
            move |world, done| {
                let preview = world.attachment_preview(&request);

                match preview {
                    Ok(preview) => {
                        let service = Arc::new(FakePreview::new(service, request));
                        world.ask_shell(done, move |shell, done| {
                            shell.open_attachment_preview(preview.filename, service, done);
                        });
                    }
                    Err(error) => world.answer(done, Err(error)),
                }
            },
        );
    }

    fn save_attachment(
        &self,
        owner: WindowId,
        request: AttachmentRequest,
        done: Done<SaveOutcome>,
    ) {
        let named = format!("{owner:?} {request:?}");
        self.start(Method::SaveAttachment, named, done, move |world, done| {
            save_attachment(world, owner, &request, done);
        });
    }

    // ------------------------------------------------------------ Drafts and sending

    fn list_stashed_drafts(
        &self,
        owner: WindowId,
        account_ids: Vec<AccountId>,
        done: Done<Vec<Draft>>,
    ) {
        let request = format!("{owner:?} {account_ids:?}");
        self.ask(Method::ListStashedDrafts, request, done, move |world| {
            world.stashed_drafts(owner, &account_ids)
        });
    }

    fn load_thread_draft(&self, owner: WindowId, key: ThreadKey, done: Done<Option<Draft>>) {
        let request = format!("{owner:?} {key:?}");
        self.ask(Method::LoadThreadDraft, request, done, move |world| {
            world.thread_draft(owner, &key)
        });
    }

    fn save_draft(&self, owner: WindowId, input: DraftInput, done: Done<Draft>) {
        let request = format!("{owner:?} {input:?}");
        self.ask(Method::SaveDraft, request, done, move |world| {
            input.validate().map_err(|_| fallback::SAVE_DRAFT)?;
            world.save_draft(owner, input)
        });
    }

    fn discard_draft(&self, request: DraftDiscard, done: Done<()>) {
        let named = format!("{request:?}");
        self.ask(Method::DiscardDraft, named, done, move |world| {
            world.discard_draft(&request)
        });
    }

    fn send_message(&self, owner: WindowId, message: NewMessage, done: Done<SendResult>) {
        let request = format!("{owner:?} {message:?}");
        // A failure waits until the message leaves, as a mail server's would.
        self.runtime.call(
            Method::SendMessage,
            request,
            Box::new(move |world, failure| {
                if message.validate().is_ok() {
                    world.send_message(owner, message, failure, done);
                } else {
                    world.answer(done, Err(fallback::SEND_MESSAGE.into()));
                }
            }),
        );
    }

    fn send_thread_message(&self, owner: WindowId, reply: ThreadReply, done: Done<SendResult>) {
        let request = format!("{owner:?} {reply:?}");
        // A failure waits until the message leaves, as a mail server's would.
        self.runtime.call(
            Method::SendThreadMessage,
            request,
            Box::new(move |world, failure| {
                if reply.validate().is_ok() {
                    world.send_reply(owner, reply, failure, done);
                } else {
                    world.answer(done, Err(fallback::SEND_THREAD_MESSAGE.into()));
                }
            }),
        );
    }

    fn cancel_send(
        &self,
        owner: WindowId,
        account_id: AccountId,
        draft_id: DraftId,
        done: Done<CancelOutcome>,
    ) {
        let request = format!("{owner:?} {account_id} {draft_id}");
        self.ask(Method::CancelSend, request, done, move |world| {
            world.cancel_send(owner, &account_id, &draft_id)
        });
    }

    // ------------------------------------------------------------ Scheduled mail

    fn list_scheduled_mail_page(&self, request: ScheduledPageRequest, done: Done<ScheduledPage>) {
        let named = format!("{request:?}");
        self.ask(Method::ListScheduledMailPage, named, done, move |world| {
            request
                .validate()
                .map_err(|_| fallback::LIST_SCHEDULED_MAIL_PAGE)?;
            world.scheduled_page(&request)
        });
    }

    fn scheduled_mail_attention_count(
        &self,
        account_ids: Vec<AccountId>,
        done: Done<ScheduledAttention>,
    ) {
        let request = format!("{account_ids:?}");
        self.ask(
            Method::ScheduledMailAttentionCount,
            request,
            done,
            move |world| {
                validate_scheduled_scope(&account_ids)
                    .map_err(|_| fallback::SCHEDULED_MAIL_ATTENTION_COUNT)?;
                Ok(world.scheduled_attention(&account_ids))
            },
        );
    }

    fn schedule_mail(
        &self,
        owner: WindowId,
        request: ScheduleRequest,
        done: Done<ScheduledSummary>,
    ) {
        let named = format!("{owner:?} {:?}", request.draft);
        self.ask(Method::ScheduleMail, named, done, move |world| {
            request.validate().map_err(|_| fallback::SCHEDULE_MAIL)?;
            world.schedule(owner, request)
        });
    }

    fn begin_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        done: Done<ScheduledEditSession>,
    ) {
        let request = format!("{owner:?} {key:?}");
        self.ask(
            Method::BeginScheduledMailEdit,
            request,
            done,
            move |world| world.begin_scheduled_edit(owner, &key),
        );
    }

    fn finish_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        action: ScheduledEditAction,
        done: Done<ScheduledEditResult>,
    ) {
        let request = format!("{owner:?} {key:?}");
        self.ask(
            Method::FinishScheduledMailEdit,
            request,
            done,
            move |world| world.finish_scheduled_edit(owner, &key, action),
        );
    }

    fn cancel_scheduled_mail_to_stash(&self, key: ScheduledKey, done: Done<()>) {
        let request = format!("{key:?}");
        self.ask(
            Method::CancelScheduledMailToStash,
            request,
            done,
            move |world| world.cancel_scheduled_to_stash(&key),
        );
    }

    fn discard_scheduled_mail(&self, key: ScheduledKey, done: Done<()>) {
        let request = format!("{key:?}");
        self.ask(Method::DiscardScheduledMail, request, done, move |world| {
            world.discard_scheduled(&key)
        });
    }

    fn send_scheduled_mail_now(
        &self,
        key: ScheduledKey,
        allow_possible_duplicate: bool,
        done: Done<()>,
    ) {
        let request = format!("{key:?} allow_possible_duplicate: {allow_possible_duplicate}");
        self.ask(Method::SendScheduledMailNow, request, done, move |world| {
            world.send_scheduled_now(&key, allow_possible_duplicate)
        });
    }

    fn set_scheduled_outcome_readiness(&self, owner: WindowId, ready: bool, done: Done<()>) {
        let request = format!("{owner:?} ready: {ready}");
        self.ask(
            Method::SetScheduledOutcomeReadiness,
            request,
            done,
            move |world| world.set_outcome_readiness(owner, ready),
        );
    }

    // ------------------------------------------------------------ Account settings, signatures

    fn list_account_settings(&self, done: Done<Vec<AccountSettings>>) {
        self.ask(Method::ListAccountSettings, NO_DETAILS, done, |world| {
            Ok(world.account_settings())
        });
    }

    fn update_account_settings(
        &self,
        owner: WindowId,
        update: AccountSettingsUpdate,
        done: Done<Vec<AccountSettings>>,
    ) {
        let request = format!("{owner:?} {}", update.account_id());
        self.ask(Method::UpdateAccountSettings, request, done, move |world| {
            update
                .validate()
                .map_err(|_| fallback::UPDATE_ACCOUNT_SETTINGS)?;
            world.update_account_settings(owner, update)
        });
    }

    fn stage_signature_image(
        &self,
        owner: WindowId,
        file: UserFile,
        done: Done<StagedSignatureImage>,
    ) {
        let request = format!("{owner:?}");
        self.ask(Method::StageSignatureImage, request, done, move |world| {
            world.stage_signature_image(owner, &file)
        });
    }

    fn load_signature_image_preview(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
        variant: SignatureVariant,
        done: Done<SignaturePreview>,
    ) {
        let request = format!("{account_id} {asset_id} {variant:?}");
        self.ask(
            Method::LoadSignatureImagePreview,
            request,
            done,
            move |world| world.signature_image_preview(&account_id, &asset_id, variant),
        );
    }

    // ------------------------------------------------------------ Database key and import

    /// Asks where to save, but writes nothing: the fake has no key.
    fn export_database_recovery_key(&self, done: Done<SaveOutcome>) {
        self.start(
            Method::ExportDatabaseRecoveryKey,
            NO_DETAILS,
            done,
            |world, done| {
                world.afterwards(Box::new(|shell| match shell {
                    None => done(Ok(SaveOutcome::Cancelled)),
                    Some(shell) => shell.choose_save_path(
                        SaveFileDialog {
                            title: "Export database recovery key".into(),
                            default_name: "Kisa Database Recovery Key.kisa-key".into(),
                            filters: vec![recovery_key_filter()],
                            parent: None,
                        },
                        Box::new(|chosen| {
                            done(chosen.map(|path| match path {
                                Some(_) => SaveOutcome::Saved,
                                None => SaveOutcome::Cancelled,
                            }));
                        }),
                    ),
                }));
            },
        );
    }

    fn begin_database_import(&self, done: Done<ImportSessionId>) {
        self.ask(
            Method::BeginDatabaseImport,
            NO_DETAILS,
            done,
            FakeWorld::begin_import,
        );
    }

    fn cancel_database_import(&self, session: ImportSessionId, done: Done<()>) {
        let request = session.to_string();
        self.ask(Method::CancelDatabaseImport, request, done, move |world| {
            world.cancel_import(&session);
            Ok(())
        });
    }

    fn select_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        done: Done<Option<String>>,
    ) {
        let request = format!("{session} {kind:?}");
        let runtime = Arc::clone(&self.runtime);
        let work = move |world: &mut FakeWorld, done: Done<Option<String>>| {
            if !world.has_import(&session) {
                return world.answer(done, Err(fallback::IMPORT_DATABASE.into()));
            }

            world.afterwards(Box::new(move |shell| match shell {
                None => done(Ok(None)),
                Some(shell) => shell.choose_file(
                    import_dialog(kind),
                    Box::new(move |chosen| {
                        done(match chosen {
                            Ok(Some(file)) => runtime
                                .change(|world| world.take_import_file(&session, kind, &file)),
                            Ok(None) => Ok(None),
                            Err(error) => Err(error),
                        });
                    }),
                ),
            }));
        };
        self.start(Method::SelectDatabaseImportFile, request, done, work);
    }

    fn drop_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        file: UserFile,
        done: Done<Option<String>>,
    ) {
        let request = format!("{session} {kind:?}");
        self.ask(
            Method::DropDatabaseImportFile,
            request,
            done,
            move |world| world.take_import_file(&session, kind, &file),
        );
    }

    fn import_database(&self, session: ImportSessionId, done: Done<()>) {
        let request = session.to_string();
        self.ask(Method::ImportDatabase, request, done, move |world| {
            world.run_import(&session)
        });
    }

    fn database_import_status(&self, done: Done<ImportStatus>) {
        self.ask(Method::DatabaseImportStatus, NO_DETAILS, done, |world| {
            Ok(world.import_status())
        });
    }

    fn discard_database_import(&self, done: Done<()>) {
        self.ask(Method::DiscardDatabaseImport, NO_DETAILS, done, |world| {
            world.discard_import();
            Ok(())
        });
    }

    fn restart_for_database_import(&self, done: Done<()>) {
        self.ask(
            Method::RestartForDatabaseImport,
            NO_DETAILS,
            done,
            |world| {
                world.tell_shell(|shell| shell.relaunch());
                Ok(())
            },
        );
    }

    // ------------------------------------------------------------ Templates

    fn list_templates(&self, done: Done<Vec<Template>>) {
        self.ask(Method::ListTemplates, NO_DETAILS, done, |world| {
            Ok(world.templates.clone())
        });
    }

    fn save_template(&self, input: TemplateInput, done: Done<Template>) {
        let request = format!("{input:?}");
        self.ask(Method::SaveTemplate, request, done, move |world| {
            input.validate().map_err(|_| fallback::SAVE_TEMPLATE)?;
            world.save_template(input)
        });
    }

    fn delete_template(&self, template_id: TemplateId, done: Done<()>) {
        let request = template_id.to_string();
        self.ask(Method::DeleteTemplate, request, done, move |world| {
            world.delete_template(&template_id)
        });
    }

    // ------------------------------------------------------------ AI

    fn list_ai_providers(&self, done: Done<Vec<AiProviderStatus>>) {
        self.ask(Method::ListAiProviders, NO_DETAILS, done, |world| {
            Ok(world.ai_providers.clone())
        });
    }

    fn ai_settings(&self, done: Done<AiSettings>) {
        self.ask(Method::AiSettings, NO_DETAILS, done, |world| {
            Ok(world.ai_settings.clone())
        });
    }

    fn update_ai_settings(&self, settings: AiSettings, done: Done<AiSettings>) {
        let request = format!("{settings:?}");
        self.ask(Method::UpdateAiSettings, request, done, move |world| {
            settings
                .validate()
                .map_err(|_| fallback::UPDATE_AI_SETTINGS)?;
            world.ai_settings.clone_from(&settings);
            Ok(settings)
        });
    }

    fn generate_email_reply(&self, request: AiReplyRequest, done: Done<AiWrittenReply>) {
        let named = format!("{request:?}");
        self.ask(Method::GenerateEmailReply, named, done, move |world| {
            request
                .validate()
                .map_err(|_| fallback::GENERATE_EMAIL_REPLY)?;
            world.generate_reply(&request)
        });
    }

    fn generate_email(&self, request: AiEmailRequest, done: Done<AiWrittenDraft>) {
        let named = format!("{request:?}");
        self.ask(Method::GenerateEmail, named, done, move |world| {
            request.validate().map_err(|_| fallback::GENERATE_EMAIL)?;
            world.generate_email(&request)
        });
    }

    fn cleanup_email_draft(&self, request: AiCleanupRequest, done: Done<AiWrittenDraft>) {
        let named = format!("{request:?}");
        self.ask(Method::CleanupEmailDraft, named, done, move |world| {
            request
                .validate()
                .map_err(|_| fallback::CLEANUP_EMAIL_DRAFT)?;
            world.cleanup_draft(&request)
        });
    }

    fn ask_mailbox(&self, question: AiQuestion, done: Done<AiAnswer>) {
        let named = format!("{question:?}");
        self.ask(Method::AskMailbox, named, done, move |world| {
            question.validate().map_err(|_| fallback::ASK_MAILBOX)?;
            world.ask_mailbox(&question)
        });
    }

    /// The sample answers at once, so there is nothing to stop.
    fn stop_question(&self, id: AiQuestionId, done: Done<()>) {
        self.ask(Method::StopQuestion, format!("{id:?}"), done, |_| Ok(()));
    }

    fn list_writing_styles(&self, done: Done<Vec<WritingStyle>>) {
        self.ask(Method::ListWritingStyles, NO_DETAILS, done, |world| {
            Ok(world.writing_styles.clone())
        });
    }

    fn save_writing_style(&self, input: WritingStyleInput, done: Done<WritingStyle>) {
        let named = format!("{input:?}");
        self.ask(Method::SaveWritingStyle, named, done, move |world| {
            input.validate().map_err(|_| fallback::SAVE_WRITING_STYLE)?;
            world.save_writing_style(input)
        });
    }

    fn delete_writing_style(&self, style_id: WritingStyleId, done: Done<()>) {
        let named = style_id.to_string();
        self.ask(Method::DeleteWritingStyle, named, done, move |world| {
            world.delete_writing_style(&style_id);
            Ok(())
        });
    }

    fn count_sent_mail(&self, done: Done<Vec<SentMailCount>>) {
        self.ask(Method::CountSentMail, NO_DETAILS, done, |world| {
            Ok(world.count_sent_mail())
        });
    }

    fn learn_writing_styles(&self, request: LearnStylesRequest, done: Done<Vec<WritingStyle>>) {
        let named = format!("{request:?}");
        self.ask(Method::LearnWritingStyles, named, done, move |world| {
            request.validate().map_err(|_| fallback::LEARN_STYLES)?;
            world.learn_writing_styles(&request)
        });
    }

    /// The sample answers at once, so there is nothing to stop.
    fn stop_learning_styles(&self, id: StyleLessonId, done: Done<()>) {
        let named = format!("{id:?}");
        self.ask(Method::StopLearningStyles, named, done, |_| Ok(()));
    }

    fn categorize_thread(&self, key: ThreadKey, done: Done<Vec<LabelId>>) {
        let request = format!("{key:?}");
        self.ask(Method::CategorizeThread, request, done, move |world| {
            world.categorize(&key)
        });
    }

    // ------------------------------------------------------------ Updates

    fn update_status(&self, done: DoneBare<UpdateStatus>) {
        self.tell(Method::UpdateStatus, done, |world| {
            world.updates.status.clone()
        });
    }

    fn check_for_updates(&self, done: Done<UpdateStatus>) {
        self.ask(Method::CheckForUpdates, NO_DETAILS, done, |world| {
            Ok(world.check_for_updates())
        });
    }

    fn download_update(&self, done: Done<UpdateStatus>) {
        self.runtime.call(
            Method::DownloadUpdate,
            NO_DETAILS,
            Box::new(move |world, failure| match failure {
                Some(error) => world.answer(done, Err(error)),
                None => world.download_update(done),
            }),
        );
    }

    /// Restarts through the shell when an update is ready; the version stays the same.
    fn install_update(&self, done: Done<()>) {
        self.ask(Method::InstallUpdate, NO_DETAILS, done, |world| {
            if matches!(world.updates.status, UpdateStatus::Ready { .. }) {
                world.tell_shell(|shell| shell.relaunch());
            }

            Ok(())
        });
    }
}

fn recovery_key_filter() -> FileFilter {
    FileFilter {
        name: "Kisa recovery key".into(),
        extensions: vec!["kisa-key".into()],
    }
}

fn import_dialog(kind: ImportFileKind) -> OpenFileDialog {
    let (title, filter) = match kind {
        ImportFileKind::Database => (
            "Choose Kisa database",
            FileFilter {
                name: "SQLite database".into(),
                extensions: vec!["sqlite".into(), "sqlite3".into(), "db".into()],
            },
        ),
        ImportFileKind::RecoveryKey => ("Choose database recovery key", recovery_key_filter()),
    };

    OpenFileDialog {
        title: title.into(),
        filters: vec![filter],
        parent: None,
    }
}

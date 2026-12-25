//! Hands every event of the engine to the module whose data it changes.
//!
//! Events arrive on any thread, in order, and become jobs of the UI thread like every answer. Modules
//! do not subscribe by themselves: what an event touches is read here, in one place.

use crate::backend::Post;
use crate::data::{
    account_settings, accounts, index, labels, scheduled as attention, templates as template_data,
    trusted_senders, unread, updates, writing_styles,
};
use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{compose, mailbox, nav, reader, reply, scheduled, search, settings, templates};
use kisa_contracts::{
    KisaEvent, KisaService, Mailbox, MailboxPlace, OutcomeIntent, OutcomeKind, ScheduledKey,
    Subscription,
};
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;
use std::sync::Arc;

pub(crate) fn subscribe(service: &dyn KisaService, post: Post) -> Subscription {
    service.subscribe(Arc::new(move |event| {
        post.job(Box::new(move |ui, tx| {
            handle(ui, event, tx);
            true
        }));
    }))
}

/// `tx` is the main window's. What is for another window goes through [`Ui::in_window`].
fn handle(ui: &mut Ui, event: KisaEvent, tx: &mut Tx) {
    match event {
        KisaEvent::AppClosing => ui.main_mut().gate.is_closing = true,
        KisaEvent::AccountsChanged(reply) => accounts::changed(ui, reply, tx),
        KisaEvent::AccountSettingsChanged(reply) => account_settings::changed(ui, reply),
        KisaEvent::AiQuestionProgress { id, step } => search::progressed(ui, id, step, tx),
        KisaEvent::TemplateChanged(change) => {
            template_data::changed(ui, change.clone());
            templates::template_changed(ui, &change, tx);
        }
        KisaEvent::DatabaseImportProgress(progress) => {
            settings::import_progressed(ui, progress, tx);
        }
        KisaEvent::DraftChanged { to, change } => {
            if ui.window(to).is_none() {
                return;
            }
            ui.in_window(to, tx, move |ui, tx| {
                if to == MAIN {
                    compose::draft_changed(ui, &change, tx);
                }
                reply::draft_changed(ui, to, &change, tx);
            });
        }
        KisaEvent::IndexProgressChanged(progress) => index::progress_changed(ui, progress, tx),
        KisaEvent::SyncStatusChanged { account_ids } => index::sync_changed(ui, account_ids, tx),
        KisaEvent::LabelCatalogChanged { account_id } => labels::changed(ui, account_id),
        KisaEvent::MailChangeFailed {
            account_id: _,
            operation,
            threads,
        } => ui.show_error(
            MAIN,
            mailbox::plans::failure_of(&operation, threads > 1),
            tx,
        ),
        KisaEvent::MailChangesWaiting {
            account_id,
            changes,
        } => {
            ui.data.pending.set_waiting(&account_id, changes);
            tx.animated();
            mailbox::refresh(ui, tx);
        }
        KisaEvent::ThreadListUpdated { changes } => {
            // The first sync sends these by the hundred, and most are of mail that is not on screen.
            unread::threads_changed(ui, &changes);
            reader::ahead::threads_changed(ui, &changes);
            let mut is_seen = mailbox::threads_changed(ui, &changes, tx);
            is_seen |= search::threads_changed(ui, &changes, tx);
            for win in ui.reading() {
                if !reader::is_changed(ui, win, &changes) {
                    continue;
                }
                is_seen = true;
                let changes = changes.clone();
                ui.in_window(win, tx, move |ui, tx| {
                    reader::threads_changed(ui, win, &changes, tx);
                });
            }
            if !is_seen {
                tx.live_only();
            }
        }
        KisaEvent::ScheduledMailChanged { key, kind } => {
            attention::reload(ui);
            scheduled::mail_changed(ui, &key, kind, tx);
        }
        KisaEvent::ScheduledOutcome { key, intent, kind } => {
            show_outcome(ui, key, intent, kind, tx);
        }
        KisaEvent::TrustedImageSendersChanged(reply) => trusted_senders::changed(ui, reply),
        KisaEvent::UpdateStatus(status) => updates::changed(ui, status),
        KisaEvent::WritingStylesChanged(styles) => writing_styles::changed(ui, styles, tx),
    }
}

/// How a scheduled email ended: said in passing, or opened from its notification.
fn show_outcome(
    ui: &mut Ui,
    key: ScheduledKey,
    intent: OutcomeIntent,
    kind: OutcomeKind,
    tx: &mut Tx,
) {
    match (intent, kind) {
        (OutcomeIntent::Feedback, OutcomeKind::Sent) => {
            let toast = Toast::new(ToastKind::Success, "Scheduled email sent");
            ui.toast(MAIN, toast, tx);
        }
        (OutcomeIntent::Feedback, OutcomeKind::Attention) => {
            ui.show_error(MAIN, "Scheduled email needs attention", tx);
        }
        (OutcomeIntent::Open, OutcomeKind::Sent) => nav::open(
            ui,
            nav::Target {
                account_id: Some(key.account_id),
                place: MailboxPlace::System(Mailbox::Sent),
            },
            tx,
        ),
        (OutcomeIntent::Open, OutcomeKind::Attention) => {
            nav::select_account(ui, Some(key.account_id.clone()), tx);
            scheduled::request_open(ui, key);
            nav::show_page(ui, nav::Page::Scheduled, tx);
        }
    }
}

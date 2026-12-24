//! The lists, one conversation, unread counts, one-time codes and trusted image senders.

use std::cmp::Reverse;

use kisa_contracts::{
    AccountCount, AccountId, KisaEvent, LabelCount, MailThread, Mailbox, MessageId, Reply,
    ThreadCursor, ThreadId, ThreadKey, ThreadLoadRequest, ThreadPage, ThreadPageRequest,
    ThreadSummary, TrustedImageSender, UnreadCounts, UnreadLabels, Zeroizing,
};
use kisa_mail::ids::{SystemLabel, user_label_path};
use kisa_shared::places::{is_discarded, is_listed_in};
use kisa_text::whitespace::trim;

use super::FakeWorld;
use super::mail::{Conversation, Copy, Letter, Message, Person};

const PAGE_SIZE: usize = 50;
const NOT_CACHED: &str = "This conversation is no longer available";

/// The order of every list: newest first, then by account and thread, so that two accounts with
/// the same thread id keep their places.
type ListOrder = (Reverse<i64>, String, String);

fn list_order(summary: &ThreadSummary) -> ListOrder {
    (
        Reverse(summary.latest_at),
        summary.account_id.as_str().to_owned(),
        summary.thread_id.as_str().to_owned(),
    )
}

impl FakeWorld {
    pub fn thread_page(&self, request: &ThreadPageRequest) -> ThreadPage {
        let mailbox = request.mailbox.clone().unwrap_or(Mailbox::Inbox.into());
        let after: Option<ListOrder> = request.cursor.as_ref().map(|cursor| {
            (
                Reverse(cursor.latest_at),
                cursor.account_id.as_str().to_owned(),
                cursor.thread_id.as_str().to_owned(),
            )
        });
        let mut threads: Vec<_> = self
            .conversations(&request.account_ids)
            .iter()
            .filter(|conversation| !request.unread_only || conversation.is_unread())
            .filter(|conversation| is_listed_in(&conversation.places(), &mailbox))
            .map(Conversation::summary)
            .filter(|summary| {
                after
                    .as_ref()
                    .is_none_or(|after| list_order(summary) > *after)
            })
            .collect();
        threads.sort_by_key(list_order);
        let has_more = threads.len() > PAGE_SIZE;
        threads.truncate(PAGE_SIZE);

        ThreadPage {
            next_cursor: threads
                .last()
                .filter(|_| has_more)
                .map(|last| ThreadCursor {
                    account_id: last.account_id.clone(),
                    latest_at: last.latest_at,
                    thread_id: last.thread_id.clone(),
                }),
            threads,
        }
    }

    /// The conversation as it was before opening read it. A cached load leaves it unread and says
    /// that the server is still owed that.
    pub fn load_thread(&mut self, request: &ThreadLoadRequest) -> Reply<MailThread> {
        let key = &request.key;
        self.require_account(&key.account_id)?;
        let conversation = self.conversation(key).ok_or(NOT_CACHED)?;
        let is_unread = conversation.is_unread();
        let thread = conversation.thread(request.cached_only && is_unread);

        if is_unread && !request.cached_only {
            self.mark_read(key);
        }

        Ok(thread)
    }

    /// The conversation for somebody who has not opened it.
    pub fn peek_thread(&self, key: &ThreadKey) -> Reply<Option<MailThread>> {
        self.require_account(&key.account_id)?;

        Ok(self
            .conversation(key)
            .map(|found| found.thread(found.is_unread())))
    }

    pub fn unread_counts(&self, accounts: &[AccountId]) -> UnreadCounts {
        let mut counts = UnreadCounts::default();

        for conversation in self.conversations(accounts) {
            if conversation.is_unread() && !conversation.is_in_trash {
                counts.spam += u32::from(conversation.is_in_spam);
                counts.inbox += u32::from(conversation.is_in_inbox && !conversation.is_in_spam);
            }
        }

        counts
    }

    /// The number on the app's icon: unread conversations in every inbox.
    pub fn unread_badge(&self) -> u32 {
        let accounts: Vec<_> = self
            .accounts
            .iter()
            .map(|account| account.account_id.clone())
            .collect();

        self.unread_counts(&accounts).inbox
    }

    /// How many unread conversations each user label has, and each account has under any of them.
    pub fn unread_labels(&self, accounts: &[AccountId]) -> UnreadLabels {
        let mut accounts = accounts.to_vec();
        accounts.sort();
        accounts.dedup();
        let mut unread = UnreadLabels::default();

        for account_id in accounts {
            let mut labels: Vec<LabelCount> = Vec::new();
            let mut count = 0;

            for conversation in self.conversations(std::slice::from_ref(&account_id)) {
                if !conversation.is_unread() || is_discarded(&conversation.places()) {
                    continue;
                }

                let paths: Vec<_> = conversation
                    .labels()
                    .iter()
                    .filter_map(|label| user_label_path(label.as_str()))
                    .collect();
                count += u32::from(!paths.is_empty());

                for path in paths {
                    match labels.iter_mut().find(|label| label.label == path) {
                        Some(label) => label.count += 1,
                        None => labels.push(LabelCount {
                            account_id: account_id.clone(),
                            count: 1,
                            label: path.to_owned(),
                        }),
                    }
                }
            }

            labels.sort_by(|left, right| left.label.cmp(&right.label));
            unread.labels.extend(labels);

            if count > 0 {
                unread.accounts.push(AccountCount { account_id, count });
            }
        }

        unread
    }

    /// The newest code of a conversation. It goes to the clipboard and nowhere else.
    pub fn one_time_code(&self, key: &ThreadKey) -> Reply<Zeroizing<String>> {
        self.conversation(key)
            .and_then(|conversation| conversation.code().cloned())
            .map(|code| Zeroizing::new(code.expose().to_owned()))
            .ok_or_else(|| "One-time code is unavailable".into())
    }

    // ------------------------------------------------------------ Trusted image senders

    pub fn trust_sender(&mut self, sender: &TrustedImageSender) -> Reply<Vec<TrustedImageSender>> {
        let trusted = TrustedImageSender {
            account_id: to_key(sender.account_id.as_str())
                .try_into()
                .map_err(|_| kisa_contracts::fallback::TRUST_IMAGE_SENDER)?,
            sender_email: to_key(&sender.sender_email),
        };
        self.require_account(&trusted.account_id)
            .map_err(|_| kisa_contracts::fallback::TRUST_IMAGE_SENDER)?;

        if !self.trusted.contains(&trusted) {
            self.trusted.push(trusted);
        }

        self.emit(KisaEvent::TrustedImageSendersChanged(Ok(self
            .trusted
            .clone())));

        Ok(self.trusted.clone())
    }

    // ------------------------------------------------------------ New mail

    /// Delivers mail nobody asked for, in a conversation of its own.
    pub fn receive_new(&mut self, account_id: &AccountId, from: &str, subject: &str, html: &str) {
        let id = self.next_id("received");
        let letter = Letter {
            attachments: Vec::new(),
            bcc: Vec::new(),
            cc: Vec::new(),
            copies: vec![Copy::new(vec![
                SystemLabel::Inbox.into(),
                SystemLabel::Unread.into(),
            ])],
            from: Person {
                address: from.into(),
                name: None,
            },
            html: html.into(),
            id: MessageId::new(id.as_str()).expect("a counted id"),
            otp_token: None,
            sent_at: self.now(),
            subject: subject.into(),
            to: vec![account_id.to_string()],
        };
        let key = ThreadKey {
            account_id: account_id.clone(),
            thread_id: ThreadId::new(format!("{id}-thread")).expect("a counted id"),
        };
        self.receive(Message::new(key, letter));
    }

    /// Puts a message in its conversation, as a sync does, and announces it.
    pub fn receive(&mut self, message: Message) {
        let account_id = message.account_id.clone();
        self.change_mail(&account_id, &[], |world| world.messages.push(message));
    }
}

fn to_key(text: &str) -> String {
    trim(text).to_lowercase()
}

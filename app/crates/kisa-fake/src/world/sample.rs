//! What the scenarios put in a world beside the demo mail.

use kisa_contracts::{
    Account, AccountId, AccountProvider, AiProvider, AppTheme, DraftId, DraftInput, DraftKind,
    HtmlAndText, LabelId, MessageId, Template, TemplateId, TemplateInput, ThreadId, ThreadKey,
    TrustedImageSender, UpdateStatus,
};
use kisa_mail::ids::SystemLabel;

use super::FakeWorld;
use super::labels::UserLabel;
use super::mail::{Copy, Letter, Message, Person};

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;
/// Several pages of conversations.
const LONG_INBOX: i64 = 500;

fn account_id(address: &str) -> AccountId {
    AccountId::new(address).expect("a sample address")
}

fn body(paragraphs: &[&str]) -> HtmlAndText {
    HtmlAndText {
        html: paragraphs
            .iter()
            .map(|paragraph| format!("<p>{paragraph}</p>"))
            .collect(),
        text: paragraphs.join("\n\n"),
    }
}

fn new_draft(account: &str, id: &str, to: &str, subject: &str, text: &str) -> DraftInput {
    DraftInput {
        account_id: Some(account_id(account)),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: body(&[text]),
        cc: Vec::new(),
        id: DraftId::new(id).expect("a sample id"),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: subject.into(),
        thread_id: None,
        to: vec![to.into()],
    }
}

impl FakeWorld {
    pub fn fill_reference(&mut self) {
        self.add_demo_accounts(usize::MAX);
        self.app.theme = AppTheme::Dark;
        self.updates.status = UpdateStatus::Unsupported;
    }

    pub fn fill_everything(&mut self) {
        self.add_demo_accounts(3);
        self.ai_settings.active_provider = Some(AiProvider::Claude);
        self.updates.offer = Some("99.0.0".into());
        self.trusted.push(TrustedImageSender {
            account_id: account_id("maya@fernhill.example"),
            sender_email: "jonas@harborcoffee.example".into(),
        });
        self.add_templates();

        let now = self.now();
        self.add_scheduled(
            new_draft(
                "maya@fernhill.example",
                "scheduled-menu-boards",
                "jonas@harborcoffee.example",
                "Menu boards, round three",
                "Prices are one size larger now.",
            ),
            // The next morning at eight in Berlin, seen from the reference clock.
            now + 15 * HOUR + 37 * MINUTE,
            None,
        );
        self.store_draft(
            new_draft(
                "maya.lindqvist@gmail.example",
                "stashed-weekend",
                "jonas@harborcoffee.example",
                "Saturday",
                "Shall we meet at ten?",
            ),
            Vec::new(),
        );
    }

    fn add_templates(&mut self) {
        let now = self.now();
        let template =
            |id: &str, name: &str, subject: &str, account: Option<&str>, text: &[&str]| Template {
                created_at: now,
                input: TemplateInput {
                    account_id: account.map(account_id),
                    bcc: Vec::new(),
                    body: body(text),
                    cc: Vec::new(),
                    id: TemplateId::new(id).expect("a sample id"),
                    name: name.into(),
                    subject: subject.into(),
                    to: Vec::new(),
                },
                updated_at: now,
            };
        self.templates = vec![
            template(
                "template-invoice",
                "Invoice",
                "Invoice for this month",
                Some("maya@fernhill.example"),
                &["Hello,", "The invoice for this month is attached.", "Maya"],
            ),
            template(
                "template-thanks",
                "Thanks",
                "Thank you",
                None,
                &["Thank you, that helps a lot."],
            ),
        ];
    }

    fn add_plain_account(&mut self, address: &str, name: &str) -> AccountId {
        let id = account_id(address);
        self.accounts.push(Account {
            account_id: id.clone(),
            display_name: Some(name.into()),
            provider: AccountProvider::Imap,
        });
        self.labels.push(UserLabel::new(id.clone(), "Projects"));
        id
    }

    /// Adds one received message in a conversation of its own.
    fn add_message(
        &mut self,
        account_id: &AccountId,
        number: i64,
        subject: String,
        labels: Vec<LabelId>,
    ) {
        let key = ThreadKey {
            account_id: account_id.clone(),
            thread_id: ThreadId::new(format!("thread-{number}")).expect("a counted id"),
        };
        let letter = Letter {
            attachments: Vec::new(),
            bcc: Vec::new(),
            cc: Vec::new(),
            copies: vec![Copy::new(labels)],
            from: Person {
                address: format!("sender-{}@sample.example", number % 40),
                name: Some(format!("Sender {}", number % 40)),
            },
            html: format!("<p>{subject}, sent to {account_id}.</p>"),
            id: MessageId::new(format!("message-{number}")).expect("a counted id"),
            otp_token: None,
            sent_at: self.now() - number * 7 * MINUTE,
            subject,
            to: vec![account_id.to_string()],
        };
        self.messages.push(Message::new(key, letter));
    }

    pub fn fill_colliding(&mut self) {
        for (address, name) in [
            ("ada@first.example", "Ada First"),
            ("ada@second.example", "Ada Second"),
        ] {
            let id = self.add_plain_account(address, name);

            for number in 1..=4 {
                let mut labels = vec![SystemLabel::Inbox.into()];

                if number % 2 == 1 {
                    labels.push(SystemLabel::Unread.into());
                }

                self.add_message(&id, number, format!("Subject {number} of {name}"), labels);
            }

            self.progress.push(self.complete_progress(&id));
        }
    }

    pub fn fill_long_inbox(&mut self) {
        let id = self.add_plain_account("maya@long.example", "Maya Lindqvist");

        for number in 1..=LONG_INBOX {
            let mut labels = vec![SystemLabel::Inbox.into()];

            if number % 5 == 0 {
                labels.push(SystemLabel::Unread.into());
            }

            self.add_message(&id, number, format!("Conversation {number}"), labels);
        }

        self.progress.push(self.complete_progress(&id));
    }
}

//! The styles AI writes in. Nothing is learned; what a style becomes is fixed.

use kisa_contracts::{
    AccountId, KisaEvent, LearnStylesRequest, MAX_STYLE_EMAILS, Reply, SentMailCount, StyleExample,
    StyleExampleId, StyleLesson, WritingStyle, WritingStyleId, WritingStyleInput,
};
use kisa_text::whitespace::trim;

use super::FakeWorld;

const LEARNED: &str = "Write warmly but keep it brief: two or three short paragraphs of plain sentences. Get to the point after the greeting, without small talk. Ask one clear question at the end when you need an answer. No exclamation marks and no emoji.\n\nEnglish: open with \"Hi [name],\" and close with \"Best, Maya\".\nSwedish: open with \"Hej [name],\" and close with \"H\u{e4}lsningar, Maya\".";
const EXAMPLES: [&str; 3] = [
    "Hi Jonas,\n\nThe menu boards are ready, with the prices one size larger. Could you check the spelling of the roasts before they go to print?\n\nBest,\nMaya",
    "Hi Priya,\n\nAs promised, the proposal is attached. I kept the timeline to twelve weeks. Happy to walk you through it whenever suits.\n\nBest,\nMaya",
    "Hej Karin,\n\ntack f\u{f6}r bilderna, de blev fina. Vi ses p\u{e5} l\u{f6}rdag.\n\nH\u{e4}lsningar,\nMaya",
];

/// Those that the database comes with.
pub(super) fn first() -> Vec<WritingStyle> {
    [
        (
            "professional",
            "Professional",
            "Polite and businesslike, without stiff or old-fashioned phrases.",
        ),
        (
            "friendly",
            "Friendly",
            "Warm and personal, but still suitable for someone I work with.",
        ),
        (
            "casual",
            "Casual",
            "Relaxed and informal, as to someone I know well.",
        ),
        (
            "direct",
            "Direct",
            "Short and to the point, with the main point first and no small talk, but never rude.",
        ),
    ]
    .into_iter()
    .map(|(id, name, instructions)| WritingStyle {
        id: WritingStyleId::new(id).expect("a sample id"),
        name: name.into(),
        instructions: instructions.into(),
        examples: Vec::new(),
        is_generic: true,
    })
    .collect()
}

impl FakeWorld {
    pub fn save_writing_style(&mut self, input: WritingStyleInput) -> Reply<WritingStyle> {
        let name = trim(&input.name);
        let is_taken = self
            .writing_styles
            .iter()
            .any(|style| style.id != input.id && style.name.to_lowercase() == name.to_lowercase());
        if is_taken {
            return Err("Another writing style has this name".into());
        }
        let at = self.writing_styles.iter().position(|it| it.id == input.id);
        let mut examples = at.map_or_else(Vec::new, |at| self.writing_styles[at].examples.clone());
        examples.retain(|example| input.kept_examples.contains(&example.id));
        let style = WritingStyle {
            name: name.to_owned(),
            instructions: trim(&input.instructions).to_owned(),
            examples,
            id: input.id,
            is_generic: false,
        };
        match at {
            Some(at) => self.writing_styles[at] = style.clone(),
            None => self.writing_styles.push(style.clone()),
        }
        self.writing_styles_changed();
        Ok(style)
    }

    pub fn delete_writing_style(&mut self, style_id: &WritingStyleId) {
        self.writing_styles.retain(|style| style.id != *style_id);
        self.writing_styles_changed();
    }

    pub fn count_sent_mail(&self) -> Vec<SentMailCount> {
        let count = |account_id: &AccountId| {
            let sent = self.messages.iter().filter(|message| {
                message.account_id == *account_id && message.from.address == account_id.as_str()
            });
            sent.count().min(MAX_STYLE_EMAILS)
        };
        self.accounts
            .iter()
            .map(|account| SentMailCount {
                account_id: account.account_id.clone(),
                count: count(&account.account_id),
            })
            .collect()
    }

    /// Two of the first ones are like the sample's sent mail.
    pub fn learn_writing_styles(
        &mut self,
        request: &LearnStylesRequest,
    ) -> Reply<Vec<WritingStyle>> {
        self.require_model(request.model.as_ref())?;
        let examples = |world: &mut Self| -> Vec<StyleExample> {
            EXAMPLES
                .iter()
                .map(|text| {
                    world.next_id += 1;
                    StyleExample {
                        id: StyleExampleId(i64::try_from(world.next_id).unwrap_or(i64::MAX)),
                        account_id: request.account_ids[0].clone(),
                        text: (*text).to_owned(),
                    }
                })
                .collect()
        };
        let mut learned = Vec::new();
        match &request.lesson {
            StyleLesson::Described(description) => {
                let style = WritingStyle {
                    id: WritingStyleId::new(self.next_id("style")).expect("not empty"),
                    name: description
                        .split_whitespace()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" "),
                    instructions: LEARNED.into(),
                    examples: examples(self),
                    is_generic: false,
                };
                self.writing_styles.push(style.clone());
                learned.push(style);
            }
            StyleLesson::Generic => {
                for at in 0..self.writing_styles.len() {
                    if learned.len() == 2 || !self.writing_styles[at].is_generic {
                        continue;
                    }
                    let examples = examples(self);
                    let style = &mut self.writing_styles[at];
                    style.instructions = LEARNED.into();
                    style.examples = examples;
                    style.is_generic = false;
                    learned.push(style.clone());
                }
            }
        }
        self.writing_styles_changed();
        Ok(learned)
    }

    pub(super) fn forget_style_examples_of(&mut self, account_id: &AccountId) {
        for style in &mut self.writing_styles {
            style
                .examples
                .retain(|example| example.account_id != *account_id);
        }
        self.writing_styles_changed();
    }

    fn writing_styles_changed(&mut self) {
        let styles = self.writing_styles.clone();
        self.emit(KisaEvent::WritingStylesChanged(styles));
    }
}

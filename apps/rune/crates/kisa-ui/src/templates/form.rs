//! The template in the form, and whether it differs from the one that is saved.
//!
//! From, the recipients and the body are a [`Letter`], which `compose` knows how to edit. The name and
//! the subject, which holds variables, are the page's own.

use crate::compose::letter::Letter;
use crate::compose::people;
use crate::templates::State;
use crate::ui::Ui;
use kisa_composer::{ComposerDoc, SubjectDoc};
use kisa_contracts::{EmailSignature, HtmlAndText, Template, TemplateId, TemplateInput};
use kisa_shared::subject::truncate_subject;
use kisa_shared::template::validate_template_text;
use kisa_text::whitespace::trim;
use rune::TextEdit;
use std::borrow::Cow;
use std::cmp::Ordering;
use uuid::Uuid;

/// The template in the form.
pub(super) struct Open {
    pub id: TemplateId,
    /// The template as it is saved. `None`: it is a new one.
    pub original: Option<TemplateInput>,
    /// What the form made of `original` before anybody typed. The editor writes some markup in its
    /// own way, so the form is compared with this and not with `original`.
    pub untouched: TemplateInput,
}

pub(super) fn empty() -> TemplateInput {
    TemplateInput {
        account_id: None,
        bcc: Vec::new(),
        body: HtmlAndText::default(),
        cc: Vec::new(),
        id: TemplateId::new(Uuid::new_v4().to_string())
            .unwrap_or_else(|_| unreachable!("not empty")),
        name: String::new(),
        subject: String::new(),
        to: Vec::new(),
    }
}

/// A saved template as the form takes it: without an account that is no longer connected.
pub(super) fn input_of(ui: &Ui, template: &Template) -> TemplateInput {
    let mut input = template.input.clone();
    input
        .account_id
        .take_if(|account_id| !ui.data.accounts.contains(account_id));
    input.subject = truncate_subject(Cow::Owned(input.subject)).into_owned();
    input
}

impl State {
    /// Puts a template into the form, in the place of what it holds.
    pub(super) fn put(&mut self, input: TemplateInput, is_new: bool) {
        // Another letter has another stamp, so an answer for the one before does not reach it.
        let mut letter = Letter::blank(input.account_id.clone(), &EmailSignature::default());
        letter.body = ComposerDoc::new(&input.body.html).with_variables(true);
        letter.body_changed();
        people::replace(
            &mut letter,
            input.to.clone(),
            input.cc.clone(),
            input.bcc.clone(),
        );
        self.letter = letter;
        self.name = TextEdit::new(input.name.clone());
        self.name_error = None;
        self.subject = SubjectDoc::new(&input.subject);
        self.open = Some(Open {
            id: input.id.clone(),
            untouched: input.clone(),
            original: (!is_new).then_some(input),
        });
        self.touch_nothing();
    }

    /// What the form holds now is what it holds when nobody has typed.
    pub(super) fn touch_nothing(&mut self) {
        let current = self.current();
        if let (Some(open), Some(current)) = (&mut self.open, current) {
            open.untouched = current;
        }
    }

    pub(super) fn drop_form(&mut self) {
        self.open = None;
        self.letter = Letter::default();
        self.name_error = None;
    }

    pub(super) fn open_id(&self) -> Option<&TemplateId> {
        self.open.as_ref().map(|open| &open.id)
    }

    pub(super) fn is_new(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.original.is_none())
    }

    /// The template as the form has it, without what is still being typed into a recipient field.
    pub(super) fn current(&self) -> Option<TemplateInput> {
        let open = self.open.as_ref()?;
        let body = self.letter.shown();
        Some(TemplateInput {
            account_id: self.letter.account_id.clone(),
            bcc: self.letter.bcc.addresses.clone(),
            body: HtmlAndText {
                html: body.html.clone(),
                text: body.text.clone(),
            },
            cc: self.letter.cc.addresses.clone(),
            id: open.id.clone(),
            name: self.name.text.clone(),
            subject: self.subject.text().to_owned(),
            to: self.letter.to.addresses.clone(),
        })
    }

    /// Whether leaving the form would lose something. The page asks this in every frame, so nothing is
    /// copied for it.
    pub(super) fn is_dirty(&self) -> bool {
        let Some(open) = &self.open else {
            return false;
        };
        let (saved, letter) = (&open.untouched, &self.letter);
        let is_typing = letter
            .recipients()
            .iter()
            .any(|field| !trim(&field.typing.query.text).is_empty());
        open.original.is_none()
            || is_typing
            || self.name.text != saved.name
            || self.subject.text() != saved.subject
            || letter.account_id != saved.account_id
            || letter.to.addresses != saved.to
            || letter.cc.addresses != saved.cc
            || letter.bcc.addresses != saved.bcc
            || letter.shown().html != saved.body.html
            || letter.shown().text != saved.body.text
    }
}

/// Why a template cannot have the name it has in the form.
pub(super) fn name_error(ui: &Ui, input: &TemplateInput) -> Option<&'static str> {
    let name = trim(&input.name);
    if name.is_empty() {
        return Some("Name is required");
    }
    let order = crate::data::templates::name_order(ui);
    let is_taken = ui.data.templates.all().iter().any(|other| {
        other.input.id != input.id
            && order.compare(trim(&other.input.name), name) == Ordering::Equal
    });
    is_taken.then_some("Name must be unique")
}

/// What is wrong with the variables in it.
pub(super) fn text_error(input: &TemplateInput) -> Option<String> {
    [("Subject", &input.subject), ("Body", &input.body.text)]
        .into_iter()
        .find_map(|(field, text)| {
            let error = validate_template_text(text).err()?;
            Some(format!("{field}: {error}"))
        })
}

#[cfg(all(test, feature = "scenes"))]
pub(super) mod test_support {
    use super::State;
    use rune::TextEdit;

    /// Changes the form as typing does.
    pub fn write(state: &mut State, name: &str, body: &str) {
        state.name = TextEdit::new(name);
        state.letter.edit_body(|doc| doc.replace_content(body));
    }
}

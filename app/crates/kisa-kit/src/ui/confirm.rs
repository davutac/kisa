//! Questions that need a yes before something is done.
//!
//! The screen keeps one [`Confirms`] and mounts it once. Asking again while a
//! question is open puts the new one behind it, so that no answer can go to
//! the wrong question.

use crate::font;
use crate::icons::lucide::COPY;
use crate::look::Look;
use crate::ui::Lens;
use crate::ui::button::{Button, Size, Variant};
use crate::ui::dialog::{Dialog, dialog_description};
use crate::ui::input::Input;
use crate::ui::toast::Toasts;
use rune::{El, TextEdit, Tx, col, text};
use std::collections::VecDeque;
use std::rc::Rc;

type Answer<S> = Box<dyn FnOnce(&mut S, bool, &mut Tx)>;

/// One question.
pub struct Question<S> {
    title: String,
    description: Option<String>,
    subject: Option<String>,
    confirm: String,
    cancel: String,
    destructive: bool,
    typed: Option<(String, String)>,
    answer: Option<Answer<S>>,
}

impl<S: 'static> Question<S> {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            subject: None,
            confirm: "Confirm".into(),
            cancel: "Cancel".into(),
            destructive: false,
            typed: None,
            answer: None,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// What the question is about, on a line of its own over the description.
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    pub fn confirm_label(mut self, label: impl Into<String>) -> Self {
        self.confirm = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel = label.into();
        self
    }

    /// Red, and the focus starts on Cancel.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Yes is only possible once `text` was typed. `label` names the field.
    pub fn typed(mut self, text: impl Into<String>, label: impl Into<String>) -> Self {
        self.typed = Some((text.into(), label.into()));
        self
    }

    /// Runs once: with `true` for yes, with `false` for any other end.
    pub fn on_answer(mut self, answer: impl FnOnce(&mut S, bool, &mut Tx) + 'static) -> Self {
        self.answer = Some(Box::new(answer));
        self
    }

    /// Focus starts where Return is safe.
    fn focus(&self) -> Focus {
        if self.typed.is_some() {
            Focus::Text
        } else if self.destructive {
            Focus::Cancel
        } else {
            Focus::Confirm
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Text,
    Cancel,
    Confirm,
}

/// The question on screen and those behind it.
pub struct Confirms<S> {
    asked: VecDeque<Question<S>>,
    /// Tells one question from the next, so that a new one is a new dialog.
    serial: u64,
    edit: TextEdit,
}

impl<S> Default for Confirms<S> {
    fn default() -> Self {
        Self {
            asked: VecDeque::new(),
            serial: 0,
            edit: TextEdit::new(""),
        }
    }
}

impl<S: 'static> Confirms<S> {
    pub fn ask(&mut self, question: Question<S>) {
        self.asked.push_back(question);
    }

    /// Whether a question is open: the window's shortcuts rest then.
    pub fn is_open(&self) -> bool {
        !self.asked.is_empty()
    }

    fn confirmed(&self) -> bool {
        self.asked.front().is_some_and(|question| {
            question
                .typed
                .as_ref()
                .is_none_or(|(text, _)| self.edit.text == *text)
        })
    }

    /// Takes the open question off and hands out its answer. A yes that was
    /// not earned is a no-op.
    fn close(&mut self, yes: bool) -> Option<Answer<S>> {
        if yes && !self.confirmed() {
            return None;
        }
        let question = self.asked.pop_front()?;
        self.serial += 1;
        self.edit = TextEdit::new("");
        question.answer
    }

    /// Mounts the open question. Copying the text to type tells `toasts`.
    pub fn build(
        &self,
        look: Look,
        lens: impl Fn(&mut S) -> &mut Self + 'static,
        toasts: impl Fn(&mut S) -> &mut Toasts<S> + 'static,
        layer: &mut Vec<El>,
    ) {
        let Some(question) = self.asked.front() else {
            return;
        };
        let lens: Lens<S, Self> = Rc::new(lens);
        let ending = Rc::clone(&lens);
        let end = move |yes: bool| {
            let lens = Rc::clone(&ending);
            move |s: &mut S, tx: &mut Tx| {
                if let Some(answer) = lens(s).close(yes) {
                    answer(s, yes, tx);
                }
            }
        };
        let focus = question.focus();
        let key = format!("confirm-{}", self.serial);

        let mut dialog = Dialog::alert(key.clone(), question.title.clone());
        dialog = match (&question.subject, &question.description) {
            (Some(subject), description) => {
                let description = description.clone().unwrap_or_default();
                dialog.description_el(
                    col()
                        .items_stretch()
                        .gap(8.0)
                        .child(
                            text(subject.clone())
                                .font(font::medium(font::XS_RELAXED))
                                .color(look.theme.foreground)
                                .wrap(),
                        )
                        .child(dialog_description(look, description.clone())),
                    format!("{subject}: {description}"),
                )
            }
            (None, Some(description)) => dialog.description(description.clone()),
            (None, None) => dialog,
        };
        if let Some((expected, label)) = &question.typed {
            dialog = dialog.child(self.typing(look, &key, (expected, label), &lens, &end, toasts));
        }
        let mut cancel = Button::new(format!("{key}-cancel"))
            .label(question.cancel.clone())
            .variant(Variant::Secondary)
            .on_press(end(false))
            .build(look);
        let mut confirm = Button::new(format!("{key}-confirm"))
            .label(question.confirm.clone())
            .variant(if question.destructive {
                Variant::Destructive
            } else {
                Variant::Default
            })
            .disabled(!self.confirmed())
            .on_press(end(true))
            .build(look);
        // Return answers at once, so the ring shows which button it presses even
        // where the pointer opened the question.
        let start = |button: El| {
            button
                .autofocus()
                .focus_ring(2.0, 0.0, look.theme.ring)
                .focus_ring_always()
        };
        match focus {
            Focus::Cancel => cancel = start(cancel),
            Focus::Confirm => confirm = start(confirm),
            Focus::Text => {}
        }
        dialog
            .footer([cancel, confirm])
            .build(look, true, end(false), layer);
    }

    fn typing<F: Fn(&mut S, &mut Tx) + 'static>(
        &self,
        look: Look,
        key: &str,
        (expected, label): (&str, &str),
        lens: &Lens<S, Self>,
        end: &impl Fn(bool) -> F,
        toasts: impl Fn(&mut S) -> &mut Toasts<S> + 'static,
    ) -> El {
        let lens = Rc::clone(lens);
        let copied = expected.to_owned();
        let toasts = Rc::new(toasts);
        let copy = Button::new(format!("{key}-copy"))
            .label(expected.to_owned())
            .name(format!("Copy {expected}"))
            .variant(Variant::Outline)
            .size(Size::Xs)
            .truncate()
            .end(
                rune::icon(&COPY, 10.0)
                    .color(look.theme.foreground)
                    .opacity(0.8),
            )
            .on_press(move |_: &mut S, tx: &mut Tx| {
                let toasts = Rc::clone(&toasts);
                tx.copy_then(copied.clone(), move |s: &mut S, result, tx| {
                    let toasts = toasts(s);
                    match result {
                        Ok(()) => toasts.success(tx, "Copied"),
                        Err(_) => toasts.error(tx, "Could not copy confirmation text"),
                    };
                });
            })
            .build(look)
            .help("Copy confirmation text");
        col()
            .items_stretch()
            .gap(8.0)
            .child(
                col()
                    .items_start()
                    .gap(6.0)
                    .child(
                        text("Enter this text to confirm:")
                            .font(font::sized(14.0, font::leading::RELAXED))
                            .color(look.theme.popover_foreground),
                    )
                    .child(copy.max_w_full()),
            )
            .child(
                Input::new(format!("{key}-text"), &self.edit)
                    .name(label)
                    .description(format!("Enter this text to confirm: {expected}"))
                    .placeholder(expected)
                    .autofocus()
                    .on_edit(move |s: &mut S| &mut lens(s).edit)
                    .on_submit(end(true))
                    .build(look),
            )
    }
}

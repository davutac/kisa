//! The card over the sidebar's footer about learning writing styles from the mail the user sent. It offers
//! that once, and says how it goes, wherever it was started. It stays until it is answered.
//!
//! In Settings, which cover the sidebar, the page shows the progress and a toast tells the end.

use crate::data::writing_styles as data;
use crate::settings;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, IndexStatus, MAX_STYLE_EMAILS, Reply, StyleLesson, WritingStyle, WritingStyleId,
};
use kisa_kit::collapse::unfold;
use kisa_kit::icons::{
    self, STROKE_SIDEBAR,
    lucide::{CIRCLE_ALERT, SPARKLES, X},
};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::ai::{AiLight, AiShape, ai_light};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_kit::{Look, font};
use rune::{El, Icon, LiveRegion, Tx, col, row, text};

/// With fewer sent emails the styles would hardly change.
const ENOUGH: usize = 10;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 8.0;

#[derive(Default)]
pub(super) enum Notice {
    #[default]
    None,
    Offer,
    Learning,
    Learned(Learned),
    Failed(String),
}

#[derive(Clone)]
pub(super) enum Learned {
    /// The names of those of the first styles that were.
    Rewritten(Vec<String>),
    New {
        id: WritingStyleId,
        name: String,
    },
}

impl Learned {
    fn title_and_names(&self) -> (String, String) {
        match self {
            Self::Rewritten(names) => {
                let title = match names.len() {
                    1 => "1 style now sounds like you".to_owned(),
                    count => format!("{count} styles now sound like you"),
                };
                (title, names.join(", "))
            }
            Self::New { name, .. } => ("Your new style is ready".to_owned(), name.clone()),
        }
    }

    fn review(&self, ui: &mut Ui, tx: &mut Tx) {
        let id = match self {
            Self::Rewritten(_) => None,
            Self::New { id, .. } => Some(id),
        };
        settings::review_styles(ui, id, tx);
    }
}

fn notice(ui: &mut Ui) -> &mut Notice {
    &mut ui.main_mut().shell.style_notice
}

/// Offers it if it can be done now and was not answered before. To be called when one of the conditions
/// may have changed.
pub(crate) fn offer_styles(ui: &mut Ui) {
    if !may_offer(ui) {
        return;
    }
    data::count_sent(ui, |ui, tx| {
        let count: usize = ui.data.writing_styles.senders().map(|it| it.count).sum();
        if may_offer(ui) && count >= ENOUGH {
            *notice(ui) = Notice::Offer;
            tx.animated();
        }
    });
}

fn may_offer(ui: &Ui) -> bool {
    // While the first mail loads, most of what was sent is still to come.
    let is_loading_mail = ui
        .data
        .index
        .all()
        .iter()
        .any(|progress| progress.status == IndexStatus::Running);
    !ui.prefs.has_answered_styles()
        && !is_loading_mail
        && can_learn(ui)
        && matches!(ui.main().shell.style_notice, Notice::None)
}

fn can_learn(ui: &Ui) -> bool {
    let styles = &ui.data.writing_styles;
    styles.has_generic() && !styles.is_learning() && data::reader(&ui.data.ai).is_some()
}

/// The user looks at the styles, so there is no need to say that they are new.
pub(crate) fn styles_seen(ui: &mut Ui) {
    let notice = notice(ui);
    if matches!(notice, Notice::Learned(_)) {
        *notice = Notice::None;
    }
}

fn decline(ui: &mut Ui, tx: &mut Tx) {
    ui.prefs.set_answered_styles();
    dismiss(ui, tx);
}

fn dismiss(ui: &mut Ui, tx: &mut Tx) {
    *notice(ui) = Notice::None;
    tx.animated();
}

/// Starts learning. The user must have been told what is read. It goes on until it is done or
/// [stopped](stop_learning), whatever is closed meanwhile. `false` if it cannot be done now.
pub(crate) fn learn_styles(
    ui: &mut Ui,
    accounts: Vec<AccountId>,
    lesson: StyleLesson,
    tx: &mut Tx,
) -> bool {
    let is_started = data::learn(ui, accounts, lesson.clone(), move |ui, reply, tx| {
        finished(ui, &lesson, reply, tx);
    });
    if is_started {
        *notice(ui) = Notice::Learning;
        tx.animated();
    }
    is_started
}

fn finished(ui: &mut Ui, lesson: &StyleLesson, reply: Reply<Vec<WritingStyle>>, tx: &mut Tx) {
    dismiss(ui, tx);
    let Some(reply) = settings::learned_in_dialog(ui, reply) else {
        return;
    };
    let learned = reply.map(|styles| match (lesson, styles.first()) {
        (StyleLesson::Described(_), Some(style)) => Learned::New {
            id: style.id.clone(),
            name: style.name.clone(),
        },
        _ => Learned::Rewritten(styles.into_iter().map(|it| it.name).collect()),
    });
    if !settings::is_open(ui) {
        *notice(ui) = match learned {
            Ok(learned) => Notice::Learned(learned),
            Err(error) => Notice::Failed(error.message().to_owned()),
        };
        return;
    }
    match learned {
        Ok(learned) => {
            let (title, names) = learned.title_and_names();
            let toast = Toast::new(ToastKind::Success, title)
                .description(names)
                .action("Review", move |ui: &mut Ui, tx| learned.review(ui, tx));
            ui.toast(MAIN, toast, tx);
        }
        Err(error) => ui.show_error(MAIN, error.message(), tx),
    }
}

fn accept(ui: &mut Ui, tx: &mut Tx) {
    let accounts: Vec<AccountId> = ui
        .data
        .writing_styles
        .senders()
        .map(|it| it.account_id.clone())
        .collect();
    if !learn_styles(ui, accounts, StyleLesson::Generic, tx) {
        // Its model or its mail has gone while the offer stood there.
        *notice(ui) = Notice::Failed("AI cannot learn your style right now".to_owned());
        tx.animated();
    }
}

pub(crate) fn stop_learning(ui: &mut Ui, tx: &mut Tx) {
    data::stop_learning(ui);
    dismiss(ui, tx);
}

/// Its place, which is there always.
pub(super) fn style_notice(ui: &Ui, look: Look) -> El {
    let content = match &ui.main().shell.style_notice {
        Notice::None => None,
        // Without a model or a style to rewrite there is nothing to offer any more.
        Notice::Offer => can_learn(ui).then(|| offer(ui, look)),
        Notice::Learning => Some(learning(look)),
        Notice::Learned(learned) => Some(done(look, learned)),
        Notice::Failed(error) => Some(failed(look, error)),
    };
    // The footer has room of its own above it.
    let placed = |card| col().items_stretch().px(8.0).pt(8.0).child(card);
    unfold(look, "style-notice", content.map(placed))
}

/// Says what is read, since pressing the button lets it be read.
fn offer(ui: &Ui, look: Look) -> El {
    let reader = data::reader(&ui.data.ai).unwrap_or("AI");
    let about = format!(
        "{reader} would read up to {MAX_STYLE_EMAILS} emails you sent and learn your style."
    );
    card(look, AiLight::Resting)
        .child(says(
            look,
            head(look, &SPARKLES, "Let AI write the way you do?"),
            &about,
        ))
        .child(
            row()
                .gap(6.0)
                .child(wide(
                    Button::new("style-notice-decline")
                        .label("Not now")
                        .variant(Variant::Ghost)
                        .on_press(decline),
                    look,
                ))
                .child(wide(
                    Button::new("style-notice-learn")
                        .label("Learn")
                        .name("Learn how you write from emails you sent")
                        .on_press(accept),
                    look,
                )),
        )
}

fn learning(look: Look) -> El {
    let stop = Button::new("style-notice-stop")
        .label("Stop")
        .name("Stop learning how you write")
        .size(Size::Sm)
        .variant(Variant::Ghost)
        .on_press(stop_learning)
        .build(look);
    let spinner = spinner(look, ICON).color(look.theme.foreground);
    card(look, AiLight::Working).child(
        // Short, since the button takes from its line in a narrow sidebar.
        line(spinner, look, "Learning your style…")
            .items_center()
            // The button has room of its own around its word.
            .my(-3.0)
            .child(stop.mr(-4.0)),
    )
}

fn done(look: Look, learned: &Learned) -> El {
    let shown = learned.clone();
    let (title, about) = learned.title_and_names();
    let review = Button::new("style-notice-review")
        .label("Review")
        .name("Review your writing styles")
        .variant(Variant::Outline)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| shown.review(ui, tx));
    let head = head(look, &SPARKLES, &title).child(close(look));
    card(look, AiLight::Off)
        .child(says(look, head, &about))
        .child(row().child(wide(review, look)))
}

fn failed(look: Look, error: &str) -> El {
    let head = head(look, &CIRCLE_ALERT, "Your style was not learned").child(close(look));
    card(look, AiLight::Off).child(says(look, head, error))
}

fn close(look: Look) -> El {
    Button::icon_only("style-notice-close", "Dismiss", &X)
        .size(Size::IconXs)
        .ink(look.theme.muted_foreground)
        .on_press(dismiss)
        .build(look)
        // Its cross, and not its square, ends where the text does.
        .my(-1.0)
        .mr(-4.0)
}

/// A title, and what there is to know about it under its words.
fn says(look: Look, head: El, about: &str) -> El {
    let about = text(about.to_owned())
        .font(font::XS)
        .color(look.theme.muted_foreground)
        .wrap();
    col()
        .items_stretch()
        .gap(2.0)
        .child(head)
        .child(col().items_stretch().pl(ICON + ICON_GAP).child(about))
}

fn head(look: Look, art: &'static Icon, title: &str) -> El {
    let art = icons::stroke(art, ICON, STROKE_SIDEBAR).color(look.theme.foreground);
    line(art, look, title)
}

/// The title goes on in a second line where the sidebar is too narrow for it, and the art stays at
/// the first.
fn line(art: El, look: Look, title: &str) -> El {
    let font = font::medium(font::sized(13.0, font::leading::SM));
    let title = text(title.to_owned())
        .font(font)
        .color(look.theme.foreground)
        .wrap()
        .grow(1.0)
        .shrink()
        .flex_basis(0.0)
        .min_w(0.0);
    let art = row().h(13.0 * font::leading::SM).items_center().child(art);
    row().items_start().child(art).child(title.ml(ICON_GAP))
}

/// Buttons share the width of the card, so that they line up with it.
fn wide(button: Button, look: Look) -> El {
    button.size(Size::Sm).grow().build(look)
}

/// The light of AI is its border while AI is offered or at work.
fn card(look: Look, light: AiLight) -> El {
    let theme = look.theme;
    let card = col()
        .role("status")
        .live_region(LiveRegion::Polite)
        .items_stretch()
        .gap(10.0)
        .padding(12.0)
        .radius(radius::LG)
        .child(ai_light(look, AiShape::Button(radius::LG), light));
    if light == AiLight::Off {
        card.fill(theme.card).border(1.0, theme.border)
    } else {
        card
    }
}

/// Any state of the card.
#[cfg(feature = "scenes")]
pub(super) fn show_for_scene(ui: &mut Ui, shown: Notice) {
    *notice(ui) = shown;
}

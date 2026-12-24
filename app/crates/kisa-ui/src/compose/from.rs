//! Choosing the account that a message is from.

use super::fields::{form_row, row_label};
use super::letter::{Place, letter, letter_mut};
use crate::hotkeys::USE_ACCOUNT;
use crate::shell::tip::Tip;
use crate::ui::Ui;
use kisa_contracts::{Account, AccountId, AccountProvider};
use kisa_kit::collapse::Widths;
use kisa_kit::icons::{
    self,
    lucide::{SHUFFLE, USER_ROUND},
};
use kisa_kit::island::still;
use kisa_kit::ui::button::{Size, Variant};
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use kisa_kit::{Look, font};
use rune::{Cx, El, Side, Tx, el, row, text};

const PILL: f32 = 28.0;
const ICON: f32 = 14.0;
/// Seconds in which a pill widens for its name.
const WIDENS: f32 = 0.22;

/// The first choice in a template, which leaves the account that a message has.
const KEEP: &str = "Keep current account";
const KEEP_HELP: &str = "Use the account selected in New email";

/// The row. A scheduled email stays with its account, so that is the only one it shows.
pub(crate) fn from_picker(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    place: Place,
    layer: &mut Vec<El>,
) -> El {
    let Some(letter) = letter(ui, place) else {
        return el();
    };
    let chosen = letter.account_id.as_ref();
    let widths = &letter.name_widths;
    let is_fixed = place == Place::New && super::scheduled_item(ui).is_some();
    let is_disabled = is_fixed || letter.is_locked();
    let mut pills = toggle_group("From account").padding(2.0);
    if place == Place::Template {
        let pill = Pill {
            key: place.key("from-none"),
            name: KEEP.to_owned(),
            label: KEEP,
            art: icons::stroke(&SHUFFLE, ICON, 2.0).color(look.theme.foreground),
            is_chosen: chosen.is_none(),
            is_disabled,
            tip: Tip::new(Side::Bottom, KEEP).details(vec![KEEP_HELP.to_owned()]),
        };
        pills = pills.child(pill.view(ui, look, cx, widths, layer, move |ui, tx| {
            choose(ui, place, None, tx);
        }));
    }
    for (at, account) in ui.data.accounts.all().iter().enumerate() {
        let account_id = &account.account_id;
        let is_chosen = chosen == Some(account_id);
        if is_fixed && !is_chosen {
            continue;
        }
        let mut tip = tip(account);
        if place == Place::New
            && !is_fixed
            && let Some(command) = USE_ACCOUNT.get(at)
        {
            tip = tip.command(*command);
        }
        let verb = if is_fixed { "From" } else { "Select" };
        let pill = Pill {
            key: place.key(&format!("from-{account_id}")),
            name: format!("{verb} {account_id}"),
            label: account_id.as_str(),
            art: provider_icon(look, account),
            is_chosen,
            is_disabled,
            tip,
        };
        let account_id = account_id.clone();
        pills = pills.child(pill.view(ui, look, cx, widths, layer, move |ui, tx| {
            choose(ui, place, Some(&account_id), tx);
        }));
    }
    form_row(look)
        .min_h(41.0)
        .py(4.0)
        .child(row_label(look, "From"))
        .child(
            pills
                .key(place.key("from"))
                .scroll_x()
                .shrink()
                .min_w(0.0)
                .mx(-2.0),
        )
}

fn choose(ui: &mut Ui, place: Place, account_id: Option<&AccountId>, _: &mut Tx) {
    match (place, account_id) {
        // Its signature comes with it.
        (Place::New, Some(account_id)) => super::select_account(ui, account_id.clone()),
        // A reply is from the account that has the conversation, and offers no other.
        (Place::New | Place::Reply(_), _) => {}
        (Place::Template, account_id) => {
            letter_mut(ui, place).account_id = account_id.cloned();
        }
    }
}

fn tip(account: &Account) -> Tip {
    let email = account.account_id.as_str();
    match &account.display_name {
        Some(name) => Tip::new(Side::Bottom, name.clone()).details(vec![email.to_owned()]),
        None => Tip::new(Side::Bottom, email),
    }
}

fn provider_icon(look: Look, account: &Account) -> El {
    match account.provider {
        AccountProvider::Gmail => icons::gmail(ICON),
        AccountProvider::Icloud => icons::icloud(look, ICON),
        AccountProvider::Outlook => icons::outlook(ICON),
        AccountProvider::Imap => {
            icons::stroke(&USER_ROUND, ICON, 2.0).color(look.theme.secondary_foreground)
        }
    }
}

struct Pill<'a> {
    key: String,
    name: String,
    label: &'a str,
    art: El,
    is_chosen: bool,
    is_disabled: bool,
    tip: Tip,
}

impl Pill<'_> {
    fn view(
        self,
        ui: &Ui,
        look: Look,
        cx: &mut Cx<Ui>,
        widths: &Widths,
        layer: &mut Vec<El>,
        choose: impl Fn(&mut Ui, &mut Tx) + 'static,
    ) -> El {
        let art = row().size(PILL, PILL).center().child(self.art);
        let name = name(look, cx, widths, &self.key, self.label, self.is_chosen);
        let toggle = Toggle::new(self.key.clone(), self.name, self.is_chosen)
            .variant(Variant::Secondary)
            .size(Size::Default)
            .face(move |face| {
                face.corners([PILL / 2.0; 4])
                    .px(0.0)
                    .gap(0.0)
                    .child(art)
                    .child(name)
            })
            // It can still be reached for its tooltip.
            .disabled(self.is_disabled)
            .focusable_when_disabled()
            .on_toggle(choose)
            .build(look);
        self.tip.on(ui, look, layer, &self.key, toggle)
    }
}

/// The address beside the icon, in a box that is as wide as it while the account is chosen and has no
/// width otherwise.
fn name(
    look: Look,
    cx: &mut Cx<Ui>,
    widths: &Widths,
    pill: &str,
    label: &str,
    is_shown: bool,
) -> El {
    let words = format!("{pill}-name");
    // What it needs is known once it was laid out. Until then it takes that by itself. A new
    // sender's signature mounts with this change, hence `Widths`.
    let width = cx.layout_with(&words, |rect| rect[2]);
    let moves = look.motion.motion_tween(WIDENS);
    let label = row().key(words).w_fit().pl(6.0).pr(10.0).child(
        text(label.to_owned())
            .font(font::medium(font::XS_RELAXED))
            .color(look.theme.secondary_foreground),
    );
    let mut shell = row()
        .animated_changes()
        .clip_x()
        .a11y_hidden()
        .opacity(if is_shown { 1.0 } else { 0.0 })
        .opacity_motion(moves);
    shell = match (is_shown, width) {
        (true, Some(width)) => widths.animate(shell, pill, width, moves),
        (true, None) => shell,
        (false, _) => widths.animate(shell, pill, 0.0, moves),
    };
    shell.child(still(label))
}

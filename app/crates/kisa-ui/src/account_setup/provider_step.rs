//! The first step: which provider the account is on. Picking one goes straight
//! to its form, so each is a button rather than a choice to confirm.

use super::Host;
use super::frame::{Entry, Presentation, Step};
use super::setup::AccountSetup;
use super::{cancel_button, form::provider_name};
use kisa_contracts::AccountProvider;
use kisa_kit::icons::{self, lucide};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font};
use rune::{El, col, icon, text};

pub(super) const MICROSOFT_UNAVAILABLE: &str =
    "This build of Kisa can’t sign in to Microsoft accounts.";

/// In the order they are listed, Other last.
const PROVIDERS: [(AccountProvider, &str); 4] = [
    (AccountProvider::Gmail, "Gmail and Google Workspace"),
    (AccountProvider::Icloud, "iCloud Mail"),
    (
        AccountProvider::Outlook,
        "Outlook.com, Hotmail and Microsoft 365",
    ),
    (AccountProvider::Imap, "Any other provider with IMAP"),
];

/// The key of a provider's button.
pub(super) const fn key(provider: AccountProvider) -> &'static str {
    match provider {
        AccountProvider::Gmail => "provider-gmail",
        AccountProvider::Icloud => "provider-icloud",
        AccountProvider::Imap => "provider-imap",
        AccountProvider::Outlook => "provider-outlook",
    }
}

pub(super) fn view<S: 'static>(
    state: &AccountSetup,
    host: &Host<S>,
    look: Look,
    presentation: Presentation,
) -> El {
    let options = PROVIDERS.map(|(provider, description)| {
        let unavailable = provider == AccountProvider::Outlook && !state.target.microsoft_available;
        let description = if unavailable {
            MICROSOFT_UNAVAILABLE
        } else {
            description
        };
        option(look, host, provider, description, unavailable)
    });
    Step {
        key: "account-setup-providers",
        entry: match state.returned_from {
            None => Entry::Opened,
            Some(_) => Entry::Back,
        },
        title: "Add account".to_owned(),
        description: "Choose your mail provider.".to_owned(),
        content: vec![col().w_full().gap(8.0).children(options)],
        footer: vec![cancel_button(look, host)],
        busy: false,
        bar: &state.bar,
    }
    .build(look, presentation)
}

fn option<S: 'static>(
    look: Look,
    host: &Host<S>,
    provider: AccountProvider,
    description: &str,
    unavailable: bool,
) -> El {
    let theme = look.theme;
    let name = provider_name(provider);
    let mark = match provider {
        AccountProvider::Gmail => icons::gmail(20.0),
        AccountProvider::Icloud => icons::icloud(look, 20.0),
        AccountProvider::Outlook => icons::outlook(20.0),
        AccountProvider::Imap => icon(&lucide::MAIL, 20.0).color(theme.muted_foreground),
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(name)
                .font(font::medium(font::SM))
                .color(theme.foreground),
        )
        .child(
            text(description.to_owned())
                .font(font::XS_RELAXED)
                .color(theme.muted_foreground)
                .wrap(),
        );
    let button = Button::new(key(provider))
        .variant(Variant::Outline)
        .name(format!("{name} {description}"))
        .start(mark.a11y_hidden())
        .child(words)
        .end(
            icon(&lucide::CHEVRON_RIGHT, 14.0)
                .color(theme.muted_foreground)
                .a11y_hidden(),
        )
        .px(12.0)
        .gap(12.0)
        .disabled(unavailable)
        .focusable_when_disabled();
    let button = if unavailable {
        button
    } else {
        button.on_press(host.act(move |setup, tx| setup.pick(provider, tx)))
    };
    // `h-auto` and `py-2.5` inside a 1-point border, around two lines.
    button.build(look).w_full().h(61.5)
}

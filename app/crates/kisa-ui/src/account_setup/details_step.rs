//! The form of the picked provider, or of the account to sign in again.

use super::fields::{Note, labelled};
use super::form::{Field, Mode, Problem, Side};
use super::frame::{Entry, Presentation, Step, easing_in};
use super::provider_step::MICROSOFT_UNAVAILABLE;
use super::server_fields;
use super::setup::AccountSetup;
use super::{Host, cancel_button};
use kisa_contracts::{AccountProvider, MAX_DISPLAY_NAME_LENGTH, SignInAgain, SignInMethod};
use kisa_kit::icons::lucide::CHEVRON_LEFT;
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::field::{field_error, field_group};
use kisa_kit::ui::field_menu::field_menu;
use kisa_kit::ui::input::{Input, field_box, field_font};
use kisa_kit::{Look, font};
use kisa_shared::mail_servers::{MailPreset, OUTLOOK_IMAP_HELP_URL};
use rune::{El, InputBudget, Key, col, el, secret_input, text};

/// What a preset provider's form says of its password.
struct PresetCopy {
    description: &'static str,
    /// Says which password not to use, before the link to make the right one.
    hint: &'static str,
    link: &'static str,
    label: &'static str,
}

const fn preset_copy(preset: MailPreset) -> PresetCopy {
    match preset {
        MailPreset::Gmail => PresetCopy {
            description: "Kisa signs in to Gmail with an app password.",
            hint: "Your Google password won’t work, and app passwords need 2-Step Verification.",
            link: "Create an app password",
            label: "App password",
        },
        MailPreset::Icloud => PresetCopy {
            description: "Kisa signs in to iCloud Mail with an app-specific password.",
            hint: "Your Apple Account password won’t work.",
            link: "Create an app-specific password",
            label: "App-specific password",
        },
    }
}

fn heading(mode: Mode, again: Option<&SignInAgain>) -> (String, String) {
    if let Some(account) = again {
        let email = account.account_id.as_str();
        let description = match account.method {
            SignInMethod::Microsoft => format!(
                "Sign in to {email} with Microsoft, in your browser. Kisa keeps the account's mail."
            ),
            SignInMethod::Password => format!(
                "Enter a new app password for {email}. Kisa keeps the account's mail and settings."
            ),
        };
        return ("Sign in again".to_owned(), description);
    }
    match mode {
        Mode::Manual => (
            "Add IMAP account".to_owned(),
            "Sign in with an app password and your mail provider's server settings. Kisa checks them before saving."
                .to_owned(),
        ),
        Mode::Microsoft { .. } => (
            "Add Outlook account".to_owned(),
            "Kisa signs in to Outlook through Microsoft, in your browser.".to_owned(),
        ),
        Mode::Preset { preset, .. } => (
            format!("Add {} account", preset.title()),
            preset_copy(preset).description.to_owned(),
        ),
    }
}

/// What every field of the form needs to know.
pub(super) struct Form<'a, S> {
    pub state: &'a AccountSetup,
    pub host: &'a Host<S>,
    pub look: Look,
    /// Read-only while signing in, rather than disabled, so the control the
    /// form was sent from keeps its focus.
    pub locked: bool,
    pub problem: Option<&'a Problem>,
}

impl<S: 'static> Form<'_, S> {
    /// What is wrong with a field, if the form's one problem is there.
    pub fn wrong(&self, field: Field) -> Option<&str> {
        self.problem
            .filter(|problem| problem.field == field)
            .map(|problem| problem.message.as_str())
    }

    fn name(&self) -> El {
        let wrong = self.wrong(Field::Name);
        let note = Note::new("Optional. The name people see on mail you send.");
        let lens = self.host.lens.clone();
        let editor = Input::new(Field::Name.key(), &self.state.form.name)
            .name("Name")
            .description(wrong.unwrap_or(note.text()))
            .invalid(wrong.is_some())
            .on_edit(move |s: &mut S| &mut lens(s).form.name)
            .on_change(self.host.act(|setup, _| setup.edited()))
            .on_submit(self.host.act(AccountSetup::submit))
            .with(read_only(self.locked))
            .bare(self.look)
            .input_budget(InputBudget::utf16_user(MAX_DISPLAY_NAME_LENGTH));
        let control = boxed(self.look, wrong.is_some(), editor);
        labelled::<S>(self.look, "Name", wrong.is_some(), control, Some(note))
    }

    fn email(&self, mode: Mode) -> El {
        let wrong = self.wrong(Field::Email);
        // Signing in again, the account already reached its mailbox.
        let consumer = matches!(mode, Mode::Microsoft { consumer: true });
        let note = (consumer && !self.state.signing_in_again()).then(|| {
            Note::with_link(
                "Kisa needs IMAP, which Outlook.com has off by default.",
                "Turn on IMAP",
                OUTLOOK_IMAP_HELP_URL,
            )
        });
        let lens = self.host.lens.clone();
        let mut input = Input::new(Field::Email.key(), &self.state.form.email)
            .name("Email address")
            .placeholder("name@example.com")
            .invalid(wrong.is_some())
            .on_edit(move |s: &mut S| &mut lens(s).form.email)
            .on_change(self.host.act(|setup, _| setup.edited()))
            .on_submit(self.host.act(AccountSetup::submit))
            .with(read_only(self.locked || self.state.signing_in_again()));
        if let Some(described) = wrong.or(note.as_ref().map(Note::text)) {
            input = input.description(described);
        }
        let mut control = input.build(self.look);
        if self.state.signing_in_again() {
            // A read-only editor leaves Return alone, and with Microsoft the
            // address is the only field there is to press it in.
            let submit = self.host.act(AccountSetup::submit);
            control = control.on_key_preview(move |s: &mut S, event, tx| {
                let enter = event.key == Key::Enter;
                if enter {
                    submit(s, tx);
                }
                enter
            });
        }
        labelled::<S>(self.look, "Email address", wrong.is_some(), control, note)
    }

    fn password(&self, mode: Mode) -> El {
        let wrong = self.wrong(Field::Password);
        let (label, note) = match mode {
            Mode::Preset { preset, .. } => {
                let copy = preset_copy(preset);
                (
                    copy.label,
                    Note::with_link(copy.hint, copy.link, preset.app_password_url()),
                )
            }
            Mode::Manual | Mode::Microsoft { .. } => (
                "App password",
                Note::new("Use an app password if your provider offers one."),
            ),
        };
        let lens = self.host.lens.clone();
        // The kit's `SecretField`, but read-only while signing in: it cannot be
        // locked without losing the focus.
        let editor = secret_input(&self.state.password, field_font(self.look))
            .key(Field::Password.key())
            .label(label)
            .description(wrong.unwrap_or(note.text()))
            .invalid(wrong.is_some())
            .read_only(self.locked)
            .selection_color(self.look.selection)
            .no_focus_ring()
            .grow(1.0)
            .min_w(0.0)
            .on_secret_edit(move |s: &mut S| &mut lens(s).password)
            .on_input_change(self.host.act(|setup, _| setup.edited()))
            .on_submit(self.host.act(AccountSetup::submit));
        let control = boxed(self.look, wrong.is_some(), field_menu(editor, None));
        labelled::<S>(self.look, label, wrong.is_some(), control, Some(note))
    }
}

/// The box of the kit's one-line fields, around an editor of its own.
fn boxed(look: Look, invalid: bool, editor: El) -> El {
    field_box(look, invalid)
        .w_full()
        .min_w(0.0)
        .h(28.0)
        .px(9.0)
        .items_center()
        .child(editor)
}

pub(super) fn read_only(
    locked: bool,
) -> impl FnOnce(rune_headless::TextField) -> rune_headless::TextField {
    move |field| field.read_only(locked)
}

pub(super) fn view<S: 'static>(
    state: &AccountSetup,
    provider: AccountProvider,
    host: &Host<S>,
    look: Look,
    presentation: Presentation,
    layer: &mut Vec<El>,
) -> El {
    let again = state.target.sign_in_again.as_ref();
    let mode = Mode::of(provider, &state.form.email.text);
    let unavailable = state.microsoft_unavailable(mode);
    let problem = state.problem().filter(|_| state.tried);
    let form = Form {
        state,
        host,
        look,
        locked: state.pending.is_some(),
        problem: problem.as_ref(),
    };

    let mut fields = field_group();
    if again.is_none() {
        fields = fields.child(form.name());
    }
    fields = fields.child(form.email(mode));
    if mode.method() == SignInMethod::Password {
        fields = fields.child(form.password(mode));
    }
    if mode == Mode::Manual && again.is_none() {
        fields = fields
            .child(server_fields::view(&form, Side::Imap, layer))
            .child(server_fields::view(&form, Side::Smtp, layer));
    }
    if let Some(problem) = &problem {
        // One message for the whole form: a narrow column cannot hold it.
        fields = fields.child(field_error(look, problem.message.clone()).key("setup-problem"));
    }

    let mut content = vec![fields];
    if unavailable {
        content.push(notice(
            look,
            "setup-unavailable",
            MICROSOFT_UNAVAILABLE,
            false,
        ));
    }
    if let Some(error) = &state.error {
        content.push(notice(look, "setup-error", error.message(), true));
    }

    let mut footer = Vec::new();
    if again.is_none() {
        // Signing in again has no providers to go back to.
        footer.push(
            Button::new("account-back")
                .variant(Variant::Ghost)
                .size(Size::Lg)
                .icon(&CHEVRON_LEFT)
                .label("Back")
                .disabled(form.locked)
                .on_press(host.act(AccountSetup::go_back))
                .build(look),
        );
    }
    footer.push(el().grow(1.0));
    footer.push(cancel_button(look, host));
    footer.push(submit_button(state, host, look, mode, unavailable));

    let (title, description) = heading(mode, again);
    Step {
        key: "account-setup-details",
        entry: match again {
            None => Entry::Forward,
            Some(_) => Entry::Opened,
        },
        title,
        description,
        content,
        footer,
        busy: form.locked,
        bar: &state.bar,
    }
    .build(look, presentation)
}

/// While it waits it keeps its look and its focus, and presses do nothing:
/// [`AccountSetup::submit`] sends one sign-in at a time.
fn submit_button<S: 'static>(
    state: &AccountSetup,
    host: &Host<S>,
    look: Look,
    mode: Mode,
    unavailable: bool,
) -> El {
    let button = Button::new("account-submit").size(Size::Lg);
    let button = match state.pending.as_ref().map(|attempt| attempt.method) {
        None => button.label(match mode.method() {
            SignInMethod::Microsoft => "Sign in with Microsoft",
            SignInMethod::Password => "Sign in",
        }),
        Some(method) => button
            .start(spinner(look, 16.0).color(look.theme.primary_foreground))
            .label(match method {
                SignInMethod::Microsoft => "Waiting for Microsoft…",
                SignInMethod::Password => "Signing in…",
            }),
    };
    button
        .disabled(unavailable)
        .on_press(host.act(AccountSetup::submit))
        .build(look)
}

/// `Alert` with only a description, which eases in under the form.
fn notice(look: Look, key: &str, message: &str, destructive: bool) -> El {
    let theme = look.theme;
    let ink = if destructive {
        pct(theme.destructive, 0.9)
    } else {
        theme.muted_foreground
    };
    let alert = col()
        .role("alert")
        .w_full()
        .px(8.0)
        .py(6.0)
        .radius(radius::LG)
        .border(1.0, theme.border)
        .border_layout()
        .fill(theme.card)
        .child(
            text(message.to_owned())
                .font(font::XS_RELAXED)
                .color(ink)
                .wrap(),
        );
    let shell = col().key(key.to_owned()).w_full().mt(16.0);
    easing_in(look, shell, (0.0, 4.0), alert)
}

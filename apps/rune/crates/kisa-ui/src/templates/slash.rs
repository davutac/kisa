//! The menu that `/` opens in a message editor, and filling a template in from it.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_composer::{ComposerDoc, ComposerValue, fill_template};
use kisa_contracts::{AccountId, Template, TemplateId, TemplateInput};
use kisa_kit::ui::picks::{Highlight, Pick};
use kisa_kit::ui::trigger_menu::TriggerMenu;
use kisa_kit::{Look, font};
use kisa_shared::dates::Dates;
use kisa_shared::template::{VariableContext, resolve_template_text, template_suggestions};
use rune::{Cx, El, Tx, col, text};

/// `max-w-72`.
const WIDEST: f32 = 288.0;

/// What the menu of one editor remembers. It is open while the caret follows a `/name`.
#[derive(Default)]
pub struct SlashMenu {
    highlight: Highlight,
    /// Where the slash stands whose menu Escape closed.
    dismissed: Option<usize>,
}

/// The editor whose menu it is.
pub struct SlashEditor<'a> {
    /// The key the editor was built with.
    pub key: &'static str,
    pub doc: &'a ComposerDoc,
    pub menu: &'a SlashMenu,
    /// The account the message is from, whose name the variables read unless the template has an
    /// account of its own.
    pub account_id: Option<&'a AccountId>,
}

/// A template with its variables read, ready to stand in for what the message has. Attachments stay
/// as they are.
pub struct Filled {
    /// The account to send from. `None` leaves the one that is chosen, which is also what an account
    /// that is no longer connected comes to.
    pub account_id: Option<AccountId>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    /// For a new [`ComposerDoc`], whose undo does not go back into the message before.
    pub body: ComposerValue,
}

/// Gives `editor` its menu, which goes into `layer`.
///
/// A choice first takes the typed `/name` out of the document and calls `edited`, then `apply` with
/// the filled template. If a variable cannot be read it says so instead of `apply`, and the message
/// keeps what it had.
#[expect(
    clippy::too_many_arguments,
    reason = "an element, its editor and four ways into the caller"
)]
pub fn slash_menu(
    ui: &Ui,
    look: Look,
    cx: &Cx<Ui>,
    of: &SlashEditor<'_>,
    editor: El,
    doc: impl Fn(&mut Ui) -> &mut ComposerDoc + Clone + 'static,
    menu: impl Fn(&mut Ui) -> &mut SlashMenu + Clone + 'static,
    edited: impl Fn(&mut Ui, &mut Tx) + Clone + 'static,
    apply: impl Fn(&mut Ui, Filled, &mut Tx) + Clone + 'static,
    layer: &mut Vec<El>,
) -> El {
    let query = of.doc.slash_query();
    let start = query.as_ref().map(|query| query.range.start);
    let is_open = start.is_some() && of.menu.dismissed != start;
    let Some(query) = query.filter(|_| is_open) else {
        // The slash that was dismissed is gone or left; the next one opens again.
        if of.menu.dismissed.is_none() || start.is_some() {
            return editor;
        }
        return editor.chain_on_key_preview(move |ui: &mut Ui, _, _| {
            menu(ui).dismissed = None;
            false
        });
    };

    let found = template_suggestions(ui.data.templates.all(), &query.query, ui.clock.locale());
    let picks = found.into_iter().map(|template| {
        let id = template.input.id.clone();
        let account_id = of.account_id.cloned();
        let (doc, edited, apply) = (doc.clone(), edited.clone(), apply.clone());
        row(template).on_choose(move |ui: &mut Ui, tx: &mut Tx| {
            choose(ui, &id, account_id.as_ref(), &doc, &edited, &apply, tx);
        })
    });
    let popup = TriggerMenu::new(format!("{}-templates", of.key), "Templates")
        .picks(picks)
        .empty("No template answers to that name.");
    let highlight = highlight_of(menu.clone());
    let keys = popup.on_key(highlight.clone(), {
        let menu = menu.clone();
        move |ui: &mut Ui, _: &mut Tx| menu(ui).dismissed = start
    });
    if let Some(caret) = cx.caret(of.key) {
        popup.build(look, &of.menu.highlight, highlight, caret, layer);
    }
    editor.chain_on_key_preview(move |ui: &mut Ui, event, tx| {
        let took = keys(ui, event, tx);
        if !took {
            menu(ui).highlight.reset();
        }
        took
    })
}

/// A closure of its own kind, so that it may return what it borrows.
fn highlight_of(
    menu: impl Fn(&mut Ui) -> &mut SlashMenu + Clone + 'static,
) -> impl Fn(&mut Ui) -> &mut Highlight + Clone + 'static {
    move |ui| &mut menu(ui).highlight
}

fn row(template: &Template) -> Pick<Ui> {
    let (name, subject) = (template.input.name.clone(), template.input.subject.clone());
    Pick::new(template.input.id.to_string(), name.clone()).content(move |look, _| {
        let line = |words: &str| text(words.to_owned()).max_w(WIDEST).truncate();
        let name = line(&name)
            .font(font::medium(font::SM))
            .color(look.theme.popover_foreground);
        let subject = (!subject.is_empty()).then(|| {
            line(&subject)
                .font(font::XS)
                .color(look.theme.muted_foreground)
        });
        vec![col().items_start().child(name).children(subject)]
    })
}

fn choose(
    ui: &mut Ui,
    id: &TemplateId,
    account_id: Option<&AccountId>,
    doc: &impl Fn(&mut Ui) -> &mut ComposerDoc,
    edited: &impl Fn(&mut Ui, &mut Tx),
    apply: &impl Fn(&mut Ui, Filled, &mut Tx),
    tx: &mut Tx,
) {
    let Some(template) = ui.data.templates.get(id) else {
        return;
    };
    let filled = fill(ui, &template.input, account_id);
    let doc = doc(ui);
    if let Some(query) = doc.slash_query() {
        doc.remove_slash_query(&query);
        edited(ui, tx);
    }
    match filled {
        Ok(filled) => apply(ui, filled, tx),
        Err(message) => ui.show_error(MAIN, &message, tx),
    }
}

/// Reads the variables of a template for a message from `account_id`.
pub(super) fn fill(
    ui: &Ui,
    template: &TemplateInput,
    account_id: Option<&AccountId>,
) -> Result<Filled, String> {
    let dates = ui.clock.dates();
    let context = context(ui, template, account_id, &dates);
    let subject = resolve_template_text(&template.subject, &context)
        .map_err(|error| format!("Subject: {error}"))?;
    let body = fill_template(&template.body.html, |source| {
        resolve_template_text(source, &context)
    })
    .map_err(|error| format!("Body: {error}"))?;
    let account_id = template.account_id.clone();
    Ok(Filled {
        account_id: account_id.filter(|id| ui.data.accounts.contains(id)),
        to: template.to.clone(),
        cc: template.cc.clone(),
        bcc: template.bcc.clone(),
        subject,
        body,
    })
}

/// What the variables of a template read for a message from `account_id`.
pub(super) fn context<'a>(
    ui: &'a Ui,
    template: &'a TemplateInput,
    account_id: Option<&'a AccountId>,
    dates: &'a Dates,
) -> VariableContext<'a> {
    let email = template.account_id.as_ref().or(account_id);
    let account = email.and_then(|email| ui.data.accounts.get(email));
    VariableContext {
        account_email: email.map(AccountId::as_str),
        account_name: account.and_then(|account| account.display_name.as_deref()),
        to_email: match template.to.as_slice() {
            [only] => Some(only),
            _ => None,
        },
        now: ui.clock.now(),
        dates,
    }
}

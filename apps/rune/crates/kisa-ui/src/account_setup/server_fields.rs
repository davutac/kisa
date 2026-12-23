//! One server of an account whose servers are typed by hand.

use super::details_step::{Form, read_only};
use super::fields::labelled;
use super::form::Side;
use super::setup::AccountSetup;
use kisa_contracts::ServerSecurity;
use kisa_kit::font;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::select::Select;
use rune::{El, col, row, text};

const SECURITY: [(&str, &str, ServerSecurity); 2] = [
    ("tls", "SSL/TLS", ServerSecurity::Tls),
    ("starttls", "STARTTLS", ServerSecurity::StartTls),
];

pub(super) fn view<S: 'static>(form: &Form<'_, S>, side: Side, layer: &mut Vec<El>) -> El {
    let look = form.look;
    let server = form.state.form.server(side);
    let (legend, placeholder) = match side {
        Side::Imap => ("Incoming mail (IMAP)", "imap.example.com"),
        Side::Smtp => ("Outgoing mail (SMTP)", "smtp.example.com"),
    };

    let (host_field, port_field) = (side.host_field(), side.port_field());
    let host_wrong = form.wrong(host_field);
    let lens = form.host.lens.clone();
    let mut host = Input::new(host_field.key(), &server.host)
        .name("Server")
        .placeholder(placeholder)
        .invalid(host_wrong.is_some())
        .on_edit(move |s: &mut S| &mut lens(s).form.server_mut(side).host)
        .on_change(form.host.act(|setup, _| setup.edited()))
        .on_submit(form.host.act(AccountSetup::submit))
        .with(read_only(form.locked));
    if let Some(message) = host_wrong {
        host = host.description(message);
    }

    let port_wrong = form.wrong(port_field);
    let lens = form.host.lens.clone();
    let mut port = Input::new(port_field.key(), &server.port)
        .name("Port")
        .invalid(port_wrong.is_some())
        .on_edit(move |s: &mut S| &mut lens(s).form.server_mut(side).port)
        .on_change(form.host.act(|setup, _| setup.edited()))
        .on_submit(form.host.act(AccountSetup::submit))
        .with(read_only(form.locked));
    if let Some(message) = port_wrong {
        port = port.description(message);
    }

    col()
        .role("group")
        .label(legend)
        .w_full()
        .child(
            text(legend)
                .font(font::medium(font::XS_RELAXED))
                .color(look.theme.foreground)
                .mb(8.0)
                .a11y_hidden(),
        )
        .child(
            col()
                .w_full()
                .gap(12.0)
                .child(labelled::<S>(
                    look,
                    "Server",
                    host_wrong.is_some(),
                    host.build(look),
                    None,
                ))
                .child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(12.0)
                        .child(
                            labelled::<S>(
                                look,
                                "Port",
                                port_wrong.is_some(),
                                port.build(look),
                                None,
                            )
                            .w(96.0),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(security(form, side, layer)),
                        ),
                ),
        )
}

fn security<S: 'static>(form: &Form<'_, S>, side: Side, layer: &mut Vec<El>) -> El {
    let look = form.look;
    let chosen = form.state.form.server(side).security;
    let (key, list) = match side {
        Side::Imap => ("account-imap-security", &form.state.imap_security),
        Side::Smtp => ("account-smtp-security", &form.state.smtp_security),
    };
    let (open, choose) = (form.host.lens.clone(), form.host.lens.clone());
    let mut select = Select::new(key, "Security").full().current(
        SECURITY
            .iter()
            .find(|(_, _, security)| *security == chosen)
            .map(|(id, ..)| *id),
    );
    for (id, label, _) in SECURITY {
        select = select.option(id, label);
    }
    let control = select.build(
        look,
        list,
        move |s: &mut S| {
            let setup = open(s);
            match side {
                Side::Imap => &mut setup.imap_security,
                Side::Smtp => &mut setup.smtp_security,
            }
        },
        move |s: &mut S, id, _| {
            let picked = SECURITY.iter().find(|(known, ..)| *known == id);
            if let Some((_, _, security)) = picked {
                let setup = choose(s);
                setup.edited();
                setup.form.server_mut(side).choose_security(*security);
            }
        },
        layer,
    );
    // It has no read-only state of its own; this one looks the same and opens
    // nothing.
    let control = if form.locked {
        control.inert()
    } else {
        control
    };
    labelled::<S>(look, "Security", false, control, None)
}

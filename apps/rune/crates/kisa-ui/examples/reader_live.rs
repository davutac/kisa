//! The reader in a real window, over sample mail. The scenes show no message bodies, since WebKit
//! draws them; this shows them, with links, selection, scrolling and themes as in the app.
//!
//! ```sh
//! cargo run -p kisa-ui --example reader_live -- "Type Notes"
//! ```
//!
//! The argument is a part of the subject of the conversation to open.

use kisa_fake::{FakeKisaService, REFERENCE_NOW, Scenario};
use kisa_shared::dates::Locale;
use kisa_ui::clock::Clock;
use kisa_ui::host::NoHost;
use kisa_ui::mailbox::{self, Where};
use kisa_ui::prefs::Prefs;
use kisa_ui::root;
use kisa_ui::scenes::find_thread;
use kisa_ui::ui::Parts;
use std::sync::Arc;

fn main() {
    let subject = std::env::args().nth(1);
    let subject = subject.unwrap_or_else(|| "Rebrand".to_owned());
    // Without a place for the rules that block remote content, no message is shown at all.
    let rules = tempfile::tempdir().expect("a temporary folder");
    kisa_webview::set_rules_directory(rules.path());

    let service = FakeKisaService::with(Scenario::Reference);
    let app = root::app(&[], move |post| Parts {
        service: Arc::new(service),
        post,
        prefs: Prefs::in_memory(),
        clock: Clock::fixed(
            REFERENCE_NOW,
            jiff::tz::TimeZone::system(),
            Locale::from_languages(["en-GB"]),
        ),
        host: Box::new(NoHost),
    });
    let handle = app.handle();
    app.on_ready(move |_| {
        let subject = subject.clone();
        handle.update(move |ui, tx| {
            ui.settle(tx);
            let key = find_thread(ui, &subject);
            mailbox::open(ui, key, Where::Inline, tx);
        });
    })
    .run();
}

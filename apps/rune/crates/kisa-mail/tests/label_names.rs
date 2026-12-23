//! A label name the server would hold as something else could file mail in the wrong mailbox.

use kisa_mail::labels::{LabelPath, to_label_path};
use serde::Deserialize;

#[derive(Deserialize)]
struct Expected {
    name: String,
    path: String,
}

/// The fixture holds what the TypeScript app answers.
#[test]
fn label_names_are_taken_and_refused_as_before() {
    let rows: Vec<(String, String, Option<Expected>)> =
        serde_json::from_str(include_str!("fixtures/label-names.json"))
            .expect("the fixture parses");

    for (name, delimiter, expected) in rows {
        assert_eq!(
            to_label_path(&name, &delimiter),
            expected.map(|Expected { name, path }| LabelPath { name, path }),
            "{name:?} with {delimiter:?}"
        );
    }
}

use kisa_contracts::{EmailSignature, SignatureItem, SignatureItemKind, StructuredSignature};
use kisa_text::whitespace;
use uuid::Uuid;

/// A signature copied from one account to another. Rows get ids of their own, and a row with the
/// first account's address gets the second's, so mail from one never names the other by accident.
///
/// The image still names the first account's asset; the caller copies the file and points it at
/// the copy.
pub fn copy_signature_for_account(
    source: &EmailSignature,
    source_email: &str,
    target_email: &str,
) -> EmailSignature {
    let EmailSignature::Structured(signature) = source else {
        return source.clone();
    };
    let source_email = folded(source_email);
    let is_source = |text: &str| folded(text) == source_email;
    let items = signature
        .items
        .iter()
        .map(|item| {
            let mut copied = SignatureItem {
                id: Uuid::new_v4().to_string(),
                ..item.clone()
            };

            if item.kind == SignatureItemKind::Email && is_source(&item.value) {
                target_email.clone_into(&mut copied.value);

                if is_source(&item.label) {
                    target_email.clone_into(&mut copied.label);
                }
            }

            copied
        })
        .collect();

    EmailSignature::Structured(StructuredSignature {
        items,
        ..signature.clone()
    })
}

fn folded(email: &str) -> String {
    whitespace::trim(email).to_lowercase()
}

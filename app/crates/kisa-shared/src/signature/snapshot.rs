use std::borrow::Cow;

use kisa_contracts::{AccountId, ContentId, EmailSignature, HtmlAndText, SignatureSnapshot};
use kisa_text::whitespace::{trim, trim_end};

use super::compile::{compile_signature, escape_html};
use super::{is_signature_empty, normalize_signature, shown_image};

/// The signature a new draft of `account_id` keeps, or `None` when there is nothing to add.
pub fn signature_snapshot(
    account_id: &AccountId,
    signature: &EmailSignature,
) -> Option<SignatureSnapshot> {
    let signature = normalize_signature(signature.clone());

    if is_signature_empty(&signature) {
        return None;
    }

    let HtmlAndText { html, text } = compile_signature(&signature);
    let image = match &signature {
        EmailSignature::Structured(signature) => shown_image(signature),
        EmailSignature::Freeform(_) => None,
    };

    Some(SignatureSnapshot {
        account_id: account_id.clone(),
        html,
        image_asset_id: image.map(|image| image.asset_id.clone()),
        image_content_id: image.map(|image| image.content_id.clone()),
        text,
    })
}

/// A message's body with a signature below it.
pub fn stitch_signature(body: HtmlAndText, signature: Option<&SignatureSnapshot>) -> HtmlAndText {
    let Some(signature) = signature
        .filter(|signature| !trim(&signature.html).is_empty() || !trim(&signature.text).is_empty())
    else {
        return body;
    };
    let text = trim_end(&body.text);
    let signature_text = trim_end(&signature.text);
    let between = if text.is_empty() || signature_text.is_empty() {
        ""
    } else {
        "\n\n"
    };

    HtmlAndText {
        html: format!("{}{}", trim_end(&body.html), trim(&signature.html)),
        text: format!("{text}{between}{signature_text}"),
    }
}

/// A signature's HTML with its image taken from `source` instead of from the message it is part
/// of, for showing it before it is sent.
pub fn replace_signature_image_source<'a>(
    html: &'a str,
    content_id: &ContentId,
    source: &str,
) -> Cow<'a, str> {
    let sent = format!("src=\"cid:{}\"", escape_html(content_id.as_ref()));

    if html.contains(&sent) {
        Cow::Owned(html.replace(&sent, &format!("src=\"{}\"", escape_html(source))))
    } else {
        Cow::Borrowed(html)
    }
}

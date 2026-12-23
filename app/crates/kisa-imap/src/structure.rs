//! `BODYSTRUCTURE`: the parts of a message, without their content.

use kisa_mail::session::BodyStructureNode;

use crate::limits;
use crate::parameters::read_parameters;
use crate::wire::Token;

/// Reads a structure. `None` when it is none, and when a sender built one whose part numbers
/// alone would fill memory: such a message is still listed, only its content is not.
pub(crate) fn read_structure(token: &Token<'_>) -> Option<BodyStructureNode> {
    let mut budget = limits::PART_NUMBER_COMPONENTS;

    read_part(token.list()?, &[], &mut budget)
}

/// Recurses once for each level of nesting, which [`crate::wire`] bounds.
fn read_part(
    fields: &[Token<'_>],
    number: &[usize],
    budget: &mut usize,
) -> Option<BodyStructureNode> {
    *budget = budget.checked_sub(number.len() + 1)?;

    let mut part = if fields.first().and_then(Token::list).is_some() {
        read_multipart(fields, number, budget)?
    } else {
        read_single(fields, number, budget)?
    };

    part.part = (!number.is_empty()).then(|| {
        let numbers: Vec<String> = number.iter().map(usize::to_string).collect();
        numbers.join(".")
    });
    Some(part)
}

fn read_multipart(
    fields: &[Token<'_>],
    number: &[usize],
    budget: &mut usize,
) -> Option<BodyStructureNode> {
    let children = fields.iter().map_while(Token::list);
    let mut child_nodes = Vec::new();

    for (index, child) in children.enumerate() {
        let number = [number, &[index + 1]].concat();
        child_nodes.push(read_part(child, &number, budget)?);
    }

    let mut rest = fields[child_nodes.len()..].iter();
    let mime_type = format!("multipart/{}", lower_text(rest.next()));
    let parameters = read_parameters(rest.next());
    let (disposition, disposition_parameters) = read_disposition(rest.next());

    Some(BodyStructureNode {
        child_nodes,
        disposition,
        disposition_parameters,
        mime_type,
        parameters,
        ..BodyStructureNode::default()
    })
}

/// `(type subtype parameters id description encoding size …)`, then what depends on the type,
/// then a checksum and the disposition.
fn read_single(
    fields: &[Token<'_>],
    number: &[usize],
    budget: &mut usize,
) -> Option<BodyStructureNode> {
    let mime_type = format!(
        "{}/{}",
        lower_text(fields.first()),
        lower_text(fields.get(1))
    );
    let mut next = 7;
    let mut child_nodes = Vec::new();

    if mime_type == "message/rfc822" {
        // The envelope, the structure and the line count of the message inside, which goes by
        // its wrapper's number.
        if let Some(inside) = fields.get(next + 1).and_then(Token::list) {
            child_nodes.push(read_part(inside, number, budget)?);
        }
        next += 3;
    }

    if mime_type.starts_with("text/") && !lacks_line_count(fields, next) {
        next += 1;
    }

    // Past the checksum.
    let (disposition, disposition_parameters) = read_disposition(fields.get(next + 1));

    Some(BodyStructureNode {
        child_nodes,
        disposition,
        disposition_parameters,
        encoding: fields
            .get(5)
            .and_then(Token::text)
            .map(|encoding| encoding.to_lowercase()),
        id: fields.get(3).and_then(Token::text).map(Into::into),
        mime_type,
        parameters: read_parameters(fields.get(2)),
        part: None,
        size: fields.get(6).and_then(Token::number),
    })
}

/// Some servers leave out a text's line count, which moves the disposition one place forward.
fn lacks_line_count(fields: &[Token<'_>], line_count: usize) -> bool {
    let is_list = |index: usize| fields.get(index).and_then(Token::list).is_some();

    fields.len() == 11 && is_list(line_count + 1) && !is_list(line_count + 2)
}

/// `("attachment" ("filename" "a.pdf"))`.
fn read_disposition(
    token: Option<&Token<'_>>,
) -> (Option<String>, std::collections::BTreeMap<String, String>) {
    let fields = token.and_then(Token::list).unwrap_or_default();

    (
        fields.first().map(|kind| lower_text(Some(kind))),
        read_parameters(fields.get(1)),
    )
}

fn lower_text(token: Option<&Token<'_>>) -> String {
    token
        .and_then(Token::text)
        .unwrap_or_default()
        .to_lowercase()
}

//! Making a message out of a template.

use crate::doc::{ComposerValue, end_with_paragraph};
use crate::html::parse;
use crate::tree::{Inline, Leaf, Node, variable_label};

/// Fills in the variables of a template's body and gives the HTML and text of the message.
///
/// `resolve` replaces every `{{…}}` in a text, or says why it can't. Text that only looks like a
/// variable goes through it too, so a broken template fails here instead of being sent.
pub fn fill_template<E>(
    html: &str,
    resolve: impl Fn(&str) -> Result<String, E>,
) -> Result<ComposerValue, E> {
    let mut nodes = parse(html);
    fill_nodes(&mut nodes, &resolve)?;
    end_with_paragraph(&mut nodes);
    Ok(ComposerValue::of(&nodes))
}

fn fill_nodes<E>(
    nodes: &mut [Node],
    resolve: &impl Fn(&str) -> Result<String, E>,
) -> Result<(), E> {
    for node in nodes {
        match node {
            Node::Paragraph(inlines) => fill_inlines(inlines, resolve)?,
            Node::Quote(children) => fill_nodes(children, resolve)?,
            Node::List(list) => list
                .items
                .iter_mut()
                .try_for_each(|item| fill_nodes(item, resolve))?,
            Node::Code { text, .. } => {
                if has_braces(text) {
                    *text = resolve(text)?;
                }
            }
            Node::Rule => {}
        }
    }
    Ok(())
}

fn has_braces(text: &str) -> bool {
    text.contains("{{") || text.contains("}}")
}

fn fill_inlines<E>(
    inlines: &mut Vec<Inline>,
    resolve: &impl Fn(&str) -> Result<String, E>,
) -> Result<(), E> {
    for inline in inlines.iter_mut() {
        let source = match &inline.leaf {
            Leaf::Variable(expression) => variable_label(expression),
            Leaf::Text(text) if has_braces(text) => text.clone(),
            _ => continue,
        };
        inline.leaf = Leaf::Text(resolve(&source)?);
    }
    inlines.retain(|inline| !matches!(&inline.leaf, Leaf::Text(text) if text.is_empty()));
    Ok(())
}

//! The element that shows a [`ComposerDoc`] and sends it every key, paste and copy.

use std::rc::Rc;

use rune::{
    Block, CaretStyle, ClipboardContent, Color, El, InlineImage, LineLayout, PillStyle, Pixels,
    RichStyle, Span, TextEdit, TextStyle, Tx, el, text_input,
};

use crate::doc::ComposerDoc;
use crate::keys::is_plain_paste;
use crate::subject::SubjectDoc;

/// The colours of an editor, named after what Kisa's stylesheet calls them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorColors {
    pub text: Color,
    pub muted: Color,
    pub muted_text: Color,
    pub border: Color,
    /// Links.
    pub primary: Color,
    /// Behind selected text.
    pub selection: Color,
}

/// Gives the pixels of an inline image by its content id, once they are loaded.
pub type FindImage = Rc<dyn Fn(&str) -> Option<Pixels>>;

/// What an editor needs besides its document.
#[derive(Clone)]
pub struct EditorOptions {
    pub colors: EditorColors,
    pub placeholder: String,
    /// What a screen reader calls it.
    pub label: String,
    pub enabled: bool,
    pub find_image: Option<FindImage>,
    /// How wide the text is, which is as wide as an image gets.
    pub width: f32,
}

impl EditorOptions {
    pub fn new(colors: EditorColors) -> Self {
        Self {
            colors,
            placeholder: "Write a message".into(),
            label: "Message".into(),
            enabled: true,
            find_image: None,
            width: f32::INFINITY,
        }
    }
}

/// 14 px on lines of 22.75, `text-sm leading-relaxed`.
pub const TEXT: TextStyle = TextStyle::new(14.0, 400.0).lh(22.75);

const PARAGRAPH_GAP: f32 = 12.0;
const MAX_IMAGE_HEIGHT: f32 = 384.0;
const IMAGE_MARGIN: f32 = 6.0;
/// Rune goes through the whole text for every gap that is added, so a text with thousands of lines,
/// a pasted log for one, goes without. Typing in it would lag otherwise.
const MAX_GAPS: usize = 800;
/// Rune indents a list by 20 points a level at this size, the stylesheet by 24.
const MORE_INDENT: f32 = 4.0;
/// Chromium's caret is a hairline.
const CARET_WIDTH: f32 = 1.0;

/// The text of a message, without the padding and the card around it. `key` is what to focus.
///
/// `doc` finds the document in the app's state. `on_change` runs after everything that changed the
/// message or could have: typing, commands by key, pasting, undo.
pub fn composer_editor<S: 'static>(
    key: &'static str,
    shown: &ComposerDoc,
    options: &EditorOptions,
    doc: impl Fn(&mut S) -> &mut ComposerDoc + Clone + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + Clone + 'static,
) -> El {
    let colors = options.colors;
    let edit = shown.edit();
    let placeholder = if shown.shows_placeholder() {
        options.placeholder.clone()
    } else {
        String::new()
    };
    let mut field = text_input(edit, TEXT)
        .key(key)
        .w_full()
        .color(colors.text)
        .placeholder(placeholder, colors.muted_text)
        .caret(colors.text, colors.selection)
        .caret_style(CaretStyle {
            width: CARET_WIDTH,
            ..CaretStyle::DEFAULT
        })
        .label(options.label.clone())
        .return_inserts_newline(true)
        .spellcheck(true)
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: colors.muted,
            code_block_bg: colors.muted,
            link: colors.primary,
            quote_bar: colors.border,
            marker: Some(colors.text),
        })
        .code_padding(12.0, 12.0)
        .code_spacing(12.0)
        .spans(quoted_text(edit, colors.muted_text))
        .line_layouts(list_indents(edit))
        .pill_style(move |id| chip(id, colors));
    if let Some(find) = options.find_image.clone() {
        let width = options.width;
        field = field
            .pill_inline_image(move |id| inline_image(&find(id.strip_prefix("cid:")?)?, width));
    }
    for (at, height) in gaps(edit) {
        field = field.line_widget(at, height, gap(key, at, doc.clone()));
    }
    if !options.enabled {
        return field.disabled(true);
    }
    connect(field, doc, on_change)
}

fn connect<S: 'static>(
    field: El,
    doc: impl Fn(&mut S) -> &mut ComposerDoc + Clone + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + Clone + 'static,
) -> El {
    let (of_edit, of_change, of_key, of_plain, of_paste, of_copy) = (
        doc.clone(),
        doc.clone(),
        doc.clone(),
        doc.clone(),
        doc.clone(),
        doc,
    );
    let (changed, key_changed, plain_pasted, pasted, cut_changed) = (
        on_change.clone(),
        on_change.clone(),
        on_change.clone(),
        on_change.clone(),
        on_change,
    );
    field
        .on_edit(move |state: &mut S| of_edit(state).edit_mut())
        .on_input_change(move |state: &mut S, tx| {
            of_change(state).edited(tx.input_cause());
            changed(state, tx);
        })
        // Rune doesn't call `on_input_change` for a change made here.
        .on_input_key(move |state: &mut S, event, tx| {
            if is_plain_paste(event) {
                let (doc, changed) = (of_plain.clone(), plain_pasted.clone());
                tx.read_clipboard(move |state: &mut S, content, tx| {
                    if !content.text().is_empty() {
                        doc(state).paste(None, content.text());
                        changed(state, tx);
                    }
                });
                return true;
            }
            let took = of_key(state).key(event);
            if took {
                key_changed(state, tx);
            }
            took
        })
        .on_input_paste(move |state: &mut S, content: &ClipboardContent, tx| {
            // Files and images without text are the screen's to attach.
            if content.text().is_empty() && content.html().is_none() {
                return false;
            }
            of_paste(state).paste(content.html(), content.text());
            pasted(state, tx);
            true
        })
        .on_input_copy(move |state: &mut S, is_cut, tx| {
            let doc = of_copy(state);
            let copied = doc.selected()?;
            if is_cut {
                doc.delete_selection();
                cut_changed(state, tx);
            }
            Some(ClipboardContent::new(copied.text).with_html(copied.html))
        })
}

/// The one-line editor for the subject of a template, to be labelled by the caller. Return and Tab aren't handled here.
pub fn subject_editor<S: 'static>(
    key: &'static str,
    shown: &SubjectDoc,
    colors: EditorColors,
    style: TextStyle,
    doc: impl Fn(&mut S) -> &mut SubjectDoc + Clone + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + Clone + 'static,
) -> El {
    let (of_edit, of_change, of_paste) = (doc.clone(), doc.clone(), doc);
    let (changed, pasted) = (on_change.clone(), on_change);
    text_input(shown.edit(), style)
        .key(key)
        .single_line()
        .spellcheck(true)
        .color(colors.text)
        .caret(colors.text, colors.selection)
        .caret_style(CaretStyle {
            width: CARET_WIDTH,
            ..CaretStyle::DEFAULT
        })
        .pill_style(move |id| chip(id, colors))
        .on_edit(move |state: &mut S| of_edit(state).edit_mut())
        .on_input_change(move |state: &mut S, tx| {
            of_change(state).edited(tx.input_cause());
            changed(state, tx);
        })
        .on_input_paste(move |state: &mut S, content: &ClipboardContent, tx| {
            of_paste(state).paste(content.text());
            pasted(state, tx);
            true
        })
}

/// A quote is in muted text, its links included no more than in the stylesheet.
fn quoted_text(edit: &TextEdit, color: Color) -> Vec<Span> {
    let is_quote = |line: usize| edit.blocks().get(line) == Some(&Block::Quote);
    let mut at = 0;
    let mut spans: Vec<Span> = Vec::new();
    for (line, text) in edit.text.split('\n').enumerate() {
        let end = at + text.len();
        if is_quote(line) && at < end {
            let mut from = at;
            // Links keep their own colour.
            let links = edit.marks().iter().filter(|mark| {
                matches!(mark.mark, rune::Mark::Link(_)) && mark.start < end && mark.end > at
            });
            for link in links {
                if from < link.start {
                    spans.push(Span::new(from, link.start).color(color));
                }
                from = from.max(link.end);
            }
            if from < end {
                spans.push(Span::new(from, end).color(color));
            }
        }
        at = end + 1;
    }
    spans
}

fn list_indents(edit: &TextEdit) -> Vec<LineLayout> {
    edit.blocks()
        .iter()
        .map(|block| {
            let more = block
                .list_level()
                .map_or(0.0, |level| MORE_INDENT * f32::from(level + 1));
            LineLayout {
                first_line_x: more,
                wrap_x: more,
                nowrap: false,
            }
        })
        .collect()
}

/// The space below a line, by a byte of the line. Two paragraphs in a row have one between them.
fn gaps(edit: &TextEdit) -> Vec<(usize, f32)> {
    let block = |line: usize| edit.blocks().get(line).copied().unwrap_or(Block::Paragraph);
    let mut out = Vec::new();
    let mut end = 0;
    for (line, text) in edit.text.split('\n').enumerate() {
        end += text.len();
        let is_soft = u32::try_from(line + 1)
            .is_ok_and(|next| edit.soft_breaks().binary_search(&next).is_ok());
        let is_last = end == edit.text.len();
        if !is_last
            && !is_soft
            && matches!(block(line), Block::Paragraph | Block::Quote)
            && block(line) == block(line + 1)
        {
            out.push((end, PARAGRAPH_GAP));
        }
        end += 1;
    }
    if out.len() > MAX_GAPS {
        out.clear();
    }
    out
}

/// A press between two paragraphs goes to the end of the one above.
fn gap<S: 'static>(
    key: &'static str,
    at: usize,
    doc: impl Fn(&mut S) -> &mut ComposerDoc + 'static,
) -> El {
    el().on_press(move |state: &mut S, tx: &mut Tx| {
        let edit = doc(state).edit_mut();
        edit.set_caret(at.min(edit.text.len()));
        tx.focus(key, false);
    })
}

fn chip(id: &str, colors: EditorColors) -> PillStyle {
    let style = PillStyle::default().bg(colors.muted).fg(colors.muted_text);
    if id.starts_with("cid:") {
        // An image that isn't loaded is a bordered box with its name.
        style.ring(colors.border, 1.0).radius(6.0).pad_x(12.0)
    } else {
        style.radius(5.6).pad_x(4.8)
    }
}

/// Fits an image into the text. It stands on the middle of its line, with a margin.
fn inline_image(pixels: &Pixels, width: f32) -> Option<InlineImage> {
    let (w, h) = pixels.size();
    if w == 0 || h == 0 {
        return None;
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "images are far smaller than f32's exact range"
    )]
    let (w, h) = (w as f32, h as f32);
    let scale = (width / w).min(MAX_IMAGE_HEIGHT / h).min(1.0);
    let (w, h) = (w * scale, h * scale);
    // `vertical-align: middle` is half an x-height above the baseline.
    let above_baseline = h / 2.0 + TEXT.size * 0.265;
    Some(InlineImage::new(
        pixels.clone(),
        w,
        above_baseline + IMAGE_MARGIN,
        h - above_baseline + IMAGE_MARGIN,
    ))
}

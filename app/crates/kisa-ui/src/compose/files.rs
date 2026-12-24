//! Files attached to a letter, and pictures inside its text.
//!
//! The engine reads a file once, when it is attached, and answers with a reference to it. A picture in
//! the text has a content id besides, by which the text refers to it. Taking the picture out of the
//! text keeps its file at hand for undo, but it is not sent.

use super::letter::{Message, letter, letter_for, letter_mut};
use crate::ui::Ui;
use kisa_composer::{ComposerDoc, FindImage};
use kisa_contracts::{
    ContentId, DraftAttachment, MAX_OUTGOING_ATTACHMENT_BYTES, UserFile, validate_attachment_count,
};
use kisa_shared::attachment::{
    MAX_INLINE_IMAGE_BYTES, MAX_INLINE_MESSAGE_BYTES, is_outgoing_inline_image,
};
use rune::{FileDialogOptions, Image, Tx};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Files {
    all: Vec<DraftAttachment>,
    /// Selections the engine is reading.
    reading: usize,
    previews: HashMap<ContentId, Preview>,
}

enum Preview {
    /// Being read, or it could not be.
    None,
    Image(Image),
}

impl Files {
    pub fn of(all: Vec<DraftAttachment>) -> Self {
        Self {
            all,
            ..Self::default()
        }
    }

    pub fn is_reading(&self) -> bool {
        self.reading > 0
    }

    /// The files beside the text, for the tray.
    pub fn attached(&self) -> impl Iterator<Item = &DraftAttachment> {
        self.all.iter().filter(|file| file.content_id.is_none())
    }

    /// What goes with this text: every attached file, and the pictures that are still in it.
    pub fn sent_with(&self, body: &ComposerDoc) -> Vec<DraftAttachment> {
        let mut shown = None;
        self.all
            .iter()
            .filter(|file| {
                file.content_id.as_ref().is_none_or(|id| {
                    shown
                        .get_or_insert_with(|| body.content_ids())
                        .iter()
                        .any(|shown| shown == id.as_str())
                })
            })
            .cloned()
            .collect()
    }

    pub fn remove(&mut self, id: &str) {
        self.all.retain(|file| file.id != id);
    }

    /// Pictures that the text no longer shows become attached files, so that a template which
    /// replaces the text does not lose them.
    pub fn detach_missing(&mut self, body: &ComposerDoc) {
        let shown = body.content_ids();
        for file in &mut self.all {
            file.content_id
                .take_if(|id| !shown.iter().any(|shown| shown == id.as_str()));
        }
    }

    fn total(&self) -> u64 {
        self.all.iter().map(|file| file.size).sum()
    }

    fn in_text(&self) -> u64 {
        let pictures = self.all.iter().filter(|file| file.content_id.is_some());
        pictures.map(|file| file.size).sum()
    }

    /// Gives every picture that is small enough a content id, while there is room for it.
    fn name_pictures(&self, files: &mut [DraftAttachment]) {
        let mut room = MAX_INLINE_MESSAGE_BYTES.saturating_sub(self.in_text());
        for file in files {
            let fits = file.size <= MAX_INLINE_IMAGE_BYTES && file.size <= room;
            if fits && is_outgoing_inline_image(&file.media_type) {
                room -= file.size;
                file.content_id =
                    ContentId::new(format!("{}@inline.kisa.email", Uuid::new_v4())).ok();
            }
        }
    }
}

/// Where files from the user go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    Tray,
    /// Pictures into the text at this place, the rest into the tray.
    Text(usize),
}

/// Asks for files in a dialog and attaches them.
pub(crate) fn pick(ui: &mut Ui, message: Message, tx: &mut Tx) {
    if !can_edit(ui, message) {
        return;
    }
    tx.open_files(
        FileDialogOptions::default(),
        move |ui: &mut Ui, result, tx| {
            match result {
                Ok(Some(paths)) => attach(ui, message, paths, Goal::Tray, tx),
                Ok(None) => {}
                Err(_) => ui.show_error(message.win(), "Could not attach files", tx),
            };
        },
    );
}

/// The form takes changes: nothing is being sent.
pub(crate) fn can_edit(ui: &Ui, message: Message) -> bool {
    letter(ui, message.into()).is_some_and(|letter| letter.work.is_none())
}

/// Attaches files that the user picked, dropped or pasted.
pub(crate) fn attach(ui: &mut Ui, message: Message, paths: Vec<PathBuf>, goal: Goal, tx: &mut Tx) {
    if !can_edit(ui, message) || paths.is_empty() {
        return;
    }
    let files: Vec<UserFile> = paths
        .into_iter()
        .filter_map(|path| {
            let media_type = media_type(&path);
            UserFile::from_a_file_the_user_picked_dropped_or_pasted(path, media_type).ok()
        })
        .collect();
    if validate_attachment_count(files.len()).is_err() {
        ui.show_error(message.win(), "Too many attachments were selected", tx);
        return;
    }
    let letter = letter_mut(ui, message.into());
    letter.files.reading += 1;
    let stamp = letter.stamp();
    let text = letter.body.value().html;
    let win = message.win();
    ui.ask(
        win,
        |service, done| service.authorize_outgoing_attachments(win, files, done),
        move |ui, reply, tx| {
            // They were meant for a draft that is no longer here.
            let Some(letter) = letter_for(ui, message.into(), stamp) else {
                return;
            };
            letter.files.reading -= 1;
            let mut added = match reply {
                Ok(added) => added,
                Err(error) => {
                    ui.show_error(win, error.message(), tx);
                    return;
                }
            };
            let size: u64 = added.iter().map(|file| file.size).sum();
            if letter.files.total() + size > MAX_OUTGOING_ATTACHMENT_BYTES {
                ui.show_error(win, "Attachments can total up to 25 MB", tx);
                return;
            }
            // Only while the text is the one it was dropped on is the place still right.
            if let Goal::Text(at) = goal
                && letter.body.value().html == text
            {
                letter.files.name_pictures(&mut added);
                let pictures: Vec<_> = added
                    .iter()
                    .filter_map(|file| {
                        let id = file.content_id.as_ref()?;
                        Some((id.as_str().to_owned(), file.filename.clone()))
                    })
                    .collect();
                letter.files.all.append(&mut added);
                if !pictures.is_empty() {
                    letter.edit_body(|doc| doc.insert_images(Some(at), &pictures));
                }
                load_previews(ui, message);
            } else {
                letter.files.all.append(&mut added);
            }
            // They come from an answer, and slide in all the same.
            tx.animated();
            changed(ui, message, tx);
        },
    );
}

pub(crate) fn remove(ui: &mut Ui, message: Message, id: &str, tx: &mut Tx) {
    if can_edit(ui, message) {
        letter_mut(ui, message.into()).files.remove(id);
        changed(ui, message, tx);
    }
}

fn changed(ui: &mut Ui, message: Message, tx: &mut Tx) {
    if let Message::Reply(win) = message {
        crate::reply::changed(ui, win, tx);
    }
}

/// Reads the pictures in the text that are not here yet, to show them.
pub(crate) fn load_previews(ui: &mut Ui, message: Message) {
    let letter = letter_mut(ui, message.into());
    let stamp = letter.stamp();
    let shown = letter.body.content_ids();
    let files = &mut letter.files;
    let missing: Vec<_> = files
        .all
        .iter()
        .filter_map(|file| {
            let id = file.content_id.clone()?;
            let is_missing =
                shown.iter().any(|shown| shown == id.as_str()) && !files.previews.contains_key(&id);
            is_missing.then(|| (id, file.reference_id.clone()))
        })
        .collect();
    for (id, _) in &missing {
        files.previews.insert(id.clone(), Preview::None);
    }
    let win = message.win();
    for (id, reference_id) in missing {
        ui.ask(
            win,
            |service, done| service.load_outgoing_inline_image_preview(win, reference_id, done),
            move |ui, reply, tx| match reply {
                Ok(image) => {
                    let image = ui.images.load(image.bytes);
                    if let Some(letter) = letter_for(ui, message.into(), stamp) {
                        letter.files.previews.insert(id, Preview::Image(image));
                    }
                }
                Err(error) if letter_for(ui, message.into(), stamp).is_some() => {
                    ui.show_error(win, error.message(), tx);
                }
                Err(_) => {}
            },
        );
    }
}

/// The pictures for the editor. One that is still being decoded has no size yet and counts as
/// missing.
pub(crate) fn find_image(ui: &Ui, message: Message) -> Option<FindImage> {
    let previews = &letter(ui, message.into())?.files.previews;
    let ready: HashMap<String, Image> = previews
        .iter()
        .filter_map(|(id, preview)| match preview {
            Preview::Image(image) if image.size().is_some() => {
                Some((id.as_str().to_owned(), image.clone()))
            }
            _ => None,
        })
        .collect();
    Some(Rc::new(move |id| {
        ready.get(id).map(|image| image.pixels().clone())
    }))
}

/// What a browser calls a file's type, by its name. The engine sends one without a type as
/// "application/octet-stream".
fn media_type(path: &std::path::Path) -> &'static str {
    let extension = path.extension().and_then(|found| found.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("css") => "text/css",
        Some("csv") => "text/csv",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("eml") => "message/rfc822",
        Some("gif") => "image/gif",
        Some("gz" | "tgz") => "application/gzip",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("htm" | "html") => "text/html",
        Some("ico") => "image/x-icon",
        Some("ics") => "text/calendar",
        Some("jpeg" | "jpg") => "image/jpeg",
        Some("js" | "mjs") => "text/javascript",
        Some("json") => "application/json",
        Some("m4a") => "audio/x-m4a",
        Some("md") => "text/markdown",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("mp4") => "video/mp4",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("rtf") => "text/rtf",
        Some("svg") => "image/svg+xml",
        Some("tif" | "tiff") => "image/tiff",
        Some("txt" | "log") => "text/plain",
        Some("wav") => "audio/wav",
        Some("webm") => "video/webm",
        Some("webp") => "image/webp",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("xml") => "text/xml",
        Some("zip") => "application/zip",
        _ => "",
    }
}

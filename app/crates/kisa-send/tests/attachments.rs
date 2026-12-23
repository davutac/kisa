//! What a window may attach, and Kisa's own copies of it.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use kisa_contracts::{
    AttachmentCapability, ContentId, DraftAttachment, DraftId, PrepareAttachment, UserFile,
    WindowId,
};
use kisa_send::attachments::{
    AttachmentError, OutgoingAttachments, OwnedAttachments, load_all, recover_inline_content_ids,
};
use kisa_store::drafts::StoredDraftAttachment;
use tempfile::TempDir;
use tokio::time::advance;

const WINDOW: WindowId = WindowId(1);
const OTHER_WINDOW: WindowId = WindowId(2);
const INLINE_LIMIT: usize = 2 * 1024 * 1024;

struct Files {
    directory: TempDir,
}

impl Files {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("a temporary directory"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, contents).expect("the file is written");
        path
    }
}

fn picked(path: &Path, media_type: &str) -> UserFile {
    UserFile::from_a_file_the_user_picked_dropped_or_pasted(path.to_owned(), media_type)
        .expect("a path")
}

fn attach(windows: &OutgoingAttachments, path: &Path, media_type: &str) -> DraftAttachment {
    windows
        .authorize(WINDOW, &[picked(path, media_type)])
        .expect("the file can be attached")
        .remove(0)
}

fn stored(windows: &OutgoingAttachments, attachment: &DraftAttachment) -> StoredDraftAttachment {
    windows
        .records(WINDOW, std::slice::from_ref(attachment))
        .expect("the attachment is authorized")
        .remove(0)
}

fn to_send(attachment: &DraftAttachment) -> PrepareAttachment {
    PrepareAttachment {
        content_id: attachment.content_id.clone(),
        reference_id: attachment.reference_id.clone(),
    }
}

fn content_id(id: &str) -> ContentId {
    ContentId::new(id).expect("a content id")
}

fn refusal<T>(result: Result<T, AttachmentError>) -> String {
    match result {
        Err(AttachmentError::Refused(message)) => message.message().to_owned(),
        Err(other) => panic!("refused for another reason: {other:?}"),
        Ok(_) => panic!("it was allowed"),
    }
}

#[test]
fn a_reference_means_nothing_in_another_window_or_after_its_own_closed() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let attachment = attach(&windows, &files.write("notes.txt", "notes"), "text/plain");
    let record = stored(&windows, &attachment);
    let gone = "An attachment is no longer authorized; attach it again";

    let elsewhere = windows.records(OTHER_WINDOW, std::slice::from_ref(&attachment));
    assert_eq!(refusal(elsewhere), gone);
    assert_eq!(
        refusal(windows.prepare(OTHER_WINDOW, &[to_send(&attachment)])),
        gone
    );

    let restored = windows.restore(OTHER_WINDOW, vec![Some(record.clone())], "");
    let again = windows.restore(OTHER_WINDOW, vec![Some(record)], "");
    assert_ne!(restored[0].reference_id, attachment.reference_id);
    assert_eq!(restored, again);

    windows.window_closed(WINDOW);
    assert_eq!(
        refusal(windows.prepare(WINDOW, &[to_send(&attachment)])),
        gone
    );
}

#[test]
fn an_unreadable_record_shows_as_unavailable_and_cannot_be_sent() {
    let windows = OutgoingAttachments::default();
    let shown = windows.restore(WINDOW, vec![None], "");

    assert_eq!(
        shown[0].filename,
        "Attachment unavailable — remove and reattach"
    );
    refusal(windows.prepare(WINDOW, &[to_send(&shown[0])]));
    refusal(windows.records(WINDOW, &shown));
}

#[test]
fn a_draft_cannot_go_over_the_limits_or_name_a_file_twice() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let attachment = attach(&windows, &files.write("notes.txt", "notes"), "text/plain");
    let twice = [attachment.clone(), attachment.clone()];
    assert_eq!(
        refusal(windows.records(WINDOW, &twice)),
        "Attachment authorization is invalid"
    );

    let record = stored(&windows, &attachment);
    let large = (0..3)
        .map(|index| {
            Some(StoredDraftAttachment {
                id: format!("large-{index}"),
                size: 10_000_000,
                ..record.clone()
            })
        })
        .collect();
    let large = windows.restore(WINDOW, large, "");
    assert_eq!(
        refusal(windows.records(WINDOW, &large)),
        "Attachments can total up to 25 MB"
    );
}

#[test]
fn only_small_images_go_inline() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let path = files.write("picture", "picture");
    let inline = |attachment: DraftAttachment| DraftAttachment {
        content_id: Some(content_id("image@inline.kisa.email")),
        ..attachment
    };
    let refused = "Only JPEG, PNG, GIF, and WebP images up to 2 MB can be inserted inline";

    let injected = windows.authorize(WINDOW, &[picked(&path, "image/png\r\nX-Injected: true")]);
    assert_eq!(refusal(injected), "Attachment media type is invalid");

    let unsupported = inline(attach(&windows, &path, "image/heic"));
    assert_eq!(refusal(windows.records(WINDOW, &[unsupported])), refused);

    let large = files.write("large", vec![0; INLINE_LIMIT + 1]);
    let large = inline(attach(&windows, &large, "image/png"));
    assert_eq!(
        refusal(windows.prepare(WINDOW, &[to_send(&large)])),
        refused
    );

    let image = inline(attach(&windows, &path, "image/png"));
    let record = stored(&windows, &image);
    let restored = windows
        .restore(OTHER_WINDOW, vec![Some(record)], "")
        .remove(0);
    assert_eq!(restored.content_id, image.content_id);
    let preview = windows.inline_image_preview(OTHER_WINDOW, &restored.reference_id);
    assert_eq!(&*preview.expect("the image is shown").bytes, b"picture");
    refusal(windows.inline_image_preview(WINDOW, &restored.reference_id));
}

#[tokio::test(start_paused = true)]
async fn what_was_prepared_is_sent_once_by_its_window_within_a_minute() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let path = files.write("notes.txt", "original");
    let attachment = attach(&windows, &path, "text/plain");
    let prepare = || {
        windows
            .prepare(WINDOW, &[to_send(&attachment)])
            .expect("the file is as it was")
    };
    let expired = "Attachment authorization expired; attach the file again";

    // Undo and then Send prepares the same attachment again.
    let first = prepare();
    assert_eq!(
        &*windows.consume(WINDOW, &first).expect("it is sent")[0].bytes,
        b"original"
    );
    let second = prepare();

    fs::rename(&path, files.path("moved.txt")).expect("the file is moved");
    fs::write(&path, "replacement").expect("another takes its place");
    assert_eq!(refusal(windows.consume(OTHER_WINDOW, &second)), expired);
    assert_eq!(
        &*windows.consume(WINDOW, &second).expect("it is sent")[0].bytes,
        b"original"
    );
    assert_eq!(refusal(windows.consume(WINDOW, &second)), expired);

    fs::rename(files.path("moved.txt"), &path).expect("the file is moved back");
    let late = prepare();
    advance(Duration::from_secs(61)).await;
    assert_eq!(refusal(windows.consume(WINDOW, &late)), expired);

    let made_up = AttachmentCapability::new("made up").expect("a capability");
    assert_eq!(refusal(windows.consume(WINDOW, &[made_up])), expired);
    assert!(
        windows
            .consume(WINDOW, &[])
            .expect("nothing to send")
            .is_empty()
    );
}

#[test]
fn a_file_that_changed_or_was_replaced_is_not_sent() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let path = files.write("notes.txt", "original");
    let attachment = attach(&windows, &path, "text/plain");
    let prepare = || refusal(windows.prepare(WINDOW, &[to_send(&attachment)]));
    let refused = "Could not read attachment: notes.txt";

    let original = files.path("moved.txt");
    fs::rename(&path, &original).expect("the file is moved");
    fs::write(&path, "original").expect("a copy takes its place");
    assert_eq!(prepare(), refused);

    #[cfg(unix)]
    {
        fs::remove_file(&path).expect("the copy is removed");
        std::os::unix::fs::symlink(&original, &path).expect("a link takes its place");
        assert_eq!(prepare(), refused);

        // Opening a pipe would wait for its other end.
        fs::remove_file(&path).expect("the link is removed");
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.expect("mkfifo runs").success());
        assert_eq!(prepare(), refused);
    }

    fs::remove_file(&path).expect("what took its place is removed");
    fs::rename(&original, &path).expect("the file is moved back");
    windows
        .prepare(WINDOW, &[to_send(&attachment)])
        .expect("it is the same file again");
    fs::write(&path, "changed!").expect("the file is changed");
    set_modified(&path, 1_000_000_000_000);
    assert_eq!(prepare(), refused);
}

/// File times are stored as numbers with a fraction, which have to come back exactly.
#[test]
fn a_stored_file_is_still_recognized_after_a_restart() {
    let files = Files::new();
    let path = files.write("notes.txt", "notes");

    for step in 0..200 {
        set_modified(&path, 1_790_000_000_000_000_000 + step * 7_654_321_987_653);
        let windows = OutgoingAttachments::default();
        let attachment = attach(&windows, &path, "text/plain");
        let row = serde_json::to_string(&stored(&windows, &attachment)).expect("it is stored");
        let record = serde_json::from_str(&row).expect("it is read");

        load_all(vec![record]).expect("the file has not changed");
    }
}

fn set_modified(path: &Path, nanoseconds: u64) {
    File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_nanos(nanoseconds)))
        .expect("the time is set");
}

#[test]
fn old_drafts_get_back_which_attachment_is_which_image() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let mut record = stored(
        &windows,
        &attach(&windows, &files.write("image.png", "image"), "image/png"),
    );
    // Windows has no files of such a name.
    record.filename = r#"a "b".png"#.into();
    let html = r#"<img src="cid:one@kisa" alt="a &quot;b&quot;.png"><img alt='a "b".png' src='cid:two@kisa'>
        <img src="cid:one@kisa" alt="a &quot;b&quot;.png"><img src="cid:three@kisa" alt="other.png">"#;

    let recovered = recover_inline_content_ids(html, vec![record.clone(), record.clone(), record]);
    let ids: Vec<_> = recovered
        .into_iter()
        .map(|record| record.content_id)
        .collect();
    assert_eq!(
        ids,
        [
            Some(content_id("one@kisa")),
            Some(content_id("two@kisa")),
            None
        ]
    );
}

// ---------------------------------------------------------------- Kisa's copies

fn draft(id: &str) -> DraftId {
    DraftId::new(id).expect("a draft id")
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    fs::metadata(path).expect("it exists").permissions().mode() & 0o777
}

#[test]
fn a_copy_is_private_and_outlives_the_original() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let owned = OwnedAttachments::new(&files.path("app-data"));
    let path = files.write("notes.txt", "hello");
    let record = stored(&windows, &attach(&windows, &path, "text/plain"));

    let adoption = owned
        .adopt(&draft("1"), vec![record])
        .expect("it is copied");
    let copy = adoption.attachments[0].clone();
    assert!(copy.is_app_owned);
    #[cfg(unix)]
    {
        let path = Path::new(&copy.path);
        assert_eq!(mode(path), 0o600);
        assert_eq!(mode(path.parent().expect("a directory")), 0o700);
    }

    fs::remove_file(path).expect("the original is removed");
    let loaded = load_all(vec![copy.clone()]).expect("the copy is read");
    assert_eq!(
        (&*loaded[0].bytes, &*loaded[0].filename),
        (&b"hello"[..], "notes.txt")
    );

    // Saving the draft again keeps the copy, and another draft gets its own.
    let again = owned
        .adopt(&draft("1"), vec![copy.clone()])
        .expect("it is kept");
    assert!(again.created.is_empty());
    let other = owned
        .adopt(&draft("2"), vec![copy.clone()])
        .expect("it is copied");
    assert_ne!(other.attachments[0].path, copy.path);

    owned.delete(std::slice::from_ref(&copy));
    assert_eq!(load_all(vec![copy]).err(), Some(AttachmentError::Missing));
    load_all(other.attachments).expect("the other draft's copy is still there");
}

#[test]
fn a_draft_whose_attachments_cannot_all_be_copied_leaves_none_behind() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let owned = OwnedAttachments::new(&files.path("app-data"));
    let records = ["first", "second"].map(|name| {
        let path = files.write(name, name);
        stored(&windows, &attach(&windows, &path, "text/plain"))
    });
    fs::remove_file(files.path("second")).expect("the second is removed");

    assert!(owned.adopt(&draft("1"), records.to_vec()).is_err());
    let left = fs::read_dir(files.path("app-data/attachments/drafts")).expect("the directory");
    assert_eq!(left.count(), 0);
}

#[test]
fn cleaning_up_deletes_unused_copies_and_nothing_else() {
    let files = Files::new();
    let windows = OutgoingAttachments::default();
    let owned = OwnedAttachments::new(&files.path("app-data"));
    let [kept, orphan] = ["kept", "orphan"].map(|name| {
        let path = files.write(name, name);
        let record = stored(&windows, &attach(&windows, &path, "text/plain"));
        owned
            .adopt(&draft(name), vec![record])
            .expect("it is copied")
            .attachments
    });
    // Rows that claim to own the user's files, plainly and through a detour.
    let claimed = stored(
        &windows,
        &attach(&windows, &files.path("kept"), "text/plain"),
    );
    let copy = Path::new(&kept[0].path);
    let directory = copy.parent().expect("a directory").display();
    let detour = format!("{directory}/../../../../kept");
    let claims = [claimed.path.clone(), detour].map(|path| StoredDraftAttachment {
        is_app_owned: true,
        path,
        ..claimed.clone()
    });

    owned.delete(&claims);
    owned.delete_not_retained(&claims, &[]);
    owned.delete_orphans(&kept);

    assert!(files.path("kept").exists());
    assert!(copy.exists());
    assert!(!Path::new(&orphan[0].path).exists());

    owned.delete_draft(&draft("kept"));
    assert!(!copy.exists());
}

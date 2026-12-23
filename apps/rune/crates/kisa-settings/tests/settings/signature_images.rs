use std::fs;
use std::io::Cursor;
use std::num::NonZeroU32;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use kisa_contracts::{
    AccountSettings, AccountSettingsUpdate, ContentId, DraftDiscard, DraftId, DraftInput,
    DraftKind, EmailSignature, HtmlAndText, Reply, SignatureAssetId, SignatureImage,
    SignatureImageFrame, SignatureImageSize, SignatureImageSource, SignatureVariant,
    StagedSignatureImage, StructuredSignature, UserFile, WindowId,
};
use kisa_settings::AccountSettingsService;
use kisa_shared::signature::signature_snapshot;
use kisa_store::drafts::{discard_draft, save_draft};

use crate::support::{Fixture, account};

const WINDOW: WindowId = WindowId(7);
const WORK: &str = "work@example.com";
const PERSONAL: &str = "personal@example.com";

fn service(fixture: &Fixture) -> AccountSettingsService {
    AccountSettingsService::new(fixture.db.clone(), fixture.sink())
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = RgbaImage::from_pixel(width, height, Rgba([40, 120, 220, 255]));
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::from(picture)
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("a PNG");
    bytes.into_inner()
}

async fn stage(
    settings: &AccountSettingsService,
    fixture: &Fixture,
    name: &str,
    contents: &[u8],
) -> Reply<StagedSignatureImage> {
    let path = fixture.directory.path().join(name);
    fs::write(&path, contents).expect("the file is written");
    let file = UserFile::from_a_file_the_user_picked_dropped_or_pasted(path, "").expect("a path");

    settings.stage_signature_image(WINDOW, file).await
}

fn signature(frame: SignatureImageFrame, asset_id: &str) -> StructuredSignature {
    let side = NonZeroU32::new(56).expect("not zero");

    StructuredSignature {
        image: Some(SignatureImage {
            alt: "Work".into(),
            asset_id: SignatureAssetId::new(asset_id).expect("an id"),
            content_id: ContentId::new("preview@signature.kisa.email").expect("an id"),
            frame,
            height: side,
            href: None,
            size: SignatureImageSize::Md,
            width: side,
        }),
        name: "Work Name".into(),
        ..StructuredSignature::default()
    }
}

fn update(
    account_id: &str,
    signature: StructuredSignature,
    image: Option<SignatureImageSource>,
) -> AccountSettingsUpdate {
    AccountSettingsUpdate::Signature {
        account_id: account(account_id),
        signature: EmailSignature::Structured(signature),
        image,
    }
}

fn saved(settings: &[AccountSettings], account_id: &str) -> StructuredSignature {
    let found = settings
        .iter()
        .find(|settings| settings.account_id == account_id)
        .expect("the account has settings");

    match &found.email_signature {
        EmailSignature::Structured(signature) => signature.clone(),
        EmailSignature::Freeform(_) => panic!("a structured signature"),
    }
}

/// Uploads a picture and saves it with the work account's signature.
async fn save_work_signature(
    settings: &AccountSettingsService,
    fixture: &Fixture,
) -> StructuredSignature {
    let staged = stage(settings, fixture, "avatar.png", &png(300, 180))
        .await
        .expect("staged");
    let update = update(
        WORK,
        signature(SignatureImageFrame::Circle, staged.stage_id.as_str()),
        Some(SignatureImageSource::Staged {
            stage_id: staged.stage_id,
        }),
    );

    saved(&settings.update(WINDOW, update).await.expect("saved"), WORK)
}

fn asset_id(signature: &StructuredSignature) -> SignatureAssetId {
    signature.image.as_ref().expect("an image").asset_id.clone()
}

#[tokio::test]
async fn draws_a_circle_at_twice_its_size_with_transparent_corners() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let signature = save_work_signature(&settings, &fixture).await;
    let preview = settings
        .signature_image_preview(
            account(WORK),
            asset_id(&signature),
            SignatureVariant::Rendered,
        )
        .await
        .expect("loaded");

    assert_eq!((preview.width.get(), preview.height.get()), (56, 56));
    let drawn = image::load_from_memory(&preview.bytes)
        .expect("a picture")
        .into_rgba8();
    assert_eq!(drawn.dimensions(), (112, 112));
    assert_eq!(drawn.get_pixel(0, 0).0[3], 0);
    assert_eq!(drawn.get_pixel(56, 56).0, [40, 120, 220, 255]);
}

#[tokio::test]
async fn an_svg_cannot_bring_a_file_from_the_disk() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let private = fixture.directory.path().join("private.png");
    fs::write(&private, png(10, 10)).expect("the file is written");
    let svg = |href: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
                 width="10" height="10"><image width="10" height="10" xlink:href="{href}"/></svg>"#
        )
    };

    for href in [
        private.to_str().expect("a text path").to_owned(),
        format!("file://{}", private.display()),
        "private.png".to_owned(),
    ] {
        let staged = stage(&settings, &fixture, "logo.svg", svg(&href).as_bytes())
            .await
            .expect("staged");
        let drawn = image::load_from_memory(&staged.preview_bytes)
            .expect("a picture")
            .into_rgba8();
        assert_eq!(drawn.dimensions(), (400, 400));
        assert!(drawn.pixels().all(|pixel| pixel.0[3] == 0));
    }
}

#[tokio::test]
async fn refuses_what_is_not_an_image() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let refused = stage(&settings, &fixture, "a.png", b"not an image").await;
    assert_eq!(
        refused.expect_err("refused").message(),
        "Use a PNG, JPEG, WebP, GIF, or SVG image"
    );

    let refused = stage(&settings, &fixture, "a.png", b"").await;
    assert_eq!(
        refused.expect_err("refused").message(),
        "Choose an image up to 10 MB"
    );
}

#[tokio::test]
async fn only_the_window_that_uploaded_an_image_can_use_it_and_only_while_open() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let staged = stage(&settings, &fixture, "avatar.png", &png(200, 200))
        .await
        .expect("staged");
    let update = update(
        WORK,
        signature(SignatureImageFrame::Circle, staged.stage_id.as_str()),
        Some(SignatureImageSource::Staged {
            stage_id: staged.stage_id,
        }),
    );
    let expired = "The selected image expired; please choose it again";

    let refused = settings.update(WindowId(99), update.clone()).await;
    assert_eq!(refused.expect_err("refused").message(), expired);

    settings.window_closed(WINDOW);
    let refused = settings.update(WINDOW, update).await;
    assert_eq!(refused.expect_err("refused").message(), expired);
    assert_eq!(settings.list().await.expect("listed"), []);
}

#[tokio::test]
async fn a_draft_keeps_the_picture_it_was_written_with() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let first = save_work_signature(&settings, &fixture).await;
    let first_id = asset_id(&first);
    let account_id = account(WORK);
    let draft_id = DraftId::new("draft-with-signature").expect("an id");
    let snapshot = signature_snapshot(&account_id, &EmailSignature::Structured(first.clone()));
    assert_eq!(
        snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.image_asset_id.clone()),
        Some(first_id.clone())
    );
    let draft = DraftInput {
        account_id: Some(account_id.clone()),
        attachments: vec![],
        bcc: vec![],
        body: HtmlAndText {
            html: "<p>Hello</p>".into(),
            text: "Hello".into(),
        },
        cc: vec![],
        id: draft_id.clone(),
        kind: DraftKind::New,
        message_id: None,
        signature: snapshot,
        signature_removed: false,
        subject: "Hi".into(),
        thread_id: None,
        to: vec!["friend@example.com".into()],
    };
    save_draft(&fixture.db, &draft, vec![])
        .await
        .expect("saved");

    // Saving without changing the picture keeps its row.
    let unchanged = StructuredSignature {
        name: "New Name".into(),
        ..first.clone()
    };
    let settings_now = settings
        .update(WINDOW, update(WORK, unchanged, None))
        .await
        .expect("saved");
    assert_eq!(asset_id(&saved(&settings_now, WORK)), first_id);
    assert_eq!(fixture.pictures(WORK).await.len(), 1);

    let mut reshaped = first;
    reshaped.image.as_mut().expect("an image").frame = SignatureImageFrame::Rounded;
    let settings_now = settings
        .update(WINDOW, update(WORK, reshaped, None))
        .await
        .expect("saved");
    let second_id = asset_id(&saved(&settings_now, WORK));
    assert_ne!(second_id, first_id);
    assert_eq!(fixture.pictures(WORK).await.len(), 2);

    let discard = DraftDiscard {
        account_id: Some(account_id),
        draft_id,
        preserve_attachments: false,
    };
    discard_draft(&fixture.db, &discard)
        .await
        .expect("discarded");
    assert_eq!(fixture.pictures(WORK).await, [second_id.as_str()]);
}

#[tokio::test]
async fn copies_a_picture_to_another_account_and_keeps_the_two_apart() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let work = save_work_signature(&settings, &fixture).await;
    let copy = update(
        PERSONAL,
        work.clone(),
        Some(SignatureImageSource::Copy {
            asset_id: asset_id(&work),
            source_account_id: account(WORK),
        }),
    );
    let settings_now = settings.update(WINDOW, copy).await.expect("copied");
    let personal_id = asset_id(&saved(&settings_now, PERSONAL));
    assert_ne!(personal_id, asset_id(&work));

    // An id is only good for its own account.
    let refused = settings
        .signature_image_preview(
            account(PERSONAL),
            asset_id(&work),
            SignatureVariant::Rendered,
        )
        .await;
    assert_eq!(
        refused.expect_err("refused").message(),
        "Signature image is no longer available"
    );

    settings
        .update(WINDOW, update(WORK, StructuredSignature::default(), None))
        .await
        .expect("cleared");
    assert_eq!(fixture.pictures(WORK).await, Vec::<String>::new());
    assert_eq!(fixture.pictures(PERSONAL).await, [personal_id.as_str()]);

    settings
        .forget_account(&account(PERSONAL))
        .await
        .expect("forgotten");
    assert_eq!(fixture.pictures(PERSONAL).await, Vec::<String>::new());
    let left = settings.list().await.expect("listed");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].email_signature, EmailSignature::default());
}

#[tokio::test]
async fn changing_one_setting_leaves_the_others() {
    let fixture = Fixture::new().await;
    let settings = service(&fixture);
    let account_id = account(WORK);
    save_work_signature(&settings, &fixture).await;

    for update in [
        AccountSettingsUpdate::Categorization {
            account_id: account_id.clone(),
            enabled: true,
        },
        AccountSettingsUpdate::Notifications {
            account_id: account_id.clone(),
            enabled: false,
        },
    ] {
        settings.update(WINDOW, update).await.expect("saved");
    }

    let listed = settings.list().await.expect("listed");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].categorization_enabled);
    assert!(!listed[0].notifications_enabled);
    assert!(listed[0].show_system_labels);
    assert_eq!(saved(&listed, WORK).name, "Work Name");
    assert!(
        settings
            .is_categorization_enabled(&account_id)
            .await
            .expect("read")
    );
    assert!(
        !settings
            .is_categorization_enabled(&account(PERSONAL))
            .await
            .expect("read")
    );
}

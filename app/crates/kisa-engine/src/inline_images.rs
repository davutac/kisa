//! Showing the images a message carries for its own text.

use std::collections::{HashMap, HashSet};

use kisa_contracts::ThreadMessage;
use kisa_db::Lane;
use kisa_html::{
    InlineImageCandidate, fill_inline_images, is_inline_image_media_type, normalize_content_id,
    select_inline_images, to_image_data_url,
};
use kisa_mail::MailError;
use kisa_mail::attachments::fetch_attachment;
use kisa_mail::store::MailAccount;
use kisa_store::inline_images::{
    InlineImage, InlineImagePart, KeptInlineImage, mark_inline_images_used, read_inline_images,
    save_inline_images,
};
use kisa_store::reads::MessageSource;

use crate::Engine;
use crate::error::EngineError;

/// An image part a message's body points at with a `cid:` url.
struct Wanted {
    content_id: String,
    message: usize,
    part: InlineImagePart,
}

impl Engine {
    /// Replaces `cid:` references with the images they name: kept ones from the cache, and with
    /// `fetch_missing` the rest from the server, which are then kept. Answers how many the cache
    /// lacked.
    ///
    /// An image that cannot be fetched leaves its dead reference rather than failing the
    /// conversation, and the cache failing only costs a fetch.
    pub(crate) async fn show_inline_images(
        &self,
        account: &MailAccount,
        sources: &[MessageSource],
        messages: &mut Vec<ThreadMessage>,
        fetch_missing: bool,
    ) -> Result<usize, EngineError> {
        let wanted = wanted_images(sources, messages);

        if wanted.is_empty() {
            return Ok(0);
        }

        let mut images = self.kept_images(account, &wanted).await;
        let missing: Vec<InlineImagePart> = wanted
            .iter()
            .filter(|image| !images.contains_key(&image.part))
            .map(|image| image.part.clone())
            .collect();
        let missing_count = missing.len();

        if fetch_missing && !missing.is_empty() {
            let fetched = self.fetch_images(account, missing).await;

            if !fetched.is_empty()
                && save_inline_images(
                    self.db(),
                    Lane::Foreground,
                    &account.account_id,
                    fetched.clone(),
                )
                .await
                .is_err()
            {
                tracing::warn!("Could not keep inline images");
            }

            images.extend(fetched.into_iter().map(|image| (image.part.clone(), image)));
        }

        if !images.is_empty() {
            let mut shown = std::mem::take(messages);
            // Megabytes of text to encode and search, off the threads that serve connections.
            *messages = tokio::task::spawn_blocking(move || {
                fill_messages(&mut shown, &wanted, &images);

                shown
            })
            .await
            .map_err(|_| EngineError::Unforeseen)?;
        }

        Ok(missing_count)
    }

    async fn kept_images(
        &self,
        account: &MailAccount,
        wanted: &[Wanted],
    ) -> HashMap<InlineImagePart, InlineImage> {
        let message_ids: Vec<_> = wanted
            .iter()
            .map(|image| image.part.message_id.clone())
            .collect();
        let kept = read_inline_images(self.db(), &account.account_id, message_ids.clone())
            .await
            .unwrap_or_default();
        let now = self.now();

        if kept.values().any(|image| image.is_use_stale(now)) {
            // Not recorded, they are cleared earlier than they should be, and fetched again.
            let _ = mark_inline_images_used(
                self.db(),
                Lane::Foreground,
                &account.account_id,
                message_ids,
            )
            .await;
        }

        kept.into_iter()
            .map(|(part, KeptInlineImage { image, .. })| (part, image))
            .collect()
    }

    /// The parts that turn out to be images. One that is not, or that fails, is tried again when
    /// the conversation is opened again.
    async fn fetch_images(
        &self,
        account: &MailAccount,
        parts: Vec<InlineImagePart>,
    ) -> Vec<InlineImage> {
        let mut images = Vec::new();

        let Ok(mut session) = self.foreground_session(account).await else {
            return images;
        };
        let mut ended = Ok(());

        for part in parts {
            match fetch_attachment(&mut session.scope(), &part.message_id, &part.section).await {
                Ok(Some(found)) if is_inline_image_media_type(&found.media_type) => {
                    images.push(InlineImage {
                        bytes: found.bytes,
                        media_type: found.media_type,
                        part,
                    });
                }
                Ok(_) => {}
                Err(
                    failure @ (MailError::Auth { .. }
                    | MailError::Connection { .. }
                    | MailError::Throttled { .. }),
                ) => {
                    // The others would fail with it, or make a busy server busier.
                    ended = Err(failure);
                    break;
                }
                Err(_) => {}
            }
        }

        let _ = session.finish(ended).await;

        images
    }
}

fn wanted_images(sources: &[MessageSource], messages: &[ThreadMessage]) -> Vec<Wanted> {
    let mut wanted = Vec::new();

    for (index, (source, message)) in sources.iter().zip(messages).enumerate() {
        let Some(html) = &message.body.html else {
            continue;
        };
        let candidates: Vec<InlineImageCandidate<'_>> = source
            .attachments
            .iter()
            .map(|attachment| InlineImageCandidate {
                content_id: attachment.content_id.as_deref(),
                media_type: &attachment.media_type,
                size: attachment.size,
            })
            .collect();

        for selected in select_inline_images(html, &candidates) {
            let attachment = &source.attachments[selected];

            wanted.push(Wanted {
                content_id: normalize_content_id(
                    attachment.content_id.as_deref().unwrap_or_default(),
                ),
                message: index,
                part: InlineImagePart {
                    message_id: message.id.clone(),
                    section: attachment.section.clone(),
                },
            });
        }
    }

    wanted
}

/// Images shown in the text are no longer listed as attachments.
fn fill_messages(
    messages: &mut [ThreadMessage],
    wanted: &[Wanted],
    images: &HashMap<InlineImagePart, InlineImage>,
) {
    for (index, message) in messages.iter_mut().enumerate() {
        let mut data_urls = HashMap::new();
        let mut shown_sections = HashSet::new();

        for image in wanted.iter().filter(|image| image.message == index) {
            if let Some(found) = images.get(&image.part)
                && let Some(data_url) = to_image_data_url(&found.media_type, &found.bytes)
            {
                data_urls.insert(image.content_id.clone(), data_url);
                shown_sections.insert(image.part.section.as_str());
            }
        }

        if data_urls.is_empty() {
            continue;
        }

        if let Some(html) = &mut message.body.html {
            *html = fill_inline_images(html, &data_urls).into_owned();
        }

        message.attachments.retain(|attachment| {
            attachment
                .part_id
                .as_deref()
                .is_none_or(|section| !shown_sections.contains(section))
        });
    }
}

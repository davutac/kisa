# Attachments

## Received mail

The cache holds attachment metadata. Opening a file requires a server copy of the message
unless the preview has already loaded it. Inline images used by the
[message body](mail-engine.md#bodies) have a separate cache.

[`kisa-services`](../../app/crates/kisa-services/src/attachments.rs) looks up the account,
message and MIME section in the cache. It uses the part ID when available and the attachment
ID otherwise. The cached record supplies the sanitized filename, media type and size.
Kisa checks both the declared and downloaded sizes against a 50,000,000-byte limit.

- **Images and PDFs** open in a separate window. Its `AttachmentPreviewService` can load and
  save that one attachment. Both operations share the downloaded bytes in memory. Rune
  [draws PDF pages](../../app/crates/kisa-ui/src/preview/pages.rs) near the viewport off the
  UI thread and releases distant page images.
- **Other files** open the system save dialog first. Cancelling leaves the file on the server
  without downloading it. The preview's Download action uses the same dialog.
- **Filenames** lose path components, control characters and bidirectional overrides. The
  visible type label uses the extension first so a misleading MIME type cannot hide it.
- **Saved files** get a download mark where supported, `com.apple.quarantine` on macOS and
  `Zone.Identifier` on Windows. Failure to add the mark leaves the saved file in place.

## Outgoing mail

[`kisa-send`](../../app/crates/kisa-send/src/attachments) records the identity of a file
selected for a message. The composer refers to it by a window-specific reference.
Preparing a send reopens and checks the file. The resulting single-use capability keeps
the file open for up to 60 seconds. A message can have up to 100 attachments totaling
25,000,000 bytes.

An ordinary [draft](mail-drafts.md) can still depend on the original file. Scheduling
[copies the files](scheduled-mail.md#attachments) so delivery can proceed after the originals move.

Dropping or pasting JPEG, PNG, GIF or WebP files into the text can insert inline images.
The limits are 2 MiB per image and 8 MiB per message. Other files and images that exceed
the inline budget go into the attachment list. The HTML refers to inline parts by `cid:`,
so saving the draft does not embed their bytes in the body.

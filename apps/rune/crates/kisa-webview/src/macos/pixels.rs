//! Pictures from WebKit as plain pixels Rune can draw.

use objc2_app_kit::NSImage;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};

use crate::snapshot::Snapshot;

/// Four bytes a pixel. A picture past this is a fault, not a message.
const MAX_BYTES: usize = 512 * 1024 * 1024;

/// `area` is the part of the message pictured, in Rune's points.
pub(super) fn read(image: &NSImage, area: CGRect) -> Option<Snapshot> {
    // SAFETY: null asks for the image's own size, and no hints are given.
    let image =
        unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    let (width, height) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
    let bytes = width.checked_mul(height)?.checked_mul(4)?;

    if bytes == 0 || bytes > MAX_BYTES {
        return None;
    }

    let mut rgba = vec![0_u8; bytes];
    // SAFETY: the name is a constant of CoreGraphics.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    // SAFETY: the buffer holds `height` rows of `width * 4` bytes and outlives the context, which
    // is dropped at the end of this block.
    unsafe {
        let context = CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )?;
        CGContext::draw_image(
            Some(&context),
            CGRect::new(
                CGPoint::new(0.0, 0.0),
                CGSize::new(width as f64, height as f64),
            ),
            Some(&image),
        );
    }

    unmultiply(&mut rgba);

    Some(Snapshot::new(
        [
            area.origin.x as f32,
            area.origin.y as f32,
            area.size.width as f32,
            area.size.height as f32,
        ],
        [width as u32, height as u32],
        rgba,
    ))
}

/// CoreGraphics multiplies colour by opacity. Rune's images expect it unmultiplied.
fn unmultiply(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);

        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

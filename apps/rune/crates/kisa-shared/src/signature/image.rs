use std::num::NonZeroU32;

use kisa_contracts::{SignatureImageFrame, SignatureImageSize};

/// The size, in pixels, to show an image of `width` by `height` at. Portraits fill a square of a
/// fixed size; a logo keeps its proportions and is never enlarged.
pub fn signature_image_size(
    width: u32,
    height: u32,
    frame: SignatureImageFrame,
    size: SignatureImageSize,
) -> (NonZeroU32, NonZeroU32) {
    if frame != SignatureImageFrame::Logo {
        let side = pixels(match size {
            SignatureImageSize::Sm => 40.0,
            SignatureImageSize::Md => 56.0,
            SignatureImageSize::Lg => 72.0,
        });

        return (side, side);
    }

    let (max_width, max_height) = match size {
        SignatureImageSize::Sm => (160.0, 32.0),
        SignatureImageSize::Md => (200.0, 44.0),
        SignatureImageSize::Lg => (240.0, 56.0),
    };
    let width = f64::from(width.max(1));
    let height = f64::from(height.max(1));
    let scale = (max_width / width).min(max_height / height).min(1.0);

    (pixels(width * scale), pixels(height * scale))
}

/// Rounded, and large enough to be seen.
fn pixels(length: f64) -> NonZeroU32 {
    const SMALLEST: NonZeroU32 = NonZeroU32::new(16).expect("16 is not zero");

    NonZeroU32::new(length.round() as u32).map_or(SMALLEST, |length| length.max(SMALLEST))
}

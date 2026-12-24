//! The logo a sender's domain publishes. The engine fetched and checked it; it arrives as a data URL.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_contracts::SenderBrand;
use rune::{Image, ImageCache};

/// As drawn, on the sharpest screen.
const SIDE: f32 = 32.0;
const SCALE: f32 = 3.0;

/// `None` for anything but an image in base64. One that turns out not to decode draws nothing.
pub fn logo(images: &ImageCache, brand: &SenderBrand) -> Option<Image> {
    let data = brand.image_data_url.strip_prefix("data:image/")?;
    let (_, data) = data.split_once(";base64,")?;
    let bytes = STANDARD.decode(data).ok()?;
    Some(images.load_scaled(bytes, SIDE, SCALE))
}

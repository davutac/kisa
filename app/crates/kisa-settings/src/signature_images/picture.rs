//! Turning an uploaded file into the two pictures that are stored: the source, for later changes
//! of shape and size, and the one recipients get.
//!
//! Everything here is slow; call it off the UI thread and the runtime's own threads.

use std::io::Cursor;
use std::num::NonZeroU32;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::imageops;
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, ImageResult, Limits, Rgba, Rgba32FImage,
    RgbaImage,
};
use kisa_contracts::{SignatureImageFrame, SignatureImageSize};
use kisa_shared::signature::signature_image_size;
use moxcms::{ColorProfile, Layout, TransformOptions};
use resvg::{tiny_skia, usvg};

pub(super) const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;
pub(super) const WRONG_SIZE: &str = "Choose an image up to 10 MB";
const NOT_AN_IMAGE: &str = "Use a PNG, JPEG, WebP, GIF, or SVG image";
const NOT_PROCESSED: &str = "Could not process that image";
const NOT_PREPARED: &str = "Could not prepare the signature image";

const MAX_SOURCE_SIDE: u32 = 400;
const MAX_RENDERED_BYTES: usize = 150 * 1024;
const MAX_INPUT_PIXELS: u64 = 16_777_216;
/// Room for [`MAX_INPUT_PIXELS`] at 16 bits a channel, and the decoder's own copy.
const MAX_DECODE_BYTES: u64 = MAX_INPUT_PIXELS * 16;
/// In the points the image is shown at.
const ROUNDED_CORNER: f32 = 10.0;
const JPEG_QUALITY: u8 = 86;

/// A PNG in sRGB without metadata, at most 400 pixels a side.
pub(super) struct Source {
    pub bytes: Vec<u8>,
    pub width: NonZeroU32,
    pub height: NonZeroU32,
}

/// What recipients get: twice the size it is shown at, with the frame's corners already cut, since
/// some mail apps ignore `border-radius`.
pub(super) struct Rendered {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    /// The size to show it at.
    pub width: NonZeroU32,
    pub height: NonZeroU32,
}

impl Rendered {
    pub fn extension(&self) -> &'static str {
        if self.media_type == "image/jpeg" {
            "jpg"
        } else {
            "png"
        }
    }
}

pub(super) fn normalize(file: &[u8]) -> Result<Source, &'static str> {
    if file.is_empty() || file.len() as u64 > MAX_UPLOAD_BYTES {
        return Err(WRONG_SIZE);
    }

    let picture = match svg_text(file) {
        Some(text) => draw_svg(text)?,
        None => fit_inside(decode(file)?, MAX_SOURCE_SIDE, MAX_SOURCE_SIDE),
    };
    let side = |length| NonZeroU32::new(length).ok_or(NOT_PROCESSED);

    Ok(Source {
        width: side(picture.width())?,
        height: side(picture.height())?,
        bytes: to_png(&picture).map_err(|_| NOT_PROCESSED)?,
    })
}

pub(super) fn size(source: &[u8]) -> Option<(NonZeroU32, NonZeroU32)> {
    let (width, height) = ImageReader::with_format(Cursor::new(source), ImageFormat::Png)
        .into_dimensions()
        .ok()?;

    NonZeroU32::new(width).zip(NonZeroU32::new(height))
}

/// Draws a normalized source as recipients get it.
pub(super) fn render(
    source: &[u8],
    frame: SignatureImageFrame,
    size: SignatureImageSize,
) -> Result<Rendered, &'static str> {
    let picture = image::load_from_memory_with_format(source, ImageFormat::Png)
        .map_err(|_| NOT_PREPARED)?
        .into_rgba8();
    let (width, height) = signature_image_size(picture.width(), picture.height(), frame, size);

    // A picture too heavy at twice its size goes out at its plain size.
    for scale in [2, 1] {
        let (pixel_width, pixel_height) = (width.get() * scale, height.get() * scale);
        let corner = match frame {
            SignatureImageFrame::Logo => None,
            SignatureImageFrame::Circle => Some(pixel_width as f32 / 2.0),
            SignatureImageFrame::Rounded => Some(ROUNDED_CORNER * scale as f32),
        };
        let drawn = match corner {
            None => fit_inside(picture.clone(), pixel_width, pixel_height),
            Some(corner) => {
                let mut drawn = cover(&picture, pixel_width, pixel_height);
                cut_corners(&mut drawn, corner);
                drawn
            }
        };

        let png = to_png(&drawn).map_err(|_| NOT_PREPARED)?;

        if png.len() <= MAX_RENDERED_BYTES {
            return Ok(Rendered {
                bytes: png,
                media_type: "image/png",
                width,
                height,
            });
        }

        if is_opaque(&drawn) {
            let jpeg = to_jpeg(&drawn).map_err(|_| NOT_PREPARED)?;

            if jpeg.len() <= MAX_RENDERED_BYTES {
                return Ok(Rendered {
                    bytes: jpeg,
                    media_type: "image/jpeg",
                    width,
                    height,
                });
            }
        }
    }

    Err("Signature image is too large even after resizing")
}

/// The first frame, upright and in sRGB.
fn decode(file: &[u8]) -> Result<RgbaImage, &'static str> {
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .map_err(|_| NOT_AN_IMAGE)?;
    let known = matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)
    );

    if !known {
        return Err(NOT_AN_IMAGE);
    }

    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| NOT_AN_IMAGE)?;
    let (width, height) = decoder.dimensions();

    // The header alone tells, so a small file cannot unpack into gigabytes.
    if u64::from(width) * u64::from(height) > MAX_INPUT_PIXELS {
        return Err(NOT_AN_IMAGE);
    }

    let orientation = decoder.orientation().ok();
    let profile = decoder.icc_profile().ok().flatten();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| NOT_PROCESSED)?;

    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }

    let picture = picture.into_rgba8();

    // A damaged profile, or one of another kind of colour, leaves the colours as they are.
    Ok(profile
        .and_then(|profile| to_srgb(&picture, &profile))
        .unwrap_or(picture))
}

fn to_srgb(picture: &RgbaImage, profile: &[u8]) -> Option<RgbaImage> {
    let transform = ColorProfile::new_from_slice(profile)
        .ok()?
        .create_transform_8bit(
            Layout::Rgba,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            TransformOptions::default(),
        )
        .ok()?;
    let mut converted = vec![0; picture.as_raw().len()];
    transform.transform(picture.as_raw(), &mut converted).ok()?;

    RgbaImage::from_raw(picture.width(), picture.height(), converted)
}

/// The file as text if it is an SVG.
fn svg_text(file: &[u8]) -> Option<&str> {
    let start = &file[..file.len().min(1000)];

    if !start.windows(4).any(|bytes| bytes == b"<svg") {
        return None;
    }

    std::str::from_utf8(file).ok()
}

/// An SVG has no size in pixels of its own, so it is drawn as large as a source may be.
fn draw_svg(text: &str) -> Result<RgbaImage, &'static str> {
    // Reads the system's fonts only once there is text to draw.
    let fonts = usvg::FontdbResolver::system();
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            // By default a picture named inside the SVG is read from disk, and this one goes out
            // by mail.
            resolve_string: Box::new(|_, _, _| None),
            ..usvg::ImageHrefResolver::default()
        },
        font: &fonts,
    };
    let tree = usvg::Tree::from_str(text, &usvg::Options::default(), &resolvers)
        .map_err(|_| NOT_AN_IMAGE)?;
    let size = tree.size();
    let scale = MAX_SOURCE_SIDE as f32 / size.width().max(size.height());
    let pixels = |length: f32| ((length * scale).round() as u32).clamp(1, MAX_SOURCE_SIDE);
    let (width, height) = (pixels(size.width()), pixels(size.height()));
    let mut canvas = tiny_skia::Pixmap::new(width, height).ok_or(NOT_PROCESSED)?;
    let fit = tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, fit, &mut canvas.as_mut());

    let pixels = canvas
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();

    RgbaImage::from_raw(width, height, pixels).ok_or(NOT_PROCESSED)
}

/// As large as fits, in proportion, and never enlarged.
fn fit_inside(picture: RgbaImage, max_width: u32, max_height: u32) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let scale =
        (f64::from(max_width) / f64::from(width)).min(f64::from(max_height) / f64::from(height));

    if scale >= 1.0 {
        return picture;
    }

    let pixels = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);

    resize(&picture, pixels(width), pixels(height))
}

/// Fills the size, cutting off what is left over on either side equally.
fn cover(picture: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let scale = (f64::from(width) / f64::from(picture.width()))
        .max(f64::from(height) / f64::from(picture.height()));
    let kept =
        |length: u32, whole: u32| ((f64::from(length) / scale).round() as u32).clamp(1, whole);
    let kept_width = kept(width, picture.width());
    let kept_height = kept(height, picture.height());
    let middle = imageops::crop_imm(
        picture,
        (picture.width() - kept_width) / 2,
        (picture.height() - kept_height) / 2,
        kept_width,
        kept_height,
    )
    .to_image();

    resize(&middle, width, height)
}

/// Resizes with colours weighted by their opacity, so that the colour a transparent pixel happens
/// to have does not bleed into the edges.
fn resize(picture: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if picture.dimensions() == (width, height) {
        return picture.clone();
    }

    // Blocks of pixels are averaged first while that still leaves twice what is needed: the slow
    // filter then never sees a whole photo.
    let block = (picture.width() / width).min(picture.height() / height) / 2;
    let weighted = shrink_weighted(picture, block.max(1));
    let resized = imageops::resize(&weighted, width, height, imageops::FilterType::Lanczos3);
    let mut result = RgbaImage::new(width, height);

    for (result, pixel) in result.pixels_mut().zip(resized.pixels()) {
        let [red, green, blue, alpha] = pixel.0;

        if alpha > 0.0 {
            *result = Rgba(
                [red / alpha, green / alpha, blue / alpha, alpha]
                    .map(|channel| (channel * 255.0).round().clamp(0.0, 255.0) as u8),
            );
        }
    }

    result
}

/// Averages blocks of `block` by `block` pixels, each colour multiplied by its opacity.
fn shrink_weighted(picture: &RgbaImage, block: u32) -> Rgba32FImage {
    let width = picture.width().div_ceil(block);
    let mut sums = vec![[0_u64; 5]; width as usize * picture.height().div_ceil(block) as usize];

    for (y, row) in picture
        .as_raw()
        .chunks_exact(picture.width() as usize * 4)
        .enumerate()
    {
        let start = y / block as usize * width as usize;

        for (pixels, sum) in row.chunks(block as usize * 4).zip(&mut sums[start..]) {
            for pixel in pixels.as_chunks::<4>().0 {
                let alpha = u64::from(pixel[3]);
                sum[0] += u64::from(pixel[0]) * alpha;
                sum[1] += u64::from(pixel[1]) * alpha;
                sum[2] += u64::from(pixel[2]) * alpha;
                sum[3] += alpha;
                sum[4] += 1;
            }
        }
    }

    Rgba32FImage::from_fn(width, picture.height().div_ceil(block), |x, y| {
        let [red, green, blue, alpha, count] = sums[(y * width + x) as usize];
        let color = |sum: u64| sum as f32 / (count as f32 * 255.0 * 255.0);

        Rgba([
            color(red),
            color(green),
            color(blue),
            alpha as f32 / (count as f32 * 255.0),
        ])
    })
}

/// Makes everything outside a rounded rectangle transparent, with smooth edges.
fn cut_corners(picture: &mut RgbaImage, radius: f32) {
    let half_width = picture.width() as f32 / 2.0;
    let half_height = picture.height() as f32 / 2.0;

    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        // How far the pixel's middle is past the centre of its corner's circle.
        let across = ((x as f32 + 0.5 - half_width).abs() - (half_width - radius)).max(0.0);
        let down = ((y as f32 + 0.5 - half_height).abs() - (half_height - radius)).max(0.0);
        let covered = (radius - across.hypot(down) + 0.5).clamp(0.0, 1.0);
        pixel.0[3] = (f32::from(pixel.0[3]) * covered).round() as u8;
    }
}

fn is_opaque(picture: &RgbaImage) -> bool {
    picture.pixels().all(|pixel| pixel.0[3] == u8::MAX)
}

fn to_png(picture: &RgbaImage) -> ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, FilterType::Adaptive);

    if is_opaque(picture) {
        DynamicImage::from(picture.clone())
            .into_rgb8()
            .write_with_encoder(encoder)?;
    } else {
        picture.write_with_encoder(encoder)?;
    }

    Ok(bytes)
}

fn to_jpeg(picture: &RgbaImage) -> ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    DynamicImage::from(picture.clone())
        .into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY))?;

    Ok(bytes)
}

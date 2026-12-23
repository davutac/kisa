//! Takes a part out of a picture of a page.

/// `region` is `[left, top, right, bottom]` in pixels of the message, of which the picture begins
/// `stands` down.
pub(super) fn cut(
    png: &[u8],
    [left, top, right, bottom]: [u32; 4],
    stands: u32,
) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut all = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut all).ok()?;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return None,
    };
    let mut rgba = vec![0; (right - left) as usize * (bottom - top) as usize * 4];
    let line = (right - left) as usize * 4;

    for (y, to) in (top..bottom).zip(rgba.chunks_exact_mut(line)) {
        let Some(y) = y.checked_sub(stands).filter(|y| *y < info.height) else {
            continue;
        };
        let start = y as usize * info.line_size + left as usize * channels;
        let end = (y as usize + 1) * info.line_size;
        let from = all.get(start..end).unwrap_or_default();

        for (from, to) in from.chunks_exact(channels).zip(to.as_chunks_mut::<4>().0) {
            to[..3].copy_from_slice(&from[..3]);
            to[3] = from.get(3).copied().unwrap_or(255);
        }
    }

    Some(rgba)
}

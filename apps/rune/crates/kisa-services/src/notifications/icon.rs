//! A sender's logo as a notification's picture.

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use regex::Regex;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};

use crate::brands::pattern;

const SIZE: u32 = 128;
const MAX_KEPT: usize = 50;

/// Drawn logos by the data URL they were drawn from.
#[derive(Default)]
pub struct Icons {
    drawn: Mutex<VecDeque<(String, Arc<[u8]>)>>,
}

impl Icons {
    pub async fn of(&self, image_data_url: String) -> Option<Arc<[u8]>> {
        if let Some(icon) = self.drawn(&image_data_url) {
            return Some(icon);
        }

        let (_, encoded) = image_data_url.split_once(',')?;
        let svg = BASE64_STANDARD.decode(encoded).ok()?;
        let icon = tokio::task::spawn_blocking(move || draw(&svg))
            .await
            .ok()??;
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);

        if drawn.len() >= MAX_KEPT {
            drawn.pop_front();
        }

        drawn.push_back((image_data_url, Arc::clone(&icon)));

        Some(icon)
    }

    fn drawn(&self, image_data_url: &str) -> Option<Arc<[u8]>> {
        self.drawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(url, _)| url == image_data_url)
            .map(|(_, icon)| Arc::clone(icon))
    }
}

/// Fits the logo into a square. Drawing it can read files it names, so it may name none.
fn draw(svg: &[u8]) -> Option<Arc<[u8]>> {
    static UNSAFE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)<image|<style|@import|\b(?:href|src)\s*=|url\("));

    if UNSAFE.is_match(&String::from_utf8_lossy(svg)) {
        return None;
    }

    let nothing = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        ..Resolvers::default()
    };
    let tree = Tree::from_data(svg, &Options::default(), &nothing).ok()?;
    let size = SIZE as f32;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = size / width.max(height);
    let mut pixels = Pixmap::new(SIZE, SIZE)?;
    let place = Transform::from_row(
        scale,
        0.0,
        0.0,
        scale,
        (size - width * scale) / 2.0,
        (size - height * scale) / 2.0,
    );
    resvg::render(&tree, place, &mut pixels.as_mut());

    pixels.encode_png().ok().map(Arc::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_fitted_into_a_square() {
        let png = draw(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="red"/></svg>"#,
        )
        .expect("a picture");
        let picture = Pixmap::decode_png(&png).expect("a PNG");

        assert_eq!((picture.width(), picture.height()), (SIZE, SIZE));
        assert_eq!(picture.pixel(64, 16).map(|pixel| pixel.alpha()), Some(0));
        assert_eq!(picture.pixel(1, 64).map(|pixel| pixel.red()), Some(255));
    }

    #[test]
    fn a_logo_that_names_a_file_is_not_drawn() {
        for refused in [
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><image href="/etc/hosts"/></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><style>@import "x"</style></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect fill="url(#a)"/></svg>"#,
        ] {
            assert!(draw(refused.as_bytes()).is_none(), "{refused}");
        }
    }
}

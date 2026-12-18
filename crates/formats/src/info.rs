//! What the info card shows, read without decoding pixels.

use heifer::{Exif, read_metadata};
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;

use crate::gif;
use crate::webp::{self, exif_block};

/// The date taken (EXIF form `YYYY:MM:DD HH:MM:SS`), the camera and the oriented size
/// (the same as `DecodedInfo::full`) of a HEIF, AVIF, WebP or GIF file, each `None` when the
/// file has none or can't be read.
///
/// # Panics
///
/// If `format` isn't a bundled one; the caller routes only these here.
#[must_use]
pub fn read(format: Format, bytes: &[u8]) -> (Option<String>, Option<String>, Option<PixelSize>) {
    let fields = |exif: &Exif| {
        (
            exif.date_time().map(str::to_owned),
            camera(exif.make(), exif.model()),
        )
    };
    match format {
        Format::Heif | Format::Avif => {
            let (taken, camera) = read_metadata(bytes)
                .ok()
                .and_then(|meta| meta.exif_fields().map(|exif| fields(&exif)))
                .unwrap_or_default();
            let size = heifer::read_info(bytes).ok().map(|info| PixelSize {
                w: info.width,
                h: info.height,
            });
            (taken, camera, size)
        }
        Format::WebP => {
            let Some(size) = webp::coded_size(bytes) else {
                return (None, None, None);
            };
            let size = webp::orientation(bytes).oriented(size);
            let (taken, camera) = exif_block(bytes)
                .and_then(|exif| Exif::parse(exif).map(|exif| fields(&exif)))
                .unwrap_or_default();
            (taken, camera, Some(size))
        }
        Format::Gif => (None, None, gif::canvas_size(bytes)),
        other => panic!("{other:?} is not a bundled format"),
    }
}

/// "Make Model", or only the model when it already starts with the make (ignoring case).
/// Whitespace and NULs around either are dropped.
#[must_use]
pub fn camera(make: Option<&str>, model: Option<&str>) -> Option<String> {
    let clean = |s: &str| {
        s.trim_matches(|c: char| c.is_whitespace() || c == '\0')
            .to_owned()
    };
    let make = make.map(clean).filter(|s| !s.is_empty());
    let model = model.map(clean).filter(|s| !s.is_empty());
    match (make, model) {
        (Some(make), Some(model)) => {
            let starts = model
                .get(..make.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(&make));
            Some(if starts {
                model
            } else {
                format!("{make} {model}")
            })
        }
        (make, model) => make.or(model),
    }
}

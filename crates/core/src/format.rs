//! Image format detection by magic bytes and file extension.

/// An image container format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// GIF.
    Gif,
    /// Windows bitmap.
    Bmp,
    /// TIFF.
    Tiff,
    /// Windows icon.
    Ico,
    /// WebP.
    WebP,
    /// HEIF/HEIC.
    Heif,
    /// AVIF.
    Avif,
}

/// File extensions (lowercase, no dot) the viewer opens without an installed codec.
pub const KNOWN_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff", "ico", "webp", "heic",
    "heif", "hif", "avif",
];

const HEIF_BRANDS: &[&[u8]] = &[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"];
const GENERIC_HEIF_BRANDS: &[&[u8]] = &[b"mif1", b"msf1", b"heif", b"unif"];
const AVIF_BRANDS: &[&[u8]] = &[b"avif", b"avis"];

/// Detects the format from the first bytes of a file (32 are enough).
#[must_use]
pub fn sniff(head: &[u8]) -> Option<Format> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(Format::Png)
    } else if head.starts_with(b"GIF8") {
        Some(Format::Gif)
    } else if head.starts_with(b"BM") {
        Some(Format::Bmp)
    } else if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        Some(Format::Tiff)
    } else if head.get(4..8) == Some(b"ftyp") {
        // Before ICO: a 256-byte `ftyp` box starts with the ICO magic.
        sniff_ftyp(head)
    } else if head.starts_with(&[0, 0, 1, 0]) {
        Some(Format::Ico)
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some(Format::WebP)
    } else {
        None
    }
}

/// Tells HEIF from AVIF by the `ftyp` brands (major, then compatible; from a 32-byte head at
/// most four of them): any AVIF brand wins, then a specific HEIF brand, then a generic one.
fn sniff_ftyp(head: &[u8]) -> Option<Format> {
    let box_size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
    let head = &head[..box_size.min(head.len())];
    let major = head.get(8..12)?;
    let brands = || {
        std::iter::once(major).chain(
            head.get(16..)
                .unwrap_or_default()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| &b[..]),
        )
    };
    if brands().any(|b| AVIF_BRANDS.contains(&b)) {
        Some(Format::Avif)
    } else if brands().any(|b| HEIF_BRANDS.contains(&b) || GENERIC_HEIF_BRANDS.contains(&b)) {
        Some(Format::Heif)
    } else {
        None
    }
}

/// Maps a file extension (no leading dot, any case) to its format.
#[must_use]
pub fn from_extension(ext: &str) -> Option<Format> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => Some(Format::Jpeg),
        "png" => Some(Format::Png),
        "gif" => Some(Format::Gif),
        "bmp" | "dib" => Some(Format::Bmp),
        "tif" | "tiff" => Some(Format::Tiff),
        "ico" => Some(Format::Ico),
        "webp" => Some(Format::WebP),
        "heic" | "heif" | "hif" => Some(Format::Heif),
        "avif" => Some(Format::Avif),
        _ => None,
    }
}

/// Whether `ext` is a known image extension, in any case.
#[must_use]
pub fn is_image_extension(ext: &str) -> bool {
    from_extension(ext).is_some()
}

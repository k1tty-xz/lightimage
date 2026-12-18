//! DirectWrite text formats for the title bar, the floating controls, the info card,
//! the notice and the message.

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::core::{PCWSTR, Result, w};

/// Title bar and zoom readout text size in DIPs: `WinUI`'s caption.
const CAPTION_DIP: f32 = 12.0;
/// Message, notice and info card text size in DIPs: `WinUI`'s body.
const BODY_DIP: f32 = 14.0;
/// Toolbar and previous / next glyph size in DIPs.
const ICON_DIP: f32 = 16.0;

/// The text formats, vertically centered in their box and horizontally centered unless
/// noted. Device independent, so they survive a device loss, but cheap enough to
/// rebuild with the renderer.
pub(crate) struct Text {
    factory: IDWriteFactory,
    /// The title (file name and position) and zoom readout: one line, trimmed with an
    /// ellipsis when too long.
    pub caption: IDWriteTextFormat,
    /// The message in place of the image, wrapped.
    pub message: IDWriteTextFormat,
    /// Segoe Fluent Icons toolbar and previous / next glyphs.
    pub icon: IDWriteTextFormat,
    /// The notice: one line, trimmed with an ellipsis.
    pub notice: IDWriteTextFormat,
    /// Info card labels and values: one line, left-aligned, trimmed with an ellipsis.
    pub card: IDWriteTextFormat,
}

impl Text {
    /// Creates the formats.
    ///
    /// # Errors
    ///
    /// Returns the DirectWrite error if the factory or a format can't be created.
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: plain factory creation; the shared factory is process-wide.
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let caption = format(&factory, w!("Segoe UI Variable Text"), CAPTION_DIP)?;
        let message = format(&factory, w!("Segoe UI Variable Text"), BODY_DIP)?;
        let icon = format(&factory, w!("Segoe Fluent Icons"), ICON_DIP)?;
        let notice = format(&factory, w!("Segoe UI Variable Text"), BODY_DIP)?;
        let card = format(&factory, w!("Segoe UI Variable Text"), BODY_DIP)?;
        // SAFETY: `card` is a live format.
        unsafe { card.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)? };
        for one_line in [&caption, &notice, &card] {
            trim_to_one_line(&factory, one_line)?;
        }
        Ok(Self {
            factory,
            caption,
            message,
            icon,
            notice,
            card,
        })
    }

    /// Lays out `text` in `format` within a `w`×`h` DIP box.
    ///
    /// # Errors
    ///
    /// Returns the DirectWrite error if the layout can't be created.
    pub(crate) fn layout(
        &self,
        text: &[u16],
        format: &IDWriteTextFormat,
        w: f32,
        h: f32,
    ) -> Result<IDWriteTextLayout> {
        // SAFETY: `text` and `format` are valid for the call.
        unsafe { self.factory.CreateTextLayout(text, format, w, h) }
    }
}

/// Keeps `format` to one line, ending in an ellipsis where it doesn't fit.
fn trim_to_one_line(factory: &IDWriteFactory, format: &IDWriteTextFormat) -> Result<()> {
    // SAFETY: `format` and the trimming struct are valid for the calls.
    unsafe {
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ellipsis = factory.CreateEllipsisTrimmingSign(format)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        format.SetTrimming(&raw const trimming, &ellipsis)
    }
}

fn format(factory: &IDWriteFactory, family: PCWSTR, size: f32) -> Result<IDWriteTextFormat> {
    // SAFETY: the family (a static literal) and locale strings are valid for the calls;
    // no font collection means the system collection.
    unsafe {
        let format = factory.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT_REGULAR,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(format)
    }
}

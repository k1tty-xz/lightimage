//! The floating panes (toolbar, previous / next, info card and notice) and the
//! transparency checkerboard.
//!
//! A pane is a solid rounded fill with a hairline, its hover fills and its text.

use lightimage_core::chrome::{ControlId, Layout};
use lightimage_core::frame::{Controls, Frame, InfoCard};
use lightimage_core::geometry::Rect;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_WRAP, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT,
    ID2D1BitmapBrush1, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::chrome::{
    CHECKER, CONTROL_RADIUS_DIP, Color, HOVER, LINE, MUTED, NOTICE_PADDING_DIP, PANE, PRESSED,
    PRESSED_TEXT, RADIUS_DIP, TEXT, control_glyph, notice_rect,
};
use super::text::Text;
use super::{bitmap_properties, utf16};

/// The device's checkerboard brush.
pub(crate) struct Checkerboard {
    /// A 2 × 2 pixel checkerboard, tiled with wrap mode.
    checker: ID2D1BitmapBrush1,
}

impl Checkerboard {
    /// Creates the checkerboard brush on the device of `dc`.
    ///
    /// # Errors
    ///
    /// Returns the Direct2D error if the brush can't be created.
    pub(crate) fn new(dc: &ID2D1DeviceContext) -> Result<Self> {
        let [a, b] = CHECKER.map(premultiplied_bgra);
        let pixels = [a, b, b, a].concat();
        let properties = bitmap_properties(D2D1_BITMAP_OPTIONS_NONE);
        let tile = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        // SAFETY: plain object creation on our live device context; `pixels` holds two
        // rows of 8 bytes and, like the property structs, outlives the calls.
        unsafe {
            let bitmap = dc.CreateBitmap(
                D2D_SIZE_U {
                    width: 2,
                    height: 2,
                },
                Some(pixels.as_ptr().cast()),
                8,
                &raw const properties,
            )?;
            let checker = dc.CreateBitmapBrush(&bitmap, Some(&raw const tile), None)?;
            Ok(Self { checker })
        }
    }

    /// Fills `dest` with the checkerboard, its squares of side `square` (both in the
    /// context's units) starting at the corner.
    ///
    /// # Safety
    ///
    /// Call between `BeginDraw` and `EndDraw` on `dc`, the context this was made for.
    pub(crate) unsafe fn draw(&self, dc: &ID2D1DeviceContext, dest: D2D_RECT_F, square: f32) {
        let transform = Matrix3x2 {
            M11: square,
            M12: 0.0,
            M21: 0.0,
            M22: square,
            M31: dest.left,
            M32: dest.top,
        };
        // SAFETY: the caller is inside BeginDraw/EndDraw; brush and context are live.
        unsafe {
            self.checker.SetTransform(&raw const transform);
            dc.FillRectangle(&raw const dest, &self.checker);
        }
    }
}

/// One straight-alpha color as premultiplied BGRA bytes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a channel is 0 to 255"
)]
pub(super) fn premultiplied_bgra(c: Color) -> [u8; 4] {
    let byte = |v: f32| (v * c.a * 255.0).round() as u8;
    [byte(c.b), byte(c.g), byte(c.r), byte(1.0)]
}

/// Text in a pane: a layout, its box's top-left in DIPs, and its color.
struct Label {
    layout: IDWriteTextLayout,
    origin: Vector2,
    color: Color,
    /// Drawn flipped left to right about the layout box's centre.
    mirror: bool,
}

/// One pane and what goes on it, ready to draw.
pub(crate) struct Pane {
    /// The pane's shape in DIPs.
    pub(super) shape: D2D1_ROUNDED_RECT,
    /// Hover and press fills, and separators.
    fills: Vec<(D2D1_ROUNDED_RECT, Color)>,
    labels: Vec<Label>,
}

/// Lays out the panes of `frame` before drawing, so that nothing can fail while
/// drawing. Rects from core are image-area pixels; the image area starts `title_h`
/// pixels down; `scale` is DIPs per pixel.
pub(crate) struct PaneBuilder<'a> {
    pub text: &'a Text,
    pub layout: &'a Layout,
    /// The control held down by the mouse.
    pub pressed: Option<ControlId>,
    pub title_h: f32,
    pub scale: f32,
}

impl PaneBuilder<'_> {
    /// The toolbar, previous / next, info card and notice panes, bottom to top.
    pub(crate) fn panes(&self, frame: &Frame) -> Result<Vec<Pane>> {
        let mut panes = Vec::new();
        if let Some(controls) = &frame.controls {
            panes.push(self.toolbar(controls)?);
            self.nav(controls, &mut panes)?;
        }
        if let Some(info) = &frame.info {
            panes.push(self.info_card(info)?);
        }
        if let Some(notice) = &frame.notice {
            panes.push(self.notice(notice, frame.controls.is_some())?);
        }
        Ok(panes)
    }

    /// The toolbar: its buttons, separators and zoom readout.
    fn toolbar(&self, controls: &Controls) -> Result<Pane> {
        let l = self.layout;
        let mut toolbar = self.pane(l.toolbar);
        for &(id, rect) in &l.buttons {
            if controls.hovered == Some(id) {
                toolbar
                    .fills
                    .push((self.round(rect, CONTROL_RADIUS_DIP), self.fill(id)));
            }
            toolbar.labels.push(self.glyph_label(id, rect, controls)?);
        }
        for &rect in &l.separators {
            toolbar.fills.push((self.round(rect, 0.0), LINE));
        }
        toolbar.labels.push(self.label(
            &controls.zoom_label,
            &self.text.caption,
            l.readout,
            MUTED,
        )?);
        Ok(toolbar)
    }

    /// The previous and next panes, one per button, pushed onto `panes`.
    fn nav(&self, controls: &Controls, panes: &mut Vec<Pane>) -> Result<()> {
        for (id, rect) in self.layout.nav() {
            let mut nav = self.pane(rect);
            if controls.hovered == Some(id) {
                // The whole button lights up, so the fill is the pane's own shape.
                nav.fills.push((nav.shape, self.fill(id)));
            }
            nav.labels.push(self.glyph_label(id, rect, controls)?);
            panes.push(nav);
        }
        Ok(())
    }

    /// The info card: a label and a value per row, the first value as the heading.
    fn info_card(&self, info: &InfoCard) -> Result<Pane> {
        let card = self.layout.info_card(info.lines.len());
        let mut pane = self.pane(card.card);
        for (i, ((label, value), (label_box, value_box))) in
            info.lines.iter().zip(&card.rows).enumerate()
        {
            if !label.is_empty() {
                pane.labels
                    .push(self.label(label, &self.text.card, *label_box, MUTED)?);
            }
            let value = self.label(value, &self.text.card, *value_box, TEXT)?;
            if i == 0 {
                // The file name, as the card's heading.
                let all = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: u32::MAX,
                };
                // SAFETY: a plain call on a live layout.
                unsafe {
                    value
                        .layout
                        .SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, all)?;
                }
            }
            pane.labels.push(value);
        }
        Ok(pane)
    }

    /// The notice's pill, as wide as its text.
    fn notice(&self, notice: &str, toolbar: bool) -> Result<Pane> {
        let band = self.layout.notice_band(toolbar);
        let padding = NOTICE_PADDING_DIP / self.scale;
        let text_box = Rect {
            x: band.x + padding,
            w: (band.w - 2.0 * padding).max(0.0),
            ..band
        };
        let label = self.label(notice, &self.text.notice, text_box, TEXT)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out pointer; the layout is live.
        unsafe { label.layout.GetMetrics(&raw mut metrics)? };
        let rect = notice_rect(band, metrics.width / self.scale, padding);
        let mut pane = self.pane(rect);
        pane.labels.push(Label {
            origin: Vector2 {
                X: label.origin.X,
                Y: (rect.y + self.title_h) * self.scale,
            },
            ..label
        });
        Ok(pane)
    }

    /// The fill behind the hovered control `id`.
    fn fill(&self, id: ControlId) -> Color {
        if self.pressed == Some(id) {
            PRESSED
        } else {
            HOVER
        }
    }

    /// An empty pane on `rect` (image-area pixels).
    fn pane(&self, rect: Rect) -> Pane {
        Pane {
            shape: self.round(rect, RADIUS_DIP),
            fills: Vec::new(),
            labels: Vec::new(),
        }
    }

    /// `rect` (image-area pixels) in DIPs, with corners of `radius` DIPs.
    fn round(&self, rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
        let s = self.scale;
        let top = rect.y + self.title_h;
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x * s,
                top: top * s,
                right: (rect.x + rect.w) * s,
                bottom: (top + rect.h) * s,
            },
            radiusX: radius,
            radiusY: radius,
        }
    }

    /// `text` in `format` within `rect` (image-area pixels).
    fn label(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: Rect,
        color: Color,
    ) -> Result<Label> {
        let r = self.round(rect, 0.0).rect;
        let text = utf16(text);
        Ok(Label {
            layout: self
                .text
                .layout(&text, format, r.right - r.left, r.bottom - r.top)?,
            origin: Vector2 {
                X: r.left,
                Y: r.top,
            },
            color,
            mirror: false,
        })
    }

    /// The glyph of control `id` in `rect` (image-area pixels), dimmed while it is
    /// pressed with the pointer still on it. Rotate left is the rotate right glyph mirrored:
    /// the Segoe Fluent Icons page lists no left twin of `Rotate`.
    fn glyph_label(&self, id: ControlId, rect: Rect, controls: &Controls) -> Result<Label> {
        let glyph = control_glyph(id, controls.fullscreen).to_string();
        let held = self.pressed == Some(id) && controls.hovered == Some(id);
        let color = if held { PRESSED_TEXT } else { TEXT };
        let label = self.label(&glyph, &self.text.icon, rect, color)?;
        Ok(Label {
            mirror: id == ControlId::RotateLeft,
            ..label
        })
    }
}

/// Draws `panes` in order. `pixel` is one physical pixel in DIPs, the hairline's
/// width.
///
/// # Safety
///
/// Call between `BeginDraw` and `EndDraw` on `dc`.
pub(crate) unsafe fn draw_panes(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    panes: &[Pane],
    pixel: f32,
) {
    for pane in panes {
        let r = pane.shape.rect;
        let identity = Matrix3x2::identity();
        let half = pixel / 2.0;
        let radius = (pane.shape.radiusX - half).max(0.0);
        let hairline = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.left + half,
                top: r.top + half,
                right: r.right - half,
                bottom: r.bottom - half,
            },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: the caller is inside BeginDraw/EndDraw; every resource is live and
        // every pointer refers to a local that outlives its call. A mirrored label's
        // transform is reset to identity right after its draw, so nothing else is
        // flipped.
        unsafe {
            brush.SetColor(&PANE.into());
            dc.FillRoundedRectangle(&raw const pane.shape, brush);
            brush.SetColor(&LINE.into());
            dc.DrawRoundedRectangle(&raw const hairline, brush, pixel, None);
            for (shape, color) in &pane.fills {
                brush.SetColor(&(*color).into());
                dc.FillRoundedRectangle(shape, brush);
            }
            for label in &pane.labels {
                brush.SetColor(&label.color.into());
                if label.mirror {
                    // Flip about the box's vertical centre line. SetTransform replaces
                    // the world transform and applies to text drawn afterwards
                    // (Microsoft Learn, ID2D1RenderTarget::SetTransform).
                    let flip = Matrix3x2 {
                        M11: -1.0,
                        M12: 0.0,
                        M21: 0.0,
                        M22: 1.0,
                        M31: 2.0 * label.origin.X + label.layout.GetMaxWidth(),
                        M32: 0.0,
                    };
                    dc.SetTransform(&raw const flip);
                }
                dc.DrawTextLayout(
                    label.origin,
                    &label.layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if label.mirror {
                    dc.SetTransform(&raw const identity);
                }
            }
        }
    }
}

//! Zoom, pan, fit and rotation math for the image viewport.

/// A size in floating-point pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

/// A point in floating-point pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

/// An axis-aligned rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// The center point of the rectangle.
    #[must_use]
    pub fn center(&self) -> Point {
        Point {
            x: self.x + self.w / 2.0,
            y: self.y + self.h / 2.0,
        }
    }

    /// Whether `p` lies inside the rectangle (left/top inclusive, right/bottom exclusive).
    #[must_use]
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }
}

/// An image size in whole pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelSize {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
}

/// The largest size with the aspect ratio of `size` that fits `bound`, never larger
/// than `size`, rounded half up and at least 1 on each side.
#[must_use]
pub fn fit_within(size: PixelSize, bound: PixelSize) -> PixelSize {
    if size.w <= bound.w && size.h <= bound.h {
        return size;
    }
    let (w, h) = (u64::from(size.w), u64::from(size.h));
    let (bw, bh) = (u64::from(bound.w), u64::from(bound.h));
    // `n * num / den`, rounded, at least 1.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the result is at most the bound, so it fits a u32"
    )]
    let scale = |n: u64, num: u64, den: u64| ((n * num * 2 + den) / (den * 2)).max(1) as u32;
    if w * bh >= h * bw {
        PixelSize {
            w: bound.w,
            h: scale(h, bw, w),
        }
    } else {
        PixelSize {
            w: scale(w, bh, h),
            h: bound.h,
        }
    }
}

/// The box a decode must fit: `max` with each axis clamped to `max_texture`, or
/// `max_texture` square without `max`.
#[must_use]
pub fn decode_bound(max: Option<PixelSize>, max_texture: u32) -> PixelSize {
    let max = max.unwrap_or(PixelSize {
        w: max_texture,
        h: max_texture,
    });
    PixelSize {
        w: max.w.min(max_texture),
        h: max.h.min(max_texture),
    }
}

/// A clockwise rotation in quarter turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    /// No rotation.
    #[default]
    R0,
    /// 90 degrees clockwise.
    R90,
    /// 180 degrees.
    R180,
    /// 270 degrees clockwise.
    R270,
}

impl Rotation {
    /// Rotates a quarter turn clockwise.
    #[must_use]
    pub fn cw(self) -> Self {
        match self {
            Self::R0 => Self::R90,
            Self::R90 => Self::R180,
            Self::R180 => Self::R270,
            Self::R270 => Self::R0,
        }
    }

    /// Rotates a quarter turn counter-clockwise.
    #[must_use]
    pub fn ccw(self) -> Self {
        match self {
            Self::R0 => Self::R270,
            Self::R90 => Self::R0,
            Self::R180 => Self::R90,
            Self::R270 => Self::R180,
        }
    }

    /// Whether width and height trade places under this rotation.
    #[must_use]
    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::R90 | Self::R270)
    }
}

/// The zoom mode of a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// Fits the whole image in the viewport, never upscaling.
    Fit,
    /// A fixed scale factor (1.0 is 100%).
    Scale(f32),
}

/// Largest allowed scale (1600%).
pub const MAX_SCALE: f32 = 16.0;
/// The smallest scale is `min(fit, MIN_SCALE_FLOOR)`.
pub const MIN_SCALE_FLOOR: f32 = 0.10;
/// Zoom factor of one mouse-wheel notch.
pub const WHEEL_STEP: f32 = 1.25;

/// Image size after rotation, as floats.
fn rotated(image: PixelSize, rotation: Rotation) -> (f32, f32) {
    let (w, h) = (image.w as f32, image.h as f32);
    if rotation.swaps_axes() {
        (h, w)
    } else {
        (w, h)
    }
}

/// `rect` placed on whole device pixels for drawing a bitmap of `drawn` pixels
/// (unturned) turned by `rotation`.
///
/// When `rect` is within 1.0 px of the turned bitmap size on both axes, the result has
/// exactly that size, centered on `rect`'s center, so the bitmap is drawn 1:1. In
/// every case `x` and `y` are rounded with [`f32::round`] (half away from zero).
#[must_use]
pub fn snap(rect: Rect, drawn: PixelSize, rotation: Rotation) -> Rect {
    let (w, h) = rotated(drawn, rotation);
    let (w, h) = if (rect.w - w).abs() < 1.0 && (rect.h - h).abs() < 1.0 {
        (w, h)
    } else {
        (rect.w, rect.h)
    };
    let c = rect.center();
    Rect {
        x: (c.x - w / 2.0).round(),
        y: (c.y - h / 2.0).round(),
        w,
        h,
    }
}

/// The scale at which the rotated image fits the viewport, capped at 1.0.
#[must_use]
pub fn fit_scale(image: PixelSize, viewport: Size, rotation: Rotation) -> f32 {
    let (iw, ih) = rotated(image, rotation);
    if iw <= 0.0 || ih <= 0.0 {
        return 1.0;
    }
    let s = (viewport.w / iw).min(viewport.h / ih).min(1.0);
    if s.is_finite() && s > 0.0 {
        s
    } else {
        MIN_SCALE_FLOOR
    }
}

/// Zoom, pan and rotation state of the viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Zoom mode.
    pub zoom: Zoom,
    /// The point of the rotated image (in image pixels) shown at the viewport center.
    pub center: Point,
    /// Current rotation.
    pub rotation: Rotation,
}

impl Default for View {
    fn default() -> Self {
        Self::new()
    }
}

/// Clamps one axis: the center of the image's visible window, in image pixels.
fn clamp_axis(center: f32, extent: f32, viewport: f32, scale: f32) -> f32 {
    if extent * scale <= viewport {
        extent / 2.0
    } else {
        let half = viewport / 2.0 / scale;
        center.clamp(half, extent - half)
    }
}

impl View {
    /// A fitted, unrotated view.
    #[must_use]
    pub fn new() -> Self {
        Self {
            zoom: Zoom::Fit,
            center: Point { x: 0.0, y: 0.0 },
            rotation: Rotation::R0,
        }
    }

    fn min_scale(&self, image: PixelSize, viewport: Size) -> f32 {
        fit_scale(image, viewport, self.rotation).min(MIN_SCALE_FLOOR)
    }

    /// The effective scale factor.
    #[must_use]
    pub fn scale(&self, image: PixelSize, viewport: Size) -> f32 {
        match self.zoom {
            Zoom::Fit => fit_scale(image, viewport, self.rotation),
            Zoom::Scale(s) => s.clamp(self.min_scale(image, viewport), MAX_SCALE),
        }
    }

    /// The center after clamping, so edges never come inside the viewport.
    fn clamped_center(&self, image: PixelSize, viewport: Size) -> Point {
        let (iw, ih) = rotated(image, self.rotation);
        let s = self.scale(image, viewport);
        Point {
            x: clamp_axis(self.center.x, iw, viewport.w, s),
            y: clamp_axis(self.center.y, ih, viewport.h, s),
        }
    }

    /// Shows `scale` with the image point currently under `anchor` kept under it.
    fn set_scale_at(&mut self, scale: f32, anchor: Point, image: PixelSize, viewport: Size) {
        let old = self.image_rect(image, viewport);
        let old_scale = self.scale(image, viewport);
        let p = Point {
            x: (anchor.x - old.x) / old_scale,
            y: (anchor.y - old.y) / old_scale,
        };
        let new_scale = scale.clamp(self.min_scale(image, viewport), MAX_SCALE);
        self.zoom = Zoom::Scale(new_scale);
        self.center = Point {
            x: p.x + (viewport.w / 2.0 - anchor.x) / new_scale,
            y: p.y + (viewport.h / 2.0 - anchor.y) / new_scale,
        };
        self.center = self.clamped_center(image, viewport);
    }

    /// Multiplies the scale by `factor`, keeping the image point under `anchor` fixed.
    pub fn zoom_at(&mut self, factor: f32, anchor: Point, image: PixelSize, viewport: Size) {
        let s = self.scale(image, viewport) * factor;
        self.set_scale_at(s, anchor, image, viewport);
    }

    /// Moves the image by `delta` screen pixels (a drag), clamped to the viewport.
    pub fn pan_by(&mut self, delta: Point, image: PixelSize, viewport: Size) {
        if self.zoom == Zoom::Fit {
            // A fitted image is never larger than the viewport, so there is nothing to pan.
            return;
        }
        let s = self.scale(image, viewport);
        self.center = self.clamped_center(image, viewport);
        self.center.x -= delta.x / s;
        self.center.y -= delta.y / s;
        self.center = self.clamped_center(image, viewport);
    }

    /// Shows the image at exactly 100%, keeping the image point under `anchor` fixed.
    pub fn set_actual_size(&mut self, anchor: Point, image: PixelSize, viewport: Size) {
        self.set_scale_at(1.0, anchor, image, viewport);
    }

    /// Returns to fit mode.
    pub fn set_fit(&mut self) {
        self.zoom = Zoom::Fit;
    }

    /// Switches between fit and 100%, keeping the image point under `anchor` fixed.
    pub fn toggle_fit_actual(&mut self, anchor: Point, image: PixelSize, viewport: Size) {
        if self.zoom == Zoom::Fit {
            self.set_actual_size(anchor, image, viewport);
        } else {
            self.set_fit();
        }
    }

    /// Destination rectangle of the rotated image in viewport space.
    #[must_use]
    pub fn image_rect(&self, image: PixelSize, viewport: Size) -> Rect {
        let (iw, ih) = rotated(image, self.rotation);
        let s = self.scale(image, viewport);
        let c = self.clamped_center(image, viewport);
        Rect {
            x: viewport.w / 2.0 - c.x * s,
            y: viewport.h / 2.0 - c.y * s,
            w: iw * s,
            h: ih * s,
        }
    }

    /// Human-readable zoom, such as `Fit` or `100%`.
    #[must_use]
    pub fn zoom_label(&self) -> String {
        match self.zoom {
            Zoom::Fit => "Fit".to_owned(),
            Zoom::Scale(s) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a zoom percentage is small and positive"
                )]
                let pct = (s * 100.0).round() as u32;
                format!("{pct}%")
            }
        }
    }
}

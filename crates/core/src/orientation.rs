//! How a stored image is turned and mirrored for display.

use crate::geometry::PixelSize;

/// The transform that shows a stored image upright, numbered as EXIF orientations 1 to 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Orientation {
    /// 1: shown as stored.
    #[default]
    Normal,
    /// 2: mirrored left to right.
    MirrorH,
    /// 3: turned 180°.
    Rotate180,
    /// 4: mirrored top to bottom.
    MirrorV,
    /// 5: mirrored across the top-left to bottom-right diagonal.
    Transpose,
    /// 6: turned 90° clockwise.
    Rotate90,
    /// 7: mirrored across the top-right to bottom-left diagonal.
    Transverse,
    /// 8: turned 90° counter-clockwise.
    Rotate270,
}

impl Orientation {
    /// The orientation of EXIF tag value `tag`, `Normal` for anything outside 1 to 8.
    #[must_use]
    pub fn from_exif(tag: u16) -> Self {
        match tag {
            2 => Self::MirrorH,
            3 => Self::Rotate180,
            4 => Self::MirrorV,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => Self::Normal,
        }
    }

    /// Whether width and height trade places (EXIF 5 to 8).
    #[must_use]
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270
        )
    }

    /// The size of a `size` image once shown in this orientation.
    #[must_use]
    pub fn oriented(self, size: PixelSize) -> PixelSize {
        if self.swaps_axes() {
            PixelSize {
                w: size.h,
                h: size.w,
            }
        } else {
            size
        }
    }
}

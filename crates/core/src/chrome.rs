//! The floating controls: their layout, hit testing and the info card's text.
//!
//! Sizes are in DIPs, multiplied by the DPI scale. Rects are in image-area pixels, like
//! the viewport.

use std::path::Path;

use crate::event::{Command, FileInfo};
use crate::folder::name;
use crate::geometry::{Point, Rect, Size};

/// A clickable control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlId {
    /// Zoom out one step.
    ZoomOut,
    /// Zoom in one step.
    ZoomIn,
    /// Fit the image to the window.
    Fit,
    /// Turn the image a quarter counter-clockwise.
    RotateLeft,
    /// Turn the image a quarter clockwise.
    RotateRight,
    /// Show or hide the info card.
    Info,
    /// Copy the image.
    Copy,
    /// Show the file in File Explorer.
    ShowInExplorer,
    /// Enter or leave fullscreen.
    Fullscreen,
    /// The previous image.
    Previous,
    /// The next image.
    Next,
}

impl ControlId {
    /// The command a click on this control gives.
    #[must_use]
    pub fn command(self) -> Command {
        match self {
            Self::ZoomOut => Command::ZoomOut,
            Self::ZoomIn => Command::ZoomIn,
            Self::Fit => Command::Fit,
            Self::RotateLeft => Command::RotateLeft,
            Self::RotateRight => Command::RotateRight,
            Self::Info => Command::ToggleInfo,
            Self::Copy => Command::Copy,
            Self::ShowInExplorer => Command::ShowInExplorer,
            Self::Fullscreen => Command::ToggleFullscreen,
            Self::Previous => Command::Previous,
            Self::Next => Command::Next,
        }
    }
}

/// Button size: `WinUI`'s command bar button of 40 without its margins of 2.
const BUTTON: f32 = 36.0;
/// Space between a pane's edge and its buttons.
const PADDING: f32 = 4.0;
/// Space between toolbar items: two of those margins.
const TOOLBAR_GAP: f32 = 4.0;
/// Space between the toolbar and the bottom of the image area.
const TOOLBAR_BOTTOM: f32 = 20.0;
/// Width of the zoom readout.
const READOUT: f32 = 56.0;
/// Separator line height: 40 without `WinUI`'s margins of 8.
const SEPARATOR_HEIGHT: f32 = 24.0;
/// Previous / next pane size: one button.
const NAV: f32 = BUTTON + 2.0 * PADDING;
/// Space between a previous / next pane and the side of the image area.
const NAV_EDGE: f32 = 16.0;
/// Info card width.
const CARD_WIDTH: f32 = 320.0;
/// Space between the info card and the top-right corner of the image area.
const CARD_EDGE: f32 = 16.0;
/// Space inside the info card around its lines.
const CARD_PADDING: f32 = 16.0;
/// Height of one info card line.
const CARD_ROW: f32 = 20.0;
/// Space between info card lines.
const CARD_ROW_GAP: f32 = 6.0;
/// Width of an info card label.
const CARD_LABEL: f32 = 64.0;
/// Space between an info card label and its value.
const CARD_LABEL_GAP: f32 = 12.0;
/// Notice height.
const NOTICE_HEIGHT: f32 = 36.0;
/// Widest notice.
const NOTICE_MAX_WIDTH: f32 = 480.0;
/// Space between the notice and the toolbar.
const NOTICE_GAP: f32 = 12.0;

/// One toolbar item, left to right.
enum Item {
    Button(ControlId),
    Readout,
    Separator,
}

/// The toolbar's items, left to right.
const TOOLBAR: [Item; 12] = [
    Item::Button(ControlId::ZoomOut),
    Item::Readout,
    Item::Button(ControlId::ZoomIn),
    Item::Button(ControlId::Fit),
    Item::Separator,
    Item::Button(ControlId::RotateLeft),
    Item::Button(ControlId::RotateRight),
    Item::Separator,
    Item::Button(ControlId::Info),
    Item::Button(ControlId::Copy),
    Item::Button(ControlId::ShowInExplorer),
    Item::Button(ControlId::Fullscreen),
];

impl Item {
    fn width(&self) -> f32 {
        match self {
            Self::Button(_) => BUTTON,
            Self::Readout => READOUT,
            Self::Separator => 1.0,
        }
    }
}

/// Where each control goes in a viewport.
#[derive(Debug, PartialEq)]
pub struct Layout {
    /// The toolbar's bar.
    pub toolbar: Rect,
    /// The toolbar buttons, left to right.
    pub buttons: [(ControlId, Rect); 9],
    /// The zoom readout's text box.
    pub readout: Rect,
    /// The 1-pixel separator lines in the toolbar.
    pub separators: [Rect; 2],
    /// The previous button's pane; none at the folder's first image.
    pub previous: Option<Rect>,
    /// The next button's pane; none at the folder's last image.
    pub next: Option<Rect>,
    /// The band a notice is centered in, just above the toolbar.
    notice: Rect,
    /// The DPI scale, for the info card.
    scale: f32,
    /// The viewport width, for the info card.
    width: f32,
}

/// The info card's box and, per line, its label and value boxes.
#[derive(Debug, PartialEq)]
pub struct InfoLayout {
    /// The card's pane.
    pub card: Rect,
    /// Label and value boxes per line. The first line (the file name) has a
    /// zero-width label and spans the card.
    pub rows: Vec<(Rect, Rect)>,
}

impl Layout {
    /// The layout for a `viewport` in pixels at `dpi_scale` pixels per DIP.
    #[must_use]
    pub fn new(viewport: Size, dpi_scale: f32) -> Self {
        let s = dpi_scale;
        let inner: f32 =
            TOOLBAR.iter().map(Item::width).sum::<f32>() + TOOLBAR_GAP * (TOOLBAR.len() - 1) as f32;
        let (toolbar_w, toolbar_h) = ((inner + 2.0 * PADDING) * s, (BUTTON + 2.0 * PADDING) * s);
        let toolbar = Rect {
            x: (viewport.w - toolbar_w) / 2.0,
            y: viewport.h - TOOLBAR_BOTTOM * s - toolbar_h,
            w: toolbar_w,
            h: toolbar_h,
        };
        let nowhere = Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        let mut buttons = [(ControlId::ZoomOut, nowhere); 9];
        let mut separators = [nowhere; 2];
        let (mut button_count, mut separator_count) = (0, 0);
        let mut readout = toolbar;
        let top = toolbar.y + PADDING * s;
        let mut x = toolbar.x + PADDING * s;
        for item in &TOOLBAR {
            let w = item.width() * s;
            let rect = Rect {
                x,
                y: top,
                w,
                h: BUTTON * s,
            };
            match item {
                Item::Button(id) => {
                    buttons[button_count] = (*id, rect);
                    button_count += 1;
                }
                Item::Readout => readout = rect,
                Item::Separator => {
                    separators[separator_count] = Rect {
                        y: top + (BUTTON - SEPARATOR_HEIGHT) / 2.0 * s,
                        h: SEPARATOR_HEIGHT * s,
                        ..rect
                    };
                    separator_count += 1;
                }
            }
            x += w + TOOLBAR_GAP * s;
        }
        let nav_y = (viewport.h - NAV * s) / 2.0;
        let nav = |x| Rect {
            x,
            y: nav_y,
            w: NAV * s,
            h: NAV * s,
        };
        let notice_w = (viewport.w - 2.0 * NAV_EDGE * s).min(NOTICE_MAX_WIDTH * s);
        Self {
            toolbar,
            buttons,
            readout,
            separators,
            previous: Some(nav(NAV_EDGE * s)),
            next: Some(nav(viewport.w - (NAV_EDGE + NAV) * s)),
            notice: Rect {
                x: (viewport.w - notice_w) / 2.0,
                y: toolbar.y - (NOTICE_GAP + NOTICE_HEIGHT) * s,
                w: notice_w,
                h: NOTICE_HEIGHT * s,
            },
            scale: s,
            width: viewport.w,
        }
    }

    /// This layout with the previous and next buttons only where `previous` and `next`
    /// say they show.
    #[must_use]
    pub fn with_nav(self, previous: bool, next: bool) -> Self {
        Self {
            previous: self.previous.filter(|_| previous),
            next: self.next.filter(|_| next),
            ..self
        }
    }

    /// The panes of the previous and next buttons that show.
    pub fn nav(&self) -> impl Iterator<Item = (ControlId, Rect)> {
        [
            self.previous.map(|r| (ControlId::Previous, r)),
            self.next.map(|r| (ControlId::Next, r)),
        ]
        .into_iter()
        .flatten()
    }

    /// The button inside a previous / next `pane`, the size of a toolbar button.
    #[must_use]
    pub fn nav_button(&self, pane: Rect) -> Rect {
        let inset = PADDING * self.scale;
        Rect {
            x: pane.x + inset,
            y: pane.y + inset,
            w: pane.w - 2.0 * inset,
            h: pane.h - 2.0 * inset,
        }
    }

    /// The control at `p`, if any.
    #[must_use]
    pub fn hit(&self, p: Point) -> Option<ControlId> {
        self.buttons
            .iter()
            .copied()
            .chain(self.nav())
            .find_map(|(id, rect)| rect.contains(p).then_some(id))
    }

    /// The band a notice is centered in: just above the toolbar while it shows
    /// (`toolbar`), otherwise in the toolbar's place.
    #[must_use]
    pub fn notice_band(&self, toolbar: bool) -> Rect {
        if toolbar {
            self.notice
        } else {
            Rect {
                y: self.toolbar.y + (self.toolbar.h - self.notice.h) / 2.0,
                ..self.notice
            }
        }
    }

    /// The info card with `lines` lines, at the top right.
    #[must_use]
    pub fn info_card(&self, lines: usize) -> InfoLayout {
        let s = self.scale;
        let n = lines as f32;
        let card = Rect {
            x: self.width - (CARD_EDGE + CARD_WIDTH) * s,
            y: CARD_EDGE * s,
            w: CARD_WIDTH * s,
            h: (2.0 * CARD_PADDING + n * CARD_ROW + (n - 1.0).max(0.0) * CARD_ROW_GAP) * s,
        };
        let (left, inner) = (
            card.x + CARD_PADDING * s,
            (CARD_WIDTH - 2.0 * CARD_PADDING) * s,
        );
        let rows = (0..lines)
            .map(|i| {
                let y = card.y + (CARD_PADDING + i as f32 * (CARD_ROW + CARD_ROW_GAP)) * s;
                let label_w = if i == 0 { 0.0 } else { CARD_LABEL * s };
                let value_x = if i == 0 {
                    left
                } else {
                    left + (CARD_LABEL + CARD_LABEL_GAP) * s
                };
                let row = |x, w| Rect {
                    x,
                    y,
                    w,
                    h: CARD_ROW * s,
                };
                (row(left, label_w), row(value_x, left + inner - value_x))
            })
            .collect();
        InfoLayout { card, rows }
    }
}

/// `YYYY:MM:DD HH:MM:SS` as `14 Sep 2026, 19:42`, or `None` if it isn't one.
#[must_use]
pub fn format_taken(raw: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let b = raw.as_bytes();
    let separators = [(4, b':'), (7, b':'), (10, b' '), (13, b':'), (16, b':')];
    if b.len() != 19 || separators.iter().any(|&(i, c)| b[i] != c) {
        return None;
    }
    let num = |from: usize, to: usize| raw.get(from..to)?.parse::<u32>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute) = (num(11, 13)?, num(14, 16)?);
    let month_name = MONTHS.get(month.checked_sub(1)? as usize)?;
    ((1..=31).contains(&day) && hour < 24 && minute < 60)
        .then(|| format!("{day} {month_name} {year}, {hour:02}:{minute:02}"))
}

/// `bytes` in MB (10^6 bytes), or in KB below 1 MB, with one decimal.
fn format_bytes(bytes: u64) -> String {
    // KB rounded to one decimal, so 999,950 bytes is "1.0 MB", not "1000.0 KB".
    let kb = (bytes as f64 / 100.0).round() / 10.0;
    if kb < 1000.0 {
        format!("{kb:.1} KB")
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

/// The info card's lines for `path`, leaving out what is missing.
#[must_use]
pub fn info_lines(path: &Path, info: &FileInfo) -> Vec<(String, String)> {
    let size = match info.pixel_size {
        Some(px) => format!("{} × {} · {}", px.w, px.h, format_bytes(info.file_bytes)),
        None => format_bytes(info.file_bytes),
    };
    [
        Some((String::new(), name(path).into_owned())),
        info.taken
            .as_deref()
            .and_then(format_taken)
            .map(|t| ("Taken".to_owned(), t)),
        info.camera.clone().map(|c| ("Camera".to_owned(), c)),
        Some(("Size".to_owned(), size)),
        Some(("Folder".to_owned(), info.folder.clone())),
    ]
    .into_iter()
    .flatten()
    .collect()
}

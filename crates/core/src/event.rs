//! Input the shell feeds to the viewer.

use std::path::PathBuf;

use crate::effect::RequestId;
use crate::geometry::{PixelSize, Point, Size};

/// A user command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Show the next image in the folder.
    Next,
    /// Show the previous image in the folder.
    Previous,
    /// Zoom in one step.
    ZoomIn,
    /// Zoom out one step.
    ZoomOut,
    /// Fit the image to the window.
    Fit,
    /// Show the image at 100%.
    ActualSize,
    /// Ask for a file to open.
    Open,
    /// Copy the image to the clipboard.
    Copy,
    /// Copy the file's path to the clipboard.
    CopyPath,
    /// Show the file selected in File Explorer.
    ShowInExplorer,
    /// Enter or leave fullscreen.
    ToggleFullscreen,
    /// Esc: close the topmost thing open (the info card, then fullscreen); the viewer
    /// decides the order.
    Escape,
    /// Show or hide the info card.
    ToggleInfo,
    /// Turn the image a quarter clockwise on screen.
    RotateRight,
    /// Turn the image a quarter counter-clockwise on screen.
    RotateLeft,
}

impl Command {
    /// Whether a held key or a quick second click repeats it: browsing, zoom and
    /// rotation steps do, every other command acts once per press.
    #[must_use]
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Previous
                | Self::Next
                | Self::ZoomIn
                | Self::ZoomOut
                | Self::RotateRight
                | Self::RotateLeft
        )
    }
}

/// What the shell read about a file for the info card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    /// When the photo was taken, in EXIF form `YYYY:MM:DD HH:MM:SS`.
    pub taken: Option<String>,
    /// The camera, such as "iPhone 16 Pro".
    pub camera: Option<String>,
    /// The oriented image size.
    pub pixel_size: Option<PixelSize>,
    /// The file size in bytes.
    pub file_bytes: u64,
    /// The folder, as shown to the user.
    pub folder: String,
}

/// A successful decode.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedInfo {
    /// The oriented full-resolution size.
    pub full: PixelSize,
    /// The size actually decoded.
    pub decoded: PixelSize,
    /// Whether the image has transparency.
    pub has_alpha: bool,
    /// Whether the file is an animation that can play.
    pub animated: bool,
}

/// Why a decode failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The file is gone.
    NotFound,
    /// No decoder handles this extension.
    Unsupported {
        /// The file extension.
        ext: String,
    },
    /// The file's format is decoded here, but it uses a feature the decoder lacks.
    UnsupportedFeature {
        /// The file extension.
        ext: String,
    },
    /// The file is damaged.
    Corrupt {
        /// Decoder detail.
        detail: String,
    },
    /// Any other failure.
    Other {
        /// Failure detail.
        detail: String,
    },
}

impl DecodeError {
    /// The message shown to the user for `file_name`.
    #[must_use]
    pub fn message(&self, file_name: &str) -> String {
        match self {
            Self::NotFound => format!("{file_name} is no longer in this folder"),
            Self::Unsupported { ext } => format!("No decoder for {} files", ext.to_uppercase()),
            Self::UnsupportedFeature { ext } => format!(
                "This {} file uses a feature lightimage can't decode yet",
                ext.to_uppercase()
            ),
            Self::Corrupt { .. } => format!("{file_name} is damaged and can't be opened"),
            Self::Other { .. } => format!("{file_name} couldn't be opened"),
        }
    }
}

/// Something that happened in the shell.
#[derive(Debug)]
pub enum Event {
    /// Open an image file.
    Open(PathBuf),
    /// Open the first image of a folder.
    OpenFolder(PathBuf),
    /// A folder scan finished.
    FolderScanned {
        /// The scanned folder.
        folder: PathBuf,
        /// Its image files.
        files: Vec<PathBuf>,
    },
    /// A decode request finished.
    Decoded {
        /// The request.
        id: RequestId,
        /// What came of it.
        result: Result<DecodedInfo, DecodeError>,
    },
    /// A playing animation's next frame replaced the shown one.
    FrameShown {
        /// The decode request that opened the animation.
        id: RequestId,
        /// Whether the frame has transparency.
        has_alpha: bool,
    },
    /// The viewport changed size.
    Resized {
        /// The new viewport size.
        viewport: Size,
    },
    /// A user command.
    Command(Command),
    /// The mouse wheel turned by `notches` with the pointer at `at`.
    Wheel {
        /// Notches turned; positive zooms in.
        notches: f32,
        /// Pointer position.
        at: Point,
    },
    /// The image was dragged by this many pixels.
    DragBy(Point),
    /// A double click at this point.
    DoubleClick(Point),
    /// The pointer moved over the image area.
    PointerMoved {
        /// Pointer position.
        at: Point,
        /// The time of the move, in milliseconds.
        now_ms: u64,
    },
    /// The pointer left the window.
    PointerLeft,
    /// A tick asked for with `Effect::ScheduleTick`.
    Tick {
        /// The time now, in milliseconds.
        now_ms: u64,
    },
    /// A click (press and release without a drag) at this point.
    Click(Point),
    /// A `ReadInfo` finished.
    InfoRead {
        /// The file.
        path: PathBuf,
        /// What was read.
        info: FileInfo,
    },
    /// A `CopyImage` finished.
    Copied {
        /// What came of it, with the reason on failure.
        result: Result<(), String>,
    },
    /// A `CopyPath` finished: whether the path is on the clipboard.
    PathCopied(bool),
    /// The window entered (`true`) or left fullscreen.
    FullscreenChanged(bool),
    /// The window was minimized (`true`), or shown again; repeats are ignored.
    Minimized(bool),
}

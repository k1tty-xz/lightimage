//! Work the viewer asks the shell to perform.

use std::path::PathBuf;

use crate::geometry::PixelSize;

/// Identifies one decode request.
pub type RequestId = u64;

/// A request to decode an image file.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodeRequest {
    /// The request id, echoed back in `Event::Decoded`.
    pub id: RequestId,
    /// The file to decode.
    pub path: PathBuf,
    /// The size to decode to fit within, or `None` for full size.
    pub max: Option<PixelSize>,
    /// Whether this decodes the next image ahead of time: it runs after every other
    /// request, and an animation it opens waits on its first frame for `Effect::Play`.
    pub preload: bool,
}

/// An action for the shell.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// List the image files of a folder.
    ScanFolder(PathBuf),
    /// Decode an image.
    Decode(DecodeRequest),
    /// Cancel a request or free its result.
    Discard(RequestId),
    /// Play the animation this preload opened, which became the shown image.
    Play(RequestId),
    /// Let the animation go on, or hold it where it is. The shell starts playing one when
    /// it is decoded, a preload's on `Play`, and stops when its request is discarded.
    SetPlaying(bool),
    /// Draw a new frame.
    Redraw,
    /// Ask the user for a file to open.
    ShowOpenDialog,
    /// Copy the image in this file to the clipboard; answered with `Event::Copied`.
    CopyImage(PathBuf),
    /// Copy this path to the clipboard; answered with `Event::PathCopied`.
    CopyPath(PathBuf),
    /// Open File Explorer with this file selected.
    ShowInExplorer(PathBuf),
    /// Enter (`true`) or leave fullscreen; answered with `Event::FullscreenChanged`.
    SetFullscreen(bool),
    /// Read the info card's details of this file; answered with `Event::InfoRead`.
    ReadInfo(PathBuf),
    /// Send one `Event::Tick` at this time, replacing any tick asked for before.
    ScheduleTick {
        /// When, in the milliseconds of `Event::Tick`.
        at_ms: u64,
    },
    /// Hand back what memory the system can take: graphics caches and the working
    /// set. The image on screen stays.
    ReleaseMemory,
}

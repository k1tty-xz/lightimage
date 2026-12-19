//! The decode thread: one thread, newest request first, with preloads after every
//! other job. It also prepares images for the clipboard, so a full-size decode never
//! runs beside another decode.
//!
//! Results go into a queue shared with the window, followed by a [`WM_APP_RESULT`]
//! posted to it; the window drains the whole queue on each one.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use lightimage_core::effect::{DecodeRequest, RequestId};
use lightimage_core::event::{DecodeError, FileInfo};
use lightimage_core::format::{Format, from_extension, sniff};
use lightimage_core::geometry::PixelSize;
use lightimage_formats::pixels::CpuImage;
use lightimage_formats::{Decoded, info};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::shell::{ClipboardImage, DIB_HEADER_LEN, dib_from};
use crate::wic;

/// Posted to the window after a result is queued.
pub(crate) const WM_APP_RESULT: u32 = WM_APP + 1;

/// The largest side a copied image is decoded at: full size, short of giant images
/// (a 16384 × 16384 DIB is 1 GiB).
const CLIPBOARD_MAX_SIDE: u32 = 16384;

/// How many leading bytes of a file are enough to tell its format.
const HEAD_LEN: u64 = 32;

/// Nothing panics while holding a queue lock, and a release build aborts on panic.
pub(crate) const POISON: &str = "no thread panics holding the queue";

/// The result queue shared with the window.
pub(crate) type Results = Arc<Mutex<VecDeque<WorkerResult>>>;

/// Work finished off the UI thread.
pub(crate) enum WorkerResult {
    /// A decode request finished.
    Decoded {
        /// The request.
        id: RequestId,
        /// The decoded file, or why there is none.
        result: Result<Decoded, DecodeError>,
    },
    /// A playing animation's next frame is due.
    Frame {
        /// The request that opened the animation.
        id: RequestId,
        /// The frame.
        pixels: CpuImage,
    },
    /// A folder scan finished.
    Scanned {
        /// The scanned folder.
        folder: PathBuf,
        /// Its image files.
        files: Vec<PathBuf>,
    },
    /// A `CopyImage` is ready for the clipboard.
    Copied {
        /// The memory blocks of [`clipboard_image`], or why there are none.
        result: Result<ClipboardImage, String>,
    },
    /// A `ReadInfo` finished.
    InfoRead {
        /// The file.
        path: PathBuf,
        /// What was read.
        info: FileInfo,
    },
}

/// Work for the decode thread.
enum Job {
    /// A decode request, with its texture limit.
    Decode(DecodeRequest, u32),
    /// The image file to prepare for the clipboard.
    Copy(PathBuf),
}

/// Jobs waiting for the thread, oldest first.
#[derive(Default)]
struct Pending {
    queue: Mutex<VecDeque<Job>>,
    ready: Condvar,
}

/// Takes the job to run next from a non-empty `queue`: the newest that isn't a
/// preload, or else the newest preload. A preload is queued right after the current
/// image's request, so newest-first alone would run it first.
fn take_next(queue: &mut VecDeque<Job>) -> Job {
    let at = queue
        .iter()
        .rposition(|job| !matches!(job, Job::Decode(req, _) if req.preload))
        .unwrap_or(queue.len() - 1);
    queue.remove(at).expect("woken with a request")
}

/// Hands decode requests to the decode thread.
pub(crate) struct DecodeWorker {
    pending: Arc<Pending>,
}

impl DecodeWorker {
    /// Starts the decode thread. It posts [`WM_APP_RESULT`] to `hwnd` after pushing each
    /// result into `results`, and runs until the process exits.
    pub(crate) fn spawn(hwnd: HWND, results: Results) -> Self {
        let pending = Arc::new(Pending::default());
        let shared = Arc::clone(&pending);
        let hwnd = hwnd.0 as usize;
        thread::spawn(move || {
            // SAFETY: initializes COM for this new thread, once, before any COM call.
            // On a fresh thread it fails only when out of memory, and then every decode
            // reports CO_E_NOTINITIALIZED as its error.
            _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            loop {
                let job = {
                    let queue = shared.queue.lock().expect(POISON);
                    let mut queue = shared
                        .ready
                        .wait_while(queue, |queue| queue.is_empty())
                        .expect(POISON);
                    take_next(&mut queue)
                };
                let result = match job {
                    Job::Decode(request, max_texture) => WorkerResult::Decoded {
                        id: request.id,
                        result: decode_file(&request.path, request.max, max_texture),
                    },
                    Job::Copy(path) => WorkerResult::Copied {
                        result: clipboard_image(&path),
                    },
                };
                queue_result(&results, hwnd, result);
            }
        });
        Self { pending }
    }

    /// Queues `req`, to decode no larger than `max_texture` on either axis.
    pub(crate) fn request(&self, req: DecodeRequest, max_texture: u32) {
        self.push(Job::Decode(req, max_texture));
    }

    /// Queues preparing the image in `path` for the clipboard, answered with
    /// [`WorkerResult::Copied`].
    pub(crate) fn copy(&self, path: PathBuf) {
        self.push(Job::Copy(path));
    }

    fn push(&self, job: Job) {
        self.pending.queue.lock().expect(POISON).push_back(job);
        self.pending.ready.notify_one();
    }

    /// Drops every queued decode request not in `keep`. A decode already running
    /// finishes, and copies stay queued.
    pub(crate) fn cancel_all_but(&self, keep: &[RequestId]) {
        self.pending
            .queue
            .lock()
            .expect(POISON)
            .retain(|job| match job {
                Job::Decode(req, _) => keep.contains(&req.id),
                Job::Copy(_) => true,
            });
    }
}

/// Reads the info card's details of `path` on a short-lived thread, so they don't wait
/// behind a decode, then queues them for the window.
pub(crate) fn spawn_info(hwnd: HWND, results: Results, path: PathBuf) {
    let hwnd = hwnd.0 as usize;
    thread::spawn(move || {
        // SAFETY: initializes COM for this new thread, once, before any COM call; if it
        // fails, WIC finds nothing and the card shows what the file system knows.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let info = read_info(&path);
        if com.is_ok() {
            // SAFETY: closes what the call above opened; `read_info` keeps no COM object.
            unsafe { CoUninitialize() };
        }
        queue_result(&results, hwnd, WorkerResult::InfoRead { path, info });
    });
}

/// Reads what the info card shows about `path`, without decoding pixels: the date taken,
/// the camera and the oriented size from the file's metadata, the size on disk, and the
/// folder as given. What can't be read is left out.
///
/// COM must already be initialized on the calling thread.
#[must_use]
pub fn read_info(path: &Path) -> FileInfo {
    let head = read_head(path).unwrap_or_default();
    let (taken, camera, pixel_size) = if let Some(format) = sniff(&head).filter(|f| is_bundled(*f))
    {
        let bytes = std::fs::read(path).unwrap_or_default();
        info::read(format, &bytes)
    } else {
        wic::read_info(path)
    };
    FileInfo {
        taken,
        camera,
        pixel_size,
        file_bytes: std::fs::metadata(path).map_or(0, |meta| meta.len()),
        folder: path
            .parent()
            .map_or_default(|dir| dir.display().to_string()),
    }
}

/// Decodes `path` with the decoder its first bytes call for, whatever its extension:
/// HEIF, AVIF, WebP and GIF with the bundled decoders, everything else with WIC. Contents
/// that no known format starts with, under a known extension, are a damaged file;
/// under any other extension they go to WIC, for installed codecs such as JPEG XL.
///
/// COM must already be initialized on the calling thread.
///
/// # Errors
///
/// Returns why the file couldn't be decoded.
pub fn decode_file(
    path: &Path,
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    match bundled(path)? {
        Some((format, bytes)) => lightimage_formats::decode(format, &bytes, max, max_texture)
            .map_err(|e| named_by(path, e)),
        None => wic::decode(path, max, max_texture).map(Decoded::from),
    }
}

/// Whether a bundled decoder takes `format`; WIC takes the others.
fn is_bundled(format: Format) -> bool {
    matches!(
        format,
        Format::Heif | Format::Avif | Format::WebP | Format::Gif
    )
}

/// The format and contents of `path` if a bundled decoder takes it, or `None` for WIC.
fn bundled(path: &Path) -> Result<Option<(Format, Vec<u8>)>, DecodeError> {
    let head = read_head(path).map_err(|e| decode_error(&e))?;
    match sniff(&head) {
        Some(format) if is_bundled(format) => {
            let bytes = std::fs::read(path).map_err(|e| decode_error(&e))?;
            Ok(Some((format, bytes)))
        }
        Some(_) => Ok(None),
        None => match extension(path) {
            Some(ext) if from_extension(&ext).is_some() => Err(DecodeError::Corrupt {
                detail: format!("not a valid {} file", ext.to_uppercase()),
            }),
            _ => Ok(None),
        },
    }
}

/// `e` naming the extension of `path` itself, which `formats` doesn't see.
fn named_by(path: &Path, e: DecodeError) -> DecodeError {
    match (e, extension(path)) {
        (DecodeError::UnsupportedFeature { .. }, Some(ext)) => {
            DecodeError::UnsupportedFeature { ext }
        }
        (e, _) => e,
    }
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .map(|ext| ext.to_string_lossy().into_owned())
}

/// The image in `path` for the clipboard, decoded at full size (up to
/// [`CLIPBOARD_MAX_SIDE`] a side) and built straight into its two final global memory
/// blocks: the DIB first, which frees the decoded pixels, then the PNG from the DIB.
///
/// COM must already be initialized on the calling thread.
///
/// # Errors
///
/// Returns why the file couldn't be decoded or encoded.
pub fn clipboard_image(path: &Path) -> Result<ClipboardImage, String> {
    let pixels = decode_file(path, None, CLIPBOARD_MAX_SIDE)
        .map_err(|e| format!("{e:?}"))?
        .pixels;
    let size = pixels.size;
    let mut dib = dib_from(pixels).map_err(|e| e.message())?;
    let png = dib
        .with_bytes(|dib| wic::encode_png(size, &dib[DIB_HEADER_LEN..]))
        .flatten()
        .map_err(|e| e.message())?;
    Ok(ClipboardImage { dib, png })
}

/// Reads up to `HEAD_LEN` leading bytes of `path`, enough to sniff its format.
fn read_head(path: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?.take(HEAD_LEN).read_to_end(&mut head)?;
    Ok(head)
}

fn decode_error(e: &io::Error) -> DecodeError {
    if e.kind() == io::ErrorKind::NotFound {
        DecodeError::NotFound
    } else {
        DecodeError::Other {
            detail: e.to_string(),
        }
    }
}

/// Pushes `result` into `results` and tells the window (by its raw handle) it is there.
pub(crate) fn queue_result(
    results: &Mutex<VecDeque<WorkerResult>>,
    hwnd: usize,
    result: WorkerResult,
) {
    results.lock().expect(POISON).push_back(result);
    // SAFETY: posting carries no pointers. It fails only once the window is gone or its
    // queue is full; the result stays queued and the next post drains it.
    _ = unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_APP_RESULT,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(id: RequestId, preload: bool) -> Job {
        Job::Decode(
            DecodeRequest {
                id,
                path: PathBuf::new(),
                max: None,
                preload,
            },
            0,
        )
    }

    fn order(mut queue: VecDeque<Job>) -> Vec<Option<RequestId>> {
        let mut taken = Vec::new();
        while !queue.is_empty() {
            taken.push(match take_next(&mut queue) {
                Job::Decode(req, _) => Some(req.id),
                Job::Copy(_) => None,
            });
        }
        taken
    }

    #[test]
    fn preloads_wait_for_every_other_job() {
        let queue = VecDeque::from([
            decode(1, false),
            decode(2, true),
            decode(3, false),
            Job::Copy(PathBuf::new()),
            decode(4, true),
        ]);
        assert_eq!(order(queue), [None, Some(3), Some(1), Some(4), Some(2)]);
    }
}

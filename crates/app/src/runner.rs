//! The app loop: window messages become viewer events, and the viewer's effects are
//! carried out.
//!
//! Decoding runs on the [`DecodeWorker`] thread; folder scans and info reads run on
//! short-lived threads. All push into one result queue and post [`WM_APP_RESULT`]; the
//! runner drains the whole queue on each one. Everything else happens on the UI thread.
//! Work that runs a modal loop is queued for [`crate::modal::message_loop`], which also
//! handles `WM_COPYDATA` and dropped files; pointer input is in [`crate::pointer`].

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lightimage_core::effect::{Effect, RequestId};
use lightimage_core::event::{DecodeError, DecodedInfo, Event};
use lightimage_core::viewer::Viewer;
use lightimage_formats::Decoded;
use lightimage_formats::animation::Animation;
use lightimage_formats::pixels::CpuImage;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct3D11::D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::System::Memory::{
    SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::Shell::HDROP;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SIZE_MINIMIZED, SetTimer, SetWindowTextW, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_CLOSE, WM_COPYDATA, WM_DPICHANGED, WM_DROPFILES, WM_ENDSESSION,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_SIZE, WM_TIMER, WM_XBUTTONUP,
};
use windows::core::HSTRING;

use crate::decode_worker::{
    DecodeWorker, POISON, Results, WM_APP_RESULT, WorkerResult, spawn_info,
};
use crate::folder_scan::{spawn_scan, str_cmp_logical};
use crate::input::{key_down, map_key};
use crate::modal::{Deferred, DeferredQueue, WM_APP_DEFERRED, dropped_file};
use crate::playback::Playback;
use crate::pointer::Press;
use crate::render::{Renderer, TitleBar};
use crate::settings;
use crate::shell;
use crate::window::{DEFAULT_DPI, Window, WindowHandler, high_word, low_word, point_from_lparam};

/// The one timer: the tick the viewer asked for with `Effect::ScheduleTick`.
const TICK_TIMER: usize = 1;

/// Owns the viewer, the renderer (with its bitmaps) and the decode worker, and runs
/// the window.
pub(crate) struct Runner {
    pub(crate) window: Window,
    /// `None` only after a device loss, until a paint manages to make a new one.
    renderer: Option<Renderer>,
    pub(crate) viewer: Viewer,
    worker: DecodeWorker,
    results: Results,
    deferred: DeferredQueue,
    /// The playing animation.
    playback: Option<Playback>,
    /// A preloaded animation held on its first frame until `Effect::Play`, and how long
    /// that frame stays.
    waiting: Option<(RequestId, Animation, Duration)>,
    /// Decode requests the viewer still waits for.
    pending: Vec<RequestId>,
    /// The one of them that is a preload.
    preload: Option<RequestId>,
    /// Whether a `WM_MOUSELEAVE` notice for the image area is requested.
    pub(crate) leave_tracked: bool,
    active: bool,
    pub(crate) press: Option<Press>,
    /// The pointer's last image-area position, in screen pixels. Windows sends
    /// `WM_MOUSEMOVE` when a window moves or shows under a still pointer too; those
    /// neither pan nor show the controls.
    pub(crate) last_cursor: Option<POINT>,
    /// The window text last set, the frame title.
    title: String,
}

impl Runner {
    /// Starts the decode worker and tells the viewer the window's size. Nothing is drawn
    /// until [`Self::start_graphics`].
    #[must_use]
    pub(crate) fn new(window: Window) -> Self {
        let results = Arc::new(Mutex::new(VecDeque::new()));
        let mut runner = Self {
            worker: DecodeWorker::spawn(window.hwnd(), Arc::clone(&results)),
            window,
            renderer: None,
            viewer: Viewer::new(str_cmp_logical),
            results,
            deferred: Rc::default(),
            playback: None,
            waiting: None,
            pending: Vec::new(),
            preload: None,
            leave_tracked: false,
            active: false,
            press: None,
            last_cursor: None,
            title: String::new(),
        };
        runner.resized();
        runner
    }

    /// Creates the renderer, then takes what was decoded meanwhile: the message that says
    /// so may have come before the window had its handler.
    ///
    /// # Errors
    ///
    /// Returns the graphics error if the renderer can't be created.
    pub(crate) fn start_graphics(&mut self) -> windows::core::Result<()> {
        let renderer = Renderer::new(self.window.hwnd(), self.window.client_size())?;
        self.renderer = Some(renderer);
        self.drain_results();
        Ok(())
    }

    /// Tells the viewer the window's DPI scale and image area, which change together.
    fn resized(&mut self) {
        self.viewer
            .set_dpi_scale(self.window.dpi() as f32 / DEFAULT_DPI as f32);
        self.handle(Event::Resized {
            viewport: self.window.image_area(),
        });
    }

    /// Opens the image file at the absolute `path`, or the first image of the folder
    /// there.
    pub(crate) fn open(&mut self, path: &Path) {
        if path.is_dir() {
            self.handle(Event::OpenFolder(path.to_path_buf()));
        } else if path.parent().is_some() {
            // A missing drive root is neither a folder nor a file in one.
            self.handle(Event::Open(path.to_path_buf()));
        }
    }

    /// The queue [`message_loop`] runs.
    #[must_use]
    pub(crate) fn deferred_queue(&self) -> DeferredQueue {
        Rc::clone(&self.deferred)
    }

    /// Queues `work` for the message loop and wakes it.
    fn defer(&self, work: Deferred) {
        self.deferred.borrow_mut().push_back(work);
        // SAFETY: posts a plain message to our own window. If the queue is full the
        // work still runs after the next message.
        _ = unsafe {
            PostMessageW(
                Some(self.window.hwnd()),
                WM_APP_DEFERRED,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }

    pub(crate) fn handle(&mut self, event: Event) {
        self.viewer.set_now(now_ms());
        for effect in self.viewer.handle(event) {
            self.perform(effect);
        }
    }

    fn perform(&mut self, effect: Effect) {
        match effect {
            Effect::ScanFolder(folder) => {
                spawn_scan(self.window.hwnd(), Arc::clone(&self.results), folder);
            }
            Effect::Decode(request) => {
                self.pending.push(request.id);
                if request.preload {
                    self.preload = Some(request.id);
                }
                // The limit of every graphics card Windows 11 runs on (DirectX 12).
                self.worker
                    .request(request, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION);
            }
            Effect::Discard(id) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.bitmaps().remove(id);
                }
                self.playback.take_if(|playback| playback.id() == id);
                self.waiting.take_if(|(waiting, ..)| *waiting == id);
                self.preload.take_if(|&mut p| p == id);
                self.pending.retain(|&p| p != id);
                self.worker.cancel_all_but(&self.pending);
            }
            Effect::Redraw => self.invalidate(),
            Effect::Play(id) => self.play(id),
            Effect::SetPlaying(on) => {
                if let Some(playback) = &mut self.playback {
                    playback.set_playing(on);
                }
            }
            Effect::ShowOpenDialog => self.defer(Deferred::OpenDialog),
            Effect::ShowInExplorer(path) => self.defer(Deferred::ShowInExplorer(path)),
            Effect::CopyImage(path) => self.worker.copy(path),
            // Fails when another window has the clipboard open.
            Effect::CopyPath(path) => {
                let copied = shell::copy_path(self.window.hwnd(), &path).is_ok();
                self.handle(Event::PathCopied(copied));
            }
            Effect::ReadInfo(path) => {
                spawn_info(self.window.hwnd(), Arc::clone(&self.results), path);
            }
            Effect::ScheduleTick { at_ms } => {
                // A time already past fires as soon as the timer can.
                let delay = u32::try_from(at_ms.saturating_sub(now_ms())).unwrap_or(u32::MAX);
                // SAFETY: a timer on our own window, from its thread. The same id
                // replaces the pending tick. If it fails, the controls stay as they are
                // until the next input.
                unsafe { SetTimer(Some(self.window.hwnd()), TICK_TIMER, delay, None) };
            }
            // The resize inside arrives while this handler runs, so it gets only the
            // default handling; the new image area is sent here instead.
            Effect::SetFullscreen(on) => {
                self.window.set_fullscreen(on);
                self.handle(Event::FullscreenChanged(on));
                self.resized();
            }
            // The viewer has already discarded what it let go.
            Effect::ReleaseMemory => {
                if let Some(renderer) = &self.renderer {
                    renderer.release_caches();
                }
                // SAFETY: the current process's pseudo handle has PROCESS_ALL_ACCESS,
                // which includes the PROCESS_SET_QUOTA this needs. (SIZE_T)-1 for both
                // sizes removes as many pages as possible from the working set; they
                // fault back in as they are used. On failure the working set stays.
                _ = unsafe {
                    SetProcessWorkingSetSizeEx(
                        GetCurrentProcess(),
                        usize::MAX,
                        usize::MAX,
                        SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
                    )
                };
            }
        }
    }

    /// Hands every queued worker result to the viewer. A decoded image is uploaded
    /// first, unless it was discarded while decoding: then it is dropped unseen.
    fn drain_results(&mut self) {
        let results = std::mem::take(&mut *self.results.lock().expect(POISON));
        for result in results {
            let event = match result {
                WorkerResult::Scanned { folder, files } => Event::FolderScanned { folder, files },
                WorkerResult::InfoRead { path, info } => Event::InfoRead { path, info },
                // The memory is the system's once it is on the clipboard, else freed.
                WorkerResult::Copied { result } => Event::Copied {
                    result: result.and_then(|image| {
                        shell::copy_image(self.window.hwnd(), image).map_err(|e| e.message())
                    }),
                },
                WorkerResult::Decoded { id, result } => {
                    if !take_pending(&mut self.pending, id) {
                        continue;
                    }
                    let preload = self.preload.take_if(|&mut p| p == id).is_some();
                    let result = result.and_then(|decoded| self.upload(id, decoded, preload));
                    Event::Decoded { id, result }
                }
                WorkerResult::Frame { id, pixels } => match self.show_frame(id, &pixels) {
                    Some(event) => event,
                    None => continue,
                },
            };
            self.handle(event);
        }
    }

    /// Uploads a decoded file's image, and starts playing an animation, or holds a
    /// preload's for `Effect::Play`. If playing fails, its first frame stays.
    fn upload(
        &mut self,
        id: RequestId,
        decoded: Decoded,
        preload: bool,
    ) -> Result<DecodedInfo, DecodeError> {
        if let Some(renderer) = &mut self.renderer {
            renderer
                .bitmaps()
                .insert(id, decoded.pixels)
                .map_err(|e| DecodeError::Other {
                    detail: e.to_string(),
                })?;
        }
        if let Some((animation, first_delay)) = decoded.animation {
            if preload {
                self.waiting = Some((id, animation, first_delay));
            } else {
                self.start_playing(id, animation, first_delay);
            }
        }
        Ok(decoded.info)
    }

    /// Plays the preloaded animation `id`, now the shown image.
    fn play(&mut self, id: RequestId) {
        if let Some((_, animation, first_delay)) =
            self.waiting.take_if(|(waiting, ..)| *waiting == id)
        {
            self.start_playing(id, animation, first_delay);
        }
    }

    /// Starts the thread that plays the animation request `id` opened. If that fails,
    /// its first frame stays.
    fn start_playing(&mut self, id: RequestId, animation: Animation, first_delay: Duration) {
        let results = Arc::clone(&self.results);
        self.playback =
            Playback::start(self.window.hwnd(), results, id, animation, first_delay).ok();
    }

    /// Puts a frame of the playing animation in the place of the one shown, and lets the
    /// next come. A frame of anything else, or that arrives while paused, is dropped.
    fn show_frame(&mut self, id: RequestId, pixels: &CpuImage) -> Option<Event> {
        let playback = self.playback.as_mut().filter(|p| p.id() == id)?;
        if !playback.is_paused() {
            let renderer = self.renderer.as_mut()?;
            if renderer.bitmaps().update(id, pixels).is_err() {
                // Playback ends on the last good frame.
                self.playback = None;
                return None;
            }
        }
        playback.frame_taken();
        (!playback.is_paused()).then_some(Event::FrameShown {
            id,
            has_alpha: pixels.has_alpha,
        })
    }

    fn title_bar(&self) -> TitleBar {
        TitleBar {
            dpi: self.window.dpi(),
            height: self.window.title_bar_height(),
            hidden: self.window.hidden_top(),
            active: self.active,
        }
    }

    /// Resizes to the client area and draws now.
    fn redraw(&mut self) {
        let frame = self.viewer.frame();
        if frame.title != self.title {
            // SAFETY: sets our own window's text (the taskbar's name for it); the
            // string lives for the call.
            _ = unsafe { SetWindowTextW(self.window.hwnd(), &HSTRING::from(&frame.title)) };
            self.title.clone_from(&frame.title);
        }
        let (size, title_bar) = (self.window.client_size(), self.title_bar());
        let pressed = self.press.and_then(Press::control);
        if let Some(renderer) = &mut self.renderer {
            // On an error the window keeps its last frame and the next paint draws again.
            _ = renderer
                .resize(size)
                .and_then(|()| renderer.draw(&frame, &title_bar, pressed));
        }
        if self.renderer.as_ref().is_none_or(Renderer::device_lost) {
            // The old composition target must be gone before a new one binds the window.
            self.renderer = None;
            self.renderer = Renderer::new(self.window.hwnd(), size).ok();
            if self.renderer.is_some() {
                // The new renderer has no bitmaps: open the current file again.
                if let Some(path) = self.viewer.current().map(Path::to_path_buf) {
                    self.handle(Event::Open(path));
                }
                self.invalidate();
            }
        }
    }

    pub(crate) fn invalidate(&self) {
        // SAFETY: invalidates our own window; this only queues a WM_PAINT.
        _ = unsafe { InvalidateRect(Some(self.window.hwnd()), None, false) };
    }

    fn validate(&self) {
        // SAFETY: validates our own window, so WM_PAINT stops until the next change.
        _ = unsafe { ValidateRect(Some(self.window.hwnd()), None) };
    }

    /// The tick timer fired. It is one-shot: the viewer asks again if it needs
    /// another tick, so the window idles without a timer.
    fn tick(&mut self) {
        // SAFETY: kills our own window's timer, from its thread.
        _ = unsafe { KillTimer(Some(self.window.hwnd()), TICK_TIMER) };
        self.handle(Event::Tick { now_ms: now_ms() });
    }

    fn key_down(&mut self, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: GetKeyState only reads this thread's keyboard state.
        let held = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
        let vk = VIRTUAL_KEY(low_word(w.0));
        let command = key_down(
            vk,
            held(VK_CONTROL),
            held(VK_SHIFT),
            high_word(l.0.cast_unsigned()),
        )?;
        self.handle(Event::Command(command));
        Some(LRESULT(0))
    }
}

impl WindowHandler for Runner {
    fn on_message(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            // Validated first, so an invalidate from a device loss in the redraw stands.
            WM_PAINT => {
                self.validate();
                self.redraw();
                Some(LRESULT(0))
            }
            // Drawn synchronously, so a live resize never shows a stretched frame. The
            // viewer has the restored size before it hears the window is back.
            WM_SIZE => {
                self.resized();
                self.handle(Event::Minimized(w.0 == SIZE_MINIMIZED as usize));
                self.validate();
                self.redraw();
                None
            }
            WM_APP_RESULT => {
                self.drain_results();
                Some(LRESULT(0))
            }
            // Saved here, while the window still has its placement. Default handling
            // then destroys it.
            WM_CLOSE => {
                settings::save_placement(&self.window.restore_placement());
                None
            }
            // Windows logging off or shutting down ends the process without WM_CLOSE.
            WM_ENDSESSION if w.0 != 0 => {
                settings::save_placement(&self.window.restore_placement());
                Some(LRESULT(0))
            }
            WM_COPYDATA => self.copy_data(l),
            WM_DROPFILES => {
                let path = dropped_file(HDROP(w.0 as *mut c_void));
                self.open(&path);
                Some(LRESULT(0))
            }
            WM_KEYDOWN => self.key_down(w, l),
            WM_XBUTTONUP => {
                let vk = if high_word(w.0) == 1 {
                    VK_XBUTTON1
                } else {
                    VK_XBUTTON2
                };
                if let Some(command) = map_key(vk, false, false) {
                    self.handle(Event::Command(command));
                }
                // The documented result for a handled X button.
                Some(LRESULT(1))
            }
            WM_MOUSEWHEEL => {
                self.wheel(w, l);
                Some(LRESULT(0))
            }
            // Only the image area is client to the mouse: the title bar hit-tests as caption.
            WM_LBUTTONDOWN => {
                self.press(l);
                Some(LRESULT(0))
            }
            // A quick second click on a control is a click too, but only on one whose
            // command repeats, as a held key: a double-click on Info toggles it once.
            WM_LBUTTONDBLCLK if let Some(id) = self.viewer.hovered() => {
                if id.command().repeats() {
                    self.press(l);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK => {
                let at = self.image_point(point_from_lparam(l));
                self.handle(Event::DoubleClick(at));
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => Some(self.mouse_move(l)),
            WM_LBUTTONUP if self.press.is_some() => {
                self.release(l);
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.leave_tracked = false;
                self.handle(Event::PointerLeft);
                Some(LRESULT(0))
            }
            WM_TIMER if w.0 == TICK_TIMER => {
                self.tick();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                self.press = None;
                self.invalidate();
                None
            }
            WM_ACTIVATE => {
                self.active = low_word(w.0) != 0; // Low word WA_INACTIVE is 0.
                self.invalidate();
                None
            }
            // Laid out at the new DPI now: in fullscreen the size may stay the same, so
            // no WM_SIZE follows. Otherwise the default handling resizes the window, and
            // its WM_SIZE lays out again at the new size.
            WM_DPICHANGED => {
                self.resized();
                None
            }
            _ => None,
        }
    }
}

/// Takes `id` out of `pending`, and says whether it was there: a decode the viewer
/// still waits for.
fn take_pending(pending: &mut Vec<RequestId>, id: RequestId) -> bool {
    let before = pending.len();
    pending.retain(|&p| p != id);
    pending.len() != before
}

/// The time now in milliseconds, the clock of `Event::Tick` and `PointerMoved`.
pub(crate) fn now_ms() -> u64 {
    // SAFETY: no preconditions.
    unsafe { GetTickCount64() }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMAXIMIZED, WINDOWPLACEMENT};

    use super::*;
    use crate::size_of_u32;
    use crate::window::show;

    /// The start of a window that opens maximized. One test, as a process can register
    /// the window's class only once.
    #[test]
    fn photo_decoded_before_the_graphics_start_is_shown_and_not_decoded_again() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("photo.png");
        image::RgbImage::new(4000, 3000).save(&photo).unwrap();
        let placement = WINDOWPLACEMENT {
            length: size_of_u32::<WINDOWPLACEMENT>(),
            showCmd: SW_SHOWMAXIMIZED.0.cast_unsigned(),
            rcNormalPosition: RECT {
                left: 100,
                top: 100,
                right: 900,
                bottom: 700,
            },
            ..Default::default()
        };
        let window = Window::create("test", Some(&placement)).unwrap();
        let mut runner = Runner::new(window);
        runner.open(&photo);
        let decoding = runner.pending.clone();
        assert_eq!(decoding.len(), 1);

        // It arrives while there is no renderer and nothing handles messages.
        let started = Instant::now();
        let decoded = |r: &WorkerResult| matches!(r, WorkerResult::Decoded { .. });
        while !runner.results.lock().unwrap().iter().any(decoded) {
            assert!(started.elapsed() < Duration::from_secs(20), "no result");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runner.viewer.frame().image.is_none());
        runner.start_graphics().unwrap();
        let shown = runner.viewer.frame().image.map(|image| image.id);
        assert_eq!(shown, Some(decoding[0]));

        let hidden = runner.window.image_area();
        show(runner.window.hwnd(), Some(&placement));
        assert_eq!(runner.window.image_area(), hidden);
        runner.resized();
        assert_eq!(runner.pending, []);
        // The window still knows the size to restore to.
        assert_eq!(
            runner.window.restore_placement().rcNormalPosition,
            placement.rcNormalPosition
        );
    }

    #[test]
    fn stale_decode_is_not_uploaded() {
        let mut pending = vec![3, 5];
        // Discarded while decoding: not pending, so it is dropped before any upload.
        assert!(!take_pending(&mut pending, 4));
        assert_eq!(pending, [3, 5]);
        assert!(take_pending(&mut pending, 5));
        assert_eq!(pending, [3]);
        assert!(!take_pending(&mut pending, 5));
    }
}

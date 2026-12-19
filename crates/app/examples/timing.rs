//! Times the built viewer from the outside, as a user sees it: from starting it to the
//! first correct pixel, and from an arrow key to the next image. Also its memory.
//!
//! `timing lightimage.exe PHOTO PHOTO PHOTO`: three photos with different colors in the
//! middle (the HEIC test fixtures will do), which it copies to a temporary folder and
//! converts to JPEG and PNG. Close lightimage first, and leave the mouse and keyboard
//! alone meanwhile: the window must stay in front. The viewer is killed, never closed,
//! so it doesn't save its window's place.
//!
//! Each time comes from reading one pixel off the screen over and over, so it includes the
//! wait for the monitor: compare times with each other, to about one frame (17 ms).

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    windows_only::main();
}

#[cfg(windows)]
mod windows_only {
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use lightimage::decode_file;
    use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, GetPixel, HDC};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LEFT, VK_RIGHT};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetClientRect, PostMessageW, WM_KEYDOWN,
    };
    use windows::core::w;

    const RUNS: usize = 10;
    const TIMEOUT: Duration = Duration::from_secs(10);
    /// Long enough for the first image and the preload to be done.
    const SETTLE: Duration = Duration::from_millis(2500);

    /// The running viewer, killed when dropped.
    struct Viewer {
        process: Child,
        started: Instant,
        screen: HDC,
    }

    impl Drop for Viewer {
        fn drop(&mut self) {
            _ = self.process.kill();
            _ = self.process.wait();
        }
    }

    impl Viewer {
        fn start(exe: &Path, file: &Path, screen: HDC) -> Self {
            let started = Instant::now();
            let process = Command::new(exe).arg(file).spawn().expect("start");
            Self {
                process,
                started,
                screen,
            }
        }

        fn window() -> Option<HWND> {
            // SAFETY: the class name is a static wide string.
            unsafe { FindWindowW(w!("lightimage.main"), None) }.ok()
        }

        /// The screen's color in the middle of the window.
        fn color(&self) -> Option<COLORREF> {
            let hwnd = Self::window()?;
            let mut rect = RECT::default();
            // SAFETY: `rect` and `middle` are live locals; a window that is gone fails.
            unsafe {
                GetClientRect(hwnd, &raw mut rect).ok()?;
                let mut middle = POINT {
                    x: rect.right / 2,
                    y: rect.bottom / 2,
                };
                ClientToScreen(hwnd, &raw mut middle).ok().ok()?;
                Some(GetPixel(self.screen, middle.x, middle.y))
            }
        }

        /// How long after `from` the middle of the window has `color`.
        fn wait(&self, color: COLORREF, from: Instant) -> Option<f64> {
            while from.elapsed() < TIMEOUT {
                if self.color() == Some(color) {
                    return Some(from.elapsed().as_secs_f64() * 1e3);
                }
            }
            None
        }

        fn press(key: VIRTUAL_KEY) -> Instant {
            let hwnd = Self::window().expect("the window");
            // SAFETY: posts a plain message.
            unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(1)) }
                .expect("post a key");
            Instant::now()
        }

        /// The private working set (Task Manager's Memory) now, and the peak of the private
        /// bytes, in MB.
        fn memory(&self) -> (usize, usize) {
            let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
            let size = u32::try_from(size_of_val(&counters)).expect("small");
            // SAFETY: the child's live handle, and a struct of the size given.
            unsafe {
                GetProcessMemoryInfo(
                    HANDLE(self.process.as_raw_handle()),
                    (&raw mut counters).cast(),
                    size,
                )
            }
            .expect("memory");
            (
                counters.PrivateWorkingSetSize >> 20,
                counters.PeakPagefileUsage >> 20,
            )
        }
    }

    /// Prints the median and the spread of `times`; `None` is one that never came.
    fn report(what: &str, times: Vec<Option<f64>>) {
        let missed = times.iter().filter(|t| t.is_none()).count();
        let mut times: Vec<f64> = times.into_iter().flatten().collect();
        times.sort_by(f64::total_cmp);
        let (Some(min), Some(max)) = (times.first(), times.last()) else {
            return println!("  {what:34} never came");
        };
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let variance = times.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / times.len() as f64;
        println!(
            "  {what:34} median {:6.1} ms   min {min:6.1}   max {max:6.1}   stdev {:5.1}   missed {missed}",
            times[times.len() / 2],
            variance.sqrt(),
        );
    }

    /// Copies the photos to `dir` as `ext`: as they are, or converted.
    fn prepare(photos: &[PathBuf], dir: &Path, ext: &str) -> Vec<PathBuf> {
        std::fs::create_dir_all(dir).expect("make the folder");
        let files = photos.iter().enumerate().map(|(i, photo)| {
            let to = dir.join(format!("{i}.{ext}"));
            if photo.extension().is_some_and(|e| e == ext) {
                std::fs::copy(photo, &to).expect("copy");
            } else {
                let pixels = decode_file(photo, None, 16384).expect("decode").pixels;
                let rgb = pixels.pbgra.as_chunks::<4>().0.iter();
                let rgb = rgb.flat_map(|&[b, g, r, _]| [r, g, b]).collect();
                image::RgbImage::from_raw(pixels.size.w, pixels.size.h, rgb)
                    .expect("pixels of that size")
                    .save(&to)
                    .expect("save");
            }
            to
        });
        files.collect()
    }

    fn measure(exe: &Path, files: &[PathBuf], screen: HDC) {
        // What each image looks like in the middle of the window, once it has settled.
        let colors: Vec<COLORREF> = files
            .iter()
            .map(|file| {
                let viewer = Viewer::start(exe, file, screen);
                sleep(SETTLE);
                viewer.color().expect("the window")
            })
            .collect();
        assert!(
            colors[0] != colors[1] && colors[1] != colors[2] && colors[0] != colors[2],
            "the photos need different colors in the middle: {colors:x?}"
        );

        let start = |file: usize| Viewer::start(exe, &files[file], screen);
        let cold = (0..RUNS).map(|_| {
            let viewer = start(0);
            viewer.wait(colors[0], viewer.started)
        });
        report("start to first correct pixel", cold.collect());

        let (mut preloaded, mut back, mut early) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..RUNS {
            let viewer = start(0);
            sleep(SETTLE);
            preloaded.push(viewer.wait(colors[1], Viewer::press(VK_RIGHT)));
            sleep(SETTLE);
            back.push(viewer.wait(colors[0], Viewer::press(VK_LEFT)));
            drop(viewer);
            // Pressed as soon as the first image shows, so nothing is preloaded yet.
            let viewer = start(0);
            viewer.wait(colors[0], viewer.started);
            early.push(viewer.wait(colors[1], Viewer::press(VK_RIGHT)));
        }
        report("next image, preloaded", preloaded);
        report("back to the previous image", back);
        report("next image, pressed at once", early);

        let viewer = start(0);
        sleep(SETTLE);
        let (now, peak) = viewer.memory();
        println!("  memory at rest {now} MB (private working set), peak {peak} MB (private bytes)");
    }

    pub fn main() {
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let [exe, photos @ ..] = args.as_slice() else {
            panic!("usage: timing lightimage.exe PHOTO PHOTO PHOTO");
        };
        assert_eq!(photos.len(), 3, "three photos");
        assert!(Viewer::window().is_none(), "close lightimage first");
        // SAFETY: set before any window or screen call, and COM before any WIC call.
        let screen = unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                .expect("real pixels");
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .expect("COM");
            GetDC(None)
        };
        let dir = std::env::temp_dir().join(format!("lightimage-timing-{}", std::process::id()));
        for ext in ["jpg", "heic", "png"] {
            println!("{ext}");
            let files = prepare(photos, &dir.join(ext), ext);
            measure(exe, &files, screen);
        }
        _ = std::fs::remove_dir_all(dir);
    }
}

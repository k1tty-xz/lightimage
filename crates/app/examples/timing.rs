//! Times the built viewer from the outside, as a user sees it: from starting it to the
//! first correct pixel, and from an arrow key to the next image. Also its memory.
//!
//! `timing PHOTO PHOTO PHOTO lightimage.exe [other.exe]`: three photos with different colors
//! in the middle (the HEIC test fixtures will do), which it copies to a temporary folder and
//! converts to JPEG and PNG. With two programs, as before and after a change, they take
//! turns. Close lightimage first. The window is kept in front; the viewer is killed, never
//! closed, so it doesn't save its window's place.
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
    use std::cell::Cell;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use lightimage::decode_file;
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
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
        FindWindowW, GetClientRect, HWND_TOPMOST, IsWindowVisible, IsZoomed, PostMessageW,
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WM_KEYDOWN,
        WindowFromPoint,
    };
    use windows::core::w;

    const RUNS: usize = 6;
    const TIMEOUT: Duration = Duration::from_secs(3);
    /// Long enough for the first image and the preload to be done.
    const SETTLE: Duration = Duration::from_millis(1500);

    /// The running viewer, killed when dropped.
    struct Viewer {
        process: Child,
        started: Instant,
        screen: HDC,
        /// Whether it was asked to come to the front.
        asked: Cell<bool>,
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
                asked: Cell::new(false),
            }
        }

        fn window() -> Option<HWND> {
            // SAFETY: the class name is a static wide string.
            unsafe { FindWindowW(w!("lightimage.main"), None) }.ok()
        }

        /// The screen's color in the middle of the window, once nothing covers it.
        fn color(&self) -> Option<u32> {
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
                if WindowFromPoint(middle) != hwnd {
                    // Only once: each request waits in the viewer's message queue, and
                    // thousands of them would hold up its start.
                    if IsWindowVisible(hwnd).as_bool() && !self.asked.replace(true) {
                        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                        SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags).ok()?;
                    }
                    return None;
                }
                Some(GetPixel(self.screen, middle.x, middle.y).0)
            }
        }

        /// How long after `from` the middle of the window has `color`. If it never does, says
        /// what is there instead.
        fn wait(&self, color: u32, from: Instant) -> Option<f64> {
            while from.elapsed() < TIMEOUT {
                if self.color() == Some(color) {
                    return Some(from.elapsed().as_secs_f64() * 1e3);
                }
            }
            println!("    missed {color:06x}, saw {:06x?}", self.color());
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

    /// The window's size, and whether it is maximized.
    fn window_size() -> String {
        let hwnd = Viewer::window().expect("the window");
        let mut rect = RECT::default();
        // SAFETY: a window of another process, and a live local.
        let maximized = unsafe {
            GetClientRect(hwnd, &raw mut rect).expect("its size");
            IsZoomed(hwnd).as_bool()
        };
        format!("{}x{}, maximized: {maximized}", rect.right, rect.bottom)
    }

    fn measure(exes: &[PathBuf], files: &[PathBuf], screen: HDC) {
        // What each image looks like in the middle of each program's window, once it has
        // settled. A few pixels more or less of title bar make another color.
        let settled = |exe: &PathBuf| -> Vec<u32> {
            let color = |file| {
                let viewer = Viewer::start(exe, file, screen);
                sleep(SETTLE);
                viewer.color();
                sleep(SETTLE);
                viewer.color().expect("a window that nothing covers")
            };
            let colors: Vec<u32> = files.iter().map(|file| color(file)).collect();
            assert!(
                colors[0] != colors[1] && colors[1] != colors[2] && colors[0] != colors[2],
                "the photos need different colors in the middle: {colors:x?}"
            );
            colors
        };
        let colors: Vec<Vec<u32>> = exes.iter().map(settled).collect();

        let mut all: Vec<[Vec<Option<f64>>; 4]> = vec![Default::default(); exes.len()];
        for _ in 0..RUNS {
            for ((exe, colors), [start, next, back, early]) in
                exes.iter().zip(&colors).zip(&mut all)
            {
                let viewer = Viewer::start(exe, &files[0], screen);
                start.push(viewer.wait(colors[0], viewer.started));
                sleep(SETTLE);
                next.push(viewer.wait(colors[1], Viewer::press(VK_RIGHT)));
                sleep(SETTLE);
                back.push(viewer.wait(colors[0], Viewer::press(VK_LEFT)));
                drop(viewer);
                // Pressed as soon as the first image shows, so nothing is preloaded yet.
                let viewer = Viewer::start(exe, &files[0], screen);
                let shown = viewer.wait(colors[0], viewer.started);
                let next = || viewer.wait(colors[1], Viewer::press(VK_RIGHT));
                early.push(shown.and_then(|_| next()));
                start.push(shown);
            }
        }
        for (exe, [start, next, back, early]) in exes.iter().zip(all) {
            let viewer = Viewer::start(exe, &files[0], screen);
            sleep(SETTLE);
            println!(" {}, {}", exe.display(), window_size());
            report("start to first correct pixel", start);
            report("next image, preloaded", next);
            report("back to the previous image", back);
            report("next image, pressed at once", early);
            let (now, peak) = viewer.memory();
            println!(
                "  memory at rest {now} MB (private working set), peak {peak} MB (private bytes)"
            );
        }
    }

    pub fn main() {
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        let Some((photos, exes @ [_, ..])) = args.split_at_checked(3) else {
            panic!("usage: timing PHOTO PHOTO PHOTO lightimage.exe [other.exe]");
        };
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
            measure(exes, &files, screen);
        }
        _ = std::fs::remove_dir_all(dir);
    }
}

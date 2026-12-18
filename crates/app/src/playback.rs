//! The playback thread: decodes an animation frame by frame and hands each frame to the
//! window when it is due.
//!
//! The window takes a frame before the next is sent, so at most one is under way. A high
//! resolution timer keeps the time: `SetTimer` can't be trusted below 10 to 16 ms.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use lightimage_core::effect::RequestId;
use lightimage_core::playback::next_due;
use lightimage_formats::animation::{AnimFrame, Animation};
use lightimage_formats::pixels::CpuImage;
use windows::Win32::Foundation::{HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, INFINITE,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, SetWaitableTimer, TIMER_MODIFY_STATE,
    WaitForMultipleObjects,
};
use windows::core::{PCWSTR, Result};

use crate::decode_worker::{Results, WorkerResult, queue_result};

/// The events that steer a playback thread.
struct Signals {
    /// Set, and left set, when the thread must end.
    stop: OwnedHandle,
    /// Set when the window took a frame; waiting for it resets it.
    taken: OwnedHandle,
}

/// An animation playing on its own thread, which ends when this is dropped.
pub(crate) struct Playback {
    id: RequestId,
    signals: Arc<Signals>,
    paused: bool,
    /// Whether a frame was taken while paused, so that resuming asks for the next.
    owed: bool,
}

impl Playback {
    /// Starts playing the `animation` that request `id` opened, whose first frame is on
    /// screen and stays for `first_delay`. Each frame is queued in `results` as a
    /// [`WorkerResult::Frame`] for the window `hwnd`.
    ///
    /// # Errors
    ///
    /// Returns the Windows error if the thread or its events can't be made.
    pub(crate) fn start(
        hwnd: HWND,
        results: Results,
        id: RequestId,
        animation: Animation,
        first_delay: Duration,
    ) -> Result<Self> {
        let signals = Arc::new(Signals {
            stop: event(true)?,
            taken: event(false)?,
        });
        let shared = Arc::clone(&signals);
        let hwnd = hwnd.0 as usize;
        thread::Builder::new().spawn(move || {
            play(&shared, animation, first_delay, |pixels| {
                queue_result(&results, hwnd, WorkerResult::Frame { id, pixels });
            });
        })?;
        Ok(Self {
            id,
            signals,
            paused: false,
            owed: false,
        })
    }

    /// The request that opened the animation.
    pub(crate) fn id(&self) -> RequestId {
        self.id
    }

    /// Whether playback is paused; a frame that still arrives is to be dropped.
    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    /// Says that the window has dealt with the frame it got, so the next may come.
    pub(crate) fn frame_taken(&mut self) {
        if self.paused {
            self.owed = true;
        } else {
            set(&self.signals.taken);
        }
    }

    /// Holds playback, when the thread sends at most one more frame, or goes on.
    pub(crate) fn set_playing(&mut self, on: bool) {
        self.paused = !on;
        if on && std::mem::take(&mut self.owed) {
            set(&self.signals.taken);
        }
    }
}

impl Drop for Playback {
    /// Doesn't wait for the thread, which may be in the middle of a frame.
    fn drop(&mut self) {
        set(&self.signals.stop);
    }
}

/// Decodes and sends frames until told to stop, or until something fails: then the last
/// good frame stays on screen.
fn play(
    signals: &Signals,
    mut animation: Animation,
    first_delay: Duration,
    send: impl Fn(CpuImage),
) {
    let Ok(timer) = timer() else { return };
    let begun = Instant::now();
    let mut due = first_delay;
    while let Some(frame) = next_frame(&mut animation) {
        // A due time in the past fires at once.
        let after = due.saturating_sub(begun.elapsed());
        if set_timer(&timer, after).is_err() || !wait(signals, &timer) {
            return;
        }
        send(frame.pixels);
        if !wait(signals, &signals.taken) {
            return;
        }
        due = next_due(due, frame.delay, begun.elapsed());
    }
}

/// The next frame, going back to the first after the last; `None` if it is damaged.
fn next_frame(animation: &mut Animation) -> Option<AnimFrame> {
    if let Some(frame) = animation.next_frame().ok()? {
        return Some(frame);
    }
    animation.rewind();
    animation.next_frame().ok()?
}

/// Waits for `handle`; `false` if the thread must end instead.
fn wait(signals: &Signals, handle: &OwnedHandle) -> bool {
    // SAFETY: both handles are live. With both signaled the lower index, the stop event,
    // is reported.
    let woken =
        unsafe { WaitForMultipleObjects(&[raw(&signals.stop), raw(handle)], false, INFINITE) };
    woken.0 == WAIT_OBJECT_0.0 + 1
}

fn event(manual_reset: bool) -> Result<OwnedHandle> {
    // SAFETY: creates an unnamed event, whose handle nothing else owns.
    unsafe {
        let handle = CreateEventW(None, manual_reset, false, PCWSTR::null())?;
        Ok(OwnedHandle::from_raw_handle(handle.0))
    }
}

fn timer() -> Result<OwnedHandle> {
    // SAFETY: creates an unnamed timer, whose handle nothing else owns.
    unsafe {
        let handle = CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            (SYNCHRONIZATION_SYNCHRONIZE | TIMER_MODIFY_STATE).0,
        )?;
        Ok(OwnedHandle::from_raw_handle(handle.0))
    }
}

/// Makes `timer` fire once, `after` from now.
fn set_timer(timer: &OwnedHandle, after: Duration) -> Result<()> {
    // In 100 ns units; negative means relative to now.
    let due = -i64::try_from(after.as_nanos() / 100).unwrap_or(i64::MAX);
    // SAFETY: a live timer of ours, with no completion routine.
    unsafe { SetWaitableTimer(raw(timer), &raw const due, 0, None, None, false) }
}

fn set(event: &OwnedHandle) {
    // SAFETY: a live event of ours; setting one can't fail then.
    _ = unsafe { SetEvent(raw(event)) };
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Instant;

    use gif::{Encoder, Frame};
    use lightimage_core::format::Format;
    use lightimage_formats::decode;

    use super::*;
    use crate::decode_worker::POISON;

    /// A GIF of one-pixel frames with blue 0, 10, 20 and so on, each for `delay`
    /// hundredths of a second.
    fn gif(frames: u8, delay: u16) -> Vec<u8> {
        let palette: Vec<u8> = (0..frames).flat_map(|i| [0, 0, 10 * i]).collect();
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 1, 1, &palette).unwrap();
        for i in 0..frames {
            let frame = Frame {
                width: 1,
                height: 1,
                delay,
                buffer: vec![i].into(),
                ..Frame::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        bytes
    }

    fn start(bytes: &[u8]) -> (Playback, Results) {
        let results: Results = Arc::new(Mutex::new(VecDeque::new()));
        let decoded = decode(Format::Gif, bytes, None, 16384).unwrap();
        let (animation, delay) = decoded.animation.unwrap();
        // Without a window the posts go nowhere that matters.
        let hwnd = HWND::default();
        let playback = Playback::start(hwnd, Arc::clone(&results), 7, animation, delay).unwrap();
        (playback, results)
    }

    /// The blue of the next frame, waiting for it up to `limit`.
    fn next(results: &Results, limit: Duration) -> Option<u8> {
        let end = Instant::now() + limit;
        loop {
            match results.lock().expect(POISON).pop_front() {
                Some(WorkerResult::Frame { id, pixels }) => {
                    assert_eq!(id, 7);
                    return Some(pixels.pbgra[0]);
                }
                Some(_) => panic!("not a frame"),
                None if Instant::now() >= end => return None,
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    const SOON: Duration = Duration::from_secs(5);
    const A_WHILE: Duration = Duration::from_millis(200);

    /// Whether `playback`'s thread ends soon after it is dropped.
    fn ends(signals: &std::sync::Weak<Signals>) -> bool {
        let end = Instant::now() + Duration::from_secs(1);
        while signals.strong_count() > 0 {
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }

    #[test]
    fn frames_come_in_order_and_on_time_and_loop() {
        let begun = Instant::now();
        let (mut playback, results) = start(&gif(3, 3));
        for blue in [10, 20, 0, 10, 20] {
            assert_eq!(next(&results, SOON), Some(blue));
            playback.frame_taken();
        }
        assert!(begun.elapsed() >= Duration::from_millis(140));
        assert!(begun.elapsed() < Duration::from_millis(600));
    }

    #[test]
    fn the_next_frame_waits_until_this_one_is_taken() {
        let (mut playback, results) = start(&gif(3, 3));
        assert_eq!(next(&results, SOON), Some(10));
        assert_eq!(next(&results, A_WHILE), None);
        playback.frame_taken();
        assert_eq!(next(&results, SOON), Some(20));
    }

    #[test]
    fn dropping_ends_the_thread_during_a_long_delay() {
        let (playback, _) = start(&gif(3, 6000));
        thread::sleep(Duration::from_millis(50));
        let signals = Arc::downgrade(&playback.signals);
        drop(playback);
        assert!(ends(&signals));
    }

    #[test]
    fn dropping_ends_the_thread_waiting_for_the_window() {
        let (playback, results) = start(&gif(3, 3));
        assert_eq!(next(&results, SOON), Some(10));
        let signals = Arc::downgrade(&playback.signals);
        drop(playback);
        assert!(ends(&signals));
    }

    #[test]
    fn pausing_holds_and_resuming_goes_on() {
        let (mut playback, results) = start(&gif(3, 3));
        playback.set_playing(false);
        assert!(playback.is_paused());
        assert_eq!(next(&results, SOON), Some(10));
        playback.frame_taken();
        assert_eq!(next(&results, A_WHILE), None);
        playback.set_playing(true);
        assert!(!playback.is_paused());
        assert_eq!(next(&results, SOON), Some(20));
        // Paused and resumed with no frame taken: nothing is owed.
        playback.set_playing(false);
        playback.set_playing(true);
        assert_eq!(next(&results, A_WHILE), None);
    }

    #[test]
    fn a_damaged_frame_ends_the_thread() {
        let mut bytes = gif(3, 3);
        bytes.truncate(bytes.len() - 4);
        let (mut playback, results) = start(&bytes);
        assert_eq!(next(&results, SOON), Some(10));
        playback.frame_taken();
        assert_eq!(next(&results, A_WHILE), None);
        assert_eq!(Arc::strong_count(&playback.signals), 1);
    }
}

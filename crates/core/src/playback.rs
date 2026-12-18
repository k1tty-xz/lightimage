//! When an animation's frames are due.

use std::time::Duration;

/// When the next frame is due, given that the shown one was due at `due` and stays for
/// `delay`. Due times add up, so small waiting errors don't accumulate; an animation
/// that fell behind goes on from `now`, slower, with no frame skipped.
#[must_use]
pub fn next_due(due: Duration, delay: Duration, now: Duration) -> Duration {
    due.saturating_add(delay).max(now)
}

use std::time::Duration;

use lightimage_core::playback::next_due;

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn due_times_add_up_from_the_previous_one() {
    assert_eq!(next_due(ms(100), ms(40), ms(110)), ms(140));
}

#[test]
fn falling_behind_restarts_from_now() {
    assert_eq!(next_due(ms(100), ms(40), ms(500)), ms(500));
}

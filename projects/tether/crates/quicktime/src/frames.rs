use std::time::Duration;

use web_time::Instant;

/// The direction the phone's screen changed in is read from its frames: one
/// that is on sends a frame every 16 ms, and one that is off none at all. A
/// screen that wakes sends its first frames just before the change is told (iOS
/// 27.3), so frames alone would take a wake for the screen going off. It went
/// off only if frames came lately and had been coming without a gap for longer
/// than [`LIT`].
#[derive(Default)]
pub struct Frames {
    last: Option<Instant>,
    /// The time frames came again after a gap of [`GAP`] or more.
    since: Option<Instant>,
}

/// The time frames must have been coming for the screen to have been on.
const LIT: Duration = Duration::from_secs(1);

/// A pause in the frames this long means the screen was off.
const GAP: Duration = Duration::from_millis(500);

impl Frames {
    pub fn came(&mut self, now: Instant) {
        if self.last.is_none_or(|last| now - last >= GAP) {
            self.since = Some(now);
        }

        self.last = Some(now);
    }

    /// Asked when the phone tells of a change to its display.
    pub fn went_off(&self, now: Instant) -> bool {
        self.last.is_some_and(|last| now - last < GAP)
            && self.since.is_some_and(|since| now - since >= LIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(frames: &mut Frames, from: Instant, long: Duration) -> Instant {
        let mut at = from;

        while at < from + long {
            frames.came(at);
            at += Duration::from_millis(16);
        }

        at
    }

    #[test]
    fn a_change_after_steady_frames_is_the_screen_going_off() {
        let mut frames = Frames::default();
        let now = stream(&mut frames, Instant::now(), Duration::from_secs(3));

        assert!(frames.went_off(now));
    }

    #[test]
    fn a_change_just_after_frames_came_back_is_a_wake() {
        let mut frames = Frames::default();
        let start = Instant::now();
        let slept = stream(&mut frames, start, Duration::from_secs(3));
        // Off for 5 s, then the wake's first frames just before it is told.
        let now = stream(
            &mut frames,
            slept + Duration::from_secs(5),
            Duration::from_millis(100),
        );

        assert!(!frames.went_off(now));
        // With no frames at all lately, a change is a wake too.
        assert!(!frames.went_off(slept + Duration::from_secs(2)));
    }
}

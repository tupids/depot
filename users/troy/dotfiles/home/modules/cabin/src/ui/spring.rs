// SPDX-License-Identifier: GPL-3.0-only

//! Spring loading: something dragged and held over a place a moment
//! presses it, so a drag can open a folder, a tab, the overview or a window
//! on its way to where it's dropped. The place brightens toward the accent
//! as the wait runs out (`charge`), so the press doesn't come from nowhere
//! and moving off in time is a choice.

use std::time::{Duration, Instant};

use cosmic::{Element, iced::Color, widget};

/// How long a drag rests on a place before it counts as a press.
pub const DELAY: Duration = Duration::from_millis(700);

/// How often a waiting place is redrawn, brightening.
pub const FRAME: Duration = Duration::from_millis(16);

/// Where a drag is held, and since when.
#[derive(Debug)]
pub struct Spring<K> {
    over: Option<K>,
    since: Option<Instant>,
}

impl<K> Default for Spring<K> {
    fn default() -> Self {
        Self { over: None, since: None }
    }
}

impl<K: PartialEq + Clone> Spring<K> {
    /// The drag is over `place` now (None: over nothing). Coming onto a
    /// place starts its wait; moving about on it doesn't restart it.
    pub fn over(&mut self, place: Option<K>) {
        if self.over != place {
            self.since = place.is_some().then(Instant::now);
            self.over = place;
        }
    }

    /// A wait is running: frames are wanted, to draw it and end it.
    pub fn waiting(&self) -> bool {
        self.since.is_some()
    }

    /// How far the wait on `place` has run, 0 to 1 (0 when it isn't the
    /// place waited on).
    pub fn progress(&self, place: &K) -> f32 {
        match (&self.over, self.since) {
            (Some(over), Some(since)) if over == place => (since.elapsed().as_secs_f32() / DELAY.as_secs_f32()).min(1.0),
            _ => 0.0,
        }
    }

    /// Held long enough: the place, to press. Once: it presses again only
    /// after the drag has left it and come back.
    pub fn due(&mut self) -> Option<K> {
        self.due_at(Instant::now())
    }

    fn due_at(&mut self, now: Instant) -> Option<K> {
        if now.duration_since(self.since?) < DELAY {
            return None;
        }
        self.since = None;
        self.over.clone()
    }
}

/// `rest` brightening to `full` as a wait runs `progress` (0 to 1): slow at
/// first, so a drag passing over barely stirs it.
pub fn charge(rest: Color, full: Color, progress: f32) -> Color {
    let t = progress * progress;
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Color {
        r: mix(rest.r, full.r),
        g: mix(rest.g, full.g),
        b: mix(rest.b, full.b),
        a: mix(rest.a, full.a),
    }
}

/// `content` noticing drags over it without taking their drops: `over` as
/// one moves across it, `off` when it leaves. With no types of its own a
/// drop zone is told of a drag but never accepts it, so the drop goes on to
/// wherever it's let go.
pub fn zone<'a, M: Clone + 'static>(content: impl Into<Element<'a, M>>, over: M, off: M) -> Element<'a, M> {
    widget::dnd_destination::DndDestination::new(content, Vec::new())
        .on_motion(move |_, _| over.clone())
        .on_leave(move || off.clone())
        .into()
}

#[cfg(test)]
mod tests {
    use super::{DELAY, Spring};
    use std::time::Duration;

    #[test]
    fn presses_once_where_it_was_held() {
        let mut spring = Spring::default();
        spring.over(Some("a"));
        let start = spring.since.unwrap();
        assert_eq!(spring.due_at(start + DELAY / 2), None, "not yet");
        spring.over(Some("a"));
        assert_eq!(spring.since, Some(start), "moving about on it doesn't restart the wait");
        assert_eq!(spring.due_at(start + DELAY), Some("a"));
        assert_eq!(spring.due_at(start + DELAY * 2), None, "only once");
        assert!(!spring.waiting());
        spring.over(Some("a"));
        assert!(!spring.waiting(), "still there: not again");
        // Away and back: the wait starts over.
        spring.over(Some("b"));
        spring.over(Some("a"));
        let again = spring.since.unwrap();
        assert!(again >= start);
        assert_eq!(spring.due_at(again + DELAY - Duration::from_millis(1)), None);
        assert_eq!(spring.progress(&"b"), 0.0);
        spring.over(None);
        assert!(!spring.waiting(), "off everything: nothing to wait for");
    }
}

//! Cursor blink timing.

use std::time::Duration;
use web_time::Instant;

/// Half-period of the cursor blink (the common desktop default).
pub const BLINK_INTERVAL: Duration = Duration::from_millis(530);

/// Blinks while active; input shows the cursor solid and restarts the blink.
#[derive(Debug)]
pub struct Blink {
    active: bool,
    visible: bool,
    next: Instant,
}

impl Blink {
    pub fn new(now: Instant) -> Self {
        Self {
            active: false,
            visible: false,
            next: now + BLINK_INTERVAL,
        }
    }

    /// Whether the cursor blinks (the window has the keyboard).
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Starts or stops blinking (e.g. when the window gains or loses focus).
    pub fn set_active(&mut self, active: bool, now: Instant) {
        self.active = active;
        self.restart(now);
    }

    /// Shows the cursor solid and restarts the blink, as after any input.
    pub fn restart(&mut self, now: Instant) {
        self.visible = self.active;
        self.next = now + BLINK_INTERVAL;
    }

    /// Toggles the cursor if due. Returns whether a redraw is needed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.active || now < self.next {
            return false;
        }
        self.visible = !self.visible;
        self.next = now + BLINK_INTERVAL;
        true
    }

    /// When the next toggle is due, or `None` while inactive.
    pub fn next_wakeup(&self) -> Option<Instant> {
        self.active.then_some(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinks_only_while_active() {
        let start = Instant::now();
        let mut blink = Blink::new(start);
        assert!(!blink.tick(start + BLINK_INTERVAL));
        assert_eq!(blink.next_wakeup(), None);

        assert!(!blink.active());
        blink.set_active(true, start);
        assert!(blink.active());
        assert!(blink.visible());
        assert!(!blink.tick(start + BLINK_INTERVAL / 2));
        assert!(blink.tick(start + BLINK_INTERVAL));
        assert!(!blink.visible());
        assert!(blink.tick(start + BLINK_INTERVAL * 2));
        assert!(blink.visible());
    }

    #[test]
    fn restart_keeps_cursor_solid() {
        let start = Instant::now();
        let mut blink = Blink::new(start);
        blink.set_active(true, start);
        blink.tick(start + BLINK_INTERVAL);
        assert!(!blink.visible());

        let typed = start + BLINK_INTERVAL + Duration::from_millis(100);
        blink.restart(typed);
        assert!(blink.visible());
        assert_eq!(blink.next_wakeup(), Some(typed + BLINK_INTERVAL));
    }

    #[test]
    fn deactivating_hides_cursor() {
        let start = Instant::now();
        let mut blink = Blink::new(start);
        blink.set_active(true, start);
        blink.set_active(false, start);
        assert!(!blink.visible());
    }
}

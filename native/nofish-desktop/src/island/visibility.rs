//! Click-only island visibility. Activity is evaluated by the existing status tick.
use super::*;
use crate::display::screen_for;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rules {
    fullscreen: bool,
    idle: bool,
    delay: Duration,
    working: bool,
    unread: bool,
}
impl Rules {
    pub(super) fn read(d: &Desk) -> Self {
        let cfg = &d.data.settings["island"];
        Self {
            fullscreen: cfg["hideFullscreen"] != false,
            idle: cfg["hideIdle"] != false,
            delay: Duration::from_secs(
                d.options
                    .value(&d.data.settings, settings::Range::IdleSeconds) as u64,
            ),
            working: cfg["keepWorking"] != false,
            unread: cfg["keepUnread"] != false,
        }
    }
}
#[derive(Default)]
pub(super) struct Visibility {
    pub hidden: bool,
    since: Option<Instant>,
    fullscreen: Option<usize>,
    restored: Option<usize>,
    rules: Option<Rules>,
}
impl Visibility {
    pub(super) fn touch(&mut self, now: Instant) {
        self.since = Some(now);
        self.hidden = false;
    }
    pub(super) fn restore(&mut self, now: Instant) {
        self.touch(now);
        self.restored = self.fullscreen;
    }
    fn evaluate(
        &mut self,
        now: Instant,
        rules: Rules,
        full: Option<usize>,
        busy: bool,
        unread: bool,
        interacting: bool,
    ) -> bool {
        let old = self.hidden;
        if self.rules != Some(rules) {
            self.rules = Some(rules);
            self.restored = None;
            self.since = Some(now);
        }
        // Time covered by another app is not idle time on the desktop.
        if self.fullscreen.is_some() && full.is_none() {
            self.since = Some(now);
        }
        self.fullscreen = full;
        if self.restored != full {
            self.restored = None;
        }
        let fullscreen = rules.fullscreen && full.is_some();
        let covered = fullscreen && self.restored != full;
        let protected = (busy && rules.working) || (unread && rules.unread);
        // Unread messages and AI work suspend only ordinary idle hiding.
        // A click on the line grants one temporary reveal during full screen.
        if interacting || (protected && !fullscreen) {
            self.touch(now);
        } else {
            let idle = now.saturating_duration_since(*self.since.get_or_insert(now));
            self.hidden = covered || (rules.idle && idle >= rules.delay);
            if self.hidden {
                self.restored = None;
            }
        }
        old != self.hidden
    }
}

impl Desk {
    pub(crate) fn evaluate_island(&mut self) -> bool {
        let rules = Rules::read(self);
        let full = if rules.fullscreen {
            self.console.fullscreen
        } else {
            None
        };
        let busy = self.isle.feed.sessions.iter().any(|row| row.active);
        if self.isle.line_press && self.isle.visibility.hidden {
            return false;
        }
        let interacting = self.isle.grab.is_some()
            || self.isle.pressed
            || (self.isle.page.is_some()
                && (full.is_none() || self.isle.visibility.restored == full));
        let changed = self.isle.visibility.evaluate(
            Instant::now(),
            rules,
            full,
            busy,
            self.isle.feed.has_unread(),
            interacting,
        );
        if self.isle.visibility.hidden && self.isle.page.is_some() {
            self.isle.page = None;
            self.isle.reveal = None;
            self.isle.until = None;
            if !self.island.is_null() {
                unsafe {
                    KillTimer(self.island, TIMEOUT);
                }
            }
        }
        changed
    }
    pub(crate) fn island_line(&self) -> Option<(R, Frame)> {
        let (area, scale, _) = self.island_size(false, false);
        let h = (10. * scale).round().max(1.) as i32;
        let y = screen_for(self.work).map_or(self.work.y, |(_, info)| info.rcMonitor.top);
        let rect = r(area.x, y, area.w, h);
        let canvas = Canvas::blank(rect, scale, &self.data);
        // A nearly transparent hit area reaches the topmost pixel. Only the line is visible.
        canvas.fill(r(0, 0, canvas.width, canvas.height), 0, 0x01000000);
        canvas.island_indicator(r(0, 2, canvas.width, 3), eye_rgb(&self.data));
        Some((rect, canvas.freeze(&[], false)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rules() -> Rules {
        Rules {
            fullscreen: true,
            idle: true,
            delay: Duration::from_secs(30),
            working: true,
            unread: true,
        }
    }
    #[test]
    fn idle_and_click_reset() {
        let mut v = Visibility::default();
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        for (s, hidden) in [(0, false), (29, false), (30, true), (31, true)] {
            v.evaluate(at(s), rules(), None, false, false, false);
            assert_eq!(v.hidden, hidden);
        }
        v.restore(at(32));
        assert!(!v.hidden);
        v.evaluate(at(61), rules(), None, false, false, false);
        assert!(!v.hidden);
        v.evaluate(at(62), rules(), None, false, false, false);
        assert!(v.hidden);
    }
    #[test]
    fn full_screen_restore_persists_until_exit_or_timeout() {
        let mut v = Visibility::default();
        let t = Instant::now();
        let full_only = Rules {
            idle: false,
            ..rules()
        };
        v.evaluate(t, full_only, Some(1), false, false, false);
        assert!(v.hidden);
        v.restore(t);
        v.evaluate(
            t + Duration::from_secs(60),
            full_only,
            Some(1),
            false,
            false,
            false,
        );
        assert!(!v.hidden);
        v.evaluate(
            t + Duration::from_secs(61),
            full_only,
            None,
            false,
            false,
            false,
        );
        v.evaluate(
            t + Duration::from_secs(62),
            full_only,
            Some(1),
            false,
            false,
            false,
        );
        assert!(v.hidden);
        v.restore(t);
        v.evaluate(t, full_only, Some(2), false, false, false);
        assert!(v.hidden);
        v.evaluate(t, full_only, None, false, false, false);
        assert!(!v.hidden);
    }
    #[test]
    fn fullscreen_priority_and_idle_protection() {
        let mut v = Visibility::default();
        let t = Instant::now();
        for (busy, unread) in [(true, false), (false, true), (true, true)] {
            v.evaluate(t, rules(), Some(7), busy, unread, false);
            assert!(v.hidden);
            v.restore(t);
            v.evaluate(t, rules(), Some(7), busy, unread, false);
            assert!(!v.hidden);
            v.evaluate(t, rules(), None, busy, unread, false);
            v.evaluate(
                t + Duration::from_secs(60),
                rules(),
                None,
                busy,
                unread,
                false,
            );
            assert!(!v.hidden);
        }
    }
    #[test]
    fn manual_restore_expires_even_with_active_codex_and_unread_messages() {
        let mut v = Visibility::default();
        let t = Instant::now();
        let cfg = Rules {
            delay: Duration::from_secs(5),
            ..rules()
        };
        v.evaluate(t, cfg, Some(1), true, true, false);
        assert!(v.hidden);
        v.restore(t);
        v.evaluate(t + Duration::from_secs(4), cfg, Some(1), true, true, false);
        assert!(!v.hidden);
        v.evaluate(t + Duration::from_secs(5), cfg, Some(1), true, true, false);
        assert!(v.hidden);
        v.touch(t + Duration::from_secs(6));
        v.evaluate(t + Duration::from_secs(6), cfg, Some(1), true, true, false);
        assert!(v.hidden);
    }
    #[test]
    fn no_triggers_keeps_island_visible() {
        let mut v = Visibility::default();
        let t = Instant::now();
        let disabled = Rules {
            idle: false,
            fullscreen: false,
            ..rules()
        };
        v.evaluate(t, disabled, Some(1), false, false, false);
        v.evaluate(
            t + Duration::from_secs(120),
            disabled,
            Some(1),
            false,
            false,
            false,
        );
        assert!(!v.hidden);
    }
    #[test]
    fn custom_delay_and_optional_protection() {
        let mut v = Visibility::default();
        let t = Instant::now();
        let prefs = Rules {
            delay: Duration::from_secs(5),
            working: false,
            unread: false,
            ..rules()
        };
        v.evaluate(t, prefs, Some(42), true, true, false);
        assert!(v.hidden);
        v.restore(t);
        v.evaluate(
            t + Duration::from_secs(4),
            prefs,
            Some(42),
            true,
            true,
            false,
        );
        assert!(!v.hidden);
        v.evaluate(
            t + Duration::from_secs(5),
            prefs,
            Some(42),
            true,
            true,
            false,
        );
        assert!(v.hidden);
    }
    #[test]
    fn leaving_fullscreen_restarts_idle_and_work_prevents_hiding() {
        let mut v = Visibility::default();
        let start = Instant::now();
        let prefs = Rules {
            delay: Duration::from_secs(5),
            ..rules()
        };
        let mut check = |seconds, full, busy, hidden| {
            v.evaluate(
                start + Duration::from_secs(seconds),
                prefs,
                full,
                busy,
                false,
                false,
            );
            assert_eq!(v.hidden, hidden);
        };
        check(0, Some(12), true, true);
        check(100, None, false, false);
        check(104, None, false, false);
        check(105, None, true, false);
        check(200, None, true, false);
        check(204, None, false, false);
        check(205, None, false, true);
    }
}

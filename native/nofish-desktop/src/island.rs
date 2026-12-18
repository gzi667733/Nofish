//! Native, non-activating island. Its lifetime and surface are independent of
//! the transient launcher / settings window. The Console timer provides the clock and background updates.
use super::*;
use settings::Range::{
    CompactWidth, IslandHeight, IslandRound, IslandWidth, IslandX, IslandY, Opacity,
};
use std::time::{Duration, Instant};
mod badges;
mod interaction;
mod layout;
mod panel;
mod render;
#[cfg(test)]
mod tests;
mod visibility;
use layout::{header_target, slots};
use motion::Fold;
#[cfg(test)]
pub(super) use tests::test_panel;
pub const CLASS: &str = "NofishNativeIsland";
pub const LAYER: usize = 3;
pub const EXPANDED: usize = 4;
pub const TAB: usize = 5;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Slot {
    Eyes,
    Alerts,
    Preview,
    Time,
    Weather,
    Codex,
    Gear,
}
use Slot::*;

const MOVE: usize = 86;
struct Grab {
    cursor: POINT,
    origin: R,
    scale: f64,
    moved: Option<(i32, i32)>,
}
impl Grab {
    fn position(&self, pt: POINT, work: R) -> Option<(i32, i32)> {
        let dx = pt.x - self.cursor.x;
        let dy = pt.y - self.cursor.y;
        if self.moved.is_none() && (dx.abs().max(dy.abs()) as f64) < 5. * self.scale {
            return None;
        }
        let unit = |v: i32| (v as f64 / self.scale).round() as i32;
        let x = unit(self.origin.x + dx - work.x - (work.w - self.origin.w) / 2);
        let y = unit(self.origin.y + dy - work.y);
        Some((
            if x.abs() <= 8 { 0 } else { x.clamp(-900, 900) },
            if y <= 8 { 0 } else { y.min(300) },
        ))
    }
}
#[derive(Default)]
pub struct State {
    visibility: visibility::Visibility,
    pressed: bool,
    line_press: bool,
    grab: Option<Grab>,
    page: Option<Slot>,
    start: usize,
    #[cfg(test)]
    activated: Option<(NotificationApp, String)>,
    badges: badges::Badges,
    feed: feed::Feed,
    weather: weather::Weather,
    frame: Option<(R, Frame)>,
    showing_line: bool,
    pulse: Option<LinePulse>,
    fold: Option<Fold>,
    look: (f32, f32),
    reveal: Option<feed::Card>,
    until: Option<std::time::Instant>,
}
const PALE: u32 = 0xffd3dfef;
const TIMEOUT: usize = 83;
const GAZE: usize = 84;
const PULSE: usize = 85;

struct LinePulse {
    started: Instant,
    original: Vec<u8>,
}
impl LinePulse {
    fn level(elapsed: Duration) -> u8 {
        let phase = (elapsed.as_millis() % 1600) as f32 / 1600.;
        (127.5 * (1. + (phase * std::f32::consts::TAU).cos())).round() as u8
    }
}

pub fn eye_rgb(data: &Data) -> u32 {
    data.settings["island"]["eyeColor"]
        .as_u64()
        .filter(|v| *v <= 0xffffff)
        .unwrap_or(0xa827f0) as u32
}
impl State {
    fn show_summary(&self) -> bool {
        self.page.is_some() || self.feed.has_unread()
    }
}
fn codex_foreground() -> bool {
    NotificationApp::Codex.owns(unsafe { GetForegroundWindow() })
}
impl Desk {
    pub(super) fn island_enabled(&self) -> bool {
        self.data.settings["island"]["enabled"] != false
    }

    pub(super) fn island_preferences_changed(&mut self) {
        if !self.island_enabled() {
            self.isle.feed.pause();
            self.isle.visibility = visibility::Visibility::default();
        } else if !self.isolated {
            self.evaluate_island();
        }
        self.redraw_island();
    }
    pub(super) fn island_animation_start(&self) -> Option<Instant> {
        self.isle.fold.as_ref().map(|fold| fold.started)
    }
    pub(super) fn advance_island_animation(&mut self) {
        let Some(fold) = self.isle.fold.as_mut() else {
            return;
        };
        let Some((target, frame)) = self.isle.frame.as_mut() else {
            self.isle.fold = None;
            return;
        };
        if !fold.advance(self.island, *target, frame, self.isle.showing_line) {
            self.isle.fold = None;
        }
    }
    fn pulse_line(&mut self, now: Instant) {
        if self.isle.fold.is_some() || !self.isle.showing_line {
            return;
        }
        if let Some(pulse) = &self.isle.pulse
            && let Some((rect, frame)) = &mut self.isle.frame
        {
            let level = LinePulse::level(now.saturating_duration_since(pulse.started));
            frame.shade_line(&pulse.original, level);
            frame.draw(self.island, *rect);
        }
    }
    pub fn redraw_island(&mut self) {
        if self.isle.grab.is_some() || self.island.is_null() {
            return;
        }
        unsafe {
            KillTimer(self.island, GAZE);
            KillTimer(self.island, PULSE);
            self.isle.pulse = None;
            let follow = self.data.settings["island"]["followEyes"] != false;
            if !follow {
                self.isle.look = (0., 0.);
            }
            if !self.island_enabled() {
                self.isle.frame = None;
                self.isle.fold = None;
                ShowWindow(self.island, SW_HIDE);
                return;
            }
            let hidden = self.isle.visibility.hidden;
            let surface = if hidden {
                self.island_line()
            } else {
                self.island_surface()
            };
            if let Some((rect, mut frame)) = surface {
                let animate = !self.isolated;
                if !animate || self.isle.frame.as_ref().is_none_or(|old| old.0 != rect) {
                    self.isle.fold = None;
                }
                if animate
                    && hidden != self.isle.showing_line
                    && let Some(from) = self.isle.frame.take()
                {
                    self.isle.fold = Fold::new(&self.data, from, rect);
                }
                if self.isle.fold.is_none() {
                    frame.draw(self.island, rect);
                }
                if hidden
                    && self.isle.feed.has_unread()
                    && SetTimer(self.island, PULSE, 40, None) != 0
                {
                    self.isle.pulse = Some(LinePulse {
                        started: Instant::now(),
                        original: frame.snapshot_pixels(),
                    });
                }
                self.isle.frame = Some((rect, frame));
                self.isle.showing_line = hidden;
                if !hidden && follow && rect.w as f64 / self.island_geometry().1 >= 286. {
                    SetTimer(self.island, GAZE, 30, None);
                }
                if IsWindowVisible(self.island) == 0 {
                    ShowWindow(self.island, SW_SHOWNOACTIVATE);
                }
            }
        }
    }
    fn expand(&mut self, page: Option<Slot>) {
        self.expand_with(page, None);
    }
    fn expand_with(&mut self, page: Option<Slot>, reveal: Option<feed::Card>) {
        self.isle.visibility.touch(Instant::now());
        self.isle.until = reveal
            .as_ref()
            .map(|_| std::time::Instant::now() + std::time::Duration::from_secs(5));
        self.isle.reveal = reveal;
        self.isle.start = 0;
        self.isle.page = page;
        if page == Some(Weather) && !self.isolated {
            self.isle.weather.refresh(
                &self.data.root,
                text(&self.data.settings["island"]["weatherCity"]),
                false,
            );
        }
        if !self.isolated && self.isle.reveal.is_none() && matches!(page, Some(Alerts | Codex)) {
            self.isle.feed.request(true, &self.data.root);
        }
        if !self.island.is_null() {
            unsafe {
                if page.is_some() {
                    SetTimer(self.island, TIMEOUT, 45, None);
                } else {
                    KillTimer(self.island, TIMEOUT);
                }
            }
        }
        self.redraw_island();
    }
    pub fn island_tick(&mut self) {
        if self.isolated {
            return;
        }
        if !self.island_enabled() {
            self.isle.feed.pause();
            self.isle.visibility = visibility::Visibility::default();
            if self.isle.page.is_some() {
                self.expand(None);
            }
            return;
        }
        let badges_visible = matches!(self.isle.page, Some(Alerts | Codex));
        let badges_changed = self
            .isle
            .badges
            .poll(badges_visible || self.isle.feed.has_unread());
        let changed =
            (badges_changed && badges_visible) | self.isle.feed.poll() | self.isle.weather.poll();
        if self
            .isle
            .reveal
            .as_ref()
            .is_some_and(|c| !self.isle.feed.unread.contains(c))
        {
            self.expand(None);
        }
        self.isle.feed.request(false, &self.data.root);
        self.isle.weather.refresh(
            &self.data.root,
            text(&self.data.settings["island"]["weatherCity"]),
            false,
        );
        if self.isle.pressed && unsafe { GetAsyncKeyState(VK_LBUTTON as i32) >= 0 } {
            self.isle.pressed = false;
            self.isle.line_press = false;
        }
        let pending = self.isle.feed.pending.take();
        let was_hidden = self.isle.visibility.hidden;
        if pending.is_some() {
            self.isle.visibility.touch(Instant::now());
        }
        self.evaluate_island();
        if let Some(card) = pending
            && !self.isle.visibility.hidden
            && self.isle.page.is_none()
            && self.isle.grab.is_none()
            && !codex_foreground()
        {
            self.expand_with(Some(Codex), Some(card));
        } else if was_hidden != self.isle.visibility.hidden
            || (changed && !self.isle.visibility.hidden)
            // A Codex reply can arrive while fullscreen keeps the line hidden.
            || (self.isle.visibility.hidden && self.isle.feed.has_unread() != self.isle.pulse.is_some())
        {
            self.redraw_island();
        }
    }
    pub(super) fn shell_listening(&self) -> bool {
        self.isle.feed.listening
    }
    pub fn watch_shell(&mut self) -> u32 {
        if self.isolated || self.island.is_null() {
            return 0;
        }
        unsafe {
            // A DPI change can send TaskbarCreated without replacing Explorer.
            // Windows rejects a duplicate registration on the same HWND.
            if self.isle.feed.listening {
                DeregisterShellHookWindow(self.island);
            }
            let id = RegisterWindowMessageW(wide("SHELLHOOK").as_ptr());
            self.isle.feed.listening = id != 0 && RegisterShellHookWindow(self.island) != 0;
            id
        }
    }
    pub fn shell_alert(&mut self, msg: &MSG) {
        if !self.island_enabled() {
            return;
        }
        // HSHELL_WINDOWACTIVATED / HSHELL_RUDEAPPACTIVATED can precede
        // the next status tick when the user switches back quickly.
        if matches!(msg.wParam, 4 | 0x8004) && self.isle.feed.sync_wechat() {
            self.evaluate_island();
            self.redraw_island();
        }
        if msg.wParam == 0x8006
            && unsafe { GetForegroundWindow() != msg.lParam as HWND }
            && self.isle.feed.wechat(msg.lParam as HWND)
        {
            self.isle.visibility.touch(Instant::now());
            self.evaluate_island();
            self.redraw_island();
        }
    }
}

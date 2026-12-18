//! Persistent left-hand switcher. The compositor owns all preview pixels.
//! A shaped host sits immediately behind the input/badge layer.
use super::*;
use std::time::Instant;
use windows_sys::Win32::Graphics::{
    Dwm::*,
    Gdi::{CreatePolyPolygonRgn, DeleteObject, SetWindowRgn, WINDING},
};

const CENTER: (i32, i32) = (144, 90);
const OUTER: (i32, i32) = (118, 74);
pub(crate) const SIDE_WIDTH: i32 = CENTER.0 + 16;
const PITCH: i32 = (CENTER.1 + OUTER.1) / 2 + 17;
const STEP_SECONDS: f32 = 0.22;
mod geometry;
mod render;
mod thumbnails;
use geometry::*;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::{check_layout, check_restore};

struct Slide {
    from: f32,
    start: Instant,
    seconds: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Hit(usize, u32);

#[derive(Default)]
pub(crate) struct Deck {
    host: HWND,
    previews: Vec<Preview>,
    layout: Vec<(Hit, R)>,
    badges: Vec<(Hit, R)>,
    shapes: Vec<R>,
    keys: Vec<Hit>,
    center: usize,
    position: f32,
    slide: Option<Slide>,
    hot: Option<Hit>,
    down: Option<Hit>,
    area: Option<R>,
    pub(crate) tick: Option<Instant>,
    zoom: Vec<(Hit, f32)>,
    wheel_delta: i32,
    wheel_anchor: Option<(i32, i32)>,
}

struct Preview {
    key: Hit,
    tokens: Vec<isize>,
    placed: Option<(R, i32, i32, Vec<R>)>,
}
fn growth(level: f32) -> (i32, i32) {
    ((4. * level).round() as i32, (2. * level).round() as i32)
}
impl Deck {
    fn sync(&mut self, keys: Vec<Hit>) {
        if keys == self.keys {
            return;
        }
        let last = keys.len().saturating_sub(1);
        let index = if self.keys.is_empty() {
            usize::from(keys.len() >= 3)
        } else {
            self.keys
                .get(self.center)
                .and_then(|key| keys.iter().position(|k| k == key))
                .unwrap_or(self.center.min(last))
        };
        if self.keys.get(self.center) != keys.get(index) || self.slide.is_none() {
            self.position = index as f32;
            self.slide = None;
        } else {
            let shift = index as f32 - self.center as f32;
            self.position = (self.position + shift).clamp(0., last as f32);
            if let Some(slide) = &mut self.slide {
                slide.from = (slide.from + shift).clamp(0., last as f32);
            }
        }
        self.keys = keys;
        self.center = index;
    }

    // Keep the travelling pair a fixed pitch apart. The outer card folds
    // under its neighbour and is fully covered at the midpoint.
    fn stack(&self, width: i32, height: i32) -> Vec<(usize, R)> {
        let front = self.position.round() as usize;
        let mut slots = Vec::with_capacity(3);
        for index in front.saturating_sub(1)..(front + 2).min(self.keys.len()) {
            let distance = index as f32 - self.position;
            let t = distance.abs().min(1.);
            let fold = ((distance.abs() - 1.) * 2.).clamp(0., 1.);
            let offset = PITCH as f32 * (t - 0.5 * fold);
            let half_size = |center: i32, outer: i32, inset: f32| {
                ((center as f32 + (outer - center) as f32 * t) * 0.5 - inset * fold).round() as i32
            };
            let w = half_size(CENTER.0, OUTER.0, 15.);
            let h = half_size(CENTER.1, OUTER.1, 12.);
            let cy = height / 2 + (distance.signum() * offset).round() as i32;
            let b = r(width / 2 - w, cy - h, 2 * w, 2 * h);
            slots.push((index, self.enlarged(self.keys[index], b)));
        }
        slots.sort_by(|a, b| {
            (a.0 as f32 - self.position)
                .abs()
                .total_cmp(&(b.0 as f32 - self.position).abs())
        });
        slots
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<Hit> {
        self.badges
            .iter()
            .rev()
            .chain(self.layout.iter().rev())
            .find_map(|&(hit, b)| {
                (x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h).then_some(hit)
            })
    }
    fn point(&mut self, x: i32, y: i32) -> Option<Hit> {
        // Windows can send synthetic mouse moves when the region changes.
        if let Some((ax, ay)) = self.wheel_anchor {
            if ax.abs_diff(x) <= 3 && ay.abs_diff(y) <= 3 {
                return self.hot;
            }
            self.wheel_anchor = None;
            self.wheel_delta = 0;
        }
        self.hit_at(x, y)
    }
    fn focus(&mut self, hit: Option<Hit>) -> bool {
        if self.hot == hit {
            return false;
        }
        self.hot = hit;
        if let Some(key) = hit
            && !self.zoom.iter().any(|&(k, _)| k == key)
        {
            self.zoom.push((key, 0.));
        }
        if !self.zoom.is_empty() {
            self.tick.get_or_insert_with(Instant::now);
        }
        true
    }
    fn advance(&mut self, now: Instant, snap: bool) -> bool {
        let Some(last) = self.tick.take() else {
            return false;
        };
        let dt = now.saturating_duration_since(last).as_secs_f32();
        let mut changed = false;
        if let Some(slide) = &self.slide {
            let t = now.saturating_duration_since(slide.start).as_secs_f32() / slide.seconds;
            let end = self.center as f32;
            if snap || t >= 1. {
                self.position = end;
                self.slide = None;
            } else {
                self.position = slide.from + (end - slide.from) * t * t * (3. - 2. * t);
                self.tick = Some(now);
            }
            changed = true;
        }
        for (key, level) in &mut self.zoom {
            let old = growth(*level);
            if motion::fade(level, self.hot == Some(*key), dt, snap) {
                self.tick = Some(now);
            }
            changed |= old != growth(*level);
        }
        self.zoom
            .retain(|&(key, level)| self.hot == Some(key) || level > 0.);
        changed
    }
    fn enlarged(&self, key: Hit, b: R) -> R {
        let level = self
            .zoom
            .iter()
            .find(|&&(k, _)| k == key)
            .map_or(0., |&(_, v)| v);
        let (x, y) = growth(level);
        r(b.x - x, b.y - y, b.w + 2 * x, b.h + 2 * y)
    }
    fn travel(&mut self, steps: i32) -> bool {
        let target = self
            .center
            .saturating_add_signed(steps as isize)
            .min(self.keys.len().saturating_sub(1));
        if self.center == target {
            return false;
        }
        self.focus(None);
        self.center = target;
        let start = Instant::now();
        let distance = (target as f32 - self.position).abs();
        self.slide = Some(Slide {
            from: self.position,
            start,
            seconds: (STEP_SECONDS * distance.sqrt()).clamp(0.1, 0.36),
        });
        self.tick = Some(start);
        true
    }
    fn wheel(&mut self, x: i32, y: i32, delta: i32) -> bool {
        if self.down.is_some() {
            return false;
        }
        self.wheel_delta += delta;
        let steps = -(self.wheel_delta / 120);
        self.wheel_delta %= 120;
        if !self.travel(steps) {
            return false;
        }
        self.wheel_anchor = Some((x, y));
        true
    }
}
impl Desk {
    pub(crate) unsafe fn card_event(&mut self, msg: &MSG) -> bool {
        let deck = &mut self.console.cards;
        let mut x = msg.lParam as i16 as i32;
        let mut y = (msg.lParam >> 16) as i16 as i32;
        // Wheel messages carry screen coordinates, button/move messages use client coordinates.
        if msg.message == WM_MOUSEWHEEL
            && let Some(area) = self.console.side_area
        {
            x -= area.x;
            y -= area.y;
        }
        let x = (x as f64 / self.scale).floor() as i32;
        let y = (y as f64 / self.scale).floor() as i32;
        if matches!(msg.message, WM_MOUSEMOVE | WM_MOUSEWHEEL) {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.side,
                ..Default::default()
            };
            TrackMouseEvent(&mut tracking);
        }
        match msg.message {
            APPBAR_REPOSITION => self.sync_cards(),
            WM_MOUSEMOVE => {
                let hit = deck.point(x, y);
                if hit.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
                if deck.focus(hit) {
                    self.draw_cards();
                }
            }
            windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => {
                deck.wheel_anchor = None;
                deck.wheel_delta = 0;
                if deck.focus(None) {
                    self.draw_cards();
                }
            }
            WM_MOUSEWHEEL => {
                if deck.wheel(x, y, (msg.wParam >> 16) as i16 as i32) {
                    self.draw_cards();
                }
            }
            WM_LBUTTONDOWN => {
                let hit = deck.hit_at(x, y);
                deck.down = hit;
                if hit.is_some() {
                    SetCapture(self.side);
                    self.draw_cards();
                }
            }
            WM_LBUTTONUP => {
                let hit = deck.hit_at(x, y);
                if GetCapture() == self.side {
                    ReleaseCapture();
                }
                let down = deck.down.take();
                if hit == down
                    && let Some(Hit(hwnd, pid)) = hit
                {
                    let foreground = GetForegroundWindow();
                    self.show(Closed);
                    if let Some(win) = self
                        .console
                        .tasks
                        .groups
                        .iter()
                        .flat_map(|g| &g.windows)
                        .find(|w| w.hwnd == hwnd && w.pid == pid)
                        .cloned()
                    {
                        self.switch_window(&win, foreground, "card");
                    }
                    self.probe_fullscreen();
                }
                self.draw_cards();
            }
            _ => return false,
        }
        true
    }
}

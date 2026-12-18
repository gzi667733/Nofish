mod icons;
use super::*;
use icons::IconMotion;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, VREFRESH},
    System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
        TIMER_ALL_ACCESS,
    },
};

pub(super) struct Fold {
    pub(super) started: Instant,
    from: (R, Frame),
    pub(super) target: R,
    buffer: Frame,
}
impl Fold {
    pub(super) fn new(data: &Data, from: (R, Frame), target: R) -> Option<Self> {
        let bounds = r(0, 0, target.w.max(from.0.w), target.h.max(from.0.h));
        let buffer = Canvas::blank(bounds, 1., data).freeze(&[], false)?;
        Some(Self {
            started: Instant::now(),
            from,
            target,
            buffer,
        })
    }
    const BAR_TIME: Duration = Duration::from_millis(210);

    pub(super) fn bar(
        data: &Data,
        from: (R, Frame),
        target: R,
        previous: Option<Self>,
    ) -> Option<Self> {
        if let Some(mut back) = previous
            && back.from.0 == target
            && back.target == from.0
        {
            // Reverse on the same curve if the user switches back mid-flight.
            back.started = Instant::now() - Self::BAR_TIME.saturating_sub(back.started.elapsed());
            back.from = from;
            back.target = target;
            return Some(back);
        }
        Self::new(data, from, target)
    }

    // The final frame is drawn once at full resolution and then cached.
    pub(super) fn advance(
        &mut self,
        hwnd: HWND,
        target: R,
        frame: &mut Frame,
        hiding: bool,
    ) -> bool {
        let duration = if hiding { 0.20 } else { 0.17 };
        let t = self.started.elapsed().as_secs_f32() / duration;
        if t >= 1. {
            frame.draw(hwnd, target);
            return false;
        }
        let (area, alpha) = Self::sample(self.from.0, target, t);
        self.buffer
            .draw_fold(hwnd, area, &self.from.1, frame, alpha);
        true
    }

    pub(super) fn sample(from: R, to: R, t: f32) -> (R, f32) {
        let p = t.clamp(0., 1.);
        let eased = p * p * (3. - 2. * p);
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * eased).round() as i32;
        let width = lerp(from.w, to.w);
        let center = lerp(from.x + from.w / 2, to.x + to.w / 2);
        (
            r(
                center - width / 2,
                lerp(from.y, to.y),
                width,
                lerp(from.h, to.h),
            ),
            eased,
        )
    }
}
// Share one wake-up across the desktop windows. Never change the system timer
// resolution, and let GetMessage block normally once the last animation ends.
pub struct FrameClock {
    handle: HANDLE,
    period: Duration,
    deadline: Option<Instant>,
    armed: Option<Instant>,
    pub pending_status: Option<Instant>,
}
impl FrameClock {
    pub fn new() -> Self {
        Self {
            handle: unsafe {
                CreateWaitableTimerExW(
                    null(),
                    null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            },
            period: Duration::from_secs_f64(1. / 60.),
            deadline: None,
            armed: None,
            pending_status: None,
        }
    }
    pub fn refresh(&mut self) {
        unsafe {
            let dc = GetDC(null_mut());
            if !dc.is_null() {
                let hz = GetDeviceCaps(dc, VREFRESH as i32);
                ReleaseDC(null_mut(), dc);
                let hz = if hz < 24 { 60 } else { hz.min(240) };
                self.period = Duration::from_secs_f64(1. / hz as f64);
                self.deadline = None;
            }
        }
    }
    unsafe fn wait(&mut self, due: Instant) {
        let delay = due.saturating_duration_since(Instant::now());
        if delay.is_zero() {
            return;
        }
        if !self.handle.is_null() && self.armed != Some(due) {
            let ticks = -((delay.as_nanos() / 100).max(1) as i64);
            self.armed =
                (SetWaitableTimer(self.handle, &ticks, 0, None, null(), 0) != 0).then_some(due);
        }
        let armed = self.armed == Some(due);
        let timeout = if armed {
            u32::MAX
        } else {
            (delay.as_secs_f64() * 1000.).ceil() as u32
        };
        let result = MsgWaitForMultipleObjectsEx(
            u32::from(armed),
            if armed { &self.handle } else { null() },
            timeout,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
        if result == WAIT_OBJECT_0 && armed {
            self.armed = None;
        }
        if result == WAIT_FAILED {
            std::thread::sleep(delay);
        }
    }
}
impl Drop for FrameClock {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

impl Desk {
    pub unsafe fn next_message(&mut self, msg: &mut MSG) -> bool {
        loop {
            let Some(start) = self
                .motion
                .tick
                .or(self.motion.panel_tick)
                .or_else(|| self.window_fade.as_ref().map(|f| f.started))
                .or_else(|| self.island_animation_start())
                .or(self.console.cards.tick)
                .or_else(|| self.console.transition.as_ref().map(|f| f.started))
            else {
                self.clock.deadline = None;
                return GetMessageW(msg, null_mut(), 0, 0) > 0;
            };
            let period = self.clock.period;
            let due = *self.clock.deadline.get_or_insert(start + period);
            let now = Instant::now();
            // Service input while waiting. When rendering overruns, allow input
            // through as well and skip missed frames instead of bursting.
            if now < due || now.duration_since(due) >= period {
                if PeekMessageW(msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    return msg.message != WM_QUIT;
                }
                if now < due {
                    self.clock.wait(due);
                    continue;
                }
            }
            self.clock.deadline = Some(if now.duration_since(due) > period / 2 {
                now + period
            } else {
                due + period
            });
            *msg = MSG {
                hwnd: self.main,
                message: FRAME,
                ..Default::default()
            };
            return true;
        }
    }
    pub fn animating(&self) -> bool {
        self.motion.tick.is_some()
            || self.motion.panel_tick.is_some()
            || self.console.cards.tick.is_some()
            || self.console.transition.is_some()
            || self.window_fade.is_some()
    }
    pub fn advance_motion(&mut self) {
        self.advance_window_fade();
        self.advance_island_animation();
        self.advance_cards();
        if let Some(fold) = &mut self.console.transition {
            let t = fold.started.elapsed().as_secs_f32() / Fold::BAR_TIME.as_secs_f32();
            if let Some(frame) = &self.bar_frame
                && t < 1.
            {
                let (area, alpha) = Fold::sample(fold.from.0, fold.target, t);
                fold.buffer
                    .draw_fold(self.main, area, &fold.from.1, frame, alpha);
            } else {
                self.console.transition = None;
                self.present(true, 0., true);
            }
        }
        if self.motion.tick.is_some() {
            self.animate();
        }
        if self.motion.panel_tick.is_some() {
            self.animate_panel();
        }
    }
}

#[derive(Default)]
pub struct Motion {
    pub bar: Action,
    pub popup: Action,
    pointer: Option<f64>,
    frames: Vec<IconMotion>,
    tick: Option<Instant>,
    pub panel_tick: Option<Instant>,
}

pub fn fade(level: &mut f32, active: bool, dt: f32, snap: bool) -> bool {
    let target = if active { 1. } else { 0. };
    if snap || (*level - target).abs() < 0.008 {
        *level = target;
        return false;
    }
    *level += (target - *level) * (1. - (-dt / 0.046).exp());
    true
}
pub(super) fn magnifiable(a: Action) -> bool {
    matches!(a, Go(Launcher | Folder(_)) | Pin(_) | Running(_))
}
impl Motion {
    // 只根据固定槽位计算波浪，避免图标上抬或让位后反过来影响下一帧。
    fn magnify(&mut self, hits: &Hits, press: Action, dt: f64) -> bool {
        let count = hits.iter().take_while(|(_, a)| magnifiable(*a)).count();
        self.frames.resize(count, IconMotion::default());
        let mut moving = false;
        for (t, (b, action)) in self.frames.iter_mut().zip(hits) {
            let weight = self.pointer.map_or(0., |x| {
                let distance = ((x - b.x as f64) / b.w as f64 - 0.5).abs();
                let phase = (distance / 2.25).min(1.) * std::f64::consts::PI;
                (1. + phase.cos()) * 0.5
            });
            moving |= t.advance(weight, *action == press, dt);
        }
        moving
    }
    pub(super) fn reset_console(&mut self) {
        self.tick = None;
        self.pointer = None;
        self.bar = Blank;
        self.frames.clear();
    }
    pub fn scale(&self, i: usize) -> f32 {
        self.frames.get(i).map_or(1., IconMotion::scale)
    }
    pub fn glow(&self, i: usize) -> u32 {
        self.frames.get(i).map_or(0, IconMotion::glow)
    }
}

impl Desk {
    pub(super) fn enhanced(&self) -> bool {
        self.console.folded.is_none()
    }
    pub fn frame(&mut self, dt: f64) -> bool {
        self.enhanced() && self.motion.magnify(&self.bar_hits, self.pressed, dt)
    }
    pub fn animate(&mut self) {
        let now = Instant::now();
        let dt = self
            .motion
            .tick
            .map_or(self.clock.period.as_secs_f64(), |i| {
                now.duration_since(i).as_secs_f64()
            });
        let ongoing = self.frame(dt);
        let more = self.present(true, dt as f32, false);
        let ongoing = ongoing || more;
        self.motion.tick = ongoing.then_some(now);
    }
    pub fn animate_panel(&mut self) {
        if self.page == Closed {
            return;
        }
        let now = Instant::now();
        let dt = self
            .motion
            .panel_tick
            .map_or(self.clock.period.as_secs_f32(), |i| {
                now.duration_since(i).as_secs_f32()
            });
        let ongoing = self.present(false, dt, false);
        self.motion.panel_tick = ongoing.then_some(now);
    }
    pub fn hover(&mut self, bar: bool, action: Action, x: f64) {
        if bar {
            let position = if self.enhanced() {
                let in_gap = action == Blank
                    && self.bar_hits.first().is_some_and(|(b, _)| x >= b.x as f64)
                    && self
                        .bar_hits
                        .iter()
                        .take_while(|(_, a)| magnifiable(*a))
                        .last()
                        .is_some_and(|(b, _)| x < (b.x + b.w) as f64);
                (magnifiable(action) || in_gap).then_some(x)
            } else {
                None
            };
            let changed = self.motion.bar != action;
            if !changed && self.motion.pointer == position {
                return;
            }
            self.motion.bar = action;
            self.motion.pointer = position;
            if self.motion.tick.is_none() {
                self.animate();
            }
        } else if self.motion.popup != action && self.page != Closed {
            self.motion.popup = action;
            if self.motion.panel_tick.is_none() {
                self.animate_panel();
            }
        }
    }
    #[cfg(feature = "dev-preview")]
    pub(super) fn enhanced_preview(
        &mut self,
        path: &std::path::Path,
        action: Action,
    ) -> std::io::Result<()> {
        let Some(&(b, _)) = self.bar_hits.iter().find(|(_, a)| *a == action) else {
            return Ok(());
        };
        self.motion.bar = action;
        self.motion.pointer = Some(b.x as f64 + b.w as f64 / 2.);
        self.frame(0.55);
        let result = self.preview_frame(true, path);
        self.motion.reset_console();
        result
    }
    #[cfg(feature = "dev-preview")]
    pub fn hover_preview(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        if let Some(&(b, action)) = self
            .bar_hits
            .iter()
            .find(|(_, a)| matches!(a, Go(Folder(_))))
        {
            self.motion.bar = action;
            self.motion.pointer = Some((b.x + b.w / 2) as f64);
            self.frame(0.45);
            self.preview_frame(true, &dir.join("hover.png"))?;
            self.pressed = action;
            for _ in 0..9 {
                self.frame(1. / 60.);
            }
            self.preview_frame(true, &dir.join("pressed.png"))?;
            self.motion = Motion::default();
            self.pressed = Blank;
        }
        Ok(())
    }
}
#[cfg(test)]
pub(super) fn check_bar_transition(d: &mut Desk) {
    let saved = d.data.settings.clone();
    d.data.settings["dock"]["showStatusBar"] = true.into();
    let work = d.work;
    let scale = d.scale;
    d.work = r(0, 0, 1920, 1080);
    d.scale = 1.25;
    running::demo(d);
    let wide = d.console.strip.unwrap();
    d.console.taskbar = false;
    d.redraw_bar();
    let small = d.bar;
    assert!(small.w < wide.w);
    let hwnd = d.main;
    let width = || unsafe {
        let mut rect = RECT::default();
        assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
        rect.right - rect.left
    };
    d.console.taskbar = true;
    d.change_bar_layout(true);
    assert_eq!(d.bar, wide);
    assert!(d.animating());
    d.redraw_bar(); // AppBar and foreground notifications can arrive mid-change.
    let half = Fold::BAR_TIME / 2;
    d.console.transition.as_mut().unwrap().started = Instant::now() - half;
    d.advance_motion();
    let mid = width();
    assert!(small.w < mid && mid < wide.w);
    let frame = &d.console.transition.as_ref().unwrap().buffer;
    let pixels = frame.snapshot_pixels();
    let centre = (wide.w * (wide.h / 2) + mid / 2) as usize * 4;
    assert_ne!(pixels[centre + 3], 0);
    d.console.taskbar = false;
    d.change_bar_layout(true);
    assert_eq!(d.bar, small);
    assert_eq!(d.console.strip, Some(wide));
    d.console.transition.as_mut().unwrap().started = Instant::now() - Fold::BAR_TIME;
    d.advance_motion();
    assert!(d.console.transition.is_none());
    assert_eq!(width(), small.w);
    d.redraw_bar();
    d.console.taskbar = true;
    d.change_bar_layout(true);
    d.console.transition.as_mut().unwrap().started = Instant::now() - Fold::BAR_TIME;
    d.advance_motion();
    assert_eq!(width(), wide.w);
    assert!(d.console.transition.is_none());
    d.console = Default::default();
    d.work = work;
    d.scale = scale;
    d.data.settings = saved;
    d.redraw_bar();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enhanced_wave_tracks_across_groups_and_settles() {
        let hits: Hits = [
            Go(Launcher),
            Go(Folder(0)),
            Pin(0),
            Running(0),
            Running(1),
            Go(Calendar),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, a)| (r(12 + i as i32 * 42, 0, 42, 44), a))
        .collect();
        let mut m = Motion {
            pointer: Some(117.),
            ..Default::default()
        };
        assert!(m.magnify(&hits, Blank, 0.016));
        assert!(m.scale(2) > 1. && m.scale(2) < 1.58);
        assert!(!m.magnify(&hits, Blank, 0.6));
        assert_eq!(m.scale(2), 1.58);
        assert!(m.scale(1) > 1.3 && m.scale(0) < 1.03);
        assert_eq!(m.scale(1), m.scale(3));
        assert_eq!(m.scale(0), m.scale(4));
        m.pointer = Some(138.);
        m.magnify(&hits, Blank, 0.6);
        assert_eq!(m.scale(2), m.scale(3));
        assert_eq!(m.scale(5), 1.);
        m.pointer = None;
        assert!(!m.magnify(&hits, Blank, 0.6));
        assert!((0..5).all(|i| m.scale(i) == 1.));
    }
    #[test]
    fn wave_crosses_icon_boundaries_and_gaps_continuously() {
        let hits = vec![(r(0, 0, 46, 56), Go(Folder(0))), (r(46, 0, 46, 56), Pin(0))];
        let mut m = Motion::default();
        let mut previous = 1.58;
        for x in 230..=690 {
            m.pointer = Some(x as f64 / 10.);
            assert!(!m.magnify(&hits, Blank, 0.4));
            assert!((previous - m.scale(0)).abs() < 0.004);
            assert!(m.scale(0) <= previous);
            if x == 460 {
                assert_eq!(m.scale(0), m.scale(1));
            }
            previous = m.scale(0);
        }
        assert!(previous > 1.3);
        assert_eq!(m.scale(1), 1.58);
    }
    #[test]
    fn fade_reverses_and_stops() {
        let mut level = 0.;
        assert!(fade(&mut level, true, 0.016, false));
        let rising = level;
        assert!(fade(&mut level, false, 0.016, false));
        assert!(level > 0. && level < rising);
        for _ in 0..30 {
            fade(&mut level, false, 0.016, false);
        }
        assert_eq!(level, 0.);
        assert!(!fade(&mut level, true, 0., true));
        assert_eq!(level, 1.);
    }
}

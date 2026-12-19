//! All window coordinates are physical desktop pixels, including negative origins.
use super::*;
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint,
};
mod coverage;
mod placement;
pub(super) use coverage::{cloaked, fullscreen_on, restores_maximized, window_coverage};
pub(super) use placement::PLACE_NEW;

fn monitor_at(point: POINT, fallback: u32) -> Option<(HMONITOR, MONITORINFO)> {
    unsafe {
        let monitor = MonitorFromPoint(point, fallback);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.is_null() || GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        Some((monitor, info))
    }
}
pub(super) fn screen_for(work: R) -> Option<(HMONITOR, MONITORINFO)> {
    monitor_at(
        POINT {
            x: work.x + work.w / 2,
            y: work.y + work.h / 2,
        },
        MONITOR_DEFAULTTONULL,
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Display {
    pub bounds: R,
    pub work: R,
    pub scale: f64,
}
pub(super) fn at(x: i32, y: i32) -> Option<Display> {
    unsafe {
        let (monitor, info) = monitor_at(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY)?;
        let rect = |a: RECT| r(a.left, a.top, a.right - a.left, a.bottom - a.top);
        let bounds = rect(info.rcMonitor);
        let mut work = rect(info.rcWork);
        if bounds.w <= 0 || bounds.h <= 0 {
            return None;
        }
        if work.w <= 0 || work.h <= 0 {
            work = bounds;
        }
        let (mut dx, mut dy) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) < 0 || dx == 0 {
            dx = GetDpiForSystem();
        }
        Some(Display {
            bounds,
            work,
            scale: (f64::from(dx) / 96.).max(1.),
        })
    }
}
pub(super) const REFLOW: usize = 97;
impl Desk {
    pub(super) fn panel_space(&self) -> (R, f64) {
        self.popup_display
            .map_or((self.work, self.scale), |d| (d.work, d.scale))
    }
    pub(super) fn anchor_panel(&mut self, opening: bool) {
        if self.isolated || self.page == Closed {
            return;
        }
        let point = if self.page == Launcher
            && self.data.settings["display"]["launcherFollowsPointer"] != false
        {
            if opening {
                let mut p = POINT::default();
                (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
            } else {
                Some((
                    self.panel.x + self.panel.w / 2,
                    self.panel.y + self.panel.h / 2,
                ))
            }
        } else if self.dirs() {
            self.files.center
        } else if matches!(self.page, Settings | FontList | Quick) {
            self.options.center
        } else {
            None
        };
        let next = point.and_then(|(x, y)| at(x, y));
        if next != self.popup_display {
            self.reusable = false;
        }
        self.popup_display = next;
    }
    pub(super) fn drag_display(&mut self, pt: (i32, i32), grab: (i32, i32)) -> bool {
        if self.isolated {
            return false;
        }
        let Some(target) = at(pt.0, pt.1) else {
            return false;
        };
        let old = self.panel_scale();
        let space = self.panel_space();
        if space == (target.work, target.scale) {
            return false;
        }
        self.popup_display = Some(target);
        let factor = self.panel_scale() / old;
        let px = |n: i32| (f64::from(n) * factor).round() as i32;
        let grip = (px(grab.0), px(grab.1));
        let center = Some((
            pt.0 - grip.0 + px(self.panel.w) / 2,
            pt.1 - grip.1 + px(self.panel.h) / 2,
        ));
        self.options.grab = Some(grip);
        if self.dirs() {
            self.files.center = center;
        } else {
            self.options.center = center;
        }
        self.redraw();
        true
    }
    pub(super) fn reflow(&mut self, reset: bool) {
        if reset {
            self.data.wallpaper.take();
            self.images = Default::default();
            self.end_grab(true);
            self.scroll.glass.clear();
        }
        self.reusable = false;
        self.screen();
        self.sync_cards();
        self.position_strip();
        self.screen();
        self.anchor_panel(false);
        self.redraw_bar();
        self.probe_fullscreen();
        self.redraw_island();
        self.redraw();
        let center = Some((
            self.panel.x + self.panel.w / 2,
            self.panel.y + self.panel.h / 2,
        ));
        if self.dirs() && self.files.center.is_some() {
            self.files.center = center;
        }
        if matches!(self.page, Settings | FontList) && self.options.center.is_some() {
            self.options.center = center;
        }
    }
}

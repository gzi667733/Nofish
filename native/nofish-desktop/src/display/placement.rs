//! 新建或从最大化、全屏还原的窗口只避让一次，不修改系统工作区。
use super::*;
use windows_sys::Win32::{
    Graphics::{
        Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::MonitorFromWindow,
    },
    System::Threading::GetCurrentProcessId,
};

pub(crate) const PLACE_NEW: usize = 98;

fn usable(work: R, header: Option<R>, bar: R, gap: i32) -> Option<R> {
    let mut top = work.y;
    let mut bottom = work.y + work.h;
    if let Some(header) = header {
        top = top.max(header.y + header.h + gap);
    }
    if bar.h > 0 && bar.y < bottom && bar.y + bar.h > work.y {
        if bar.y + bar.h / 2 < work.y + work.h / 2 {
            top = top.max(bar.y + bar.h + gap);
        } else {
            bottom = bottom.min(bar.y - gap);
        }
    }
    (bottom > top && work.w > 0).then(|| r(work.x, top, work.w, bottom - top))
}

// Win32 positions the outside rectangle, including invisible resize borders.
// Fit the visible DWM frame, then put those borders back without guessing DPI.
fn target(space: R, outer: R, frame: R, resizable: bool) -> Option<R> {
    if frame.w <= 0 || frame.h <= 0 || outer.w <= 0 || outer.h <= 0 {
        return None;
    }
    let (w, h) = if resizable {
        (frame.w.min(space.w), frame.h.min(space.h))
    } else {
        (frame.w, frame.h)
    };
    let dest = space.fit(frame.x.into(), frame.y.into(), w, h);
    if dest == frame {
        return None;
    }
    let rect = r(
        outer.x + (dest.x - frame.x),
        outer.y + (dest.y - frame.y),
        outer.w + (w - frame.w),
        outer.h + (h - frame.h),
    );
    (rect.w > 0 && rect.h > 0).then_some(rect)
}

fn external_window(hwnd: HWND) -> Option<(HWND, u32)> {
    let mut pid = 0;
    unsafe {
        (GetWindowThreadProcessId(hwnd, &mut pid) != 0 && pid != GetCurrentProcessId())
            .then_some((hwnd, pid))
    }
}

impl Desk {
    pub(crate) fn track_restore(&mut self, covering: Option<usize>) {
        if self.console.last_covering.map(|(hwnd, _)| hwnd as usize) == covering {
            return;
        }
        let previous = self.console.last_covering.take();
        self.console.last_covering = covering.and_then(|id| external_window(id as HWND));
        // 还原时焦点可能仍在其他窗口。只复查原窗口，仍最大化或已最小化的由 fit_window 排除。
        if let Some(window) = previous {
            self.queue_placement(window);
        }
    }

    pub(crate) fn queue_opening(&mut self, hwnd: HWND) {
        if !self.isolated
            && !hwnd.is_null()
            && let Some(window) = external_window(hwnd)
        {
            self.queue_placement(window);
        }
    }

    fn queue_placement(&mut self, window: (HWND, u32)) {
        // 等待系统还原动画和 Console 布局更新，再按最新边界统一处理。
        let queue = &mut self.console.openings;
        if queue.is_empty() && unsafe { SetTimer(self.main, PLACE_NEW, 85, None) } == 0 {
            return;
        }
        if !queue.contains(&window) {
            queue.push(window);
        }
    }

    pub(crate) fn opening_space(&self, work: RECT) -> Option<R> {
        let left = self
            .console
            .side_area
            .map_or(work.left, |s| work.left.max(s.x + s.w));
        let work = r(left, work.top, work.right - left, work.bottom - work.top);
        // self.bar is the visible resting surface, not the larger input/zoom HWND.
        let gap = (6. * self.scale).round() as i32;
        usable(work, self.island_header(), self.bar, gap)
    }

    pub(crate) fn place_openings(&mut self) {
        unsafe {
            KillTimer(self.main, PLACE_NEW);
        }
        let windows = std::mem::take(&mut self.console.openings);
        if windows.is_empty() {
            return;
        }
        let Some((monitor, info)) = screen_for(self.work) else {
            return;
        };
        let work = info.rcWork;
        let Some(space) = self.opening_space(work) else {
            return;
        };
        for (hwnd, pid) in windows {
            unsafe {
                fit_window(hwnd, pid, monitor, &info, space);
            }
        }
    }
}

unsafe fn fit_window(hwnd: HWND, pid: u32, monitor: HMONITOR, info: &MONITORINFO, space: R) {
    let mut owner = 0;
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let resizable = style & WS_THICKFRAME != 0;
    let thread = GetWindowThreadProcessId(hwnd, &mut owner);
    if thread == 0
        || owner != pid
        || style & WS_CHILD != 0
        || (style & WS_CAPTION != WS_CAPTION && !resizable)
        || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) != 0
        || !GetWindow(hwnd, GW_OWNER).is_null()
        || IsWindowVisible(hwnd) == 0
        || IsIconic(hwnd) != 0
        || IsZoomed(hwnd) != 0
        || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != monitor
        || cloaked(hwnd)
        || window_coverage(hwnd, info).is_some()
    {
        return;
    }
    // 仅跳过正在移动或调整大小的目标窗口，其他窗口上的点击不应取消避让。
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if GetGUIThreadInfo(thread, &mut gui) != 0 && gui.hwndMoveSize == hwnd {
        return;
    }
    let mut outer = RECT::default();
    if GetWindowRect(hwnd, &mut outer) == 0 {
        return;
    }
    let mut frame = RECT::default();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        std::ptr::from_mut(&mut frame).cast(),
        size_of::<RECT>() as u32,
    ) < 0
    {
        frame = outer;
    }
    let rect = |a: RECT| r(a.left, a.top, a.right - a.left, a.bottom - a.top);
    let outer = rect(outer);
    if let Some(out) = target(space, outer, rect(frame), resizable) {
        let mut flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        if out.w == outer.w && out.h == outer.h {
            flags |= SWP_NOSIZE;
        }
        #[cfg(feature = "window-probe")]
        diagnostics::probe::note(
            hwnd,
            pid,
            "fit-window",
            format_args!(
                "rect={},{},{},{} flags={flags:x}",
                out.x, out.y, out.w, out.h
            ),
        );
        SetWindowPos(hwnd, null_mut(), out.x, out.y, out.w, out.h, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tall_window_keeps_width_and_invisible_borders() {
        let area = usable(
            r(240, 0, 2320, 1600),
            Some(r(946, 0, 698, 60)),
            r(640, 1478, 1521, 87),
            9,
        )
        .unwrap();
        let frame = r(347, 0, 1169, 1600);
        let outer = r(338, 0, 1187, 1609);
        assert_eq!(
            target(area, outer, frame, true),
            Some(r(338, 69, 1187, 1409))
        );
        let small = r(450, 1350, 800, 400);
        assert_eq!(
            target(area, small, small, false),
            Some(r(450, 1069, 800, 400))
        );
        let fits = r(500, 400, 800, 700);
        assert_eq!(target(area, fits, fits, true), None);
    }

    #[test]
    fn offsets_top_console_and_reserved_strip_use_actual_edges() {
        let work = r(-1920, -120, 1920, 1036);
        let header = r(-1220, -75, 320, 80);
        let strip = r(-1920, 916, 1920, 44);
        assert_eq!(
            usable(work, Some(header), strip, 8),
            Some(r(-1920, 13, 1920, 903))
        );
        let top = r(-1500, -100, 900, 120);
        assert_eq!(usable(work, None, top, 8), Some(r(-1920, 28, 1920, 888)));
        assert_eq!(usable(work, None, strip, 8), Some(work));
    }
}

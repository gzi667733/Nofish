//! Floating Console, bottom taskbar and optional left-hand window cards.
use super::*;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
    SHAppBarMessage,
};

pub(super) const AUTO_HIDE: usize = 12;
pub(super) const CHECK: usize = 88;
pub(super) const SETTLE: usize = 89;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};

thread_local! {
    static BAR_WINDOW: std::cell::Cell<HWND> = const {std::cell::Cell::new(null_mut())};
}

// Out-of-context events run on the registering thread. Never enumerate windows
// inside this callback. Coalesce the geometry burst during maximize/restore.
pub(super) unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    thread: u32,
    time: u32,
) {
    if object == OBJID_WINDOW && child == 0 && !hwnd.is_null() {
        #[cfg(feature = "window-probe")]
        if event == EVENT_OBJECT_DESTROY {
            diagnostics::probe::win_event(hwnd, "win-destroy", thread, time);
            return;
        }
        let stage = match event {
            EVENT_SYSTEM_MINIMIZESTART => Some("win-min-start"),
            EVENT_SYSTEM_MINIMIZEEND => Some("win-min-end"),
            EVENT_SYSTEM_FOREGROUND => Some("win-front"),
            EVENT_OBJECT_HIDE => Some("win-hide"),
            EVENT_OBJECT_SHOW => Some("win-show"),
            _ => None,
        };
        if let Some(stage) = stage {
            #[cfg(feature = "window-probe")]
            diagnostics::probe::win_event(hwnd, stage, thread, time);
            diagnostics::switches::win_event(hwnd, stage, thread, time)
        }
    }
    if matches!(
        event,
        EVENT_OBJECT_HIDE | EVENT_OBJECT_SHOW | EVENT_OBJECT_DESTROY
    ) {
        return;
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE
        && (object != OBJID_WINDOW
            || child != 0
            || hwnd.is_null()
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
                != 0)
    {
        return;
    }
    let bar = BAR_WINDOW.get();
    if !bar.is_null() {
        SetTimer(bar, SETTLE, 65, None);
    }
}

pub(super) struct WindowEvents {
    bar: HWND,
    hooks: Vec<HWINEVENTHOOK>,
}
impl WindowEvents {
    pub fn start(bar: HWND) -> Self {
        let first_object = if cfg!(feature = "window-probe") {
            EVENT_OBJECT_DESTROY
        } else {
            EVENT_OBJECT_SHOW
        };
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (first_object, EVENT_OBJECT_HIDE),
        ];
        BAR_WINDOW.set(bar);
        let mut hooks = Vec::new();
        let mut layout_ready = true;
        unsafe {
            for (first, last) in ranges {
                let hook = SetWinEventHook(
                    first,
                    last,
                    null_mut(),
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if !hook.is_null() {
                    hooks.push(hook);
                } else if first != first_object {
                    // 隐藏事件只补充诊断时间线，监听失败不影响全屏检查频率。
                    layout_ready = false;
                }
            }
            // Recover missed events (e.g. exclusive fullscreen), or a failed hook.
            SetTimer(bar, CHECK, if layout_ready { 3000 } else { 500 }, None);
        }
        Self { bar, hooks }
    }
}
impl Drop for WindowEvents {
    fn drop(&mut self) {
        BAR_WINDOW.set(null_mut());
        unsafe {
            for hook in &self.hooks {
                UnhookWinEvent(*hook);
            }
            KillTimer(self.bar, CHECK);
            KillTimer(self.bar, SETTLE);
        }
    }
}

#[derive(Default)]
pub(super) struct ConsoleState {
    pub fullscreen: Option<usize>,
    // The shell reserves this rectangle even when Console is floating.
    pub strip: Option<R>,
    pub taskbar: bool,
    pub transition: Option<motion::Fold>,
    restoring: Option<(usize, Instant)>,
    pub side_area: Option<R>,
    pub side_registered: bool,
    // Fullscreen policy and pointer auto-hide can independently hide the bar.
    pub hidden: bool,
    window_hidden: bool,
    pointer_left_at: Option<Instant>,
    pub folded: Option<usize>,
    pub peek: Option<(usize, Instant)>,
    pub registered: bool,
    pub last_covering: Option<(HWND, u32)>,
    pub openings: Vec<(HWND, u32)>,
    pub tasks: running::Tasks,
    pub cards: running::cards::Deck,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bottom {
    Floating,
    Taskbar,
    Line(usize),
    Hidden,
}

// Resolve both surfaces in one pass. Keep the island tied to its previous
// window while it still covers this monitor, so clicking the line to reveal
// it remains effective even when another small window takes focus.
fn coverage(
    front: Option<(usize, bool)>,
    previous: Option<usize>,
    hide_maximized: bool,
    left: bool,
    behind: impl IntoIterator<Item = (usize, bool)>,
) -> (Option<usize>, Option<usize>) {
    if let Some((id, maximized)) = front {
        return ((!maximized || hide_maximized).then_some(id), None);
    }
    let mut owner = None;
    let mut bottom = None;
    for (id, maximized) in behind {
        if (left || maximized) && (bottom.is_none() || previous == Some(id)) {
            bottom = Some(id);
        }
        if (!maximized || hide_maximized) && (owner.is_none() || previous == Some(id)) {
            owner = Some(id);
        }
        if bottom.is_some() && owner.is_some() && (previous.is_none() || bottom == previous) {
            break;
        }
    }
    (owner, bottom)
}

fn taskbar_enabled(dock: &serde_json::Value, left: bool) -> bool {
    if left {
        dock["taskbarWithCards"] == true
    } else {
        dock["taskbarMode"] != false
    }
}

fn bottom_mode(
    covered: Option<(usize, bool)>,
    left: bool,
    dock: &serde_json::Value,
    background: Option<usize>,
) -> Bottom {
    let taskbar = taskbar_enabled(dock, left);
    // A small foreground window must not release the work area underneath it.
    let Some((owner, maximized)) = covered else {
        return match background {
            Some(_) if taskbar => Bottom::Taskbar,
            Some(id) if left => Bottom::Line(id),
            _ => Bottom::Floating,
        };
    };
    if left {
        if taskbar {
            Bottom::Taskbar
        } else {
            Bottom::Line(owner)
        }
    } else if !taskbar {
        Bottom::Floating
    } else if maximized {
        Bottom::Taskbar
    } else {
        Bottom::Hidden
    }
}

impl ConsoleState {
    // Only the floating Console may draw into its own AppBar reservation.
    // Keep the left cards, other AppBars and the user's offsets intact.
    pub(super) fn floating_work(&self, mut work: R) -> R {
        if self.registered
            && let Some(strip) = self.strip
            && strip.y == work.y + work.h
        {
            work.h += strip.h;
        }
        work
    }

    // Keep a temporary reveal tied to the window that was covering the screen.
    fn fold_for(&mut self, owner: Option<usize>, busy: bool, now: Instant) -> Option<usize> {
        if let Some((id, until)) = &mut self.peek
            && Some(*id) == owner
        {
            if busy {
                *until = (*until).max(now + Duration::from_millis(500));
            }
            if now < *until {
                return None;
            }
        }
        self.peek = None;
        owner
    }
}
impl Desk {
    pub(super) fn reveal_console(&mut self) {
        if let Some(id) = self.console.folded {
            self.console.peek = Some((id, Instant::now() + Duration::from_millis(1800)));
            self.probe_fullscreen();
        }
    }

    pub(super) fn console_line(&mut self) -> Canvas {
        let scale = self.scale;
        let (center, bottom) = display::screen_for(self.work)
            .map(|(_, info)| {
                let m = info.rcMonitor;
                ((m.left + m.right) / 2, m.bottom)
            })
            .unwrap_or((self.work.x + self.work.w / 2, self.work.y + self.work.h));
        let width = ((240. * scale).round() as i32).min(self.work.w);
        let height = (10. * scale).round() as i32;
        self.bar = r(center - width / 2, bottom - height, width, height);
        self.bar_scale = scale;
        self.bar_hits.clear();
        let c = Canvas::blank(self.bar, scale, &self.data);
        // Make the edge clickable without making the visible line thicker.
        c.fill(r(0, 0, c.width, c.height), 0, 0x01000000);
        c.fill(r(0, c.height - 6, c.width, 5), 2, 0x60ffffff);
        c.fill(r(1, c.height - 5, c.width - 2, 3), 1, 0xff000000);
        c
    }

    fn appbar(hwnd: HWND, left: bool) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: APPBAR_CALLBACK,
            uEdge: if left { ABE_LEFT } else { ABE_BOTTOM },
            ..Default::default()
        }
    }
    pub(super) fn reset_reservations(&mut self) {
        for (hwnd, left, registered) in [
            (self.main, false, &mut self.console.registered),
            (self.side, true, &mut self.console.side_registered),
        ] {
            if std::mem::take(registered) {
                unsafe {
                    SHAppBarMessage(ABM_REMOVE, &mut Self::appbar(hwnd, left));
                }
            }
        }
    }
    pub(super) fn release_strip(&mut self) {
        if std::mem::take(&mut self.console.registered) {
            unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut Self::appbar(self.main, false));
            }
        }
        self.console.strip = None;
        self.console.taskbar = false;
    }
    pub(super) fn close_cards(&mut self) {
        if !self.side.is_null() {
            unsafe {
                ShowWindow(self.side, SW_HIDE);
            }
        }
        self.console.cards = Default::default();
        if std::mem::take(&mut self.console.side_registered) {
            unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut Self::appbar(self.side, true));
            }
        }
        self.console.side_area = None;
    }
    // Explorer notifies both edges after each reservation. Only commit a
    // changed rectangle so that each edge can settle without moving the other.
    fn reserve_edge(&mut self, left: bool) -> Option<R> {
        let (_, info) = display::screen_for(self.work)?;
        let (hwnd, registered, previous) = if left {
            (
                self.side,
                &mut self.console.side_registered,
                self.console.side_area,
            )
        } else {
            (self.main, &mut self.console.registered, self.console.strip)
        };
        let mut ab = Self::appbar(hwnd, left);
        let thickness = ((if left { running::cards::SIDE_WIDTH } else { 44 }) as f64 * self.scale)
            .round() as i32;
        let fit = |mut v: RECT| {
            if left {
                v.right = v.left + thickness;
            } else {
                v.top = v.bottom - thickness;
            }
            v
        };
        let rect = |v: RECT| r(v.left, v.top, v.right - v.left, v.bottom - v.top);
        let first = !*registered;
        unsafe {
            if first {
                *registered = SHAppBarMessage(ABM_NEW, &mut ab) != 0;
            }
            ab.rc = fit(info.rcMonitor);
            if *registered {
                SHAppBarMessage(ABM_QUERYPOS, &mut ab);
                ab.rc = fit(ab.rc);
                if !first && previous == Some(rect(ab.rc)) {
                    return previous;
                }
                SHAppBarMessage(ABM_SETPOS, &mut ab);
            } else {
                ab.rc = fit(info.rcWork);
            }
        }
        Some(rect(ab.rc))
    }
    pub(super) fn position_strip(&mut self) {
        if self.console.strip.is_none() || self.isolated {
            return;
        }
        if let Some(area) = self.reserve_edge(false)
            && self.console.strip != Some(area)
        {
            self.console.strip = Some(area);
            self.screen();
            self.redraw_bar();
        }
    }
    pub(super) fn sync_cards(&mut self) {
        if self.isolated || self.side.is_null() {
            return;
        }
        if self.data.dock()["leftAppBar"] == true {
            let Some(area) = self.reserve_edge(true) else {
                return;
            };
            if self.console.side_area == Some(area) {
                return;
            }
            self.console.side_area = Some(area);
            self.console.tasks.refresh();
            self.draw_cards();
            unsafe {
                ShowWindow(self.side, SW_SHOWNOACTIVATE);
            }
        } else if self.console.side_area.is_some() {
            self.close_cards();
        } else {
            return;
        }
        self.screen();
        self.redraw_bar();
    }
    pub(super) fn refresh_tasks(&mut self) -> bool {
        if (!self.console.hidden || self.console.side_area.is_some())
            && self.pressed == Blank
            && !self.isolated
        {
            let changed = self.console.tasks.refresh();
            if self.console.side_area.is_some() {
                self.draw_cards();
            }
            return changed;
        }
        false
    }
    pub(super) fn prepare_restore(&mut self, hwnd: HWND, pid: u32) {
        self.console.restoring = None;
        if self.isolated
            || !taskbar_enabled(self.data.dock(), self.console.side_area.is_some())
            || !display::restores_maximized(hwnd, pid, self.work)
        {
            return;
        }
        self.console.restoring = Some((hwnd as usize, Instant::now() + Duration::from_millis(450)));
        if !self.console.taskbar {
            self.probe_fullscreen();
        }
    }

    pub(super) fn probe_fullscreen(&mut self) {
        if self.isolated || self.main.is_null() {
            return;
        }
        let cfg = &self.data.settings["island"];
        let enabled = self.island_enabled();
        let left = self.console.side_area.is_some();
        let hide_island = enabled && cfg["hideFullscreen"] != false;
        let taskbar = taskbar_enabled(self.data.dock(), left);
        let covered = display::fullscreen_on(self.work);
        let behind = (covered.is_none() && (hide_island || left || taskbar))
            .then(|| self.console.tasks.covering_windows(self.work))
            .into_iter()
            .flatten();
        // A line or its temporary click reveal has its own owner, even if
        // the island is disabled or ignores ordinary maximized windows.
        let previous = self
            .console
            .folded
            .or(self.console.peek.map(|p| p.0))
            .or(self.console.fullscreen);
        let (owner, background) = coverage(
            covered,
            previous,
            cfg["hideMaximized"] != false,
            left,
            behind,
        );
        // 还原避让独立于灵动岛的隐藏开关，也要记住被小窗暂时盖住的最大化窗口。
        let covering = covered.map(|(id, _)| id).or(background).or(owner);
        self.track_restore(covering);
        let full = owner.filter(|_| hide_island);
        if self.console.fullscreen != full {
            self.console.fullscreen = full;
            if enabled && self.evaluate_island() {
                self.redraw_island();
            }
        }
        if self.pressed != Blank || unsafe { GetCapture() == self.main } {
            // Retry once the user releases the mouse.
            unsafe {
                SetTimer(self.main, SETTLE, 200, None);
            }
            return;
        }
        let mut mode = bottom_mode(covered, left, self.data.dock(), background);
        // SW_RESTORE is asynchronous. Keep the taskbar visible across intermediate
        // DWM rectangles until actual coverage takes over, or the restore fails.
        if let Some((id, deadline)) = self.console.restoring {
            if !taskbar
                || Instant::now() >= deadline
                || covered.is_some_and(|(h, _)| h == id)
                || background == Some(id)
                || unsafe { IsWindow(id as HWND) == 0 }
            {
                self.console.restoring = None;
            } else {
                mode = Bottom::Taskbar;
                unsafe {
                    SetTimer(self.main, SETTLE, 55, None);
                }
            }
        }
        let hidden = mode == Bottom::Hidden;
        let show_taskbar = mode == Bottom::Taskbar;
        let owner = match mode {
            Bottom::Line(id) => Some(id),
            _ => None,
        };
        let busy = self.console.peek.is_some()
            && (self.page != Closed
                || unsafe {
                    let mut pt = POINT::default();
                    let b = self.bar;
                    GetCursorPos(&mut pt) != 0
                        && ((pt.x >= b.x && pt.x < b.x + b.w && pt.y >= b.y && pt.y < b.y + b.h)
                            || (self.enhanced() && WindowFromPoint(pt) == self.main))
                });
        let folded = self.console.fold_for(owner, busy, Instant::now());
        if self.console.peek.is_some() {
            // Only temporary reveals need a short cursor/expiry timer.
            unsafe {
                SetTimer(self.main, SETTLE, 200, None);
            }
        }
        if self.console.taskbar == show_taskbar
            && self.console.strip.is_some() == taskbar
            && self.console.hidden == hidden
            && self.console.folded == folded
        {
            if (!hidden || self.console.side_area.is_some()) && self.console.tasks.focus_changed() {
                self.refresh_tasks();
                self.redraw_bar();
            }
            return;
        }
        let morph = left
            && !hidden
            && !self.console.window_hidden
            && self.console.folded.is_none()
            && folded.is_none()
            && show_taskbar != self.console.taskbar
            && self.data.dock()["placement"] != "TopCenter";
        self.motion.reset_console();
        self.reusable = false;
        self.console.hidden = hidden;
        self.console.folded = folded;
        self.console.pointer_left_at = None;
        if hidden {
            unsafe {
                ShowWindow(self.main, SW_HIDE);
            }
        }
        self.refresh_tasks();
        // Reserve before a new application asks for its maximized bounds.
        if taskbar && self.console.strip.is_none() {
            self.console.strip = self.reserve_edge(false);
        } else if !taskbar && self.console.strip.is_some() {
            self.release_strip();
        }
        self.console.taskbar = show_taskbar && self.console.strip.is_some();
        self.screen();
        self.change_bar_layout(morph);
        if !hidden && self.console.window_hidden {
            unsafe {
                ShowWindow(self.main, SW_SHOWNOACTIVATE);
            }
        }
        self.console.window_hidden = hidden;
        self.update_visibility();
        self.redraw();
    }
}

impl Desk {
    pub fn update_visibility(&mut self) {
        if self.main.is_null()
            || self.console.taskbar
            || self.console.hidden
            || self.console.folded.is_some()
            || self.console.peek.is_some()
        {
            return;
        }
        unsafe {
            let auto = self.data.dock()["autoHide"] == true;
            let mut pt = POINT::default();
            if auto && GetCursorPos(&mut pt) == 0 {
                return;
            }
            let b = self.bar;
            let over = (pt.x >= b.x && pt.x < b.x + b.w && pt.y >= b.y && pt.y < b.y + b.h)
                || (auto && self.enhanced() && WindowFromPoint(pt) == self.main);
            let hide = if !auto || self.page != Closed || over || self.pressed != Blank {
                self.console.pointer_left_at = None;
                false
            } else {
                self.console
                    .pointer_left_at
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    .as_millis()
                    >= number(&self.data.dock()["autoHideLeaveDelayMs"], 300.).clamp(0., 3000.)
                        as u128
            };
            if hide != self.console.window_hidden {
                ShowWindow(self.main, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE });
                self.console.window_hidden = hide;
            }
        }
    }
    pub fn install_auto_hide(&mut self) {
        if self.main.is_null() {
            return;
        }
        unsafe {
            if self.data.dock()["autoHide"] == true {
                SetTimer(self.main, AUTO_HIDE, 65, None);
            } else {
                KillTimer(self.main, AUTO_HIDE);
            }
        }
        self.sync_cards();
        self.probe_fullscreen();
        self.update_visibility();
    }
}

#[cfg(test)]
pub(super) fn check_window_events(bar: HWND) {
    let events = WindowEvents::start(bar);
    assert_eq!(events.hooks.len(), 5);
    assert_eq!(BAR_WINDOW.get(), bar);
    unsafe {
        changed(null_mut(), EVENT_SYSTEM_FOREGROUND, bar, 0, 0, 0, 0);
        assert_ne!(KillTimer(bar, SETTLE), 0);
        changed(null_mut(), EVENT_OBJECT_HIDE, bar, OBJID_WINDOW, 0, 0, 0);
        assert_eq!(KillTimer(bar, SETTLE), 0, "隐藏诊断不应触发布局刷新");
        changed(
            null_mut(),
            EVENT_OBJECT_LOCATIONCHANGE,
            bar,
            OBJID_CURSOR,
            0,
            0,
            0,
        );
        assert_eq!(KillTimer(bar, SETTLE), 0);
    }
    drop(events);
    assert!(BAR_WINDOW.get().is_null());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_can_keep_the_bottom_taskbar_for_both_window_states() {
        use serde_json::json;
        for auto in [false, true] {
            let mut dock = json!({"taskbarMode":auto,"autoHide":true});
            for maximized in [false, true] {
                let window = Some((7, maximized));
                let normal = if !auto {
                    Bottom::Floating
                } else if maximized {
                    Bottom::Taskbar
                } else {
                    Bottom::Hidden
                };
                assert_eq!(bottom_mode(window, true, &dock, None), Bottom::Line(7));
                dock["taskbarWithCards"] = true.into();
                assert_eq!(bottom_mode(window, true, &dock, None), Bottom::Taskbar);
                assert_eq!(bottom_mode(None, true, &dock, None), Bottom::Floating);
                assert_eq!(bottom_mode(window, false, &dock, None), normal);
                dock["taskbarWithCards"] = false.into();
                assert_eq!(bottom_mode(window, true, &dock, None), Bottom::Line(7));
            }
        }
    }
    #[test]
    fn small_foreground_window_preserves_background_mode() {
        for left in [false, true] {
            for taskbar in [false, true] {
                let dock = serde_json::json!({"taskbarMode":taskbar,"taskbarWithCards":taskbar});
                for max in [false, true] {
                    for hide_max in [false, true] {
                        let (owner, background) =
                            coverage(None, Some(42), hide_max, left, [(42, max)]);
                        assert_eq!(owner, (!max || hide_max).then_some(42));
                        let expected = if left && !taskbar {
                            Bottom::Line(42)
                        } else if taskbar && (left || max) {
                            Bottom::Taskbar
                        } else {
                            Bottom::Floating
                        };
                        assert_eq!(bottom_mode(None, left, &dock, background), expected);
                        assert_eq!(bottom_mode(None, left, &dock, None), Bottom::Floating);
                    }
                }
            }
        }
    }
    #[test]
    fn front_window_takes_priority_and_leaving_resets_coverage() {
        assert_eq!(
            coverage(Some((9, true)), Some(8), false, true, [(8, false)]),
            (None, None)
        );
        assert_eq!(
            coverage(Some((9, false)), Some(8), true, true, []),
            (Some(9), None)
        );
        assert_eq!(coverage(None, Some(9), true, true, []), (None, None));
    }
    #[test]
    fn island_and_taskbar_can_match_different_background_windows() {
        let windows = [(7, true), (8, false)];
        assert_eq!(
            coverage(None, None, false, false, windows),
            (Some(8), Some(7))
        );
        assert_eq!(
            coverage(None, Some(8), true, true, windows),
            (Some(8), Some(8))
        );
        assert_eq!(
            coverage(None, Some(7), false, true, windows),
            (Some(8), Some(7))
        );
    }
    #[test]
    fn line_reveal_follows_one_window_and_expires_when_idle() {
        let mut state = ConsoleState::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(2);
        assert_eq!(state.fold_for(Some(4), false, now), Some(4));
        state.peek = Some((4, now + Duration::from_secs(1)));
        assert_eq!(state.fold_for(Some(4), true, now), None);
        assert_eq!(
            state.fold_for(Some(4), false, now + Duration::from_millis(800)),
            None
        );
        assert_eq!(state.fold_for(Some(4), true, later), None);
        assert_eq!(
            state.fold_for(Some(4), false, later + Duration::from_secs(1)),
            Some(4)
        );
        state.peek = Some((4, later));
        assert_eq!(state.fold_for(Some(5), false, now), Some(5));
        assert!(state.peek.is_none());
        state.peek = Some((5, later));
        assert_eq!(state.fold_for(None, false, now), None);
        assert!(state.peek.is_none());
    }
}

use super::*;
fn inside(b: R, x: i32, y: i32) -> bool {
    x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h
}
impl Desk {
    pub(super) unsafe fn outside_click(&mut self, msg: &MSG) {
        let flags = self.outside.input(msg);
        if flags != 0 && IsWindowEnabled(self.pop) != 0 {
            self.popup_mouse(flags, WindowFromPoint(msg.pt));
        }
    }
    fn panel_y(&self, l: isize) -> i32 {
        ((l >> 16) as i16 as f64 / self.panel_scale()).floor() as i32
    }
    fn hit(&self, bar: bool, l: isize) -> (Action, i32) {
        self.hit_at(bar, l as i16 as i32, (l >> 16) as i16 as i32)
    }
    fn hit_at(&self, bar: bool, x: i32, y: i32) -> (Action, i32) {
        let scale = if bar {
            self.bar_scale
        } else {
            self.panel_scale()
        };
        let x = x as f64 / scale;
        let (icon, y) = if bar && let Some(frame) = &self.bar_frame {
            frame.bar_hit(x, y)
        } else {
            (None, y)
        };
        let x = x as i32;
        if let Some(action) = icon {
            return (action, x);
        }
        let y = (y as f64 / scale).floor() as i32;
        let hits = if bar { &self.bar_hits } else { &self.hits };
        (
            hits.iter()
                .rev()
                .find(|(b, _)| inside(*b, x, y))
                .map_or(Blank, |(_, a)| *a),
            x,
        )
    }
    fn animate_press(&mut self, bar: bool) {
        if bar {
            self.animate();
        } else {
            self.animate_panel();
        }
    }
    pub(super) unsafe fn pointer_event(&mut self, msg: &MSG, bar: bool) -> bool {
        let (h, w, l) = (msg.hwnd, msg.wParam, msg.lParam);
        // The moving surface has no stable hit map until the final layout.
        if bar
            && self.console.transition.is_some()
            && matches!(
                msg.message,
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP
            )
        {
            return true;
        }
        match msg.message {
            WM_MOUSEMOVE if bar && self.console.folded.is_some() => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
            WM_LBUTTONUP if bar && self.console.folded.is_some() => {
                let clicked = GetCapture() == h
                    && (0..self.bar.w).contains(&(l as i16 as i32))
                    && (0..self.bar.h).contains(&((l >> 16) as i16 as i32));
                ReleaseCapture();
                self.pressed = Blank;
                if clicked {
                    self.reveal_console();
                }
            }
            WM_MOUSEMOVE => self.pointer_move(msg, bar),
            MENU_CLOSED => self.resume_hover(h, bar),
            windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => self.hover(bar, Blank, -1.),
            WM_MOUSEWHEEL if !bar && matches!(self.page, Folder(_)) => {
                if self.scroll.grab.is_none() && self.scroll.wheel((w >> 16) as i16) {
                    self.scroll_redraw();
                }
            }
            WM_MOUSEWHEEL if !bar => self.click(if (w >> 16) as i16 > 0 { Prev } else { Next }, 0),
            WM_LBUTTONDOWN => self.pointer_down(h, bar, l),
            WM_LBUTTONUP => self.pointer_up(h, bar, l),
            WM_CAPTURECHANGED if !bar && self.scroll.grab.is_some() => self.scroll.grab = None,
            WM_CAPTURECHANGED if self.page == Center && self.pressed != Blank => {
                self.pressed = Blank;
                self.control_reply();
            }
            WM_RBUTTONUP if self.item_drag.is_some() => self.cancel_item_drag(),
            WM_RBUTTONUP if !bar && self.page == Quick => {}
            WM_RBUTTONUP => self.context(self.hit(bar, l).0, h),
            WM_DROPFILES => self.drop_files(bar, w),
            _ => return false,
        }
        true
    }

    fn slide_at(&mut self, action: Action, x: i32, commit: bool) -> bool {
        match action {
            Volume | Control(controls::Op::AppLevel(_)) => {
                self.control_slide(action, x);
                if commit {
                    self.control_reply();
                }
            }
            Pref(settings::Op::Slide(k)) => self.drag_setting(k, x, commit),
            _ => return false,
        }
        true
    }
    unsafe fn track_leave(h: HWND) {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            ..Default::default()
        };
        TrackMouseEvent(&mut tracking);
    }

    unsafe fn resume_hover(&mut self, h: HWND, bar: bool) {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt) == 0
            || WindowFromPoint(pt) != h
            || windows_sys::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt) == 0
        {
            self.hover(bar, Blank, -1.);
            return;
        }
        // 菜单关闭时可能还停在原图标上，也可能已挪到相邻图标。只更新悬停，不模拟按键或拖动。
        Self::track_leave(h);
        let (action, _) = self.hit_at(bar, pt.x, pt.y);
        self.hover(bar, action, pt.x as f64 / self.bar_scale);
    }

    unsafe fn pointer_move(&mut self, msg: &MSG, bar: bool) {
        let (h, w, l) = (msg.hwnd, msg.wParam, msg.lParam);
        Self::track_leave(h);
        if !bar && self.item_drag.is_some() {
            if GetCapture() != h || w & 1 == 0 {
                self.cancel_item_drag();
                return;
            }
            if self.move_item_drag(l) {
                self.hover(false, self.hit(false, l).0, 0.);
                return;
            }
        }
        if !bar && self.scroll.grab.is_some() {
            if GetCapture() == h && w & 1 != 0 {
                if self.scroll.drag(self.panel_y(l)) {
                    self.scroll_redraw();
                }
                return;
            }
            self.scroll.grab = None;
        }
        if !bar && let Some((gx, gy)) = self.options.grab {
            if GetCapture() == h && w & 1 != 0 {
                let x = self.panel.x + l as i16 as i32 - gx;
                let y = self.panel.y + (l >> 16) as i16 as i32 - gy;
                if self.drag_display((x + gx, y + gy), (gx, gy)) {
                    return;
                }
                let rect = self
                    .panel_space()
                    .0
                    .fit(x.into(), y.into(), self.panel.w, self.panel.h);
                if rect != self.panel
                    && SetWindowPos(
                        h,
                        null_mut(),
                        rect.x,
                        rect.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    ) != 0
                {
                    self.panel = rect;
                    let center = Some((rect.x + rect.w / 2, rect.y + rect.h / 2));
                    if self.dirs() {
                        self.files.center = center;
                    } else {
                        self.options.center = center;
                    }
                }
                return;
            }
            self.options.grab = None;
        }
        let (action, x) = self.hit(bar, l);
        if !bar && self.slide_at(self.pressed, x, false) {
            return;
        }
        if matches!(action, Search | Pref(settings::Op::EditCity)) {
            SetCursor(LoadCursorW(null_mut(), IDC_IBEAM));
        } else if action != Blank {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
        }
        self.hover(bar, action, l as i16 as f64 / self.bar_scale);
    }

    unsafe fn pointer_down(&mut self, h: HWND, bar: bool, l: isize) {
        self.window_fade = None;
        if self.tray_load.clicking() {
            self.stop_tray_load();
        }
        self.tray_menu = false;
        let (action, x) = self.hit(bar, l);
        self.cancel_item_drag();
        self.pressed = action;
        SetCapture(h);
        if !bar && matches!(self.page, Folder(_)) && self.scroll.press(x, self.panel_y(l)) {
            self.pressed = Blank;
            if self.scroll.drag(self.panel_y(l)) {
                self.scroll_redraw();
            }
            return;
        }
        if !bar
            && (matches!(self.page, Settings | FontList | Quick) || self.dirs())
            && self.pressed == Blank
        {
            self.options.grab = Some((l as i16 as i32, (l >> 16) as i16 as i32));
            return;
        }
        if !bar && self.slide_at(self.pressed, x, false) {
            return;
        }
        if !bar
            && let Item(index) = action
            && let Some(app) = self.items.get(index)
        {
            self.item_drag = Some(ItemDrag::new(l, index, app));
        }
        self.animate_press(bar);
    }

    unsafe fn pointer_up(&mut self, h: HWND, bar: bool, l: isize) {
        if !bar && self.item_drag.is_some() && GetCapture() != h {
            self.cancel_item_drag();
            return;
        }
        let scrolling = !bar && self.scroll.grab.take().is_some();
        ReleaseCapture();
        if scrolling {
            return;
        }
        if !bar && let Some(start) = self.options.grab.take() {
            if self.dirs() && start != (l as i16 as i32, (l >> 16) as i16 as i32) {
                self.redraw();
            }
            return;
        }
        let (a, x) = self.hit(bar, l);
        let old = std::mem::take(&mut self.pressed);
        if !bar
            && let Some(drag) = self.item_drag.take()
            && drag.finish(self, old, a, l)
        {
            self.animate_press(false);
            return;
        }
        if !bar && self.slide_at(old, x, true) {
            return;
        }
        self.animate_press(bar);
        if bar && a == Blank && old == Blank && self.app_grid() {
            self.show(Closed);
        } else if a == old {
            self.click(a, x);
        } else if let (Item(from), Item(to)) = (old, a)
            && self.query.is_empty()
            && !self.search.enabled()
            && let Some(app) = self.item(Item(from))
        {
            if self.path.is_empty() {
                check(h, self.data.rearrange(self.folder(), &app, Some(to), false));
            } else if self.dirs() {
                match self.sort_file(from, to) {
                    Ok(()) => {
                        let row = self.items.remove(from);
                        self.items.insert(to, row);
                        self.redraw();
                    }
                    Err(err) => message(h, &err.to_string()),
                }
                return;
            }
            self.refresh();
            self.redraw();
        }
    }

    unsafe fn drop_files(&mut self, bar: bool, w: usize) {
        let files = w as *mut std::ffi::c_void;
        let mut point = POINT::default();
        windows_sys::Win32::UI::Shell::DragQueryPoint(files, &mut point);
        let target = self
            .hit(bar, ((point.y as isize) << 16) | (point.x as u16 as isize))
            .0;
        let mut paths = vec![];
        for i in 0..DragQueryFileW(files, u32::MAX, null_mut(), 0) {
            let n = DragQueryFileW(files, i, null_mut(), 0);
            let mut buf = vec![0; n as usize + 1];
            if DragQueryFileW(files, i, buf.as_mut_ptr(), n + 1) == n {
                paths.push(String::from_utf16_lossy(&buf[..n as usize]));
            }
        }
        DragFinish(files);
        let folder = if bar {
            match target {
                Go(Folder(i)) => Some(i),
                _ => None,
            }
        } else {
            self.folder()
        };
        if let Some(i) = folder
            && self.data.folders()[i]["style"] == "Files"
        {
            self.drop_into_files(i, target, paths);
        } else if bar || matches!(self.page, Launcher | Folder(_)) && self.path.is_empty() {
            self.add(bar, paths, target);
        }
    }
}

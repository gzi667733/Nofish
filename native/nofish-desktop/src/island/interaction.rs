use super::layout::place;
use super::*;
impl Desk {
    fn open_notification(&mut self, card: feed::Card) {
        let app = card.app();
        // 双开时只在对应窗口被唤醒后清除该条消息，失败时保留重试入口。
        if self.isolated || !card.wechat {
            self.isle.feed.dismiss(|c| c == &card);
        }
        self.expand(None);
        if self.isolated {
            #[cfg(test)]
            {
                self.isle.activated = Some((app, card.id));
            }
            return;
        }
        if let Some(job) = app.open_message(self.main, card)
            && app == NotificationApp::WeChat
        {
            self.isle.feed.opening.push(job);
        }
    }
    pub(super) fn panel_click(&mut self, x: i32, y: i32, w: i32) {
        if self.isle.reveal.is_some() {
            return self.expand(Some(Alerts));
        }
        if y < 44 {
            if x >= w - 52 {
                return self.expand(None);
            }
            if x >= w - 125 {
                match self.isle.page {
                    Some(Weather) => self.request_forecast(),
                    Some(Codex) => {
                        self.isle.feed.dismiss(|c| !c.wechat);
                        self.isle.start = 0;
                    }
                    Some(Alerts) => {
                        self.isle.feed.dismiss(|_| true);
                        self.isle.feed.clear_previews();
                        self.isle.start = 0;
                    }
                    _ => {}
                }
            }
        } else if self.isle.page == Some(Weather) && self.isle.weather.city.is_empty() {
            self.request_forecast();
        } else if y >= self.isle.footer() {
            if self.isle.page == Some(Weather) && x < w - 168 {
                self.expand(None);
                self.options.tab = settings::ABOUT;
                self.show(Settings);
                self.pref(settings::Op::Privacy);
                return;
            }
            if x > w - 88 {
                self.isle.scroll(if x < w - 51 { -1 } else { 1 });
            }
        } else if self.isle.page != Some(Weather) {
            let selected = self
                .isle
                .rows()
                .find(|(at, height, _)| (*at..*at + *height).contains(&y))
                .map(|(_, _, c)| c.clone());
            if let Some(card) = selected {
                return self.open_notification(card);
            }
        }
        self.redraw_island();
    }
    fn request_forecast(&mut self) {
        let city = text(&self.data.settings["island"]["weatherCity"]);
        if city.is_empty() {
            self.expand(None);
            self.options.tab = TAB;
            self.show(Settings);
            self.pref(settings::Op::EditCity);
        } else if !self.isolated {
            self.isle.weather.refresh(&self.data.root, city, true);
        }
    }
    pub fn city_changed(&mut self) {
        if !self.isolated && self.island_enabled() {
            self.isle.weather.refresh(
                &self.data.root,
                text(&self.data.settings["island"]["weatherCity"]),
                true,
            );
        }
        self.redraw_island();
    }
    fn move_island(&mut self, pt: POINT) {
        let Some(grab) = &mut self.isle.grab else {
            return;
        };
        let Some((x, y)) = grab.position(pt, self.work) else {
            return;
        };
        if grab.moved == Some((x, y)) {
            return;
        }
        grab.moved = Some((x, y));
        let unit = |v: i32| (v as f64 / grab.scale).round() as i32;
        let b = place(
            self.work,
            self.bar,
            grab.scale,
            unit(grab.origin.w),
            unit(grab.origin.h),
            x,
            y,
        );
        // Move the existing surface while dragging. Re-sample glass only at release.
        unsafe {
            SetWindowPos(
                self.island,
                null_mut(),
                b.x,
                b.y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            );
        }
    }
    pub(crate) fn end_grab(&mut self, cancel: bool) -> bool {
        let Some(grab) = self.isle.grab.take() else {
            return false;
        };
        unsafe {
            KillTimer(self.island, MOVE);
            if GetCapture() == self.island {
                ReleaseCapture();
            }
        }
        if !cancel && let Some((x, y)) = grab.moved {
            if self
                .data
                .edit("settings.json", |v| {
                    IslandX.set(v, x);
                    IslandY.set(v, y);
                })
                .is_err()
            {
                message(self.main, "灵动岛位置保存失败。");
            }
            if self.page == Settings {
                self.redraw();
            }
        }
        self.redraw_island();
        grab.moved.is_some() || cancel
    }
    pub fn island_event(&mut self, msg: &MSG) -> bool {
        if msg.message == WM_LBUTTONDOWN {
            self.isle.pressed = true;
            self.isle.line_press = self.isle.visibility.hidden;
        }
        if msg.message == WM_LBUTTONUP {
            self.isle.pressed = false;
            if std::mem::take(&mut self.isle.line_press) {
                self.isle.visibility.restore(Instant::now());
                self.redraw_island();
                return true;
            }
        }
        if self.isle.visibility.hidden {
            match msg.message {
                WM_MOUSEMOVE => unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                },
                WM_TIMER if msg.wParam == PULSE => self.pulse_line(Instant::now()),
                WM_LBUTTONUP | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEWHEEL
                | WM_TIMER => {}
                _ => return false,
            }
            return true;
        }
        match msg.message {
            WM_LBUTTONDOWN => unsafe {
                let (b, scale, h) = self.island_geometry();
                let x = (msg.lParam as i16 as f64 / scale) as i32;
                let y = ((msg.lParam >> 16) as i16 as f64 / scale) as i32;
                if self.isle.page.is_none()
                    && y < h
                    && header_target(
                        (b.w as f64 / scale).round() as i32,
                        x,
                        self.isle.show_summary(),
                    ) == Some(Eyes)
                {
                    let mut cursor = POINT::default();
                    if GetCursorPos(&mut cursor) != 0 {
                        self.isle.grab = Some(Grab {
                            cursor,
                            origin: b,
                            scale,
                            moved: None,
                        });
                        KillTimer(self.island, GAZE);
                        SetCapture(self.island);
                        SetTimer(self.island, MOVE, 16, None);
                    }
                }
            },
            WM_TIMER if msg.wParam == MOVE => unsafe {
                let mut pt = POINT::default();
                if GetAsyncKeyState(VK_ESCAPE as i32) < 0 || GetCursorPos(&mut pt) == 0 {
                    self.end_grab(true);
                } else if GetAsyncKeyState(VK_LBUTTON as i32) >= 0 {
                    self.end_grab(false);
                } else {
                    self.move_island(pt);
                }
            },
            WM_LBUTTONUP | WM_RBUTTONUP => {
                self.isle.visibility.touch(Instant::now());
                if self.end_grab(false) {
                    return true;
                }
                let (area, scale, h) = self.island_geometry();
                let w = (area.w as f64 / scale).round() as i32;
                let x = (msg.lParam as i16 as f64 / scale) as i32;
                let y = ((msg.lParam >> 16) as i16 as f64 / scale) as i32;
                if msg.message == WM_LBUTTONUP && y >= h && self.isle.page.is_some() {
                    self.panel_click(x, y - h, w);
                    return true;
                }
                let slot = if msg.message == WM_RBUTTONUP {
                    Gear
                } else {
                    let Some(slot) = header_target(w, x, self.isle.show_summary()) else {
                        return true;
                    };
                    slot
                };
                if matches!(slot, Weather | Alerts | Codex) {
                    self.expand(
                        if self.isle.page == Some(slot) && self.isle.reveal.is_none() {
                            None
                        } else {
                            Some(slot)
                        },
                    );
                } else {
                    self.expand(None);
                    match slot {
                        Gear | Eyes => {
                            self.options.tab = TAB;
                            self.show(Settings);
                        }
                        Time => self.click(Go(Calendar), 0),
                        _ => {}
                    }
                }
            }
            WM_TIMER if msg.wParam == GAZE => unsafe {
                let mut pt = POINT::default();
                if self.isle.fold.is_none()
                    && let Some((rect, frame)) = &mut self.isle.frame
                    && GetCursorPos(&mut pt) != 0
                    && let Some(look) = frame.gaze(*rect, pt)
                {
                    self.isle.look = look;
                    frame.draw(self.island, *rect);
                }
            },
            WM_TIMER if msg.wParam == TIMEOUT => unsafe {
                let mut pt = POINT::default();
                let now = Instant::now();
                let inside = GetCursorPos(&mut pt) == 0 || WindowFromPoint(pt) == self.island;
                if self.isle.page.is_some()
                    && (GetAsyncKeyState(VK_ESCAPE as i32) < 0
                        || self.isle.until.is_some_and(|t| now >= t)
                        || (!inside
                            && (GetAsyncKeyState(VK_LBUTTON as i32) < 0
                                || GetAsyncKeyState(VK_RBUTTON as i32) < 0)))
                {
                    self.expand(None);
                }
            },
            WM_MOUSEWHEEL if self.isle.page.is_some() => {
                self.isle
                    .scroll(if (msg.wParam >> 16) as i16 > 0 { -1 } else { 1 });
                self.redraw_island();
            }
            WM_MOUSEMOVE => unsafe {
                let mut pt = POINT::default();
                if self.isle.grab.is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                    if GetCursorPos(&mut pt) != 0 {
                        self.move_island(pt);
                    }
                    return true;
                }
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            },
            _ => return false,
        }
        true
    }
}

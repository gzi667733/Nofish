use super::*;
impl Desk {
    pub fn build_frame(&mut self, bar: bool) -> Option<Frame> {
        if bar {
            self.render_bar().freeze(&self.bar_hits, true)
        } else {
            self.render().freeze(&self.hits, false)
        }
    }
    pub fn present(&mut self, bar: bool, dt: f32, snap: bool) -> bool {
        if bar && self.console.hidden {
            return false;
        }
        let cached = if bar {
            self.bar_frame.take()
        } else {
            self.panel_frame.take()
        };
        let Some(mut frame) = cached.or_else(|| self.build_frame(bar)) else {
            return false;
        };
        if bar && let Some(transition) = &self.console.transition {
            if transition.target == self.bar {
                // Keep this clean background. The moving icons are painted once per frame.
                self.bar_frame = Some(frame);
                return false;
            }
            self.console.transition = None;
        }
        let active = frame.paint(self, dt, snap);
        if bar {
            frame.draw(self.main, self.bar);
            self.bar_frame = Some(frame);
        } else {
            frame.draw(self.pop, self.panel);
            self.panel_frame = Some(frame);
            if self.motion.popup != Blank || self.pressed != Blank || active {
                self.reusable = false;
            }
        }
        active
    }
    pub(crate) fn change_bar_layout(&mut self, animate: bool) {
        let previous = self.console.transition.take();
        if animate && let Some(mut frame) = self.bar_frame.take() {
            frame.restore_bar_background();
            let from = (self.bar, frame);
            self.bar_frame = self.build_frame(true);
            if self.bar_frame.is_some() {
                self.console.transition = motion::Fold::bar(&self.data, from, self.bar, previous);
                self.present(true, 0., true);
                return;
            }
        }
        self.redraw_bar();
    }
    pub fn redraw_bar(&mut self) {
        if self.console.hidden {
            return;
        }
        self.bar_frame = None;
        self.present(true, 0., true);
    }
    pub fn redraw(&mut self) {
        if self.page != Closed {
            self.panel_frame = None;
            self.present(false, 0., true);
            let editing = self.panel_frame.as_ref().is_some_and(|f| f.input.is_some());
            if !editing {
                self.cursor.0 = None;
            }
            self.blink_timer(editing);
            self.reusable = self.motion.popup == Blank
                && self.pressed == Blank
                && self.page == Launcher
                && self.query.is_empty()
                && !self.search.enabled()
                && self.index == 0;
        }
    }
    pub fn select(&mut self, page: Page) {
        self.cancel_item_drag();
        self.window_fade = None;
        self.motion.popup = Blank;
        self.options.clear();
        self.cursor.0 = None;
        self.blink_timer(false);
        self.motion.panel_tick = None;
        self.panel_frame = None;
        if self.page == Launcher {
            // Drop the on-demand full-disk session, not the small application catalog.
            self.search.close_session();
        }
        if self.page == Quick && page != Quick {
            self.picker.close()
        }
        self.page = page;
        self.controls_select(page);
        self.tray_menu = false;
        self.tray_shell_focus = null_mut();
        self.scroll = Default::default();
        self.index = 0;
        self.path.clear();
        self.query.clear();
        self.month = 0;
        self.pressed = Blank;
        if page == Tray {
            self.reload_tray();
        } else {
            self.stop_tray_load();
            self.apps.clear();
        }
        self.refresh();
    }
    pub(crate) fn query_char(&mut self, w: usize) {
        if self.cursor.edit(&mut self.query, w, usize::MAX, 240) {
            if self.page == Quick {
                return self.filter_quick();
            }
            self.index = 0;
            self.refresh();
            self.redraw();
        }
    }
    pub(crate) fn refresh(&mut self) {
        self.cancel_listing();
        self.items = match self.page {
            Launcher => self.launcher_items(),
            Folder(i) => {
                if let Some(p) = self.path.last().cloned() {
                    self.load_dir(i, p);
                    Vec::new()
                } else {
                    self.data.folder(i)
                }
            }
            _ => vec![],
        };
    }
    pub(crate) fn show(&mut self, page: Page) {
        unsafe {
            let tray_change = self.page == Tray || page == Tray;
            self.select(page);
            self.anchor_panel(true);
            self.outside
                .listen(self.pop, self.app_grid() && !self.isolated);
            if page == Closed {
                ShowWindow(self.pop, SW_HIDE);
                KillTimer(self.pop, DISMISS_TIMER);
                if !self.reusable {
                    self.hits.clear();
                }
            } else {
                if page != Launcher || !self.reusable {
                    self.redraw();
                } else {
                    self.blink_timer(true);
                }
                ShowWindow(self.pop, SW_SHOW);
                SetForegroundWindow(self.pop);
            }
            if tray_change {
                self.redraw_bar();
            }
        }
    }
}

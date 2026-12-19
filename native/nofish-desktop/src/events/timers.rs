use super::*;
impl Desk {
    pub(crate) fn status_visible(&self) -> bool {
        !self.console.hidden
            && self.console.folded.is_none()
            && self.data.dock()["showStatusBar"] != false
    }
    pub(super) fn refresh_status(&mut self) {
        self.clock.pending_status = None;
        let old = (self.volume, self.mute, self.net);
        let clock = self.island_time;
        let battery = self.battery;
        let perf = self.perf;
        let date = self.date;
        self.status();
        let tasks_changed = self.refresh_tasks();
        diagnostics::switches::settle();
        self.island_tick();
        if clock != self.island_time {
            self.redraw_island();
        }
        let status_changed = clock != self.island_time
            || date != self.date
            || battery != self.battery
            || perf != self.perf
            || old != (self.volume, self.mute, self.net);
        if (tasks_changed && self.console.folded.is_none())
            || (self.status_visible() && status_changed)
        {
            self.redraw_bar();
        }
        if self.page == Center {
            self.control_tick();
            if old != (self.volume, self.mute, self.net) {
                self.redraw();
            }
        }
    }
    pub(super) unsafe fn timer_event(&mut self, msg: &MSG, bar: bool) -> bool {
        let h = msg.hwnd;
        match msg.wParam {
            console_hide::CHECK if bar => self.probe_fullscreen(),
            console_hide::SETTLE if bar => {
                KillTimer(h, console_hide::SETTLE);
                self.probe_fullscreen();
            }
            display::PLACE_NEW if bar => self.place_openings(),
            display::REFLOW if bar => {
                KillTimer(self.main, display::REFLOW);
                let dirty = std::mem::take(&mut self.invalidate_screen);
                self.reflow(dirty);
            }
            console_hide::AUTO_HIDE => self.update_visibility(),
            tray_recovery::TIMER if h == self.pop => {
                if self.tray_load.pending() {
                    self.retry_tray();
                }
            }
            input::BLINK if h == self.pop => {
                if self.page == Launcher && self.panel_frame.is_none() {
                    self.redraw();
                } else if let Some(frame) = &mut self.panel_frame
                    && let Some(field) = &frame.input
                {
                    let visible = !field.visible && GetForegroundWindow() == self.pop;
                    frame.caret(visible);
                    frame.draw(self.pop, self.panel);
                }
            }
            outside::FALLBACK if h == self.pop => self.outside_click(msg),
            DISMISS_TIMER
                if matches!(
                    self.page,
                    Launcher | Folder(_) | Settings | FontList | Quick
                ) =>
            {
                // Grids handle launch and outside clicks explicitly. A focus change
                // alone (e.g. a file picker) must not dismiss them.
                KillTimer(h, DISMISS_TIMER);
            }
            DISMISS_TIMER => {
                if self.tray_initializing() {
                    return true;
                }
                if self.page == Tray
                    && !self.tray_shell_focus.is_null()
                    && GetForegroundWindow() == self.tray_shell_focus
                {
                    // Returning to Explorer after initialization isn't an outside click.
                    // Keep this deactivation timer until a real window gets focus.
                    return true;
                }
                self.tray_shell_focus = null_mut();
                if GetAsyncKeyState(VK_LBUTTON as i32) >= 0
                    && GetAsyncKeyState(VK_RBUTTON as i32) >= 0
                {
                    KillTimer(h, DISMISS_TIMER);
                    if self.page != Closed
                        && GetForegroundWindow() != self.pop
                        && (self.page != Tray || !self.tray_menu)
                    {
                        self.show(Closed);
                    }
                }
            }
            STATUS_TIMER => {
                // Recover even if PostMessage was lost or dispatched in a nested shell dialog.
                self.files_done();
                self.listing_done();
                self.quick_reply();
                self.tray_reply();
                self.search_reply();
                self.check_taskbar();
                self.release_idle_controls();
                // Avoid rebuilding the glass mid-zoom.
                if self.animating() {
                    self.clock
                        .pending_status
                        .get_or_insert_with(std::time::Instant::now);
                } else {
                    self.refresh_status();
                }
            }
            _ => return false,
        }
        true
    }
}

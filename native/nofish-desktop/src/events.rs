//! Route Win32 messages on the UI thread. Return false for default window processing.
use super::*;
mod actions;
mod drag;
pub(crate) use drag::ItemDrag;
mod pointer;
mod popup;
mod timers;
fn check(h: HWND, result: std::io::Result<()>) {
    if let Err(e) = result {
        diagnostics::event("operation-failed", e.raw_os_error().unwrap_or(0) as u64);
        message(h, &e.to_string());
    }
}
impl Desk {
    pub fn bind_key(&self) {
        hook(!self.isolated && self.data.settings["launcher"]["useLauncherForWindowsKey"] == true);
    }
    pub unsafe fn event(&mut self, msg: &MSG) -> bool {
        let (h, m, w, l) = (msg.hwnd, msg.message, msg.wParam, msg.lParam);
        let bar = h == self.main;
        match m {
            CAPTURE_LOST if !bar && GetCapture() != self.pop => self.cancel_item_drag(),
            WM_KEYDOWN if w as u16 == VK_ESCAPE && self.item_drag.is_some() => {
                self.cancel_item_drag()
            }
            APPBAR_REPOSITION if bar => self.position_strip(),
            AUDIO_CHANGED if bar => self.volume_event(None, false),
            CONTROL_READY => self.control_reply(),
            OPEN_FAILED | ADMIN_FAILED if bar => {
                let (tag, title) = if m == OPEN_FAILED {
                    ("open-failed", "无法打开此项目")
                } else {
                    ("elevation-failed", "无法以管理员身份启动")
                };
                diagnostics::event(tag, w as u64);
                let err = std::io::Error::from_raw_os_error(w as i32);
                message(self.main, &format!("{title}。{err}"));
            }
            SEARCH_DONE if bar => self.search_reply(),
            SEARCH_INSTALLED if bar => {
                if self.page == Closed {
                    self.show(Launcher)
                }
                if self.page == Launcher
                    && !self.search.enabled()
                    && index_service::installed().unwrap_or(false)
                {
                    self.toggle_search()
                }
            }
            TRAY_CHECKED if bar => self.tray_checked(),
            QUICK_DONE if bar => self.quick_reply(),
            FILES_DONE if bar => self.files_done(),
            LIST_DONE if bar => self.listing_done(),
            TRAY_DONE if !bar => self.tray_reply(),
            SHOW => self.show(Launcher),
            SHOW_SETTINGS => self.show(Settings),
            HIDE => self.show(Closed),
            TOGGLE => self.click(Go(Launcher), 0),
            RESIZE => {
                self.invalidate_screen |= w != 0;
                if SetTimer(self.main, display::REFLOW, 120, None) == 0 {
                    let dirty = std::mem::take(&mut self.invalidate_screen);
                    self.reflow(dirty);
                }
            }
            WM_TIMER => return self.timer_event(msg, bar),
            WM_INPUT if h == self.pop => {
                self.outside_click(msg);
                // Foreground raw input also needs DefWindowProc cleanup.
                return false;
            }
            FRAME => {
                self.advance_motion();
                if let Some(since) = self.clock.pending_status
                    && (!self.animating() || since.elapsed().as_millis() >= 400)
                {
                    self.refresh_status();
                }
            }
            TRAY => match l as u32 & 0xffff {
                windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK => self.click(ShowUpdates, 0),
                WM_LBUTTONUP => self.show(Settings),
                WM_RBUTTONUP => self.context(Blank, h),
                _ => {}
            },
            WM_KEYDOWN | WM_SYSKEYDOWN
                if !bar && self.page == Settings && self.options.recording_key =>
            {
                self.record_wake_key(w as u16);
            }
            WM_CHAR if !bar && self.page == Center => self.control_input(w),
            WM_CHAR if !bar && self.pref_input(w) => {}
            WM_KEYDOWN if !bar && self.text_key(w as u16) => {}
            WM_KEYDOWN if !bar => match w as u16 {
                VK_F5 if self.dirs() || self.page == Launcher => {
                    if self.page == Launcher && !self.search.enabled() {
                        self.search.invalidate_catalog();
                    }
                    self.refresh();
                    self.redraw();
                }
                VK_ESCAPE if self.page == Quick => self.pick_app(quick::Op::Back),
                VK_RETURN if self.page == Quick => self.pick_app(quick::Op::Apply),
                VK_ESCAPE if self.page == Center => self.control_back(),
                VK_ESCAPE if self.page == FontList => self.show(Settings),
                VK_ESCAPE => self.show(Closed),
                VK_RETURN if !self.items.is_empty() => {
                    let first = if matches!(self.page, Folder(_)) {
                        self.scroll.first()
                    } else {
                        self.index * self.cap
                    };
                    self.click(Item(first), 0)
                }
                VK_HOME | VK_END if matches!(self.page, Folder(_)) => {
                    if self
                        .scroll
                        .set(if w as u16 == VK_HOME { 0 } else { i32::MAX })
                    {
                        self.scroll_redraw();
                    }
                }
                VK_NEXT => self.click(Next, 0),
                VK_PRIOR => self.click(Prev, 0),
                VK_BACK if !self.path.is_empty() => self.click(Back, 0),
                _ => return false,
            },
            WM_CHAR if matches!(self.page, Launcher | Quick) => self.query_char(w),
            _ => return self.pointer_event(msg, bar),
        }
        true
    }
}

//! 点击与拖动共享鼠标捕获。预览不激活、不接收鼠标，仅在跨过拖动阈值后创建。
use super::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

fn point(l: LPARAM) -> POINT {
    POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    }
}

fn desktop_at(pt: POINT) -> bool {
    unsafe {
        let h = WindowFromPoint(pt);
        if h.is_null() {
            return false;
        }
        let root = GetAncestor(h, GA_ROOT);
        let shell = GetShellWindow();
        if root.is_null() || shell.is_null() {
            return false;
        }
        if root == shell || root == GetDesktopWindow() {
            return true;
        }
        let (mut pid, mut owner) = (0, 0);
        GetWindowThreadProcessId(root, &mut pid);
        GetWindowThreadProcessId(shell, &mut owner);
        let mut name = [0u16; 32];
        let n = GetClassNameW(root, name.as_mut_ptr(), name.len() as i32);
        pid != 0 && pid == owner && String::from_utf16_lossy(&name[..n as usize]) == "WorkerW"
    }
}

pub(crate) struct ItemDrag {
    start: POINT,
    index: usize,
    app: App,
    preview: HWND,
    active: bool,
}

impl Drop for ItemDrag {
    fn drop(&mut self) {
        if !self.preview.is_null() {
            unsafe {
                DestroyWindow(self.preview);
            }
        }
    }
}

impl ItemDrag {
    pub(super) fn new(l: LPARAM, index: usize, app: &App) -> Self {
        Self {
            start: point(l),
            index,
            app: app.clone(),
            preview: null_mut(),
            active: false,
        }
    }
    fn moved(&self, pt: POINT, scale: f64) -> bool {
        let threshold = (5. * scale).ceil() as i32;
        (pt.x - self.start.x).abs().max((pt.y - self.start.y).abs()) >= threshold
    }
    fn valid(&self, desk: &Desk, action: Action) -> bool {
        action == Item(self.index)
            && desk
                .items
                .get(self.index)
                .is_some_and(|a| a.target == self.app.target && a.id == self.app.id)
    }

    fn frame(&self, desk: &mut Desk, scale: f64) -> Option<Frame> {
        let size = |v: i32| (v as f64 * scale).round() as i32;
        let mut c = Canvas::blank(r(0, 0, size(168), size(52)), scale, &desk.data);
        c.fill(r(1, 2, 166, 50), 15, 0x420b1322);
        c.fill(r(1, 0, 166, 50), 15, 0xffdce3ef);
        c.fill(r(2, 1, 164, 48), 14, 0xfff9faff);
        let b = r(10, 8, 34, 34);
        if self.app.icon.is_empty() {
            c.glyph(
                b,
                if self.app.directory {
                    '\u{e8b7}'
                } else {
                    '\u{e8a5}'
                },
                23,
                if self.app.directory {
                    0xffb97412
                } else {
                    0xff426ba9
                },
            );
        } else {
            c.icon(&mut desk.images, &desk.data, &self.app, b, Blank);
        }
        let title = if self.app.title == self.app.target {
            std::path::Path::new(&self.app.target)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&self.app.title)
        } else {
            &self.app.title
        };
        c.label(r(51, 3, 106, 24), title, 13, INK, 0, true);
        c.label(
            r(51, 24, 110, 21),
            "拖到桌面创建快捷方式",
            10,
            DIM,
            0,
            false,
        );
        c.freeze(&[], false)
    }

    fn follow(&mut self, desk: &mut Desk, l: LPARAM) {
        let mut pt = point(l);
        let scale = desk.panel_scale();
        if !self.active && !self.moved(pt, scale) {
            return;
        }
        self.active = true;
        unsafe {
            if ClientToScreen(desk.pop, &mut pt) == 0 {
                return;
            }
            let gap = (12. * scale).round() as i32;
            let (width, height) = ((168. * scale).round() as i32, (52. * scale).round() as i32);
            let mut rect = r(pt.x + gap, pt.y + gap, width, height);
            if let Some(d) = display::at(pt.x, pt.y) {
                if rect.right() > d.bounds.right() {
                    rect.x = pt.x - gap - width;
                }
                if rect.bottom() > d.bounds.bottom() {
                    rect.y = pt.y - gap - height;
                }
            }
            if self.preview.is_null() {
                let Some(mut frame) = self.frame(desk, scale) else {
                    return;
                };
                self.preview = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST
                        | WS_EX_NOACTIVATE
                        | WS_EX_TRANSPARENT,
                    windows_sys::core::w!("STATIC"),
                    null(),
                    WS_POPUP | WS_DISABLED,
                    rect.x,
                    rect.y,
                    width,
                    height,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                if self.preview.is_null() {
                    return;
                }
                frame.draw(self.preview, rect);
                ShowWindow(self.preview, SW_SHOWNOACTIVATE);
            } else {
                SetWindowPos(
                    self.preview,
                    null_mut(),
                    rect.x,
                    rect.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
        }
    }

    // 已开始拖动后，松手回到原位或落在无效区域都不能触发打开。
    pub(super) fn finish(self, desk: &mut Desk, old: Action, hit: Action, l: LPARAM) -> bool {
        if !self.valid(desk, old) {
            return true;
        }
        let mut pt = point(l);
        if !self.active && !self.moved(pt, desk.panel_scale()) {
            return false;
        }
        if let Item(to) = hit {
            return self.index == to;
        }
        if unsafe { ClientToScreen(desk.pop, &mut pt) } != 0 && desktop_at(pt) {
            desk.desktop_shortcut(self.app.clone());
        }
        true
    }
}

impl Desk {
    pub(super) fn move_item_drag(&mut self, l: LPARAM) -> bool {
        let Some(mut drag) = self.item_drag.take() else {
            return false;
        };
        if !drag.valid(self, self.pressed) {
            self.pressed = Blank;
            unsafe {
                if GetCapture() == self.pop {
                    ReleaseCapture();
                }
            }
            return true;
        }
        drag.follow(self, l);
        let active = drag.active;
        self.item_drag = Some(drag);
        active
    }
    pub(crate) fn cancel_item_drag(&mut self) {
        if self.item_drag.take().is_some() {
            self.pressed = Blank;
            unsafe {
                if !self.pop.is_null() && GetCapture() == self.pop {
                    ReleaseCapture();
                }
            }
            self.animate_panel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_threshold_scales_and_accepts_negative_positions() {
        let start = ((-10i16 as u16 as isize) << 16) | (-20i16 as u16 as isize);
        let drag = ItemDrag::new(start, 0, &App::default());
        assert!(!drag.moved(POINT { x: -16, y: -6 }, 1.0));
        assert!(drag.moved(POINT { x: -20, y: -15 }, 1.0));
        assert!(!drag.moved(POINT { x: -13, y: -10 }, 1.5));
        assert!(drag.moved(POINT { x: -28, y: -10 }, 1.5));
    }
}

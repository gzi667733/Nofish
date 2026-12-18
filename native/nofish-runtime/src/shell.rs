use std::ptr::null_mut;
use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

// Only Win (left/right), a chord marker and the up/down bit cross the boundary.
// No identity of any other key is retained. Repeats must not reset a chord.
pub fn win_tap(state: &mut u32, side: u32, up: bool, modified: bool) -> bool {
    if side == 0 {
        *state &= 3;
    } else if up {
        let tap = *state == (side | 4);
        *state = 0;
        return tap;
    } else if *state & 3 != side {
        *state = side | if *state == 0 && !modified { 4 } else { 0 };
    }
    false
}

pub(crate) fn notify(owner: HWND, icon: HICON, message: u32, visible: bool) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: owner,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: message,
        hIcon: icon,
        ..Default::default()
    };
    for (slot, ch) in data.szTip.iter_mut().zip("Nofish".encode_utf16()) {
        *slot = ch;
    }
    unsafe {
        if !visible {
            return Shell_NotifyIconW(NIM_DELETE, &data) != 0;
        }
        if Shell_NotifyIconW(NIM_MODIFY, &data) != 0 {
            return true;
        }
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return false;
        }
        data.Anonymous.uVersion = 3;
        Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
    true
}

// Resolve the current shell each time. Explorer may restart between clicks.
pub fn tray_host() -> HWND {
    unsafe {
        let taskbar = FindWindowExW(
            null_mut(),
            null_mut(),
            w!("Shell_TrayWnd"),
            std::ptr::null(),
        );
        let host = FindWindowExW(
            null_mut(),
            null_mut(),
            w!("TopLevelWindowForOverflowXamlIsland"),
            std::ptr::null(),
        );
        if host.is_null() || taskbar.is_null() {
            return null_mut();
        }
        let bridge = FindWindowExW(
            host,
            null_mut(),
            w!("Windows.UI.Composition.DesktopWindowContentBridge"),
            std::ptr::null(),
        );
        let mut pid = 0;
        let mut owner = 0;
        if bridge.is_null()
            || GetWindowThreadProcessId(taskbar, &mut pid) == 0
            || GetWindowThreadProcessId(bridge, &mut owner) == 0
            || pid != owner
        {
            return null_mut();
        }
        bridge
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn right(self) -> i64 {
        self.x as i64 + self.w as i64
    }
    pub fn bottom(self) -> i64 {
        self.y as i64 + self.h as i64
    }
    pub fn fit(self, x: i64, y: i64, w: i32, h: i32) -> Rect {
        Rect {
            x: x.clamp(self.x as i64, (self.right() - w as i64).max(self.x as i64)) as i32,
            y: y.clamp(self.y as i64, (self.bottom() - h as i64).max(self.y as i64)) as i32,
            w,
            h,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solitary_and_chords() {
        let mut state = 0;
        for (side, up, modified, tap) in [
            (1, false, false, false),
            (1, false, true, false),
            (1, true, false, true),
            (1, true, false, false),
            (2, false, false, false),
            (0, false, false, false),
            (2, false, false, false),
            (2, true, false, false),
            (1, false, true, false),
            (1, true, false, false),
            (2, false, false, false),
            (2, true, false, true),
        ] {
            assert_eq!(win_tap(&mut state, side, up, modified), tap);
        }
    }
}

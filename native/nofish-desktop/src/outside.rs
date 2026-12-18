//! Focus can move to a file picker or another window without an outside click.
//! Observe only mouse buttons while an app grid is visible. Never consume the
//! target window's click, or treat a drag into the popup as a dismissal.
use super::*;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
    RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};

pub(super) const FALLBACK: usize = 0x4e46;
const DOWN: u32 =
    RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN;
const UP: u32 = DOWN << 1;

#[derive(Default)]
pub(super) struct Outside {
    listening: bool,
    polling: bool,
    previous: u32,
    armed: u32,
}
fn register(hwnd: HWND, on: bool) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { null_mut() },
    };
    unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}
fn buttons() -> u32 {
    [
        (VK_LBUTTON, RI_MOUSE_LEFT_BUTTON_DOWN),
        (VK_RBUTTON, RI_MOUSE_RIGHT_BUTTON_DOWN),
        (VK_MBUTTON, RI_MOUSE_MIDDLE_BUTTON_DOWN),
    ]
    .into_iter()
    .fold(0, |bits, (key, flag)| {
        if unsafe { GetAsyncKeyState(key.into()) } < 0 {
            bits | flag
        } else {
            bits
        }
    })
}
impl Outside {
    pub fn listen(&mut self, hwnd: HWND, on: bool) {
        self.armed = 0;
        if self.listening == on {
            return;
        }
        if on {
            self.polling = !register(hwnd, true);
            if self.polling {
                self.previous = buttons();
                unsafe {
                    SetTimer(hwnd, FALLBACK, 30, None);
                }
            }
        } else if self.polling {
            unsafe {
                KillTimer(hwnd, FALLBACK);
            }
            self.polling = false;
        } else {
            register(hwnd, false);
        }
        self.listening = on;
    }
    pub fn input(&mut self, msg: &MSG) -> u32 {
        if !self.listening {
            return 0;
        }
        if msg.message == WM_TIMER {
            if !self.polling {
                return 0;
            }
            let now = buttons();
            let changed = self.previous ^ now;
            self.previous = now;
            return (changed & now) | ((changed & !now) << 1);
        }
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        unsafe {
            let copied = GetRawInputData(
                msg.lParam as _,
                RID_INPUT,
                std::ptr::from_mut(&mut raw).cast(),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if copied == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE {
                return 0;
            }
            u32::from(raw.data.mouse.Anonymous.Anonymous.usButtonFlags) & (UP | DOWN)
        }
    }
    fn clicked(&mut self, flags: u32, outside: bool) -> bool {
        let down = flags & DOWN;
        let up = (flags & UP) >> 1;
        self.armed &= !down;
        if outside {
            self.armed |= down;
        }
        let click = outside && (self.armed & up) != 0;
        self.armed &= !up;
        click
    }
}
impl Desk {
    pub(super) fn app_grid(&self) -> bool {
        matches!(self.page, Launcher | Folder(_)) && !self.dirs()
    }
    pub(super) fn popup_mouse(&mut self, flags: u32, target: HWND) {
        // Console buttons handle switching/toggling panels themselves.
        if self.app_grid()
            && self
                .outside
                .clicked(flags, target != self.pop && target != self.main)
        {
            self.show(Closed);
        }
    }
}
#[cfg(test)]
pub(super) fn check_registration(hwnd: HWND) {
    let mut mouse = Outside::default();
    mouse.listen(hwnd, true);
    assert!(mouse.listening && !mouse.polling);
    mouse.listen(hwnd, false);
    assert!(!mouse.listening && !mouse.polling);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outside_requires_a_complete_click_not_focus_or_drag() {
        let mut c = Outside::default();
        assert!(!c.clicked(RI_MOUSE_LEFT_BUTTON_UP, true));
        assert!(!c.clicked(RI_MOUSE_LEFT_BUTTON_DOWN, false));
        assert!(!c.clicked(RI_MOUSE_LEFT_BUTTON_UP, true));
        assert!(!c.clicked(RI_MOUSE_LEFT_BUTTON_DOWN, true));
        assert!(!c.clicked(RI_MOUSE_LEFT_BUTTON_UP, false));
        assert!(!c.clicked(RI_MOUSE_RIGHT_BUTTON_DOWN, true));
        assert!(c.clicked(RI_MOUSE_RIGHT_BUTTON_UP, true));
        assert!(!c.clicked(RI_MOUSE_RIGHT_BUTTON_UP, true));
    }
}

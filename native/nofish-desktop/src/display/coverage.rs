use super::*;
use windows_sys::Win32::Graphics::{
    Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    Gdi::{ClientToScreen, MonitorFromWindow},
};
// Compare the visible frame with the entire monitor, never just its work area.
// Normal maximized windows may extend several invisible pixels past the edges.
fn covers(frame: RECT, screen: RECT) -> bool {
    let same = |a: i32, b: i32| a.abs_diff(b) <= 1;
    same(frame.left, screen.left)
        && same(frame.top, screen.top)
        && same(frame.right, screen.right)
        && same(frame.bottom, screen.bottom)
}

// When another display has focus, use the frontmost application on our
// display. This also catches a window that was already full-screen at startup.
fn local_window(monitor: HMONITOR) -> HWND {
    struct Search {
        monitor: HMONITOR,
        found: HWND,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        unsafe {
            let state = &mut *(param as *mut Search);
            if IsWindowVisible(hwnd) == 0
                || IsIconic(hwnd) != 0
                || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
                    != 0
                || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != state.monitor
                || cloaked(hwnd)
            {
                return 1;
            }
            state.found = hwnd;
            0
        }
    }
    unsafe {
        let fg = GetForegroundWindow();
        // The layered island or Console can briefly become foreground.
        // Inspect the application beneath them, including on focus changes.
        if !fg.is_null()
            && fg != handle(POP)
            && MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) == monitor
            && GetWindowLongW(fg, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE == 0
            && IsWindowVisible(fg) != 0
            && IsIconic(fg) == 0
            && !cloaked(fg)
        {
            return fg;
        }
        let mut search = Search {
            monitor,
            found: null_mut(),
        };
        EnumWindows(Some(visit), (&mut search as *mut Search) as LPARAM);
        search.found
    }
}
pub(crate) fn cloaked(hwnd: HWND) -> bool {
    let mut flag = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut flag as *mut u32).cast(),
            4,
        ) >= 0
            && flag != 0
    }
}

// MonitorFromWindow uses the window's pre-minimize rectangle. The current
// dimensions of an iconic window are not its eventual maximized bounds.
pub(crate) fn restores_maximized(hwnd: HWND, pid: u32, work: R) -> bool {
    let Some((monitor, _)) = screen_for(work) else {
        return false;
    };
    let mut owner = 0;
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut owner);
        owner == pid
            && pid != 0
            && IsWindowVisible(hwnd) != 0
            && IsIconic(hwnd) != 0
            && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == monitor
            && GetWindowPlacement(hwnd, &mut placement) != 0
            && (placement.flags & WPF_RESTORETOMAXIMIZED != 0 || IsZoomed(hwnd) != 0)
            && !cloaked(hwnd)
    }
}

pub(crate) fn fullscreen_on(work: R) -> Option<(usize, bool)> {
    let (monitor, info) = screen_for(work)?;
    window_coverage(local_window(monitor), &info)
}

// Apply the same geometry rules to foreground and background windows.
pub(crate) fn window_coverage(hwnd: HWND, info: &MONITORINFO) -> Option<(usize, bool)> {
    let screen = info.rcMonitor;
    unsafe {
        if hwnd.is_null()
            || hwnd == GetShellWindow()
            || hwnd == GetDesktopWindow()
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || cloaked(hwnd)
        {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), 64);
        if matches!(
            String::from_utf16_lossy(&class[..n.max(0) as usize]).as_str(),
            "WorkerW"
                | "Progman"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "MultitaskingViewFrame"
        ) {
            return None;
        }
        let zoomed = IsZoomed(hwnd) != 0;
        let caption = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
        // Browsers can retain their maximized style in F11. The visible
        // client area distinguishes full-screen content from a title bar.
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if GetClientRect(hwnd, &mut client) != 0 && ClientToScreen(hwnd, &mut origin) != 0 {
            client.left += origin.x;
            client.top += origin.y;
            client.right += origin.x;
            client.bottom += origin.y;
            if covers(client, screen) && !(zoomed && caption) {
                return Some((hwnd as usize, false));
            }
        }
        let mut frame = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) < 0
            && GetWindowRect(hwnd, &mut frame) == 0
        {
            return None;
        }
        // Some custom title bars fill the work area without WS_MAXIMIZE.
        // WS_MAXIMIZE can lag behind a restored window. Check actual edges.
        let work = info.rcWork;
        let fills_work = covers(frame, work)
            || (zoomed
                && frame.left <= work.left + 2
                && frame.top <= work.top + 2
                && frame.right >= work.right - 2
                && frame.bottom >= work.bottom - 2);
        if covers(frame, screen) && !caption && !zoomed {
            Some((hwnd as usize, false))
        } else {
            fills_work.then_some((hwnd as usize, true))
        }
    }
}

#[test]
fn full_screen_is_local_to_the_monitor() {
    let screen = RECT {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1600,
    };
    assert!(covers(screen, screen));
    assert!(!covers(
        RECT {
            bottom: 1520,
            ..screen
        },
        screen
    ));
    assert!(!covers(
        RECT {
            left: 2560,
            right: 5120,
            ..screen
        },
        screen
    ));
    assert!(!covers(
        RECT {
            left: -8,
            right: 2568,
            ..screen
        },
        screen
    ));
}

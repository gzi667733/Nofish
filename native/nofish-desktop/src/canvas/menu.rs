//! 保留系统菜单的键盘导航、屏幕边缘定位和焦点管理，仅自绘不透明的菜单项。
use super::*;
use windows_sys::Win32::UI::{
    Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
    Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};

const PAPER: u32 = 0xfff8f9fc;
const ROW: i32 = 36;
const PAD: i32 = 5;
const GAP: i32 = 9;

fn icon(label: &str) -> char {
    match label {
        "设置" => '\u{e713}',
        "重新加载配置" => '\u{e72c}',
        "关闭窗口" => '\u{e8bb}',
        "关闭所有窗口" => '\u{e8c8}',
        "彻底退出应用…" | "退出 Nofish" | "关机" => '\u{e7e8}',
        "重新启动" => '\u{e777}',
        "打开" => '\u{e8a7}',
        "以管理员身份运行" => '\u{ea18}',
        "选择打开方式…" => '\u{e8e5}',
        "打开所在目录" => '\u{ed25}',
        "查看路径" => '\u{e71b}',
        "取消固定" => '\u{e77a}',
        "移除映射（保留文件）" | "移除入口" => '\u{e738}',
        "添加到启动台" => '\u{e710}',
        "删除到回收站…" => '\u{e74d}',
        "取消" => '\u{e711}',
        s if s.starts_with("复制到 ") => '\u{e8c8}',
        s if s.starts_with("移动到 ") => '\u{e8de}',
        s if s.starts_with("退出游戏模式") => '\u{e72b}',
        s if std::path::Path::new(s).is_absolute() => '\u{e8b7}',
        _ => '\u{e8a5}',
    }
}

struct Menu<'a> {
    handle: HMENU,
    labels: &'a [&'a str],
    scale: f64,
    font: &'static str,
    width: i32,
}
impl Menu<'_> {
    fn gap(&self, i: usize) -> i32 {
        if i == 0 {
            PAD
        } else if matches!(
            self.labels[i],
            "退出 Nofish"
                | "彻底退出应用…"
                | "取消"
                | "移除入口"
                | "移除映射（保留文件）"
                | "取消固定"
                | "添加到启动台"
        ) {
            GAP
        } else {
            0
        }
    }
    fn size(&self, i: usize) -> (i32, i32) {
        let height = ROW + self.gap(i) + if i + 1 == self.labels.len() { PAD } else { 0 };
        let px = |v: i32| (v as f64 * self.scale).round() as i32;
        (px(self.width), px(height))
    }
    fn row(&self, i: usize, hot: bool, w: i32, h: i32) -> Canvas {
        let mut c = Canvas::with_font(r(0, 0, w, h), self.scale, self.font);
        let label = self.labels[i];
        let top = self.gap(i);
        let danger = matches!(
            label,
            "退出 Nofish" | "彻底退出应用…" | "关机" | "删除到回收站…"
        );
        c.background()
            .as_chunks_mut::<4>()
            .0
            .fill(PAPER.to_le_bytes());
        if top == GAP {
            c.fill(r(15, 4, c.width - 30, 1), 0, 0xffdfe4ec);
        }
        if hot {
            c.fill(
                r(5, top + 1, c.width - 10, ROW - 2),
                8,
                if danger { 0xffffe4e4 } else { 0xffdeebff },
            );
        }
        let ink = if danger {
            0xffac2d39
        } else if hot {
            0xff134c95
        } else {
            0xff19263b
        };
        let accent = if hot || danger { ink } else { 0xff406187 };
        if label == "启动台" {
            for dx in [-7, 1] {
                for dy in [-7, 1] {
                    c.fill(r(26 + dx, top + ROW / 2 + dy, 6, 6), 2, accent);
                }
            }
        } else {
            c.glyph(r(13, top, 26, ROW), icon(label), 16, accent);
        }
        c.label(r(46, top, c.width - 60, ROW), label, 14, ink, 0, false);
        c
    }
}

// 菜单在当前线程同步运行，子类回调只在 TrackPopupMenu 的作用域内使用。
unsafe extern "system" fn paint(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let menu = &*(data as *const Menu);
    if m == WM_MEASUREITEM && w == 0 && l != 0 {
        let item = &mut *(l as *mut MEASUREITEMSTRUCT);
        if item.CtlType == ODT_MENU
            && item.itemData == id
            && (1..=menu.labels.len()).contains(&(item.itemID as usize))
        {
            let (width, height) = menu.size(item.itemID as usize - 1);
            item.itemWidth = width as u32;
            item.itemHeight = height as u32;
            return 1;
        }
    } else if m == WM_DRAWITEM && w == 0 && l != 0 {
        let item = &*(l as *const DRAWITEMSTRUCT);
        if item.CtlType == ODT_MENU
            && std::ptr::eq(item.hwndItem, menu.handle)
            && (1..=menu.labels.len()).contains(&(item.itemID as usize))
        {
            let b = item.rcItem;
            let (width, height) = (b.right - b.left, b.bottom - b.top);
            if width > 0 && height > 0 {
                let mut c = menu.row(
                    item.itemID as usize - 1,
                    item.itemState & ODS_SELECTED != 0,
                    width,
                    height,
                );
                c.flush_labels();
                if let Some(s) = &c.surface {
                    BitBlt(item.hDC, b.left, b.top, width, height, s.dc, 0, 0, SRCCOPY);
                    return 1;
                }
            }
        }
    }
    DefSubclassProc(h, m, w, l)
}

pub(crate) fn menu(font: &'static str, h: HWND, labels: &[&str]) -> i32 {
    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        let Some(display) = display::at(point.x, point.y) else {
            return native_menu(h, labels);
        };
        let handle = CreatePopupMenu();
        if handle.is_null() {
            return 0;
        }
        let width = labels
            .iter()
            .map(|s| {
                s.chars()
                    .map(|c| if c.is_ascii() { 8 } else { 14 })
                    .sum::<i32>()
            })
            .max()
            .unwrap_or(0);
        let menu = Menu {
            handle,
            labels,
            scale: display.scale,
            font,
            width: (width + 76)
                .clamp(178, 390)
                .min((display.work.w as f64 / display.scale) as i32 - 12),
        };
        let id = handle as usize;
        if SetWindowSubclass(h, Some(paint), id, (&menu as *const Menu) as usize) == 0 {
            DestroyMenu(handle);
            return native_menu(h, labels);
        }
        let brush = CreateSolidBrush(RGB_PAPER);
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND | MIM_STYLE,
            dwStyle: MNS_NOCHECK,
            hbrBack: brush,
            ..Default::default()
        };
        SetMenuInfo(handle, &info);
        let ready = labels.iter().enumerate().all(|(i, label)| {
            let mut text = wide(label.replace('&', "&&"));
            let info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_FTYPE | MIIM_DATA | MIIM_STRING,
                fType: MFT_OWNERDRAW,
                wID: (i + 1) as u32,
                dwItemData: id,
                dwTypeData: text.as_mut_ptr(),
                ..Default::default()
            };
            InsertMenuItemW(handle, i as u32, 1, &info) != 0
        });
        let cmd = if ready {
            SetForegroundWindow(h);
            TrackPopupMenu(
                handle,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                h,
                null(),
            )
        } else {
            0
        };
        RemoveWindowSubclass(h, Some(paint), id);
        DestroyMenu(handle);
        DeleteObject(brush);
        if ready { cmd } else { native_menu(h, labels) }
    }
}
const RGB_PAPER: u32 = 0x00fcf9f8;

// 游戏模式不常驻图形资源，仅在用户主动打开托盘菜单时加载。
pub(crate) fn game_menu(h: HWND, labels: &[&str]) -> i32 {
    let Some(_runtime) = UiRuntime::start() else {
        return native_menu(h, labels);
    };
    menu(
        if typography::available(typography::OPPO) {
            typography::OPPO
        } else {
            FONT
        },
        h,
        labels,
    )
}

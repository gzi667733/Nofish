//! Discover registered icons without opening or enumerating Explorer's tray.
//! History supplies candidates only. Verify every identity against the live Shell.
use super::*;
use std::collections::{HashMap, HashSet};
use windows_sys::Win32::{
    System::{Diagnostics::ToolHelp::*, Registry::*},
    UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect},
};

pub(crate) const BRAND: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/Nofish-tray.png"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum Id {
    Guid(u128),
    Window(usize, u32),
}

impl Id {
    pub(super) fn live(self) -> bool {
        self.bounds().is_some()
    }

    pub(super) fn pid(self) -> Option<u32> {
        let Self::Window(h, _) = self else {
            return None;
        };
        let mut pid = 0;
        (unsafe { GetWindowThreadProcessId(h as HWND, &mut pid) } != 0 && pid != 0).then_some(pid)
    }

    pub(super) fn bounds(self) -> Option<RECT> {
        let mut id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            ..Default::default()
        };
        match self {
            Self::Guid(g) => id.guidItem = windows_sys::core::GUID::from_u128(g),
            Self::Window(h, uid) => {
                if unsafe { IsWindow(h as HWND) } == 0 {
                    return None;
                }
                id.hWnd = h as HWND;
                id.uID = uid;
            }
        }
        let mut rect = RECT::default();
        (unsafe { Shell_NotifyIconGetRect(&id, &mut rect) } == S_OK).then_some(rect)
    }
}

#[derive(Clone)]
pub(super) struct TrayItem {
    pub name: String,
    pub icon: Vec<u8>,
    pub(super) id: Id,
}
impl TrayItem {
    pub(super) fn own(&self, main: HWND) -> bool {
        self.id == Id::Window(main as usize, 1)
    }
    pub(super) fn live(&self) -> bool {
        self.id.live()
    }
}

fn guid(value: &str) -> Option<u128> {
    let value = value.trim_matches(['{', '}']);
    let parsed = windows_core::GUID::try_from(value).ok()?.to_u128();
    (parsed != 0).then_some(parsed)
}

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())])
}

// An incomplete snapshot must never be treated as proof that a client exited.
pub(super) fn process_names() -> Option<HashMap<u32, String>> {
    unsafe {
        let mut by_pid = HashMap::new();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            by_pid.insert(entry.th32ProcessID, text(&entry.szExeFile).to_lowercase());
            ok = Process32NextW(snap, &mut entry);
        }
        let complete = GetLastError() == ERROR_NO_MORE_FILES;
        CloseHandle(snap);
        complete.then_some(by_pid)
    }
}

// Include message-only windows. No process memory access or window activation.
unsafe fn owners() -> HashMap<String, Vec<HWND>> {
    let Some(by_pid) = process_names() else {
        return HashMap::new();
    };
    let mut out = HashMap::<String, Vec<HWND>>::new();
    for root in [null_mut(), HWND_MESSAGE] {
        let mut h = null_mut();
        for _ in 0..16384 {
            h = FindWindowExW(root, h, null(), null());
            if h.is_null() {
                break;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if let Some(exe) = by_pid.get(&pid) {
                out.entry(exe.clone()).or_default().push(h);
            }
        }
    }
    out
}

use crate::registry::Key;
impl Key {
    unsafe fn picture(&self, exe: &str) -> Vec<u8> {
        if exe == "nofish.exe" {
            return BRAND.to_vec();
        }
        let mut buf = vec![0u8; 65536];
        let len = self
            .read("IconSnapshot", RRF_RT_REG_BINARY, &mut buf)
            .unwrap_or(0);
        buf.truncate(len);
        if len < 24
            || !buf.starts_with(b"\x89PNG\r\n\x1a\n")
            || [16, 20]
                .iter()
                .any(|&i| u32::from_be_bytes(buf[i..i + 4].try_into().unwrap()) > 512)
        {
            return vec![];
        }
        buf.shrink_to_fit();
        buf
    }
}

// 资源管理器可同时注册多枚图标。仅对识别到的安全弹出系统图标补全空提示。
const EJECT_MEDIA: Id = Id::Guid(0x7820ae78_23e3_4229_82c1_e41cb67d5b9c);
const EJECT_LABEL: &str = "安全删除硬件并弹出媒体";
const AWESUN_LABEL: &str = "向日葵远程控制";

fn label(exe: &str, tip: &str, id: Id) -> String {
    let name = match exe {
        "nofish.exe" => "Nofish",
        "awesun.exe" if tip.trim().is_empty() => AWESUN_LABEL,
        "explorer.exe" if id == EJECT_MEDIA && tip.trim().is_empty() => EJECT_LABEL,
        "securityhealthsystray.exe" => "Windows 安全",
        "chatgpt.exe" => "ChatGPT",
        "weixin.exe" | "wechat.exe" => "微信",
        // 新版网盘由 Unite 进程注册托盘图标，初始提示可能为空。
        "baidunetdisk.exe" | "baidunetdiskunite.exe" => "百度网盘",
        "dengta.exe" | "nekohelper.exe" => "灯塔加速器",
        _ => tip.lines().next().unwrap_or("").trim(),
    };
    if name.is_empty() {
        exe.trim_end_matches(".exe").to_owned()
    } else {
        name.to_owned()
    }
}

// 仅在出现新的隐藏最小化窗口时，由后台线程核验托盘归属。
// 同名程序、注册表历史或无 PID 的 GUID 本身都不足以确认归属。
pub(crate) fn live_owners(wanted: &HashSet<u32>) -> HashSet<u32> {
    let mut found = HashSet::new();
    let candidates: HashMap<_, _> = wanted
        .iter()
        .filter_map(|&pid| {
            let path = sound::process_path(pid)?;
            let name = std::path::Path::new(&path)
                .file_name()?
                .to_str()?
                .to_lowercase();
            Some((pid, (name, path)))
        })
        .collect();
    if candidates.is_empty() {
        return found;
    }
    unsafe {
        let Some(root) = Key::open(
            HKEY_CURRENT_USER,
            &wide(r"Control Panel\NotifyIconSettings"),
        ) else {
            return found;
        };
        let windows = owners();
        for (_, entry) in root.children() {
            let registered = entry.string("ExecutablePath");
            let name = registered.rsplit('\\').next().unwrap_or("").to_lowercase();
            let Some(handles) = windows.get(&name) else {
                continue;
            };
            for (&pid, (exe, path)) in &candidates {
                if *exe != name || found.contains(&pid) {
                    continue;
                }
                if let Some(g) = guid(&entry.string("IconGuid")) {
                    // GUID 不携带窗口句柄，仅当路径一致且没有同名进程歧义时采用。
                    if path.eq_ignore_ascii_case(&registered)
                        && !handles.is_empty()
                        && handles.iter().all(|&h| {
                            let mut owner = 0;
                            GetWindowThreadProcessId(h, &mut owner);
                            owner == pid
                        })
                        && Id::Guid(g).live()
                    {
                        found.insert(pid);
                    }
                } else if let Some(uid) = entry.number("UID") {
                    for &h in handles {
                        let id = Id::Window(h as usize, uid);
                        if id.pid() == Some(pid) && id.live() && id.pid() == Some(pid) {
                            found.insert(pid);
                            break;
                        }
                    }
                }
            }
        }
    }
    found
}

#[cfg(test)]
#[test]
#[ignore = "仅检查指定进程的实时托盘归属，不唤醒软件"]
fn live_owner_probe() {
    let pid = std::env::var("NOFISH_TEST_PID")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let found = live_owners(&HashSet::from([pid]));
    println!("pid={pid} live-tray={}", found.contains(&pid));
    assert!(found.contains(&pid));
}

pub(super) fn items() -> Vec<TrayItem> {
    inventory(false)
}

// 通知跳转还需识别固定在系统任务栏的微信。只查微信注册项，不加载图片。
pub(super) fn wechat_ids() -> Vec<Id> {
    inventory(true).into_iter().map(|item| item.id).collect()
}

fn inventory(wechat_only: bool) -> Vec<TrayItem> {
    unsafe {
        let Some(root) = Key::open(
            HKEY_CURRENT_USER,
            &wide(r"Control Panel\NotifyIconSettings"),
        ) else {
            return vec![];
        };
        let mut order = vec![0u64; 4096];
        let count = root
            .read("UIOrderList", RRF_RT_REG_BINARY, &mut order)
            .unwrap_or(0)
            / 8;
        let ranks: HashMap<_, _> = order
            .into_iter()
            .take(count)
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let owners = owners();
        let mut seen = HashSet::new();
        let mut out = vec![];
        for (child, key) in root.children() {
            if !wechat_only && key.number("IsPromoted") == Some(1) {
                continue;
            }
            let exe = key
                .string("ExecutablePath")
                .rsplit('\\')
                .next()
                .unwrap_or("")
                .to_lowercase();
            if exe.is_empty()
                || (wechat_only && !matches!(exe.as_str(), "wechat.exe" | "weixin.exe"))
            {
                continue;
            }
            let rank = text(&child)
                .parse::<u64>()
                .ok()
                .and_then(|k| ranks.get(&k).copied())
                .unwrap_or(usize::MAX);
            let mut add = |id: Id| {
                if seen.insert(id) && id.live() {
                    out.push((
                        rank,
                        TrayItem {
                            name: label(&exe, &key.string("InitialTooltip"), id),
                            icon: if wechat_only {
                                Vec::new()
                            } else {
                                key.picture(&exe)
                            },
                            id,
                        },
                    ));
                }
            };
            if let Some(g) = guid(&key.string("IconGuid")) {
                add(Id::Guid(g));
            } else if let Some(windows) = owners.get(&exe)
                && let Some(uid) = key.number("UID")
            {
                for &h in windows {
                    add(Id::Window(h as usize, uid));
                }
            }
        }
        out.sort_by_key(|(rank, _)| *rank);
        out.into_iter().map(|(_, item)| item).collect()
    }
}

// 初始提示可能只有进程名，实时托盘则使用本地化名称。两侧先统一名称再做唯一性校验。
fn match_key(name: &str) -> String {
    let key = name.trim().to_lowercase();
    match key.as_str() {
        "awesun" | "awesun remote desktop" | "向日葵远程控制64位" | "向日葵遠端控制" => {
            AWESUN_LABEL.into()
        }
        "safely remove hardware and eject media" | "安全地移除硬體並退出媒體" => {
            EJECT_LABEL.into()
        }
        _ => key,
    }
}

// Never dispatch by slot. Explorer may reorder buttons between painting and clicking.
pub(super) fn target<'a>(
    items: &[TrayItem],
    index: usize,
    buttons: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    let labels: Vec<_> = items.iter().map(|app| match_key(&app.name)).collect();
    let label = labels.get(index)?;
    if label.is_empty() || labels.iter().filter(|s| *s == label).count() != 1 {
        return None;
    }
    let mut matched = buttons.enumerate().filter(|(_, title)| {
        let title = match_key(title);
        if label == AWESUN_LABEL || label == EJECT_LABEL {
            return title == *label;
        }
        title.starts_with(label)
            && !labels
                .iter()
                .any(|alt| alt.len() > label.len() && title.starts_with(alt))
    });
    let (j, _) = matched.next()?;
    matched.next().is_none().then_some(j)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(name: &str) -> TrayItem {
        TrayItem {
            name: name.into(),
            icon: vec![],
            id: Id::Guid(1),
        }
    }
    #[test]
    fn artwork_and_ids() {
        assert_eq!(&BRAND[16..24], &[0, 0, 0, 80, 0, 0, 0, 80]);
        assert_eq!(
            guid("{12345678-1234-1234-1234-123456789ABC}"),
            Some(0x12345678123412341234123456789abc)
        );
        assert_eq!(guid("00000000-0000-0000-0000-000000000000"), None);
        assert_eq!(guid(""), None);
    }
    #[test]
    fn baidu_netdisk_tray_matches_both_clients() {
        for (exe, tip) in [
            ("baidunetdiskunite.exe", ""),
            ("baidunetdisk.exe", "百度网盘"),
        ] {
            let apps = [item(&label(exe, tip, Id::Window(1, 0))), item("微信")];
            let buttons = ["微信", " 百度网盘"];
            assert_eq!(target(&apps, 0, buttons.into_iter()), Some(1));
            let duplicate = ["百度网盘", " 百度网盘"];
            assert_eq!(target(&apps, 0, duplicate.into_iter()), None);
            assert_eq!(target(&apps, 0, ["微信"].into_iter()), None);
        }
    }
    #[test]
    fn awesun_empty_tooltip_matches_localized_menu_without_slot_guessing() {
        let name = label("awesun.exe", "", Id::Window(70, 1));
        assert_eq!(name, AWESUN_LABEL);
        let apps = [item(&name), item("微信")];
        for caption in [
            "向日葵远程控制",
            "AweSun",
            "AweSun Remote Desktop",
            "向日葵远程控制64位",
        ] {
            assert_eq!(target(&apps, 0, ["微信", caption].into_iter()), Some(1));
        }
        assert_eq!(
            target(&[item("awesun")], 0, [AWESUN_LABEL].into_iter()),
            Some(0)
        );
        for buttons in [[AWESUN_LABEL, "AweSun"], ["微信", "向日葵远程控制助手"]] {
            assert_eq!(target(&apps, 0, buttons.into_iter()), None);
        }
        assert_eq!(
            target(
                &[item("AweSun"), item(AWESUN_LABEL)],
                0,
                [AWESUN_LABEL].into_iter()
            ),
            None
        );
    }

    #[test]
    fn eject_media_never_uses_generic_explorer_identity() {
        let name = label("explorer.exe", "", EJECT_MEDIA);
        let apps = [item(&name)];
        assert_eq!(name, EJECT_LABEL);
        assert_eq!(target(&apps, 0, ["其他", EJECT_LABEL].into_iter()), Some(1));
        assert_eq!(
            target(
                &apps,
                0,
                ["Safely Remove Hardware and Eject Media"].into_iter()
            ),
            Some(0)
        );
        let other = label("explorer.exe", "", Id::Window(99, 0));
        assert_eq!(target(&[item(&other)], 0, [EJECT_LABEL].into_iter()), None);
        assert_ne!(label("other.exe", "", EJECT_MEDIA), EJECT_LABEL);
    }

    #[test]
    fn resolve_by_unique_label_only() {
        let apps = [item("File"), item("Filee"), item("微信")];
        let buttons = [" 微信", "Filee more", "File"].into_iter();
        assert_eq!(target(&apps, 0, buttons.clone()), Some(2));
        assert_eq!(target(&apps, 1, buttons.clone()), Some(1));
        assert_eq!(target(&apps, 2, buttons), Some(0));
        assert_eq!(target(&apps, 2, ["微信", "微信"].into_iter()), None);
        assert_eq!(target(&apps, 0, ["Filee"].into_iter()), None);
        assert_eq!(
            target(&[item("abc"), item("abc")], 0, ["ABC"].into_iter()),
            None
        );
    }
    #[test]
    #[ignore = "只读核对 Windows 11 托盘，双开时短暂展开系统托盘"]
    fn compare_live_targets() {
        unsafe {
            let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let com = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            let start = std::time::Instant::now();
            let apps = items();
            let elapsed = start.elapsed();
            let buttons = system::tray_buttons().unwrap();
            let mut matched = HashSet::new();
            for (i, item) in apps.iter().enumerate() {
                let index = if item.name == "微信"
                    && apps.iter().filter(|item| item.name == "微信").count() > 1
                {
                    let actual =
                        tray_recovery::wechat_button(GetForegroundWindow(), item.id, || false)
                            .expect("定位双开微信按钮");
                    buttons.iter().position(|b| actual.same_element(b))
                } else {
                    target(&apps, i, buttons.iter().map(|b| b.name.as_str()))
                };
                let Some(index) = index else {
                    panic!("未找到第 {} 个图标的唯一按钮", i + 1);
                };
                assert!(matched.insert(index), "两个图标匹配到了同一个按钮");
            }
            SetThreadDpiAwarenessContext(previous);
            println!(
                "live={} unique_buttons={} shell={} elapsed={elapsed:?}",
                apps.len(),
                matched.len(),
                buttons.len()
            );
            assert!(!apps.is_empty());
            assert_eq!(matched.len(), apps.len());
            assert_eq!(matched.len(), buttons.len());
            assert!(apps.iter().any(|a| a.name == "Nofish" && a.icon == BRAND));
            drop(buttons);
            if com.is_ok() {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

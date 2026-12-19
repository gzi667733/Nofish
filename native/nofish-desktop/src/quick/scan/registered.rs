//! 仅补充安装列表中有正式名称且图标指向同名主程序的应用。
use super::*;
use crate::registry::Key;
use windows_sys::Win32::System::Registry::*;
fn compact(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
pub(super) fn programs() -> Vec<App> {
    let mut out = vec![];
    for (base, branch) in [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ] {
        unsafe {
            let Some(root) = Key::open(base, &wide(branch)) else {
                continue;
            };
            for (_, k) in root.children() {
                if k.number("SystemComponent") == Some(1) || !k.string("ParentKeyName").is_empty() {
                    continue;
                }
                let title = k.string("DisplayName");
                let icon = k.string("DisplayIcon");
                let raw = icon
                    .rsplit_once(',')
                    .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
                    .map_or(icon.as_str(), |(p, _)| p);
                let path = Path::new(raw.trim().trim_matches('"'));
                if !path.is_absolute() || !eligible(&title, path, "") {
                    continue;
                }
                let stem = compact(&path.file_stem().unwrap_or_default().to_string_lossy());
                if stem.chars().count() < 3 || !compact(&title).contains(&stem) {
                    continue;
                }
                out.push(App {
                    title,
                    target: path.to_string_lossy().into_owned(),
                    cwd: path.parent().unwrap().to_string_lossy().into_owned(),
                    ..Default::default()
                });
            }
        }
    }
    out
}

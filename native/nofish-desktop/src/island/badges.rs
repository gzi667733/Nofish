use super::*;
use crate::sprite::Sprite;
use std::thread::JoinHandle;

type Pair = [Option<Sprite>; 2];

#[derive(Default)]
pub(super) struct Badges {
    icons: Pair,
    job: Option<JoinHandle<Pair>>,
    last: Option<Instant>,
}

impl Badges {
    pub(super) fn poll(&mut self, needed: bool) -> bool {
        if let Some(job) = self.job.as_ref() {
            if !job.is_finished() {
                return false;
            }
            if let Ok(icons) = self.job.take().unwrap().join() {
                let mut changed = false;
                for (dest, icon) in self.icons.iter_mut().zip(icons) {
                    if icon.is_some() {
                        *dest = icon;
                        changed = true;
                    }
                }
                return changed;
            }
        }
        // 只在有通知时补齐缺失项，避免绘制时访问磁盘和 Shell。
        if needed
            && self.icons.iter().any(Option::is_none)
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(300))
        {
            self.last = Some(Instant::now());
            let missing = self.icons.each_ref().map(Option::is_none);
            self.job = std::thread::Builder::new()
                .spawn(move || load(missing))
                .ok();
        }
        false
    }

    pub(super) fn draw(&self, c: &mut Canvas, b: R, wechat: bool) {
        if let Some(icon) = &self.icons[usize::from(wechat)] {
            c.paint_sprite(b, icon);
        } else {
            c.glyph(b, if wechat { '\u{e8bd}' } else { '\u{e943}' }, 15, WHITE);
        }
    }
}

fn load(missing: [bool; 2]) -> Pair {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if com.is_err() {
        return [None, None];
    }
    let mut shortcuts = None;
    let apps = [NotificationApp::Codex, NotificationApp::WeChat];
    let result = std::array::from_fn(|i| {
        if !missing[i] {
            return None;
        }
        let app = apps[i];
        // 优先使用实际的桌面程序，商店应用也可以直接通过应用标识取图。
        let hwnd = app.window();
        if !hwnd.is_null() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            if let Some(path) = sound::process_path(pid)
                && let Some(icon) = Images::file_sprite(&path)
            {
                return Some(icon);
            }
        }
        if app == NotificationApp::Codex
            && let Some(icon) = Images::package_sprite(NotificationApp::CODEX_ID)
        {
            return Some(icon);
        }
        shortcuts
            .get_or_insert_with(installed)
            .iter()
            .filter(|entry| app.matches_entry(&entry.title))
            .find_map(|entry| Images::file_sprite(&entry.target))
    });
    unsafe {
        CoUninitialize();
    }
    result
}

#[cfg(test)]
#[test]
#[ignore = "仅在安装了微信和 Codex 的 Windows 桌面运行"]
fn live_local_badges() {
    for (name, icon) in ["Codex", "微信"].into_iter().zip(load([true, true])) {
        let icon = icon.unwrap_or_else(|| panic!("缺少 {name} 图标"));
        assert!(icon.w >= 16 && icon.h >= 16);
        assert!(icon.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}

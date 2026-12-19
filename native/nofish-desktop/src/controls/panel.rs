use super::*;
const ACCENT: u32 = 0xff236de0;
fn tile(c: &Canvas, b: R, shade: (u32, u32)) {
    c.gradient(b, 20, shade.0, shade.1);
}
fn button(c: &mut Canvas, h: &mut Hits, b: R, g: char, a: Action, ink: u32) {
    c.glyph(b, g, 15, ink);
    h.push((b, a));
}
fn link(c: &mut Canvas, h: &mut Hits, b: R, title: &str, action: Action) {
    c.fill(b, 13, 0x24ffffff);
    c.label(b, title, 12, WHITE, 1, false);
    h.push((b, action));
}
fn slider(c: &Canvas, b: R, level: i32) {
    let track = r(b.x, b.y + b.h / 2 - 3, b.w, 6);
    let pos = level.clamp(0, 100) * b.w / 100;
    c.fill(track, 3, 0x30487392);
    if pos > 0 {
        c.fill(r(track.x, track.y, pos, 6), 3, ACCENT);
    }
    c.fill(r(track.x + pos - 8, track.y - 5, 16, 16), 8, 0xfff7fbff);
    c.fill(r(track.x + pos - 5, track.y - 2, 10, 10), 5, ACCENT);
}
impl Desk {
    pub fn control_view(&mut self, c: &mut Canvas) {
        let h = &mut self.hits;
        let s = &self.controls;
        let t = settings::palette(&self.data);
        let w = c.width;
        let title = match s.tab {
            Home => "控制中心",
            Wifi => "Wi-Fi",
            Bluetooth => "蓝牙",
            Outputs => "声音输出",
            Mixer => "应用音量",
        };
        if s.tab == Home {
            c.label(r(22, 11, 150, 40), title, 18, WHITE, 0, true);
            button(c, h, r(w - 137, 12, 36, 36), '\u{e7e8}', Power, WHITE);
            button(c, h, r(w - 95, 12, 36, 36), '\u{e713}', Go(Settings), WHITE);
        } else {
            button(
                c,
                h,
                r(12, 12, 36, 36),
                '\u{e72b}',
                Control(Open(Home)),
                WHITE,
            );
            c.label(r(54, 11, 190, 40), title, 17, WHITE, 0, true);
            if s.edit.is_none() {
                button(
                    c,
                    h,
                    r(w - 95, 12, 36, 36),
                    '\u{e72c}',
                    Control(Refresh),
                    WHITE,
                );
            }
        }
        button(c, h, r(w - 53, 12, 36, 36), '\u{e711}', Go(Closed), WHITE);
        let notice = if s.changing && s.tab != Home {
            "正在处理…"
        } else if s.tab == Wifi && s.busy && s.edit.is_none() && s.len() != 0 {
            "正在刷新网络列表…"
        } else {
            s.notice
        };
        if s.tab == Home {
            self.control_home(c, t);
        } else if let Some(n) = &s.edit {
            s.wifi_prompt(c, h, n, t, notice);
        } else {
            s.device_list(c, h, self.index, t, notice);
        }
    }
    fn control_home(&mut self, c: &mut Canvas, t: (u32, u32)) {
        let w = c.width;
        let h = &mut self.hits;
        let s = &self.controls;
        let snap = &s.snap;
        let notice = s.notice;
        for (i, (name, g, tab)) in [("Wi-Fi", '\u{e701}', Wifi), ("蓝牙", '\u{e702}', Bluetooth)]
            .into_iter()
            .enumerate()
        {
            let bw = (w - 42) / 2;
            let x = 16 + i as i32 * (bw + 10);
            tile(c, r(x, 60, bw, 68), t);
            let on = snap.radios[i];
            let state = match on {
                _ if s.changing => "切换中",
                Some(true) if i == 0 && self.net == 2 => "已连接",
                Some(true) => "已开启",
                Some(false) => "已关闭",
                None if s.busy => "读取中",
                None => "不可用",
            };
            let b = r(x + 10, 75, 38, 38);
            c.fill(b, 19, if on == Some(true) { ACCENT } else { 0x28435974 });
            c.glyph(b, g, 18, if on == Some(true) { WHITE } else { DIM });
            h.push((r(x + 4, 68, 50, 52), Control(Toggle(i))));
            c.label(r(x + 57, 71, bw - 80, 24), name, 14, INK, 0, true);
            c.label(r(x + 57, 94, bw - 80, 20), state, 11, DIM, 0, false);
            c.glyph(r(x + bw - 30, 78, 26, 32), '\u{e76c}', 11, DIM);
            h.push((r(x + 54, 64, bw - 57, 60), Control(Open(tab))));
        }
        tile(c, r(16, 139, w - 32, 130), t);
        let label = if !snap.device.is_empty() {
            &snap.device
        } else if s.busy {
            "声音输出"
        } else {
            "没有可用的输出设备"
        };
        c.label(r(33, 144, w - 92, 33), label, 13, INK, 0, true);
        c.glyph(r(w - 55, 144, 28, 33), '\u{e76c}', 11, DIM);
        h.push((r(21, 142, w - 42, 36), Control(Open(Outputs))));
        button(
            c,
            h,
            r(25, 182, 37, 37),
            if self.mute { '\u{e74f}' } else { '\u{e767}' },
            Mute,
            INK,
        );
        let track = r(77, 181, w - 164, 38);
        slider(c, track, self.volume);
        h.push((slider_hit(track), Volume));
        c.label(
            r(w - 76, 181, 51, 38),
            &crate::view::percent(self.volume),
            13,
            INK,
            1,
            true,
        );
        c.fill(r(33, 225, w - 66, 1), 0, 0x18234164);
        c.label(r(33, 228, 165, 36), "应用音量", 13, INK, 0, false);
        c.glyph(r(w - 55, 228, 28, 36), '\u{e76c}', 11, DIM);
        h.push((r(21, 228, w - 42, 36), Control(Open(Mixer))));
        let on = self.game.is_some();
        let key = game::shortcut(&self.data);
        let tip = if on {
            "正在切换到系统任务栏…".into()
        } else if key == 0 {
            "恢复系统任务栏 · 点击托盘唤醒".into()
        } else {
            format!("系统任务栏 · {} 恢复", game::caption(key))
        };
        let card = r(16, 280, w - 32, 72);
        tile(c, card, t);
        let icon = r(29, 297, 38, 38);
        c.fill(icon, 19, if on { ACCENT } else { 0x28435974 });
        c.glyph(icon, '\u{e7fc}', 20, if on { WHITE } else { DIM });
        c.label(r(79, 292, w - 170, 24), "游戏模式", 14, INK, 0, true);
        c.label(r(79, 316, w - 163, 22), &tip, 11, DIM, 0, false);
        c.fill(
            r(w - 74, 305, 42, 22),
            11,
            if on { ACCENT } else { 0x66405976 },
        );
        c.fill(
            r(w - 71 + if on { 20 } else { 0 }, 308, 16, 16),
            8,
            0xffffffff,
        );
        h.push((card, GameMode));
        if !notice.is_empty() {
            c.label(r(16, 354, w - 32, 24), notice, 12, WHITE, 1, false);
        }
    }
}
impl Controls {
    fn wifi_prompt(&self, c: &mut Canvas, h: &mut Hits, n: &WifiRow, t: (u32, u32), notice: &str) {
        let w = c.width;
        tile(c, r(16, 64, w - 32, 213), t);
        c.glyph(r(28, 79, 38, 38), '\u{e701}', 19, ACCENT);
        c.label(r(72, 78, w - 106, 39), &n.name, 16, INK, 0, true);
        c.label(
            r(34, 119, w - 68, 25),
            if n.saved {
                "已保存，直接连接或输入新密码"
            } else {
                "输入网络密码"
            },
            12,
            DIM,
            0,
            false,
        );
        let field = r(33, 151, w - 66, 40);
        c.fill(field, 12, 0x99ffffff);
        c.fill(r(42, 190, w - 84, 2), 1, ACCENT);
        c.input(
            r(45, 151, w - 90, 40),
            &"•".repeat(self.password.chars().count()),
            "",
            INK,
        );
        h.push((field, Search));
        for (i, (name, op)) in [("取消", Cancel), ("连接", Connect)]
            .into_iter()
            .enumerate()
        {
            let b = r(33 + i as i32 * ((w - 56) / 2), 212, (w - 76) / 2, 42);
            c.fill(b, 14, if i == 0 { 0x20405668 } else { ACCENT });
            c.label(b, name, 14, if i == 0 { INK } else { WHITE }, 1, true);
            h.push((b, Control(op)));
        }
        c.label(r(17, 290, w - 34, 31), notice, 12, WHITE, 1, false);
    }
    fn device_list(&self, c: &mut Canvas, h: &mut Hits, index: usize, t: (u32, u32), notice: &str) {
        let w = c.width;
        let snap = &self.snap;
        let size = self.page_size();
        let start = index * size;
        let len = self.len();
        for i in start..(start + size).min(len) {
            let top = 62 + (i - start) as i32 * if self.tab == Mixer { 72 } else { 58 };
            if self.tab == Mixer {
                let session = &snap.sessions[i];
                tile(c, r(16, top, w - 32, 65), t);
                c.label(r(33, top + 3, w - 115, 26), &session.name, 13, INK, 0, true);
                c.label(
                    r(w - 85, top + 3, 52, 26),
                    &format!("{}%", session.volume),
                    12,
                    DIM,
                    2,
                    false,
                );
                button(
                    c,
                    h,
                    r(24, top + 25, 35, 35),
                    if session.mute { '\u{e74f}' } else { '\u{e767}' },
                    Control(AppMute(i)),
                    INK,
                );
                let track = r(70, top + 27, w - 110, 32);
                slider(c, track, session.volume);
                h.push((slider_hit(track), Control(AppLevel(i))));
                continue;
            }
            let b = r(16, top, w - 32, 51);
            tile(c, b, t);
            let (title, subtitle, op, g, selected) = if self.tab == Wifi {
                let n = &snap.networks[i];
                (
                    &n.name,
                    format!(
                        "信号 {} / 5  ·  {}",
                        n.bars,
                        if n.connected {
                            "已连接"
                        } else if n.saved {
                            "已保存"
                        } else if n.secure {
                            "安全"
                        } else {
                            "开放"
                        }
                    ),
                    if n.connected { "断开" } else { "连接" },
                    '\u{e701}',
                    n.connected,
                )
            } else {
                let d = &snap.devices[i];
                if self.tab == Bluetooth {
                    (
                        &d.name,
                        if d.connected {
                            "已连接"
                        } else {
                            "已配对"
                        }
                        .to_string(),
                        if d.id.is_empty() {
                            "管理"
                        } else if d.connected {
                            "断开"
                        } else {
                            "连接"
                        },
                        '\u{e702}',
                        d.connected,
                    )
                } else {
                    (
                        &d.name,
                        if d.selected { "当前输出" } else { "可用" }.to_string(),
                        if d.selected { "已选择" } else { "切换" },
                        '\u{e767}',
                        d.selected,
                    )
                }
            };
            c.glyph(
                r(25, top + 6, 31, 39),
                g,
                16,
                if selected { ACCENT } else { DIM },
            );
            c.label(r(62, top + 4, w - 156, 24), title, 13, INK, 0, true);
            c.label(r(62, top + 26, w - 156, 19), &subtitle, 11, DIM, 0, false);
            c.label(r(w - 90, top + 4, 62, 43), op, 12, ACCENT, 1, true);
            h.push((b, Control(Pick(i))));
        }
        if len == 0 {
            let label = if self.busy {
                "正在查找…"
            } else {
                match self.tab {
                    Wifi => "没有发现网络",
                    Bluetooth => "暂无已配对设备",
                    Mixer => "暂无音频会话",
                    _ => "没有可用设备",
                }
            };
            c.label(r(17, 148, w - 34, 54), label, 15, WHITE, 1, true);
        }
        if !notice.is_empty() {
            c.label(r(16, 344, w - 32, 28), notice, 12, WHITE, 1, false);
        }
        let (title, act) = match self.tab {
            Wifi if notice.contains("位置") => ("位置权限", Control(Location)),
            Wifi => ("网络设置", Network),
            Bluetooth => ("添加设备", Control(Pair)),
            _ => ("声音设置", Control(SoundSettings)),
        };
        link(c, h, r(16, 375, 88, 32), title, act);
        if self.tab == Bluetooth {
            link(c, h, r(111, 375, 82, 32), "蓝牙设置", Blue);
        }
        if len > size {
            button(c, h, r(w - 147, 374, 36, 34), '\u{e76b}', Prev, WHITE);
            c.label(
                r(w - 111, 374, 58, 34),
                &format!("{} / {}", index + 1, len.div_ceil(size)),
                12,
                WHITE,
                1,
                false,
            );
            button(c, h, r(w - 53, 374, 36, 34), '\u{e76c}', Next, WHITE);
        }
    }
}

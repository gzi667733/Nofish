use super::*;
impl Ui<'_> {
    fn label(&mut self, x: i32, y: i32, w: i32, s: &str) {
        self.c.label(r(x, y, w, 34), s, 14, WHITE, 0, false);
    }
    fn note(&mut self, y: i32, s: &str) {
        self.c.label(r(244, y, 692, 28), s, 12, LOW, 0, false);
    }
    fn btn(&mut self, b: R, title: &str, a: Action, selected: bool) {
        self.c
            .fill(b, 9, if selected { 0xff203851 } else { SURFACE });
        self.c.label(
            b,
            title,
            13,
            if selected { 0xffa6d2ff } else { WHITE },
            1,
            selected,
        );
        self.h.push((b, a));
    }
    fn rule(&self, y: i32) {
        self.c.fill(r(244, y, 692, 1), 0, 0xff222225);
    }
    fn setting_switch(
        &mut self,
        area: std::ops::Range<i32>,
        y: i32,
        title: &str,
        group: &'static str,
        key: &'static str,
    ) {
        self.toggle_in(
            area,
            y,
            title,
            enabled(&self.data.settings, group, key),
            Pref(Toggle(group, key)),
        );
    }
    fn toggle(&mut self, y: i32, title: &str, on: bool, a: Action) {
        self.toggle_in(244..936, y, title, on, a);
    }
    fn toggle_in(&mut self, area: std::ops::Range<i32>, y: i32, title: &str, on: bool, a: Action) {
        let x = area.end - 42;
        self.label(area.start, y, x - area.start - 8, title);
        self.c.fill(
            r(x, y + 6, 42, 22),
            11,
            if on { ACCENT } else { 0xff47474c },
        );
        self.c.fill(
            r(x + if on { 23 } else { 3 }, y + 9, 16, 16),
            8,
            if on { 0xff091625 } else { WHITE },
        );
        self.h
            .push((r(area.start - 4, y - 2, area.end - area.start + 8, 38), a));
    }
    fn choices(
        &mut self,
        y: i32,
        x: i32,
        labels: &[&str],
        current: usize,
        op: impl Fn(usize) -> Op,
    ) {
        let w = (936 - x + 10) / labels.len() as i32;
        for (i, title) in labels.iter().enumerate() {
            self.btn(
                r(x + i as i32 * w, y, w - 10, 34),
                title,
                Pref(op(i)),
                i == current,
            );
        }
    }
    fn slide(&mut self, y: i32, x: i32, title: &str, k: Range) {
        let (lo, hi, unit) = k.spec();
        let val = self.opts.value(&self.data.settings, k);
        self.label(x, y, 128, title);
        let left = x + 168;
        let width = 754 - left;
        let fill = (val - lo) * width / (hi - lo);
        self.c.fill(r(left, y + 15, width, 4), 2, 0xff38383d);
        self.c.fill(r(left, y + 15, fill, 4), 2, ACCENT);
        self.c.fill(r(left + fill - 7, y + 10, 14, 14), 7, WHITE);
        self.h
            .push((r(left - 8, y, width + 16, 34), Pref(Slide(k))));
        self.btn(r(780, y + 1, 32, 32), "−", Pref(Step(k, -1)), false);
        self.c.label(
            r(812, y, 92, 34),
            &format!("{val}{unit}"),
            13,
            WHITE,
            1,
            false,
        );
        self.btn(r(904, y + 1, 32, 32), "+", Pref(Step(k, 1)), false);
    }
    fn appearance(&mut self) {
        for (i, title) in [
            "Console 和信息栏",
            "启动台和文件夹",
            "控制中心、日历和托盘",
            "灵动岛 · 收起",
            "灵动岛 · 展开",
        ]
        .iter()
        .enumerate()
        {
            let y = 72 + i as i32 * 102;
            self.c.label(r(244, y, 205, 34), title, 14, WHITE, 0, true);
            let current = match wallpaper::glass(self.data, i).0 {
                2 => 1,
                3 => 2,
                4 => 3,
                _ => 0,
            };
            self.choices(
                y,
                482,
                if i == island::LAYER {
                    &["液态玻璃", "磨砂玻璃", "普通透明", "纯黑"]
                } else {
                    &["液态玻璃", "磨砂玻璃", "普通透明"]
                },
                current,
                |j| Material(i, j),
            );
            if current == 3 {
                self.note(y + 43, "纯黑背景固定不透明");
            } else {
                self.slide(y + 43, 244, "背景透明度", Opacity(i));
            }
            self.rule(y + 88);
        }
        self.setting_switch(244..590, 586, "窗口动画", "appearance", "windowAnimation");
        use window_motion::Style;
        let selected = Style::selected(self.data);
        for (x, label, style) in [
            (620, "空间弹出", Style::Pop),
            (728, "水晶滑动", Style::Glide),
        ] {
            self.btn(
                r(x, 587, 98, 32),
                label,
                Pref(WindowStyle(style)),
                selected == style,
            );
        }
        self.btn(r(836, 587, 100, 32), "预览", Pref(PreviewWindow), false);
    }
    fn island(&mut self) {
        self.setting_switch(244..936, 72, "显示灵动岛", "island", "enabled");
        self.setting_switch(244..936, 118, "眼睛跟随鼠标", "island", "followEyes");
        self.label(244, 164, 110, "眼睛颜色");
        let selected = island::eye_rgb(self.data);
        let colors = [
            0xa827f0, 0xff0a95, 0xff735c, 0xffca4f, 0x3ae489, 0x39c6fa, 0x6289ff, 0xffffff,
        ];
        for (j, rgb) in colors.into_iter().enumerate() {
            let x = 406 + j as i32 * 46;
            if selected == rgb {
                self.c.fill(r(x, 166, 30, 30), 15, WHITE);
                self.c.fill(r(x + 2, 168, 26, 26), 13, 0xff080808);
            }
            self.c.fill(r(x + 4, 170, 22, 22), 11, 0xff000000 | rgb);
            self.h.push((r(x - 2, 164, 34, 34), Pref(EyeColor(rgb))));
        }
        self.btn(
            r(806, 164, 130, 34),
            "自定义颜色",
            Pref(PickEye),
            !colors.contains(&selected),
        );
        if !colors.contains(&selected) {
            self.c.fill(r(780, 175, 11, 11), 6, 0xff000000 | selected);
        }
        self.slide(210, 244, "眼睛亮度", EyeBrightness);
        self.rule(250);
        for (j, (name, k)) in [
            ("无消息宽度", CompactWidth),
            ("有消息宽度", IslandWidth),
            ("高度", IslandHeight),
            ("圆角比例", IslandRound),
            ("水平偏移", IslandX),
            ("距顶部", IslandY),
        ]
        .into_iter()
        .enumerate()
        {
            self.slide(258 + j as i32 * 43, 244, name, k);
        }
        self.rule(514);
        self.btn(r(244, 532, 174, 34), "材质与透明度", Pref(Tab(0)), true);
        let auto = enabled(&self.data.settings, "island", "hideFullscreen")
            || enabled(&self.data.settings, "island", "hideIdle");
        self.btn(
            r(432, 532, 211, 34),
            if auto {
                "自动隐藏设置  ·  开"
            } else {
                "自动隐藏设置  ·  关"
            },
            Pref(HideSettings),
            auto,
        );
        self.btn(
            r(776, 532, 160, 34),
            "恢复默认布局",
            Pref(ResetIsland),
            false,
        );
        self.label(244, 584, 84, "天气城市");
        let saved = text(&self.data.settings["island"]["weatherCity"]);
        let field = r(358, 584, 360, 34);
        if let Some(name) = &self.opts.editing {
            self.c.fill(field, 9, 0xff203851);
            self.c.input(r(368, 584, 340, 34), name, "", 0xffa6d2ff);
            self.h.push((field, Search));
        } else {
            self.btn(
                field,
                if saved.is_empty() {
                    "点击输入城市名"
                } else {
                    saved
                },
                Pref(EditCity),
                false,
            );
        }
        if self.opts.editing.is_some() {
            self.btn(r(730, 584, 98, 34), "保存", Pref(SaveCity), true);
            self.btn(r(840, 584, 96, 34), "取消", Pref(CancelName), false);
        } else if !saved.is_empty() {
            self.btn(r(730, 584, 98, 34), "更换", Pref(EditCity), false);
            self.btn(r(840, 584, 96, 34), "清除", Pref(ClearCity), false);
        }
    }
    fn island_visibility(&mut self) {
        self.btn(r(780, 24, 108, 33), "返回灵动岛", Pref(HideSettings), false);
        self.c
            .label(r(244, 80, 380, 28), "隐藏条件", 14, ACCENT, 0, true);
        self.setting_switch(
            244..936,
            116,
            "所在屏幕全屏时隐藏",
            "island",
            "hideFullscreen",
        );
        self.setting_switch(
            244..936,
            162,
            "将普通窗口最大化也视为全屏",
            "island",
            "hideMaximized",
        );
        self.note(
            208,
            "全屏隐藏优先，即使 Codex 正在工作或有未读通知，也只显示细线。",
        );
        self.setting_switch(
            244..936,
            254,
            "一段时间没有新消息时隐藏",
            "island",
            "hideIdle",
        );
        self.slide(300, 244, "等待时间", IdleSeconds);
        self.rule(348);
        self.c
            .label(r(244, 366, 440, 28), "暂停超时隐藏", 14, ACCENT, 0, true);
        self.setting_switch(244..936, 402, "Codex 正在工作", "island", "keepWorking");
        self.setting_switch(244..936, 448, "灵动岛有未读通知", "island", "keepUnread");
        self.note(492, "打开通知列表后标为已读。收起列表后恢复无消息宽度。");
        self.rule(534);
        self.c.fill(r(244, 560, 188, 34), 12, 0xff29292e);
        self.c
            .island_indicator(r(254, 575, 168, 3), island::eye_rgb(self.data));
        self.label(456, 556, 480, "点击顶部细线恢复显示，并重新计时。");
        self.c.label(
            r(456, 592, 480, 26),
            "细线长度与无消息宽度一致。",
            12,
            LOW,
            0,
            false,
        );
    }
    fn console(&mut self) {
        let d = self.data.dock();
        self.label(244, 76, 126, "屏幕位置");
        self.choices(
            76,
            404,
            &["左下", "底部居中", "右下", "顶部居中"],
            index(&POS, text(&d["placement"])),
            Position,
        );
        for (i, (k, t)) in [
            (Size, "整体大小"),
            (Gap, "图标间距"),
            (Corner, "圆角"),
            (X, "水平偏移"),
            (Y, "垂直偏移"),
        ]
        .into_iter()
        .enumerate()
        {
            self.slide(122 + i as i32 * 42, 244, t, k);
        }
        self.rule(332);
        self.setting_switch(244..554, 346, "显示启动台图标", "dock", "showLauncherEntry");
        self.setting_switch(626..936, 346, "自动隐藏 Console", "dock", "autoHide");
        self.setting_switch(
            244..936,
            392,
            "未启用左侧卡片时，最大化切换为任务栏，全屏隐藏",
            "dock",
            "taskbarMode",
        );
        self.setting_switch(244..936, 438, "常驻左侧窗口卡片", "dock", "leftAppBar");
        self.setting_switch(
            244..936,
            484,
            "左侧卡片模式下，最大化或全屏时底部贴边显示任务栏",
            "dock",
            "taskbarWithCards",
        );
        self.setting_switch(
            244..936,
            530,
            "停用 Windows 任务栏",
            "dock",
            "disableTaskbar",
        );
        self.note(
            564,
            "建议在 Windows 设置中开启「自动隐藏任务栏」。此开关对所有屏幕生效，关闭开关或退出 Nofish 后恢复。",
        );
        self.btn(r(244, 596, 222, 36), "＋  添加软件到 Console", Add, true);
        let key = if self.opts.recording_key {
            "请按组合键…".into()
        } else {
            format!("游戏恢复键  {}", game::caption(game::shortcut(self.data)))
        };
        self.btn(
            r(478, 596, 288, 36),
            &key,
            Pref(WakeKey),
            self.opts.recording_key,
        );
        self.btn(r(778, 596, 158, 36), "偏移归零", Pref(ResetPosition), false);
    }
    fn launcher(&mut self) {
        self.setting_switch(
            244..936,
            92,
            "用 Win 键打开 Nofish 启动台",
            "launcher",
            "useLauncherForWindowsKey",
        );
        self.setting_switch(
            244..936,
            152,
            "使用实心启动台图标",
            "appearance",
            "launchpadIconFilled",
        );
        self.rule(212);
        self.slide(238, 244, "窗口比例", Ratio);
        self.note(280, "启动台和文件夹共用此窗口比例。");
        self.slide(338, 244, "图标大小", LauncherIcon);
        self.slide(398, 244, "每页列数", Cols);
        self.slide(458, 244, "每页行数", Rows);
        self.note(504, "空间不足时，启动台会自动减少行数和列数。");
    }
    fn folders(&mut self) {
        let fs = self.data.folders();
        let n = self.opts.folder.min(fs.len().saturating_sub(1));
        let start = n / 5 * 5;
        for (i, f) in fs.iter().enumerate().skip(start).take(5) {
            self.btn(
                r(244 + ((i - start) as i32) * 122, 94, 112, 36),
                text(&f["name"]),
                Pref(SelectFolder(i)),
                n == i,
            );
        }
        if fs.len() > 5 {
            self.btn(
                r(856, 94, 36, 36),
                "‹",
                Pref(SelectFolder(start.saturating_sub(5))),
                false,
            );
            self.btn(
                r(900, 94, 36, 36),
                "›",
                Pref(SelectFolder(if start + 5 < fs.len() {
                    start + 5
                } else {
                    n
                })),
                false,
            );
        }
        if let Some(f) = fs.get(n) {
            self.rule(158);
            if let Some(s) = &self.opts.editing {
                self.c.fill(r(244, 186, 436, 36), 9, 0xff223141);
                self.c.input(r(256, 187, 412, 34), s, "", WHITE);
                self.h.push((r(244, 186, 436, 36), Search));
                self.btn(r(692, 186, 116, 36), "取消", Pref(CancelName), false);
                self.btn(r(820, 186, 116, 36), "保存", Pref(SaveName), true);
            } else {
                self.c
                    .label(r(244, 186, 270, 36), text(&f["name"]), 16, WHITE, 0, true);
                self.btn(r(526, 186, 110, 36), "重命名", Pref(EditName), false);
                self.btn(r(648, 186, 88, 36), "左移", Pref(Move(-1)), false);
                self.btn(r(748, 186, 88, 36), "右移", Pref(Move(1)), false);
                self.btn(r(848, 186, 88, 36), "移除", Pref(Remove), false);
            }
            self.label(244, 262, 115, "图标样式");
            self.choices(
                262,
                404,
                &["原色", "线条", "实色", "强调色"],
                index(&VARIANTS, text(&f["iconVariant"])),
                Variant,
            );
            if f["style"] != "Files" {
                self.slide(326, 244, "图标大小", FolderIcon(n));
            }
            self.btn(r(244, 394, 174, 36), "打开文件夹", Go(Folder(n)), true);
            self.c.label(
                r(438, 394, 498, 36),
                if f["style"] == "Files" {
                    "拖动列表可排序，进入目录后可拖入或删除实际文件。"
                } else {
                    "打开后可拖入应用并调整顺序。"
                },
                12,
                LOW,
                0,
                false,
            );
        } else {
            self.note(206, "还没有文件夹。选择下方分类即可添加。");
        }
        self.rule(476);
        self.label(244, 502, 345, "添加文件夹");
        for (i, title) in STYLE_NAMES.iter().enumerate() {
            self.btn(
                r(244 + i as i32 * 176, 562, 164, 36),
                &format!("＋  {title}"),
                Pref(New(i)),
                false,
            );
        }
    }
    fn status(&mut self) {
        let d = self.data.dock();
        let a = &self.data.settings["appearance"];
        self.setting_switch(244..936, 92, "显示信息栏", "dock", "showStatusBar");
        self.toggle(
            154,
            "显示 CPU 和内存",
            list(&d["statusBarSecondaryItems"])
                .iter()
                .any(|item| item == "performance"),
            Pref(Performance),
        );
        self.setting_switch(
            244..936,
            216,
            "点击 CPU 和内存打开任务管理器",
            "dock",
            "openTaskManagerOnClick",
        );
        self.rule(278);
        self.c
            .label(r(244, 306, 500, 36), "控制中心卡片渐变", 15, WHITE, 0, true);
        let selected = index(&COLORS, text(&a["controlCenterCardGradient"]));
        for (i, (name, (a, z))) in ["冰蓝", "薄荷", "浅紫"].iter().zip(PALETTES).enumerate() {
            let b = r(244 + i as i32 * 236, 368, 220, 96);
            self.c.gradient(b, 13, a, z);
            self.c.label(b, name, 14, INK, 1, true);
            if i == selected {
                self.c
                    .glyph(r(b.x + b.w - 37, b.y + 7, 30, 30), '\u{e73e}', 15, INK);
            }
            self.h.push((b, Pref(Gradient(i))));
        }
        self.note(492, "所有控制中心卡片共用所选渐变。");
    }
    fn about(&mut self, u: &update::Updater) {
        use update::Action::*;
        let button = |a| Pref(Update(a));
        self.c.draw_png(r(244, 84, 64, 64), tray_source::BRAND, 64);
        self.c
            .label(r(328, 84, 360, 37), "Nofish", 24, WHITE, 0, true);
        self.c.label(
            r(328, 122, 440, 26),
            concat!(
                "正式版  ",
                env!("CARGO_PKG_VERSION"),
                "     ·     开发者  ",
                env!("CARGO_PKG_AUTHORS")
            ),
            14,
            LOW,
            0,
            false,
        );
        if !u.downloading && !u.checking() {
            self.btn(r(792, 98, 144, 36), "检查更新", button(Check), false);
        }
        self.rule(174);
        self.c
            .label(r(244, 188, 400, 34), "软件更新", 16, WHITE, 0, true);
        if cfg!(feature = "single-exe") {
            self.toggle_in(760..936, 188, "每天自动检查", u.auto(), button(Auto));
        }
        self.c.label(
            r(244, 231, 692, 31),
            &u.status(),
            14,
            if u.version().is_some() { ACCENT } else { LOW },
            0,
            false,
        );
        if u.downloading {
            self.btn(r(244, 277, 128, 36), "取消下载", button(Cancel), false);
        } else if u.version().is_some() {
            if cfg!(feature = "single-exe") {
                self.btn(
                    r(244, 277, 150, 36),
                    "立即更新并重启",
                    button(Install),
                    true,
                );
            } else {
                self.c
                    .label(r(244, 277, 155, 36), "开发版请手动构建", 13, LOW, 0, false);
            }
            self.btn(r(406, 277, 120, 36), "稍后提醒", button(Later), false);
            self.btn(r(538, 277, 134, 36), "忽略此版本", button(Ignore), false);
            self.btn(r(802, 277, 134, 36), "查看更新日志", button(Notes), false);
        } else {
            self.note(
                274,
                "通过 GitHub 检查更新。更新时保留设置、快捷方式、分类和排列顺序。",
            );
        }
        self.rule(337);
        self.c
            .label(r(244, 355, 400, 32), "隐私与数据", 16, WHITE, 0, true);
        self.btn(r(792, 353, 144, 36), "查看隐私说明", Pref(Privacy), true);
        self.note(
            397,
            "微信通知、Codex 会话摘要和文件名索引在本机处理。通知预览可能出现在录屏中。",
        );
        self.note(
            427,
            "填写天气城市后，Nofish 会把城市中心坐标发给挪威气象局，不获取设备定位。",
        );
        self.rule(480);
        self.c
            .label(r(244, 502, 580, 32), "天气数据来源", 16, WHITE, 0, true);
        self.note(
            545,
            "预报来自 MET Norway，城市表来自 GeoNames。Nofish 按当地日期汇总预报并估算日出日落。",
        );
        self.note(
            575,
            "两项数据均采用 CC BY 4.0 许可。来源及许可链接见隐私说明。",
        );
    }
    fn privacy(&mut self) {
        self.btn(r(780, 24, 108, 33), "返回关于", Pref(Privacy), false);
        for (i,(title,a,b)) in [
            ("微信通知与 Codex 会话","读取微信窗口提醒、可访问的会话标签和已授权的通知。读取本机 Codex 会话记录以显示未读回复。","通知摘要在内存中处理，已读标记保存在本地。关闭灵动岛可暂停读取，分享屏幕前请留意消息预览。"),
            ("应用图标与文件搜索","通知图标取自本机应用。全盘搜索按需索引本地 NTFS 磁盘的文件名、目录关系等，不索引文件正文。","关闭搜索会保留索引。关闭后右键全盘搜索开关，可卸载索引服务并清除索引。映射文件夹操作会修改原文件。"),
            ("天气与网络","城市名在本机匹配。填写城市后，通过 HTTPS 发送城市中心坐标。服务方可见网络出口 IP 和应用版本。","清除城市可停止天气查询。更新检查会连接 GitHub，服务方可见 IP 和版本，可在「关于」关闭自动检查。"),
            ("本地存储与诊断","设置、路径、已读标记与有限的诊断日志留在本机。日志记录事件、时间和数值，不写入消息正文。","单文件版默认数据目录为 %LOCALAPPDATA%\\Nofish\\Data。完整说明见同级 Licenses\\Privacy.txt。"),
            ("气象数据与许可","MET Norway（api.met.no）提供预报，GeoNames（www.geonames.org）提供地名。时间按城市时区显示。","已筛选地名、取整坐标并汇总预报。两项数据均使用 CC BY 4.0，详见 https://creativecommons.org/licenses/by/4.0/"),
        ].into_iter().enumerate() {
            let y=76+i as i32*116;
            self.c.label(r(244,y,692,28),title,15,ACCENT,0,true);
            self.note(y+31,a);
            self.note(y+59,b);
            if i!=4 {self.rule(y+102);}
        }
    }
}
impl Desk {
    pub fn preferences(&mut self, c: &mut Canvas) {
        let tab = self.options.tab;
        let h = &mut self.hits;
        c.label(r(28, 20, 168, 41), "Nofish 设置", 19, WHITE, 0, true);
        c.fill(r(210, 22, 1, 632), 0, 0xff252527);
        let hide_settings = tab == island::TAB && self.options.hide_settings;
        c.label(
            r(244, 20, 500, 41),
            if tab == ABOUT && self.options.privacy {
                "隐私说明"
            } else if hide_settings {
                "灵动岛 · 自动隐藏"
            } else {
                TABS[tab].0
            },
            21,
            WHITE,
            0,
            true,
        );
        c.glyph(r(906, 22, 36, 36), '\u{e711}', 14, WHITE);
        h.push((r(906, 22, 36, 36), Go(Closed)));
        for (i, &(name, icon)) in TABS.iter().enumerate() {
            // 可选页面单独放在侧栏底部，不移动已有设置项。
            let y = if i > ABOUT { 558 } else { 78 + i as i32 * 50 };
            let b = r(16, y, 178, 41);
            if tab == i {
                c.fill(b, 11, 0xff172a3e);
                c.fill(r(16, y + 12, 3, 17), 1, ACCENT);
            }
            let color = if tab == i { ACCENT } else { WHITE };
            if i == island::TAB {
                c.fill(r(33, y + 15, 21, 11), 6, color);
                c.fill(
                    r(35, y + 17, 17, 7),
                    4,
                    if tab == i { 0xff172a3e } else { 0xff000000 },
                );
                c.fill(r(38, y + 19, 3, 3), 2, color);
            } else {
                c.glyph(r(28, y, 31, 41), icon, 16, color);
            }
            c.label(r(70, y, 118, 41), name, 14, color, 0, tab == i);
            if i == ABOUT && self.updates.version().is_some() {
                c.fill(r(167, y + 17, 7, 7), 4, ACCENT);
            }
            h.push((b, Pref(Tab(i))));
        }
        c.fill(r(28, 442, 154, 1), 0, 0xff28282a);
        c.glyph(r(28, 462, 31, 31), '\u{e8d2}', 16, WHITE);
        c.label(r(70, 462, 96, 31), "界面字体", 14, WHITE, 0, false);
        c.label(
            r(30, 496, 160, 26),
            typography::display_name(typography::selected(&self.data)),
            12,
            LOW,
            0,
            false,
        );
        c.glyph(r(164, 464, 25, 28), '\u{e76c}', 11, LOW);
        h.push((r(16, 456, 178, 72), Go(FontList)));
        #[cfg(feature = "single-exe")]
        c.label(
            r(30, 526, 172, 27),
            "内置 OPPO Sans 4.0 字体",
            12,
            LOW,
            0,
            false,
        );
        c.glyph(r(28, 605, 31, 41), '\u{e7e8}', 16, LOW);
        c.label(r(70, 605, 120, 41), "退出 Nofish", 13, LOW, 0, false);
        h.push((r(16, 605, 178, 41), Quit));
        let mut ui = Ui {
            c,
            h,
            data: &self.data,
            opts: &self.options,
        };
        match tab {
            0 => ui.appearance(),
            1 => ui.console(),
            2 => ui.launcher(),
            3 => ui.folders(),
            island::TAB if hide_settings => ui.island_visibility(),
            island::TAB => ui.island(),
            4 => ui.status(),
            ABOUT if self.options.privacy => return ui.privacy(),
            ABOUT => return ui.about(&self.updates),
            SPONSOR => return canvas::sponsor::draw(ui.c, LOW),
            _ => unreachable!(),
        }
        c.label(
            r(244, 638, 692, 26),
            if tab == 0
                && self.options.note.is_empty()
                && self.data.wallpaper.borrow().unavailable()
            {
                "无法读取系统壁纸，暂用透明底色。"
            } else if self.options.note.is_empty() {
                "更改后自动保存"
            } else {
                &self.options.note
            },
            12,
            LOW,
            0,
            false,
        );
    }
}

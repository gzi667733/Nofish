use super::*;

const STATUS_FONT: i32 = 13;
const STATUS_LINE: i32 = 18;
const PERF_WIDTH: i32 = 146;
const STATUS_INSET: i32 = 8;
const TRAY_WIDTH: i32 = 36;
const CLOCK_WIDTH: i32 = 96;

pub(super) fn percent(n: i32) -> String {
    if n < 0 { "—".into() } else { format!("{n}%") }
}
fn btn(c: &mut Canvas, h: &mut Hits, b: R, name: &str, action: Action) {
    c.fill(b, 12, 0x24ffffff);
    c.label(b, name, 13, WHITE, 1, false);
    h.push((b, action));
}
pub(super) fn clock() -> SYSTEMTIME {
    unsafe {
        let mut now = SYSTEMTIME::default();
        GetLocalTime(&mut now);
        now
    }
}
fn day(t: &SYSTEMTIME) -> String {
    format!(
        "周{}",
        ["日", "一", "二", "三", "四", "五", "六"][t.wDayOfWeek as usize]
    )
}
impl Desk {
    pub fn render_bar(&mut self) -> Canvas {
        if self.console.folded.is_some() {
            return self.console_line();
        }
        let d = self.data.dock();
        let s = number(&d["sizeScale"], 0.7).clamp(0.4, 2.);
        let size = (number(&d["iconSize"], 48.) * s).clamp(20., 100.).round() as i32;
        let step = size + (number(&d["iconSpacing"], 20.) * s).clamp(3., 36.) as i32;
        let strip = if self.console.taskbar {
            self.console.strip
        } else {
            None
        };
        let (size, step, h) = if strip.is_some() {
            (28, running::STEP, 44)
        } else {
            (size, step, size + 24)
        };
        let pins = self.data.pinned();
        let launch = d["showLauncherEntry"] != false;
        let count = self.data.folders().len() + pins.len() + launch as usize;
        // Keep the control center reachable even if the desktop hides status.
        let status = d["showStatusBar"] != false;
        let perf = self.data.shows_performance();
        let batt = self.battery.0 >= 0;
        let stat = if status {
            STATUS_INSET
                + 122
                + if batt { 82 } else { 0 }
                + if perf { PERF_WIDTH } else { 0 }
                + TRAY_WIDTH
                + CLOCK_WIDTH
        } else {
            0
        };
        let fixed = 24 + step * count as i32 + stat;
        let extra_width = self
            .console
            .tasks
            .extra_width((self.work.w as f64 / self.scale) as i32 - fixed, step);
        let width = if strip.is_none() && extra_width > 0 {
            fixed + extra_width
        } else {
            fixed + if count == 0 { step } else { 0 }
        };
        let scale = if let Some(area) = strip {
            self.scale.min(area.w as f64 / (width + 110) as f64)
        } else {
            self.scale.min(self.work.w as f64 / width as f64)
        };
        self.bar_scale = scale;
        let side = match text(&d["placement"]) {
            "BottomLeft" => 1,
            "BottomRight" => 2,
            "TopCenter" => 3,
            _ => 0,
        };
        self.bar = strip.unwrap_or_else(|| {
            rt::place(
                self.console.floating_work(self.work),
                side,
                number(&d["offsetX"], 0.),
                number(&d["offsetY"], -20.),
                (
                    (width as f64 * scale).round() as i32,
                    (h as f64 * scale).round() as i32,
                ),
                (self.scale * 96.) as _,
            )
        });
        let mut c = Canvas::new(
            self.bar,
            scale,
            &self.data,
            0,
            if strip.is_some() {
                0.
            } else {
                number(&self.data.settings["appearance"]["dockCornerRadius"], 40.) * s
            },
        );
        let enhanced = self.enhanced();
        let a = &mut self.bar_hits;
        a.clear();
        let status_x = c.width - stat - 12;
        let tasks_end = status_x - running::END_GAP;
        let mut x = 12;
        let bounds = |x| r(x + (step - size) / 2, (h - size) / 2, size, size);
        if launch {
            c.artwork(&mut self.images, &self.data, bounds(x), Go(Launcher));
            a.push((r(x, 0, step, h), Go(Launcher)));
            x += step;
            if count > 1 {
                c.separator(enhanced, a.len() - 1, r(x, 16, 1, h - 32), 0x50);
            }
        }
        for i in 0..self.data.folders().len() {
            c.artwork(&mut self.images, &self.data, bounds(x), Go(Folder(i)));
            a.push((r(x, 0, step, h), Go(Folder(i))));
            x += step;
        }
        for (i, p) in pins.iter().enumerate() {
            c.icon(&mut self.images, &self.data, p, bounds(x), Pin(i));
            a.push((r(x, 0, step, h), Pin(i)));
            x += step;
        }
        if count > 0 && (status || extra_width > 0) {
            c.separator(enhanced, a.len() - 1, r(x + 4, 14, 1, h - 28), 0x60);
        }
        if strip.is_some() || extra_width > 0 {
            self.console.tasks.draw(
                &mut c,
                &mut self.images,
                &self.data,
                a,
                x + running::GAP..tasks_end,
                (size, step),
            );
        }
        if status {
            let mid = h / 2;
            // 即使关闭任务管理器点击功能，切换形态时也要保留完整的状态区。
            c.status_width = c.width - status_x;
            let mut x = status_x + STATUS_INSET;
            if perf {
                // 数值位数变化时保持整组宽度和点击范围不变。
                let digits = |n: i32| match n {
                    ..=9 => 21,
                    10..=99 => 30,
                    _ => 38,
                };
                let cpu = digits(self.perf.0);
                let memory = digits(self.perf.1);
                let gap = if cpu + memory > 68 { 4 } else { 6 };
                let mut left = x + (PERF_WIDTH - (62 + cpu + gap + memory)) / 2;
                for (label, value, len) in
                    [("CPU", self.perf.0, cpu), ("内存", self.perf.1, memory)]
                {
                    c.label(r(left, 0, 29, h), label, STATUS_FONT, WHITE, 2, true);
                    c.label(
                        r(left + 31, 0, len + 3, h),
                        &percent(value),
                        STATUS_FONT,
                        WHITE,
                        0,
                        true,
                    );
                    left += 31 + len + gap;
                }
                if settings::enabled(&self.data.settings, "dock", "openTaskManagerOnClick") {
                    a.push((r(x, 0, PERF_WIDTH, h), Perf));
                }
                x += PERF_WIDTH;
            }
            let center_x = if perf { x } else { status_x };
            c.glyph(
                r(x + 3, 0, 23, h),
                if self.net == 2 {
                    '\u{e701}'
                } else {
                    '\u{e774}'
                },
                15,
                WHITE,
            );
            c.label(
                r(x + 24, 0, 40, h),
                match self.net {
                    2 => "Wi-Fi",
                    1 => "网络",
                    _ => "离线",
                },
                STATUS_FONT,
                WHITE,
                1,
                true,
            );
            x += 64;
            c.glyph(
                r(x, 0, 19, h),
                if self.mute { '\u{e74f}' } else { '\u{e767}' },
                15,
                WHITE,
            );
            c.label(
                r(x + 18, 0, 42, h),
                &percent(self.volume),
                STATUS_FONT,
                WHITE,
                1,
                true,
            );
            x += 58;
            if batt {
                c.battery(x + 3, mid, self.battery.0);
                c.label(
                    r(x + 26, 0, 42, h),
                    &percent(self.battery.0),
                    STATUS_FONT,
                    WHITE,
                    1,
                    true,
                );
                if self.battery.1 {
                    c.glyph(r(x + 67, 0, 14, h), '\u{e945}', 12, WHITE);
                }
                x += 82;
            }
            a.push((r(center_x, 0, x - center_x, h), Go(Center)));
            c.glyph(
                r(x, 0, TRAY_WIDTH, h),
                if self.page == Tray {
                    '\u{e70d}'
                } else {
                    '\u{e70e}'
                },
                12,
                WHITE,
            );
            if self.updates.version().is_some() {
                c.fill(r(x + TRAY_WIDTH / 2 + 6, mid - 11, 6, 6), 3, 0xff77b8ff);
            }
            a.push((r(x, 0, TRAY_WIDTH, h), Go(Tray)));
            x += TRAY_WIDTH;
            c.fill(r(x, 16, 1, h - 32), 0, 0x55ffffff);
            let t = clock();
            c.label(
                r(x + 2, mid - STATUS_LINE, CLOCK_WIDTH - 4, STATUS_LINE),
                &format!("{:02}:{:02} {}", t.wHour, t.wMinute, day(&t)),
                STATUS_FONT,
                WHITE,
                1,
                true,
            );
            c.label(
                r(x + 2, mid, CLOCK_WIDTH - 4, STATUS_LINE),
                &format!("{}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay),
                STATUS_FONT,
                WHITE,
                1,
                true,
            );
            a.push((r(x, 0, CLOCK_WIDTH, h), Go(Calendar)));
        }
        c
    }
    pub fn panel_scale(&self) -> f64 {
        let (work, factor) = self.panel_space();
        let (w, h) = match self.page {
            Quick => (840., 600.),
            Settings => (settings::SIZE.0 as f64, settings::SIZE.1 as f64),
            FontList => (384., 430.),
            Center => (372., 422.),
            Tray => (230., 258.),
            Calendar => (350., 342.),
            Launcher | Folder(_) => (520., 380.),
            _ => return factor,
        };
        factor.min(work.w as f64 / w).min(work.h as f64 / h)
    }
    pub fn render(&mut self) -> Canvas {
        let (work, _) = self.panel_space();
        let scale = self.panel_scale();
        let l = &self.data.settings["launcher"];
        let ratio = number(&l["windowWorkAreaRatio"], 0.66).clamp(0.45, 1.);
        let big = matches!(self.page, Launcher | Folder(_));
        let (w, h) = match self.page {
            Center => (
                372,
                if self.controls.tab == controls::Tab::Home {
                    if self.controls.notice_empty() {
                        368
                    } else {
                        389
                    }
                } else {
                    422
                },
            ),
            Calendar => (350, 342),
            Quick => (840, 600),
            Settings => settings::SIZE,
            FontList => (384, 430),
            Tray => (
                230,
                48 + 42 * self.apps.len().div_ceil(5).clamp(1, 5) as i32,
            ),
            _ => (
                (work.w as f64 * ratio / scale) as i32,
                (work.h as f64 * ratio / scale) as i32,
            ),
        };
        let w = ((w as f64 * scale).round() as i32).clamp(1, work.w.max(1));
        let h = ((h as f64 * scale).round() as i32).clamp(1, work.h.max(1));
        let center = if self.dirs() {
            self.files.center
        } else if matches!(self.page, Settings | FontList | Quick) {
            self.options.center
        } else {
            None
        };
        let pos = if let Some((x, y)) = center {
            (x - w / 2, y - h / 2)
        } else if big || matches!(self.page, Settings | FontList | Quick) {
            (work.x + (work.w - w) / 2, work.y + (work.h - h) / 2)
        } else {
            (
                self.bar.x + self.bar.w - w,
                if self.bar.y - h - 10 >= work.y {
                    self.bar.y - h - 10
                } else {
                    self.bar.y + self.bar.h + 10
                },
            )
        };
        self.panel = work.fit(pos.0 as _, pos.1 as _, w, h);
        let mut c = if matches!(self.page, Settings | FontList | Quick) {
            Canvas::settings(self.panel, scale, &self.data)
        } else if self.scroll.scrolling && self.scroll.glass.len() == w as usize * h as usize * 4 {
            let mut canvas = Canvas::blank(self.panel, scale, &self.data);
            canvas.background().copy_from_slice(&self.scroll.glass);
            canvas
        } else {
            Canvas::new(
                self.panel,
                scale,
                &self.data,
                if big { 1 } else { 2 },
                if big {
                    40.
                } else if self.page == Tray {
                    17.
                } else {
                    24.
                },
            )
        };
        c.cursor = self.cursor.0;
        let w = c.width;
        self.hits.clear();
        if self.page == Quick {
            self.quick_table(&mut c);
            return c;
        }
        if self.page == Settings {
            self.preferences(&mut c);
            return c;
        }
        if big {
            self.grid(&mut c);
            return c;
        }
        let hits = &mut self.hits;
        if self.page == Center {
            self.control_view(&mut c);
            return c;
        }
        if self.page == Tray {
            c.label(r(15, 5, w - 62, 30), "后台应用", 14, WHITE, 0, true);
            if self.updates.version().is_some() {
                let b = r(w - 119, 8, 72, 24);
                c.fill(b, 8, 0xff203851);
                c.label(
                    b,
                    if self.updates.downloading {
                        "更新中"
                    } else {
                        "发现新版"
                    },
                    12,
                    0xffa6d2ff,
                    1,
                    true,
                );
                hits.push((b, ShowUpdates));
            }
            let close = r(w - 39, 7, 26, 26);
            c.fill(close, 9, 0x23ffffff);
            c.glyph(close, '\u{e711}', 10, WHITE);
            hits.push((close, Go(Closed)));
        } else {
            let title = if self.page == Calendar {
                "日历"
            } else {
                "界面字体"
            };
            c.label(r(21, 10, w - 126, 42), title, 17, WHITE, 0, true);
            btn(&mut c, hits, r(w - 52, 15, 34, 32), "×", Go(Closed));
        }
        match self.page {
            Calendar => {
                let t = clock();
                let total = t.wYear as i32 * 12 + t.wMonth as i32 - 1 + self.month;
                let (y, m) = (total / 12, total % 12 + 1);
                let yr = y - i32::from(m < 3);
                let first = (yr + yr / 4 - yr / 100
                    + yr / 400
                    + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m as usize - 1]
                    + 1)
                    % 7;
                let days = match m {
                    2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
                    2 => 28,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                };
                c.label(
                    r(21, 54, 175, 32),
                    &format!("{y} 年 {m} 月"),
                    15,
                    WHITE,
                    0,
                    false,
                );
                btn(&mut c, hits, r(w - 100, 54, 34, 30), "‹", Prev);
                btn(&mut c, hits, r(w - 54, 54, 34, 30), "›", Next);
                for (i, ch) in "日一二三四五六".chars().enumerate() {
                    c.label(
                        r(21 + i as i32 * 44, 88, 44, 29),
                        &ch.to_string(),
                        12,
                        MUTED,
                        1,
                        false,
                    );
                }
                for n in 1..=days {
                    let k = n + first - 1;
                    let b = r(26 + k % 7 * 44, 118 + k / 7 * 34, 34, 32);
                    if self.month == 0 && n == t.wDay as i32 {
                        c.fill(b, 10, 0xff347de8);
                    }
                    c.label(b, &n.to_string(), 13, WHITE, 1, false);
                }
            }
            FontList => {
                let active = typography::selected(&self.data);
                for (i, (name, title)) in typography::CHOICES.iter().copied().enumerate() {
                    let b = r(18, 62 + 51 * i as i32, w - 36, 46);
                    let ok = typography::available(name);
                    let selected = name == active;
                    c.fill(b, 14, if selected { 0x90508cd9 } else { 0xff191919 });
                    c.write(
                        r(33, b.y, 178, 46),
                        title,
                        if ok { name } else { FONT },
                        14,
                        if ok { WHITE } else { MUTED },
                        0,
                        false,
                    );
                    c.write(
                        r(w - 180, b.y, 116, 46),
                        if ok { "周日   13:08" } else { "未安装" },
                        if ok { name } else { FONT },
                        14,
                        WHITE,
                        2,
                        false,
                    );
                    if selected {
                        c.glyph(r(w - 58, b.y, 34, 46), '\u{e73e}', 16, WHITE);
                    }
                    if ok {
                        hits.push((b, ChooseFont(i)));
                    }
                }
                btn(
                    &mut c,
                    hits,
                    r(18, 376, w - 36, 36),
                    "返回设置",
                    Go(Settings),
                );
            }
            Tray => {
                if self.apps.is_empty() {
                    let row = r(10, 38, w - 20, 40);
                    if self.tray_load.pending() {
                        c.label(row, "正在读取后台图标…", 13, MUTED, 1, false);
                    } else {
                        c.label(row, "未读到后台图标，点击重试", 13, WHITE, 1, false);
                        hits.push((row, RetryTray));
                    }
                }
                self.cap = 25;
                for (i, item) in self
                    .apps
                    .iter()
                    .enumerate()
                    .skip(self.index * self.cap)
                    .take(self.cap)
                {
                    let b = r(
                        12 + (i % 5) as i32 * 42,
                        39 + (i % self.cap / 5) as i32 * 42,
                        38,
                        38,
                    );
                    c.fill(b, 10, 0x0cffffff);
                    if !c.snapshot(b, &item.icon) {
                        c.label(b, &item.name, 11, WHITE, 1, false);
                    }
                    hits.push((b, TrayApp(i)));
                }
            }
            _ => {}
        }
        c
    }
    fn grid(&mut self, c: &mut Canvas) {
        let (w, h) = (c.width, c.height);
        let hits = &mut self.hits;
        let l = &self.data.settings["launcher"];
        let mut size = number(&l["iconSize"], 56.) as i32;
        let mut files = false;
        if let Folder(i) = self.page {
            let f = &self.data.folders()[i];
            files = f["style"] == "Files";
            size = number(&f["iconSize"], 48.) as i32;
        }
        let disk = self.page == Launcher && self.search.enabled();
        let cols = if files || disk {
            1
        } else {
            (number(&l["columns"], 7.) as i32)
                .clamp(1, 12)
                .min(((w - 40) / 70).max(1))
        };
        let rows = if files || disk {
            ((h - 124) / 50).max(1)
        } else {
            (number(&l["rows"], 5.) as i32)
                .clamp(1, 10)
                .min(((h - 120) / 66).max(1))
        };
        let cw = (w - 40) / cols;
        let ch = ((h - 120) / rows).max(1);
        self.cap = (cols * rows) as usize;
        let pages = self.items.len().div_ceil(self.cap).max(1);
        self.index = self.index.min(pages - 1);
        let folder = matches!(self.page, Folder(_));
        let (start, shift) = if folder {
            self.scroll
                .layout(w, self.items.len(), cols, rows, ch, files);
            (self.scroll.first(), self.scroll.offset % ch)
        } else {
            (self.index * self.cap, 0)
        };
        let bottom = 80 + rows * ch;
        if let Folder(i) = self.page {
            let f = &self.data.folders()[i];
            if self.scroll.thumb().is_some() && !self.scroll.scrolling {
                self.scroll.glass.clear();
                self.scroll.glass.extend_from_slice(c.background());
            }
            let mut left = 36;
            if !self.path.is_empty() {
                btn(c, hits, r(28, 23, 46, 37), "返回", Back);
                left = 87;
            }
            let title = self
                .path
                .last()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| text(&f["name"]).into());
            c.label(
                r(left, 16, w - left - if files { 272 } else { 356 }, 50),
                &title,
                18,
                WHITE,
                0,
                true,
            );
            if files && self.files.busy() {
                c.label(r(w - 250, 23, 86, 37), "处理中…", 13, WHITE, 1, false);
            }
            if !files {
                btn(
                    c,
                    hits,
                    r(w - 343, 23, 84, 37),
                    "快速添加",
                    PickApp(quick::Op::Open),
                );
                btn(c, hits, r(w - 250, 23, 36, 37), "−", Resize(-4));
                btn(c, hits, r(w - 207, 23, 36, 37), "+", Resize(4));
            }
            if self.path.is_empty() {
                btn(
                    c,
                    hits,
                    r(w - 161, 23, 84, 37),
                    if files {
                        "映射目录"
                    } else {
                        "添加文件"
                    },
                    Add,
                );
            }
            btn(c, hits, r(w - 68, 23, 38, 37), "×", Go(Closed));
        } else {
            let compact = w < 640;
            let extra = if w >= 752 {
                96
            } else if compact {
                -132
            } else {
                0
            };
            let quick_rect = if extra > 0 {
                r(w - 400, 24, 86, 39)
            } else {
                r(w - 118, h - 39, 90, 29)
            };
            btn(c, hits, quick_rect, "快速添加", PickApp(quick::Op::Open));
            let b = r(30, 22, (w - 449 - extra).max(52), 43);
            let sx = w - 407 - extra;
            let toggle = r(sx, 25, 95, 37);
            hits.push((toggle, FullSearch));
            c.label(r(sx, 25, 42, 37), "全盘", 13, WHITE, 1, true);
            c.fill(
                r(sx + 46, 33, 42, 21),
                11,
                if disk { 0xff83befd } else { 0x8894a5bc },
            );
            c.fill(
                r(sx + if disk { 69 } else { 49 }, 36, 15, 15),
                8,
                if disk { 0xff122136 } else { WHITE },
            );
            c.fill(b, 21, 0x54202530);
            hits.push((b, Search));
            c.glyph(r(37, 22, 38, 43), '\u{e721}', 16, WHITE);
            c.input(
                r(76, 22, (w - 536 - extra).max(8), 43),
                &self.query,
                if disk {
                    "搜索文件和文件夹，如 *.pdf"
                } else {
                    "搜索应用或输入拼音"
                },
                WHITE,
            );
            if !self.query.is_empty() {
                btn(c, hits, r(w - 459 - extra, 26, 34, 34), "×", Clear);
            }
            if compact {
                for (x, icon, action) in [
                    (w - 172, '\u{e9d9}', Event),
                    (w - 124, '\u{e756}', Terminal),
                ] {
                    let b = r(x, 24, 40, 39);
                    c.fill(b, 12, 0x24ffffff);
                    c.glyph(b, icon, 17, WHITE);
                    hits.push((b, action));
                }
            } else {
                btn(c, hits, r(w - 304, 24, 100, 39), "事件查看器", Event);
                btn(c, hits, r(w - 194, 24, 112, 39), "终端 (管理员)", Terminal);
            }
            c.glyph(r(w - 74, 22, 46, 43), '\u{e7e8}', 20, WHITE);
            hits.push((r(w - 74, 22, 46, 43), Power));
        }
        let margins = (shift != 0).then(|| c.begin_rows(80, bottom));
        if self.items.is_empty() {
            c.label(
                r(10, 82, w - 20, h - 122),
                if disk {
                    let hint = self.search.hint();
                    if self.search.waiting() {
                        hint
                    } else if self.query.trim().is_empty() {
                        "输入文件名、拼音或扩展名"
                    } else {
                        "没有匹配的文件或文件夹"
                    }
                } else if !self.query.is_empty() {
                    "没有匹配的应用"
                } else if files && self.files.loading() {
                    "正在读取文件夹…"
                } else if files && self.files.error.is_some() {
                    self.files.error.as_deref().unwrap_or_default()
                } else if files && !self.path.is_empty() {
                    "拖入文件或文件夹，选择移动或复制到此处"
                } else if files {
                    "拖入文件夹以映射目录"
                } else {
                    "从资源管理器拖入应用或快捷方式"
                },
                15,
                WHITE,
                1,
                false,
            );
        }
        let count = self.cap + if shift != 0 { cols as usize } else { 0 };
        for (i, app) in self.items.iter().enumerate().skip(start).take(count) {
            let k = (i - start) as i32;
            let (x, y) = (20 + k % cols * cw, 80 + k / cols * ch - shift);
            let mid = x + cw / 2;
            if disk {
                let row = r(x + 8, y + 2, cw - 16, ch - 5);
                c.fill(
                    row,
                    10,
                    if self.motion.popup == Item(i) {
                        0x80507ca4
                    } else {
                        0x60152130
                    },
                );
                hits.push((row, Item(i)));
                c.glyph(
                    r(x + 16, y, 36, ch),
                    if app.directory {
                        '\u{e8b7}'
                    } else {
                        '\u{e8a5}'
                    },
                    19,
                    if app.directory {
                        0xffffd586
                    } else {
                        0xffc5e2ff
                    },
                );
                c.label(
                    r(x + 61, y + ch / 2 - 22, cw - 90, 22),
                    &app.title,
                    14,
                    WHITE,
                    0,
                    true,
                );
                let parent = std::path::Path::new(&app.target)
                    .parent()
                    .and_then(|p| p.to_str())
                    .unwrap_or_default();
                c.label(
                    r(x + 61, y + ch / 2, cw - 90, 20),
                    parent,
                    12,
                    0xffc7d7e9,
                    0,
                    false,
                );
            } else if files {
                let b = r(x + 8, y + 2, cw - 16, ch - 5);
                c.fill(b, 12, 0x44213140);
                hits.push((b, Item(i)));
                c.glyph(
                    r(x + 18, y, 34, ch),
                    if app.directory {
                        '\u{e8b7}'
                    } else {
                        '\u{e8a5}'
                    },
                    20,
                    WHITE,
                );
                let name = if self.path.is_empty() {
                    &app.target
                } else {
                    &app.title
                };
                c.label(r(x + 64, y, cw - 98, ch), name, 13, WHITE, 0, false);
                c.glyph(r(x + cw - 40, y, 25, ch), '\u{e700}', 12, 0x90ffffff);
            } else {
                let sz = size.clamp(22, (ch - 32).min(cw - 18).max(22));
                let top = y + (ch - sz - 26) / 2;
                let icon = r(mid - sz / 2, top, sz, sz);
                c.icon(&mut self.images, &self.data, app, icon, Item(i));
                let label = r(x + 2, top + sz + 5, cw - 4, 23);
                let font = if self.page == Launcher { 13 } else { 14 };
                c.label(
                    r(label.x, label.y + 1, label.w, label.h),
                    &app.title,
                    font,
                    0x8214171d,
                    1,
                    false,
                );
                c.label(
                    label,
                    &app.title,
                    font,
                    if app.missing { MUTED } else { WHITE },
                    1,
                    false,
                );
                hits.push((r(x + 6, top, cw - 12, sz + 26), Item(i)));
            }
        }
        if let Some(margins) = margins {
            c.end_rows(margins);
            hits.retain_mut(|(b, a)| {
                if matches!(a, Item(_)) {
                    let end = (b.y + b.h).min(bottom);
                    b.y = b.y.max(80);
                    b.h = end - b.y;
                }
                b.h > 0
            });
        }
        if disk && !self.search.waiting() {
            c.label(
                r(30, h - 40, w / 2 - 122, 28),
                self.search.hint(),
                12,
                MUTED,
                0,
                false,
            );
            if !self.items.is_empty() && w >= 752 {
                let count = if self.items.len() == 200 {
                    "前 200 项".to_owned()
                } else {
                    format!("{} 项", self.items.len())
                };
                c.label(r(w - 160, h - 40, 128, 28), &count, 12, MUTED, 2, false);
            }
        }
        if folder {
            if let Some(b) = self.scroll.thumb() {
                c.fill(r(b.x, 80, b.w, bottom - 80), 2, 0x26ffffff);
                c.fill(b, 2, 0xafffffff);
            }
        } else if pages > 1 {
            btn(c, hits, r(w / 2 - 81, h - 39, 36, 28), "‹", Prev);
            btn(c, hits, r(w / 2 + 45, h - 39, 36, 28), "›", Next);
            c.label(
                r(w / 2 - 45, h - 40, 90, 30),
                &format!("{} / {pages}", self.index + 1),
                12,
                WHITE,
                1,
                false,
            );
        }
    }
}

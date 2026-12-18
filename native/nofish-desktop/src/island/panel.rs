use super::*;

const FORECAST_TEXT: u32 = 0xfff1f6ff;

// Borrow from the message and stop scanning once the visible lines are filled.
pub(super) fn lines(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut width = 0;
        for (offset, ch) in text.char_indices() {
            width += if ch.is_ascii() { 1 } else { 2 };
            if width > 50 && !(width <= 54 && "，。、；：？！）》】”’…,.!?:;)".contains(ch))
            {
                let (line, rest) = text.split_at(offset);
                text = rest;
                return Some(line);
            }
        }
        Some(std::mem::take(&mut text))
    })
}
impl State {
    pub(super) fn items(&self) -> impl Iterator<Item = &feed::Card> {
        self.reveal.iter().chain(
            self.feed
                .unread
                .iter()
                .filter(|card| self.reveal.is_none() && (self.page != Some(Codex) || !card.wechat)),
        )
    }
    pub(super) fn rows(&self) -> impl Iterator<Item = (i32, i32, &feed::Card)> {
        let single = self.reveal.is_some();
        let first = if single { 6 } else { 46 };
        self.items()
            .skip(self.top())
            .take(4)
            .scan(first, move |y, card| {
                let height = if single {
                    38 + 21 * lines(&card.body).take(3).count() as i32
                } else {
                    58
                };
                let at = *y;
                *y += height;
                Some((at, height, card))
            })
    }
    fn draw_rows(&self, c: &mut Canvas, top: i32) {
        let w = c.width;
        let mut rows = self.rows().peekable();
        while let Some((offset, height, row)) = rows.next() {
            let y = top + offset;
            let ask = !row.wechat && !row.active && row.body.trim_end().ends_with(['?', '？']);
            let color = if ask {
                0xffffcc52
            } else if row.stopped {
                0xffff6460
            } else if row.active || row.wechat {
                0xff34c759
            } else {
                0xffa6a6ae
            };
            if row.active {
                c.fill(r(17, y + 9, 16, 16), 8, 0x3834c759);
            }
            c.fill(r(21, y + 13, 8, 8), 4, color);
            let name = if row.project.is_empty() || row.project == row.title {
                row.title.clone()
            } else {
                format!("{} · {}", row.project, row.title)
            };
            let phase = if row.stopped {
                "已停止"
            } else if ask {
                "待回复"
            } else {
                ""
            };
            let extra = if phase.is_empty() { 0 } else { 52 };
            c.label(r(39, y + 1, w - 154 - extra, 32), &name, 14, WHITE, 0, true);
            let ago = feed::now().saturating_sub(row.when);
            let time = match ago {
                0..60 => "刚刚".to_string(),
                60..3600 => format!("{} 分钟前", ago / 60),
                3600..86400 => format!("{} 小时前", ago / 3600),
                _ => format!("{} 天前", ago / 86400),
            };
            let status = if phase.is_empty() {
                time
            } else {
                format!("{phase} · {time}")
            };
            c.label(
                r(w - 119 - extra, y + 2, 74 + extra, 31),
                &status,
                12,
                if extra > 0 { color } else { PALE },
                2,
                false,
            );
            self.badges.draw(c, r(w - 37, y + 9, 17, 17), row.wechat);
            if self.reveal.is_some() {
                let mut body = lines(&row.body);
                for j in 0..3 {
                    let Some(line) = body.next() else { break };
                    let truncated;
                    let txt = if j == 2 && body.next().is_some() {
                        truncated = format!("{line}…");
                        &truncated
                    } else {
                        line
                    };
                    c.label(r(39, y + 31 + j * 21, w - 60, 21), txt, 13, WHITE, 0, false);
                }
            } else {
                c.label(r(39, y + 29, w - 65, 23), &row.body, 13, PALE, 0, false);
            }
            if rows.peek().is_some() {
                c.fill(r(38, y + height - 1, w - 60, 1), 0, 0x18ffffff);
            }
        }
    }
    pub(super) fn footer(&self) -> i32 {
        if self.page == Some(Weather) {
            return if self.weather.now.is_some() { 396 } else { 200 };
        }
        if self.items().next().is_none() {
            if self.page == Some(Codex) { 148 } else { 204 }
        } else {
            self.rows().last().map_or(47, |(y, h, _)| y + h + 1)
        }
    }
    fn limit(&self) -> usize {
        if self.page == Some(Weather) {
            self.weather
                .now
                .as_ref()
                .map_or(0, |f| f.days.len().saturating_sub(7))
        } else {
            self.items().count().saturating_sub(4)
        }
    }
    pub(super) fn top(&self) -> usize {
        self.start.min(self.limit())
    }
    pub(super) fn scroll(&mut self, delta: isize) {
        self.start = self.top().saturating_add_signed(delta).min(self.limit());
    }
    pub(super) fn draw(&self, c: &mut Canvas, top: i32) {
        let w = c.width;
        c.fill(r(18, top, w - 36, 1), 0, 0x30ffffff);
        if self.reveal.is_some() {
            self.draw_rows(c, top);
            return;
        }
        let weather = self.page == Some(Weather);
        let secondary = if weather { FORECAST_TEXT } else { PALE };
        let (title, tool) = match self.page {
            Some(Weather) => (
                "天气预报",
                if self.weather.loading() {
                    "更新中"
                } else if self.weather.city.is_empty() {
                    "设置城市"
                } else {
                    "刷新"
                },
            ),
            Some(Codex) => (
                "Codex 未读消息",
                if self.items().next().is_none() {
                    ""
                } else {
                    "全部已读"
                },
            ),
            _ => (
                "未读通知",
                if self.feed.has_unread() {
                    "全部已读"
                } else {
                    ""
                },
            ),
        };
        c.label(r(23, top + 4, w - 175, 38), title, 17, WHITE, 0, true);
        c.label(r(w - 121, top + 5, 67, 35), tool, 13, secondary, 1, weather);
        c.fill(r(w - 47, top + 8, 29, 28), 10, 0x28ffffff);
        c.glyph(r(w - 47, top + 8, 29, 28), '\u{e70e}', 12, WHITE);
        let foot = self.footer();
        let start = self.top();
        if self.page == Some(Weather) {
            self.forecast(c, top);
        } else {
            if self.items().next().is_none() {
                c.glyph(
                    r(0, top + 56, w, 50),
                    if self.page == Some(Codex) {
                        '\u{e950}'
                    } else {
                        '\u{ea8f}'
                    },
                    30,
                    PALE,
                );
                c.label(
                    r(16, top + 108, w - 32, 37),
                    if self.page == Some(Codex) {
                        "全部已读"
                    } else {
                        "暂无新通知"
                    },
                    15,
                    WHITE,
                    1,
                    true,
                );
                if self.page == Some(Alerts) {
                    c.label(
                        r(18, top + 148, w - 36, 29),
                        if self.feed.listening {
                            "微信提醒和 Codex 回复会显示在这里"
                        } else {
                            "微信提醒未连接 · 仅显示 Codex 回复"
                        },
                        12,
                        PALE,
                        1,
                        false,
                    );
                }
            }
            self.draw_rows(c, top);
        }
        let caption;
        let hint: &str = if self.page == Some(Weather) {
            caption = if self.weather.error.is_some() && self.weather.now.is_some() {
                format!("MET Norway · 离线缓存 {}", self.weather.updated)
            } else if self.weather.now.is_some() {
                format!("MET Norway · 每日汇总 {}", self.weather.updated)
            } else {
                "MET Norway · 气象数据来源".into()
            };
            &caption
        } else if self.page == Some(Alerts) {
            "微信与 Codex"
        } else if self.items().next().is_none() {
            ""
        } else {
            "点击消息进入会话"
        };
        c.label(
            r(24, top + foot, w - 145, 30),
            hint,
            if weather { 12 } else { 11 },
            secondary,
            0,
            false,
        );
        let limit = self.limit();
        if limit > 0 {
            c.label(
                r(w - 168, top + foot, 80, 30),
                &if self.page == Some(Weather) {
                    format!("{}–{} / {}", start + 1, start + 7, limit + 7)
                } else {
                    format!("{}–{} / {}", start + 1, start + 4, limit + 4)
                },
                if weather { 12 } else { 11 },
                secondary,
                2,
                false,
            );
            c.glyph(r(w - 84, top + foot, 32, 30), '\u{e70e}', 11, WHITE);
            c.glyph(r(w - 50, top + foot, 32, 30), '\u{e70d}', 11, WHITE);
        }
    }
    fn forecast(&self, c: &mut Canvas, top: i32) {
        let w = c.width;
        let Some(f) = &self.weather.now else {
            weather::symbol(c, r(0, top + 61, w, 57), 2, 34);
            c.label(
                r(18, top + 124, w - 36, 34),
                if self.weather.loading() {
                    "正在获取天气…"
                } else {
                    self.weather.error.unwrap_or("请先设置城市，输入城市名即可")
                },
                15,
                WHITE,
                1,
                true,
            );
            return;
        };
        let y = top + 44;
        weather::symbol(c, r(20, y, 47, 53), f.code, 40);
        let tx = if f.temp <= -10 { 143 } else { 136 };
        c.label(
            r(69, y - 3, tx - 69, 56),
            &format!("{}°", f.temp),
            35,
            WHITE,
            0,
            true,
        );
        c.label(
            r(tx, y + 1, w - tx - 118, 25),
            &format!("{}  ·  {}", weather::condition(f.code), f.city),
            14,
            WHITE,
            0,
            true,
        );
        // 窄面板优先收紧指标之间的空白，保留数值和单位。
        let facts = if w - tx < 320 {
            std::borrow::Cow::Owned(f.facts.replace("   ", " "))
        } else {
            std::borrow::Cow::Borrowed(f.facts.as_str())
        };
        c.label(
            r(tx, y + 26, w - tx - 16, 23),
            &facts,
            12,
            FORECAST_TEXT,
            0,
            true,
        );
        if f.trend.abs() >= 4 {
            let (tag, col) = if f.trend > 0 {
                ("明天升温", 0xffadffd7)
            } else {
                ("明天降温", 0xffffdfa9)
            };
            c.label(
                r(w - 117, y + 1, 96, 25),
                &format!("{tag} {}°", f.trend.abs()),
                12,
                col,
                2,
                true,
            );
        }
        c.wear_icons(23, y + 62, w - 133);
        c.label(r(45, y + 52, w - 185, 32), &f.advice, 13, WHITE, 0, false);
        c.label(
            r(w - 115, y + 52, 94, 32),
            &f.sun,
            12,
            FORECAST_TEXT,
            2,
            true,
        );
        c.fill(r(20, y + 90, w - 40, 1), 0, 0x30ffffff);
        let min = f.days.iter().map(|d| d.lo).min().unwrap_or(0);
        let max = f.days.iter().map(|d| d.hi).max().unwrap_or(0);
        let start = 281;
        let span = w - start - 64;
        let range =
            |v: i32| start + ((v - min).clamp(0, max - min) * (span - 5)) / (max - min).max(1);
        for (j, (i, d)) in f
            .days
            .iter()
            .enumerate()
            .skip(self.top())
            .take(7)
            .enumerate()
        {
            let ly = y + 96 + 36 * j as i32;
            if i == 0 {
                c.fill(r(13, ly, w - 26, 35), 10, 0x17ffffff);
            } else if j > 0 {
                c.fill(r(23, ly - 1, w - 46, 1), 0, 0x16ffffff);
            }
            let day = match i {
                0 => "今天",
                1 => "明天",
                _ => d.weekday,
            };
            c.label(r(24, ly, 34, 35), day, 14, WHITE, 0, i == 0);
            c.label(r(60, ly, 44, 35), &d.date, 12, FORECAST_TEXT, 0, true);
            weather::symbol(c, r(103, ly, 24, 35), d.code, 21);
            c.label(
                r(134, ly, 58, 35),
                weather::condition(d.code),
                13,
                WHITE,
                0,
                false,
            );
            if let Some(p) = d.rain
                && p >= 5
            {
                c.label(
                    r(192, ly, 39, 35),
                    &format!("{p}%"),
                    12,
                    if p >= 60 { 0xffb3eaff } else { FORECAST_TEXT },
                    2,
                    true,
                );
            }
            c.label(
                r(233, ly, 39, 35),
                &format!("{}°", d.lo),
                13,
                FORECAST_TEXT,
                2,
                true,
            );
            c.fill(r(start, ly + 15, span, 5), 3, 0x28ffffff);
            let a = range(d.lo);
            let z = range(d.hi) + 5;
            let tint = |t: i32| match t {
                ..=0 => 0xff76b2fc,
                1..=10 => 0xff72d5ed,
                11..=17 => 0xff8fe0bb,
                18..=24 => 0xffface65,
                25..=32 => 0xffffa558,
                _ => 0xffff7966,
            };
            c.gradient(r(a, ly + 15, z - a, 5), 3, tint(d.lo), tint(d.hi));
            if i == 0 {
                let x = range(f.temp) + 2;
                c.fill(r(x - 5, ly + 12, 11, 11), 6, 0x99252a36);
                c.fill(r(x - 3, ly + 14, 7, 7), 4, WHITE);
            }
            c.label(
                r(w - 55, ly, 40, 35),
                &format!("{}°", d.hi),
                13,
                WHITE,
                0,
                true,
            );
        }
    }
}

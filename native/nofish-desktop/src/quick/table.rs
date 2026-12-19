use super::*;
const FAINT: u32 = 0xffa9adb5;
const BLUE: u32 = 0xff86c2ff;
fn checkmark(c: &mut Canvas, x: i32, y: i32, on: bool, muted: bool) {
    let color = if muted {
        0xff34363a
    } else if on {
        BLUE
    } else {
        0xff64686e
    };
    c.fill(r(x, y, 18, 18), 6, color);
    if on {
        c.glyph(
            r(x, y, 18, 18),
            '\u{e73e}',
            11,
            if muted { FAINT } else { 0xff07192c },
        );
    } else {
        c.fill(r(x + 1, y + 1, 16, 16), 5, 0xff17181a)
    }
}
fn button(c: &mut Canvas, h: &mut Hits, b: R, label: &str, action: Action, primary: bool) {
    let disabled = action == Blank;
    c.fill(
        b,
        10,
        if disabled {
            0xff1a1a1c
        } else if primary {
            0xff203851
        } else {
            0xff252629
        },
    );
    c.label(
        b,
        label,
        14,
        if disabled {
            0xff75777c
        } else if primary {
            0xffa6d2ff
        } else {
            WHITE
        },
        1,
        primary,
    );
    if !disabled {
        h.push((b, action))
    }
}
impl Desk {
    pub(crate) fn quick_table(&mut self, c: &mut Canvas) {
        let p = &self.picker;
        let hits = &mut self.hits;
        let name = if let Folder(i) = p.source {
            text(&self.data.folders()[i]["name"])
        } else {
            "启动台"
        };
        c.label(r(30, 20, 114, 40), "快速添加", 22, WHITE, 0, true);
        c.label(
            r(144, 23, 226, 36),
            &format!("到 {name}"),
            14,
            FAINT,
            0,
            false,
        );
        let search = r(397, 21, 360, 38);
        c.fill(search, 12, 0xff1d1e21);
        c.glyph(r(405, 21, 32, 38), '\u{e721}', 15, FAINT);
        c.input(
            r(441, 21, 272, 38),
            &self.query,
            "搜索名称、拼音或路径",
            WHITE,
        );
        if !self.query.is_empty() {
            c.glyph(r(718, 21, 38, 38), '\u{e711}', 12, FAINT);
            hits.push((r(718, 21, 38, 38), Clear))
        }
        hits.push((r(397, 21, 321, 38), Search));
        c.glyph(r(776, 21, 38, 38), '\u{e711}', 14, WHITE);
        hits.push((r(776, 21, 38, 38), PickApp(Op::Back)));
        c.fill(r(28, 80, 784, 442), 14, 0xff111214);
        let any = p.visible.iter().any(|i| !p.existing.contains(i));
        let all = any
            && p.visible
                .iter()
                .all(|i| p.chosen.contains(i) || p.existing.contains(i));
        checkmark(c, 45, 94, all, !any);
        c.label(r(76, 83, 70, 40), "全选", 13, FAINT, 0, false);
        if any {
            hits.push((r(33, 86, 100, 35), PickApp(Op::SelectAll)))
        }
        c.label(r(130, 83, 190, 40), "应用名称", 13, FAINT, 0, false);
        c.label(r(336, 83, 300, 40), "程序路径", 13, FAINT, 0, false);
        c.label(r(650, 83, 140, 40), "添加状态", 13, FAINT, 1, false);
        c.fill(r(44, 124, 750, 1), 0, 0xff2b2c30);
        self.cap = 8;
        let pages = p.visible.len().div_ceil(self.cap).max(1);
        self.index = self.index.min(pages - 1);
        for (row, &i) in p
            .visible
            .iter()
            .skip(self.index * self.cap)
            .take(self.cap)
            .enumerate()
        {
            let entry = &p.rows[i];
            let y = 128 + row as i32 * 49;
            let b = r(34, y, 772, 47);
            let already = p.existing.contains(&i);
            let selected = p.chosen.contains(&i);
            if selected {
                c.fill(b, 9, 0xff162a3e)
            }
            checkmark(c, 45, y + 15, selected || already, already);
            c.icon(
                &mut self.images,
                &self.data,
                &entry.app,
                r(83, y + 10, 28, 28),
                Blank,
            );
            c.label(
                r(130, y, 193, 47),
                &entry.app.title,
                14,
                if already { FAINT } else { WHITE },
                0,
                false,
            );
            let path = if entry.path.chars().count() > 40 {
                let tail = entry.path.chars().rev().take(30).collect::<Vec<_>>();
                format!(
                    "{}…{}",
                    entry.path.chars().take(7).collect::<String>(),
                    tail.into_iter().rev().collect::<String>()
                )
            } else {
                entry.path.clone()
            };
            c.label(r(336, y, 300, 47), &path, 12, FAINT, 0, false);
            if let Some(label) = p.status(i) {
                let (width, bg, fg) = if already {
                    (76, 0xff16382e, 0xff81dfb3)
                } else {
                    (140, 0xff202c3b, 0xffa4ccff)
                };
                c.fill(r(720 - width / 2, y + 10, width, 27), 9, bg);
                c.label(
                    r(720 - width / 2, y + 10, width, 27),
                    &label,
                    12,
                    fg,
                    1,
                    true,
                );
            }
            if !already {
                hits.push((b, PickApp(Op::Row(i))))
            }
        }
        if p.loading.is_some() {
            let n = p.progress.load(Ordering::Relaxed);
            c.label(
                r(44, 264, 750, 36),
                if n == 0 {
                    "正在读取应用…"
                } else {
                    "正在整理应用快捷方式…"
                },
                17,
                WHITE,
                1,
                true,
            );
            c.label(
                r(44, 304, 750, 32),
                &format!("正在核对软件入口，已生成 {n} 个快捷方式。"),
                13,
                FAINT,
                1,
                false,
            );
        } else if !p.error.is_empty() {
            c.label(r(48, 260, 744, 45), &p.error, 14, WHITE, 1, false);
            button(
                c,
                hits,
                r(366, 318, 108, 36),
                "重试",
                PickApp(Op::Retry),
                false,
            );
        } else if p.visible.is_empty() {
            c.label(
                r(40, 275, 760, 44),
                if self.query.is_empty() {
                    "没有可用的应用快捷方式"
                } else {
                    "没有匹配的应用"
                },
                15,
                FAINT,
                1,
                false,
            );
        }
        let count = p.chosen.len();
        c.label(
            r(31, 541, 242, 38),
            &format!("共 {} 项     已选 {count} 项", p.visible.len()),
            14,
            if count > 0 { BLUE } else { FAINT },
            0,
            false,
        );
        if pages > 1 {
            button(
                c,
                hits,
                r(309, 542, 36, 36),
                "‹",
                if self.index > 0 { Prev } else { Blank },
                false,
            );
            c.label(
                r(347, 542, 100, 36),
                &format!("{} / {pages}", self.index + 1),
                13,
                WHITE,
                1,
                false,
            );
            button(
                c,
                hits,
                r(449, 542, 36, 36),
                "›",
                if self.index + 1 < pages { Next } else { Blank },
                false,
            );
        }
        button(
            c,
            hits,
            r(568, 540, 92, 40),
            "返回",
            PickApp(Op::Back),
            false,
        );
        button(
            c,
            hits,
            r(672, 540, 140, 40),
            "添加所选",
            if count == 0 {
                Blank
            } else {
                PickApp(Op::Apply)
            },
            true,
        );
    }
}

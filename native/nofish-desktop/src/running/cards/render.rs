use super::*;
impl Desk {
    pub(super) fn card_canvas(&mut self, area: R, live: bool) -> Canvas {
        let scale = self.scale;
        let mut c = Canvas::blank(area, scale, &self.data);
        let deck = &mut self.console.cards;
        let tasks = &self.console.tasks;
        let windows: Vec<_> = tasks
            .groups
            .iter()
            .flat_map(|g| g.windows.iter().map(|w| (&g.app, w)))
            .collect();
        deck.sync(windows.iter().map(|(_, w)| Hit(w.hwnd, w.pid)).collect());
        let mut rows = vec![];
        deck.badges.clear();
        let mut old = std::mem::take(&mut deck.previews);
        let host = if live && !windows.is_empty() {
            deck.host()
        } else {
            null_mut()
        };
        let mid = c.height / 2;
        // Keep wheel input stable over the stack while the outer cards fold.
        if live && windows.len() > 1 {
            let half = PITCH + OUTER.1 / 2 + 3;
            c.fill(r(0, mid - half, c.width, 2 * half), 0, 0x01000000);
        }
        let mut masks = Vec::new();
        let mut layers = Vec::new();
        for (i, b) in deck.stack(c.width, c.height) {
            let dest = physical(b, scale);
            let edge = outline(b);
            let bands = clip_bands(&edge, dest, scale);
            let parts = uncovered(bands.clone(), &masks);
            masks.extend(bands);
            if parts.is_empty() {
                continue;
            }
            let mut top = b.y;
            let mut bottom = b.y + b.h;
            for &(_, front, _, _, _, _) in &layers {
                let front: R = front;
                if front.y > b.y {
                    bottom = bottom.min(front.y);
                } else {
                    top = top.max(front.y + front.h);
                }
            }
            layers.push((i, b, edge, parts, top, bottom));
        }
        for (i, b, edge, parts, top, bottom) in layers.into_iter().rev() {
            let (app, win) = windows[i];
            let key = deck.keys[i];
            let active = win.hwnd == tasks.foreground;
            let hot = deck.hot == Some(key);
            let down = deck.down == Some(key);
            let dest = physical(b, scale);
            // 隐藏窗口的实时缩略图可能是黑屏，沿用已有的图标和标题样式。
            let preview = if live && unsafe { IsWindowVisible(win.hwnd as HWND) == 0 } {
                None
            } else {
                old.iter()
                    .position(|p| p.key == key)
                    .map(|j| old.swap_remove(j))
                    .or_else(|| {
                        if host.is_null() {
                            None
                        } else {
                            Preview::new(host, key)
                        }
                    })
            };
            for (size, color) in [(8., 0x09000000), (5., 0x19000000), (3., 0x30000000)] {
                c.card_stroke(&edge, size, color);
            }
            if let Some(mut p) = preview
                && p.place(host, dest, parts)
            {
                c.card_surface(&edge);
                deck.previews.push(p);
            } else {
                c.card_fill(&edge, 0xff313c50);
                let room = bottom - top;
                if room >= 32 {
                    c.label(
                        r(
                            b.x + 18,
                            top + if room >= 56 { 10 } else { (room - 19) / 2 },
                            b.w - 25,
                            19,
                        ),
                        &app.title,
                        11,
                        WHITE,
                        1,
                        true,
                    );
                }
                if room >= 56 {
                    c.label(
                        r(b.x + 12, top + 29, b.w - 24, 18),
                        &win.title,
                        10,
                        MUTED,
                        1,
                        false,
                    );
                }
            }
            let line = if down {
                0xffffffff
            } else if hot {
                0xefffffff
            } else if active {
                0xff91cbff
            } else {
                0x7ce7f0ff
            };
            c.card_stroke(&edge, if active || hot { 1.75 } else { 0.9 }, line);
            rows.push((key, b));
            if bottom - top < 28 {
                continue;
            }
            let badge_y = (bottom - 19).max(top);
            let badge = r((b.x - 7).max(2), badge_y, 25, 25);
            deck.badges.push((key, badge));
            c.fill(
                r(badge.x - 1, badge.y, badge.w + 2, badge.h + 2),
                9,
                0x56000000,
            );
            c.gradient(badge, 8, 0xf6445266, 0xfa192030);
            c.icon(
                &mut self.images,
                &self.data,
                app,
                r(badge.x + 2, badge.y + 2, 21, 21),
                Blank,
            );
        }
        drop(old);
        if let Some(hot) = deck.hot
            && !rows.iter().any(|&(key, _)| key == hot)
        {
            deck.focus(None);
            deck.wheel_anchor = None;
        }
        deck.layout = rows;
        c
    }
    pub(crate) fn advance_cards(&mut self) {
        if self.console.cards.advance(Instant::now(), false) {
            self.draw_cards();
        }
    }
    pub(crate) fn draw_cards(&mut self) {
        let Some(area) = self.console.side_area else {
            return;
        };
        if self.side.is_null() || area.w <= 0 || area.h <= 0 {
            return;
        }
        let c = self.card_canvas(area, true);
        if let Some(mut frame) = c.freeze(&[], true) {
            frame.draw(self.side, area);
            let deck = &mut self.console.cards;
            let rows = std::mem::take(&mut deck.layout);
            deck.arrange(self.side, area, self.scale, &rows);
            deck.layout = rows;
        }
    }
    #[cfg(feature = "dev-preview")]
    pub(crate) fn card_preview(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        let area = r(
            0,
            0,
            (SIDE_WIDTH as f64 * self.scale).round() as i32,
            self.work.h,
        );
        self.card_canvas(area, false)
            .freeze(&[], true)
            .ok_or_else(std::io::Error::last_os_error)?
            .png(path)?;
        if let Some(&key) = self.console.cards.keys.get(self.console.cards.center) {
            self.console.cards.focus(Some(key));
            self.console.cards.advance(Instant::now(), true);
            self.card_canvas(area, false)
                .freeze(&[], true)
                .ok_or_else(std::io::Error::last_os_error)?
                .png(&path.with_file_name("Left-AppBar-Hover.png"))?;
        }
        Ok(())
    }
}

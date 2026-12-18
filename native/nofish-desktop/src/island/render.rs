use super::*;
impl Desk {
    pub fn island_surface(&self) -> Option<(R, Frame)> {
        let (area, scale, h) = self.island_geometry();
        let kind = if self.isle.page.is_some() {
            EXPANDED
        } else {
            LAYER
        };
        let radius = if kind == EXPANDED { 24. } else { h as f64 / 2. }
            * f64::from(self.options.value(&self.data.settings, IslandRound))
            / 100.;
        let mut glass = wallpaper::glass(&self.data, kind);
        if let Some(percent) = self.options.preview(Opacity(kind)) {
            glass.1 = f64::from(percent) / 100.;
        }
        let mut c = Canvas::with_glass(area, scale, &self.data, kind, radius, glass);
        let w = c.width;
        let mid = h / 2;
        let font = (h * 2 / 5).clamp(13, 17);
        let (hour, minute) = self.island_time;
        let mut eye_center = None;
        for (slot, x, width) in slots(w, self.isle.show_summary()) {
            let b = r(x, 0, width, h);
            let cx = x + width / 2;
            if self.isle.page == Some(slot) {
                c.fill(r(x, 3, width, h - 6), 12, 0x36ffffff);
            }
            match slot {
                Eyes => eye_center = Some(cx),
                Preview => {
                    let preview = self.isle.feed.preview();
                    let summary = match preview {
                        Some(row) if width < 112 => row.body.clone(),
                        Some(row) if row.wechat => format!("{} · {}", row.title, row.body),
                        Some(row) => format!("Codex · {}", row.body),
                        None => "暂无未读消息".to_owned(),
                    };
                    c.label(
                        r(x + 7, 0, width - 12, h),
                        &summary,
                        if width < 100 { 12 } else { 13 },
                        if preview.is_some() { WHITE } else { PALE },
                        0,
                        false,
                    );
                }
                Time => c.label(b, &format!("{hour:02}:{minute:02}"), font, WHITE, 1, true),
                Weather => {
                    if let Some(f) = &self.isle.weather.now {
                        if width > 36 {
                            c.weather_icon(r(x, 0, 24, h), f.code, font + 2, true);
                            c.label(
                                r(x + 23, 0, width - 23, h),
                                &format!("{}°", f.temp),
                                font,
                                WHITE,
                                1,
                                true,
                            );
                        } else {
                            c.weather_icon(b, f.code, font + 2, true);
                        }
                    } else {
                        c.glyph(b, '\u{e753}', font, WHITE);
                    }
                }
                _ => {
                    let glyph = match slot {
                        Alerts => '\u{ea8f}',
                        Codex => '\u{e950}',
                        Gear => '\u{e713}',
                        _ => unreachable!(),
                    };
                    c.glyph(b, glyph, font, WHITE);
                    if (slot == Alerts && self.isle.feed.has_unread())
                        || (slot == Codex && self.isle.feed.sessions.iter().any(|r| r.active))
                    {
                        c.fill(
                            r(cx + 6, mid - 11, 6, 6),
                            3,
                            if slot == Alerts {
                                0xffff8178
                            } else {
                                0xff77edac
                            },
                        );
                    }
                }
            }
        }
        if self.isle.page.is_some() {
            c.adaptive_text = self.isle.page == Some(Weather);
            self.isle.draw(&mut c, h);
        }
        let mut frame = c.freeze(&[], false)?;
        if let Some(cx) = eye_center {
            let brightness = self
                .options
                .value(&self.data.settings, settings::Range::EyeBrightness)
                as u32;
            let rgb = eye_rgb(&self.data);
            let mut color = 0xff000000;
            for shift in [0, 8, 16] {
                color |= (((rgb >> shift) & 255) * brightness / 100) << shift;
            }
            frame.eyes(cx, h, color, self.isle.look);
        }
        Some((area, frame))
    }
}

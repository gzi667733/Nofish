use super::*;

// 在现有玻璃表面均匀取样，整页共用一种字色，避免同一行的文字深浅不一。
fn glass_text_style(pixels: &[[u8; 4]], width: usize) -> (bool, f32) {
    let height = pixels.len() / width;
    let (mut light, mut dark, mut opaque) = (0, 0, 0);
    const GRID: usize = 16;
    for row in 0..GRID {
        let y = (2 * row + 1) * height / (2 * GRID);
        for col in 0..GRID {
            let x = (2 * col + 1) * width / (2 * GRID);
            let [b, g, r, a] = pixels[y * width + x];
            if a < 210 {
                continue;
            }
            let luma = (54 * r as u32 + 183 * g as u32 + 19 * b as u32) >> 8;
            light += usize::from(luma > 145);
            dark += usize::from(luma < 85);
            opaque += 1;
        }
    }
    if opaque < GRID * GRID / 2 {
        // 透明区域背后的应用不可知，白字搭配较深的字影。
        (false, 1.)
    } else if light * 10 > opaque * 9 {
        (true, 0.)
    } else if dark * 10 > opaque * 9 {
        (false, 0.)
    } else {
        (false, 0.53)
    }
}

impl Canvas {
    pub(super) fn glass_text_shadow(&mut self) -> f32 {
        let width = self.w as usize;
        let (dark_ink, strength) = glass_text_style(self.background().as_chunks::<4>().0, width);
        if dark_ink {
            for label in &mut self.labels {
                label.color = if label.color == WHITE {
                    0xff101d31
                } else {
                    INK
                };
            }
        }
        strength
    }

    pub(crate) fn input(&mut self, b: R, value: &str, placeholder: &str, color: u32) {
        if b.w < 6 || b.h < 1 {
            return;
        }
        let mut label = typography::Label {
            rect: b,
            text: value.encode_utf16().collect(),
            family: self.ui_font.into(),
            size: 14.,
            color,
            align: 0,
            bold: false,
        };
        let mut stops = if value.is_empty() {
            vec![0]
        } else {
            typography::stops(&label, value)
        };
        let pos = self.cursor.unwrap_or(stops.len() - 1).min(stops.len() - 1);
        let mut start = 0;
        while start < pos && stops[pos] - stops[start] > b.w - 5 {
            start += 1;
        }
        let origin = b.x - stops[start];
        for x in &mut stops {
            *x += origin;
        }
        if value.is_empty() {
            self.label(
                r(b.x + 4, b.y, b.w - 4, b.h),
                placeholder,
                14,
                color,
                0,
                false,
            );
        } else {
            let mut end = stops.len() - 1;
            while end > pos && stops[end] > b.x + b.w - 2 {
                end -= 1;
            }
            label.text = value
                .chars()
                .skip(start)
                .take(end - start)
                .collect::<String>()
                .encode_utf16()
                .collect();
            if !label.text.is_empty() {
                self.labels.push(label);
            }
        }
        let px = |n: i32| (n as f32 * self.scale).round() as i32;
        let x = px(stops[pos] + 1).clamp(0, self.w - 1);
        let y = px(b.y + b.h / 2 - 9).clamp(0, self.h - 1);
        let rect = r(
            x,
            y,
            px(1).max(2).min(self.w - x),
            px(18).max(1).min(self.h - y),
        );
        self.input = Some(input::Input {
            stops,
            rect,
            color: color | 0xff000000,
            visible: false,
            under: Vec::new(),
        });
    }
    pub fn label(&mut self, b: R, s: &str, size: i32, col: u32, align: i32, bold: bool) {
        self.write(b, s, self.ui_font, size, col, align, bold)
    }
    pub fn glyph(&mut self, b: R, c: char, size: i32, col: u32) {
        self.write(b, &c.to_string(), SYMBOL, size, col, 1, false)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn write(
        &mut self,
        b: R,
        s: &str,
        family: &str,
        size: i32,
        col: u32,
        align: i32,
        bold: bool,
    ) {
        if s.is_empty() || b.w < 1 {
            return;
        }
        self.labels.push(typography::Label {
            rect: b,
            text: s.encode_utf16().collect(),
            family: family.into(),
            size: size as f32,
            color: col,
            align,
            bold,
        });
    }
    pub(super) fn fallback(&self, l: &typography::Label) {
        unsafe {
            let (b, col, align) = (l.rect, l.color, l.align);
            let mut fam = null_mut();
            let mut font = null_mut();
            if GdipCreateFontFamilyFromName(wide(&l.family).as_ptr(), null_mut(), &mut fam) != 0 {
                GdipGetGenericFontFamilySansSerif(&mut fam);
            }
            GdipCreateFont(fam, l.size, l.bold as i32, UnitPixel, &mut font);
            GdipDeleteFontFamily(fam);
            let mut fmt = null_mut();
            GdipCreateStringFormat(0x1000, 0, &mut fmt);
            GdipSetStringFormatAlign(fmt, align);
            GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
            GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
            let mut brush = null_mut();
            GdipCreateSolidFill(col, &mut brush);
            let string = &l.text;
            GdipDrawString(
                self.g,
                string.as_ptr(),
                string.len() as i32,
                font,
                &RectF {
                    X: b.x as f32,
                    Y: b.y as f32,
                    Width: b.w as f32,
                    Height: b.h as f32,
                },
                fmt,
                brush.cast(),
            );
            GdipDeleteFont(font);
            GdipDeleteStringFormat(fmt);
            GdipDeleteBrush(brush.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_text_follows_luminance_and_handles_transparency() {
        let style = |px| glass_text_style(&[px; 16 * 16], 16);
        assert_eq!(style([253, 246, 249, 255]), (true, 0.));
        assert_eq!(style([27, 22, 14, 255]), (false, 0.));
        let transparent = style([0, 0, 0, 0]);
        assert!(!transparent.0 && transparent.1 > 0.);
        let mut mixed = [[255; 4]; 16 * 16];
        mixed[..128].fill([0, 0, 0, 255]);
        let (dark_ink, shadow) = glass_text_style(&mixed, 16);
        assert!(!dark_ink && shadow > 0. && shadow < transparent.1);
    }
}

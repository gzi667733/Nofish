use super::*;
impl Frame {
    // Keep the background beneath the eyes, including any translucent edge.
    // 眼睛移动不重绘文字和壁纸。
    pub fn eyes(&mut self, cx: i32, h: i32, color: u32, offset: (f32, f32)) {
        let scale = self.scale;
        let start = (((cx - 17) as f32 * scale).floor() as i32).max(0);
        let end = (((cx + 17) as f32 * scale).ceil() as i32).min(self.w);
        let height = ((h as f32 * scale).round() as i32).min(self.h);
        if end <= start || height <= 0 {
            return;
        }
        let rect = r(start, 0, end - start, height);
        let stride = self.w as usize * 4;
        let mut base = Vec::with_capacity((rect.w * height * 4) as usize);
        let bits =
            unsafe { std::slice::from_raw_parts(self.surface.bits, stride * height as usize) };
        for row in bits.chunks_exact(stride) {
            base.extend_from_slice(&row[start as usize * 4..end as usize * 4]);
        }
        self.eyes = Some(EyesPatch {
            rect,
            base,
            cx: cx as f32,
            cy: h as f32 / 2.,
            height: (h as f32 * 0.35).clamp(10., 16.),
            color,
            look: offset,
        });
        self.paint_eyes();
    }
    pub fn gaze(&mut self, rect: R, cursor: POINT) -> Option<(f32, f32)> {
        let p = self.eyes.as_mut()?;
        let dx = (cursor.x - rect.x) as f32 / self.scale - p.cx;
        let dy = (cursor.y - rect.y) as f32 / self.scale - p.cy;
        let distance = dx.hypot(dy).max(48.);
        let step = |from: f32, to: f32| {
            let goal = (to * 4.).round() / 4.;
            if (goal - from).abs() < 0.055 {
                goal
            } else {
                from + (goal - from) * 0.48
            }
        };
        let look = (
            step(p.look.0, dx / distance * 4.),
            step(p.look.1, dy / distance * 3.),
        );
        if look == p.look {
            return None;
        }
        p.look = look;
        self.paint_eyes();
        Some(look)
    }
    fn paint_eyes(&mut self) {
        let Some(p) = &self.eyes else {
            return;
        };
        let b = p.rect;
        let stride = self.w as usize * 4;
        unsafe {
            GdiFlush();
        }
        let bits =
            unsafe { std::slice::from_raw_parts_mut(self.surface.bits, stride * self.h as usize) };
        let col = p.color.to_le_bytes();
        for y in 0..b.h {
            let py = ((y as f32 + 0.5) / self.scale - p.cy - p.look.1).abs();
            let dy = (py - (p.height - 7.) / 2.).max(0.);
            for x in 0..b.w {
                let dx = (((b.x + x) as f32 + 0.5) / self.scale - p.cx - p.look.0).abs() - 7.5;
                let alpha = ((3.5 - dx.hypot(dy)) * self.scale + 0.5).clamp(0., 1.);
                let pos = y as usize * stride + (x + b.x) as usize * 4;
                let base = ((y * b.w + x) * 4) as usize;
                for (ch, value) in col.iter().enumerate() {
                    let old = p.base[base + ch] as f32;
                    bits[pos + ch] = (old + (*value as f32 - old) * alpha).round() as u8;
                }
            }
        }
        if self.dirty.is_none() {
            self.dirty = Some(RECT {
                left: b.x,
                top: 0,
                right: b.x + b.w,
                bottom: b.h,
            });
        }
    }
    // The text field isn't a hover cell. Only touch the caret stripe on a blink.
    pub(crate) fn caret(&mut self, visible: bool) {
        let Some(input) = self.input.as_mut() else {
            return;
        };
        if visible == input.visible {
            return;
        }
        input.visible = visible;
        let b = input.rect;
        let row = b.w as usize * 4;
        let stride = self.w as usize * 4;
        let bits = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.surface.bits, stride * self.h as usize)
        };
        if visible {
            input.under.clear();
        }
        for y in 0..b.h as usize {
            let offset = (b.y as usize + y) * stride + b.x as usize * 4;
            let line = &mut bits[offset..offset + row];
            if visible {
                input.under.extend_from_slice(line);
                for px in line.as_chunks_mut::<4>().0 {
                    px.copy_from_slice(&input.color.to_le_bytes());
                }
            } else {
                line.copy_from_slice(&input.under[y * row..(y + 1) * row]);
            }
        }
        self.dirty.get_or_insert(RECT {
            left: b.x,
            top: b.y,
            right: b.x + b.w,
            bottom: b.y + b.h,
        });
    }
    pub fn draw(&mut self, hwnd: HWND, rect: R) {
        let Some(dirty) = self.dirty.take() else {
            return;
        };
        let top = self.band.as_ref().map_or(0, |b| b.top);
        self.present_region(hwnd, r(rect.x, rect.y - top, self.w, self.h), dirty);
    }
    // Blend only cached, premultiplied pixels. Clip the content as it slides
    // out of sight, keeping text and icons at their original resolution.
    pub(crate) fn draw_fold(
        &mut self,
        hwnd: HWND,
        area: R,
        from: &Frame,
        to: &Frame,
        progress: f32,
    ) {
        debug_assert!(area.w <= self.w && area.h <= self.h);
        unsafe {
            GdiFlush();
            std::ptr::write_bytes(self.surface.bits, 0, self.w as usize * area.h as usize * 4);
            for (source, opacity) in [(from, 1. - progress), (to, progress)] {
                let w = area.w.min(source.w);
                let h = area.h.min(source.h);
                let alpha = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: (opacity * 255.).round() as u8,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                if source.bar {
                    let mix = |a: i32, b: i32| a + ((b - a) as f32 * progress).round() as i32;
                    let left = mix(from.icon_end(), to.icon_end());
                    let right = mix(from.status_width(), to.status_width());
                    self.blend_bar(source, area, alpha, left, right);
                    continue;
                }
                GdiAlphaBlend(
                    self.surface.dc,
                    (area.w - w) / 2,
                    0,
                    w,
                    h,
                    source.surface.dc,
                    (source.w - w) / 2,
                    (source.h - h).min(h / 2),
                    w,
                    h,
                    alpha,
                );
            }
        }
        if from.bar {
            self.moving_icons(from, to, area, progress);
        }
        self.present_region(
            hwnd,
            area,
            RECT {
                left: 0,
                top: 0,
                right: area.w,
                bottom: area.h,
            },
        );
    }
    fn present_region(&self, hwnd: HWND, rect: R, dirty: RECT) {
        let dst = POINT {
            x: rect.x,
            y: rect.y,
        };
        let src = POINT::default();
        let size = SIZE {
            cx: rect.w,
            cy: rect.h,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &dst,
                psize: &size,
                hdcSrc: self.surface.dc,
                pptSrc: &src,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty,
                ..Default::default()
            };
            if UpdateLayeredWindowIndirect(hwnd, &info) == 0 {
                UpdateLayeredWindow(
                    hwnd,
                    null_mut(),
                    &dst,
                    &size,
                    self.surface.dc,
                    &src,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
            }
        }
    }
    // The hidden line already contains the eye-coloured gradient. Scale only
    // premultiplied RGB, keeping the black centre, alpha and hit area intact.
    pub(crate) fn shade_line(&mut self, original: &[u8], level: u8) {
        let len = self.w as usize * self.h as usize * 4;
        assert_eq!(original.len(), len);
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.surface.bits, len)
        };
        for (dst, src) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(original.as_chunks::<4>().0)
        {
            if src[0] | src[1] | src[2] == 0 {
                continue;
            }
            for channel in 0..3 {
                dst[channel] = ((src[channel] as u16 * level as u16 + 127) / 255) as u8;
            }
        }
        self.dirty = Some(RECT {
            left: 0,
            top: 0,
            right: self.w,
            bottom: self.h,
        });
    }
    pub fn snapshot_pixels(&self) -> Vec<u8> {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.surface.bits, (self.w * self.h) as usize * 4).to_vec()
        }
    }
    #[cfg(any(test, feature = "dev-preview"))]
    pub fn png(&self, p: &std::path::Path) -> std::io::Result<()> {
        let mut rgba = self.snapshot_pixels();
        for c in rgba.as_chunks_mut::<4>().0 {
            c.swap(0, 2);
            if c[3] != 0 && c[3] < 255 {
                for k in 0..3 {
                    c[k] = (c[k] as u32 * 255 / c[3] as u32).min(255) as u8;
                }
            }
        }
        let mut enc = png::Encoder::new(std::fs::File::create(p)?, self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgba)?;
        std::result::Result::Ok(())
    }
}

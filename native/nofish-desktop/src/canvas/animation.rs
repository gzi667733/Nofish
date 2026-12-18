use super::*;
impl IconBand {
    // 分层窗口中透明度为零的像素会把鼠标交给下层窗口。只补图标行内的空像素，
    // 图标之间、镂空处和分隔线附近都持续收到移动消息，不改变原有的点击分区。
    fn keep_pointer(row: &mut [u8], left: usize, right: usize) {
        if left >= right {
            return;
        }
        for alpha in row[4 * left..4 * right].iter_mut().skip(3).step_by(4) {
            *alpha = (*alpha).max(1);
        }
    }

    // 只覆盖图标实际上抬或下移到的范围，其余预留空间继续允许鼠标穿透。
    fn pad_hits(&self, bits: &mut [u8], stride: usize, scale: f64) {
        let height = (self.base.len() / (self.width as usize * 4)) as i32;
        let total = (bits.len() / stride) as i32;
        for slot in &self.slots {
            if slot.zoom <= 1. {
                continue;
            }
            let cy = slot.b.y as f64 + slot.b.h as f64 / 2. + slot.dy;
            let radius = slot.radius();
            let (start, end) = if self.top > 0 {
                (
                    (self.top + ((cy - radius) * scale).floor() as i32).max(0),
                    self.top,
                )
            } else {
                (height, (((cy + radius) * scale).ceil() as i32).min(total))
            };
            if start >= end {
                continue;
            }
            let center = slot.centre() + slot.dx;
            let left = (((center - radius) * scale).floor() as i32).clamp(0, self.width) as usize;
            let right = (((center + radius) * scale).ceil() as i32).clamp(0, self.width) as usize;
            for y in start..end {
                let offset = y as usize * stride;
                Self::keep_pointer(&mut bits[offset..offset + stride], left, right);
            }
        }
    }

    // Keep hairlines between the moving edges and fade them when the gap closes.
    fn separators(&self, cells: &[Cell], pixels: &mut [u8], stride: usize, scale: f64) {
        for (i, (s, c)) in self.slots.iter().zip(cells).enumerate() {
            let Some((b, opacity)) = c.separator else {
                continue;
            };
            let left = s.centre() + s.dx + s.radius();
            let right = self
                .slots
                .get(i + 1)
                .map_or(self.width as f64 / scale, |n| {
                    n.centre() + n.dx - n.radius()
                });
            let alpha = opacity as f64 * ((right - left - 2.) / 6.).clamp(0., 1.);
            let x = if right - left <= 8. {
                (left + right) * 0.5
            } else {
                (b.x as f64 + 0.5).clamp(left + 4., right - 4.)
            };
            let start = (x - 0.5) * scale;
            let end = start + scale;
            let y0 = self.top as usize + (b.y as f64 * scale).round() as usize;
            let h = (b.h as f64 * scale).round() as usize;
            for col in start.floor() as usize..(end.ceil() as usize).min(self.width as usize) {
                let weight = end.min(col as f64 + 1.) - start.max(col as f64);
                let a = (alpha * weight).round() as u32;
                for row in pixels.chunks_exact_mut(stride).skip(y0).take(h) {
                    for value in &mut row[4 * col..4 * col + 4] {
                        *value = (a + (*value as u32 * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        }
    }
    fn layout(&mut self, cells: &[Cell], motion: &motion::Motion, scale: f32) -> bool {
        if self
            .slots
            .iter()
            .zip(cells)
            .all(|(s, c)| s.zoom == motion.scale(c.index))
        {
            return false;
        }
        let right = self.width as f64 / scale as f64 - 1.;
        let mut total = 0.;
        let mut growth = 0.;
        for (s, c) in self.slots.iter_mut().zip(cells) {
            s.zoom = if c.icon.is_some() {
                motion.scale(c.index)
            } else {
                1.
            };
            total += s.b.w as f64 + 2.;
            growth += s.growth().max(0.);
        }
        // Dense layouts can have less free space than the full wave requires.
        if growth > 0. && total + growth > right {
            let factor = ((right - total) / growth).clamp(0., 1.) as f32;
            for s in &mut self.slots {
                if s.zoom > 1. {
                    s.zoom = 1. + (s.zoom - 1.) * factor;
                }
            }
        }
        let mut edge = 1.;
        for i in 0..self.slots.len() {
            let prev = if i > 0 {
                self.slots[i - 1].growth()
            } else {
                0.
            };
            let next = self.slots.get(i + 1).map_or(0., Slot::growth);
            let s = &mut self.slots[i];
            let push = (prev - next) * 0.48;
            s.dx = push.max(edge + s.radius() - s.centre());
            edge = s.centre() + s.dx + s.radius() + 2.;
            let lift = s.growth().max(0.) * 0.68;
            s.dy = if self.top > 0 { -lift } else { lift };
        }
        edge = right;
        for s in self.slots.iter_mut().rev() {
            s.dx = s.dx.min(edge - s.radius() - s.centre());
            edge = s.centre() + s.dx - s.radius() - 2.;
        }
        true
    }
}
impl Frame {
    fn prepare_band(&mut self, d: &Desk) -> Option<IconBand> {
        let slots: Vec<_> = self
            .cells
            .iter()
            .take_while(|c| motion::magnifiable(c.action))
            .map(|c| {
                let b = c.icon.as_ref().map_or(c.bounds, |(b, _)| *b);
                Slot {
                    b,
                    zoom: 0.,
                    dx: 0.,
                    dy: 0.,
                }
            })
            .collect();
        let size = slots.iter().map(|s| s.b.h).max()?;
        let extra = ((size as f32 * 0.76 + 2.) * self.scale).ceil() as i32;
        let top = if d.bar.y - d.work.y >= extra {
            extra
        } else {
            0
        };
        let end = self.cells[slots.len() - 1].area;
        let width = self
            .cells
            .get(slots.len())
            .map_or(self.w, |c| c.area.x)
            .min(end.x + end.w + (12. * self.scale).round() as i32)
            .min(self.w);
        let expanded = Surface::new(self.w, self.h + extra)?;
        let stride = self.w as usize * 4;
        let row = width as usize * 4;
        let mut base = Vec::with_capacity(row * self.h as usize);
        unsafe {
            let len = stride * self.h as usize;
            std::ptr::write_bytes(expanded.bits, 0, stride * (self.h + extra) as usize);
            std::ptr::copy_nonoverlapping(
                self.surface.bits,
                expanded.bits.add(stride * top as usize),
                len,
            );
            for pixels in std::slice::from_raw_parts(self.surface.bits, len).chunks_exact(stride) {
                base.extend_from_slice(&pixels[..row]);
            }
        }
        // 静止部分只在布局发生变化时生成一次，保留左右留白和状态区域原有行为。
        let left = self.cells[0].area.x.clamp(0, width) as usize;
        let right = (end.x + end.w).clamp(0, width) as usize;
        for line in base.chunks_exact_mut(row) {
            IconBand::keep_pointer(line, left, right);
        }
        self.surface = expanded;
        self.h += extra;
        self.dirty = Some(RECT {
            left: 0,
            top: 0,
            right: self.w,
            bottom: self.h,
        });
        Some(IconBand {
            top,
            width,
            base,
            slots,
        })
    }
    pub(crate) fn bar_hit(&self, x: f64, client_y: i32) -> (Option<Action>, i32) {
        let Some(band) = &self.band else {
            return (None, client_y);
        };
        let y = client_y - band.top;
        for (slot, cell) in band.slots.iter().zip(&self.cells) {
            if cell.icon.is_some()
                && (x - slot.centre() - slot.dx).abs() <= slot.radius()
                && (y as f64 / self.scale as f64 - slot.b.y as f64 - slot.b.h as f64 / 2. - slot.dy)
                    .abs()
                    <= slot.radius()
            {
                return (Some(cell.action), y);
            }
        }
        (None, y)
    }
    pub fn paint(&mut self, d: &mut Desk, dt: f32, snap: bool) -> bool {
        let mut moving = false;
        let hover = if self.bar {
            d.motion.bar
        } else {
            d.motion.popup
        };
        let stride = self.w as usize * 4;
        // The DIB stays selected into our private DC and is accessed on the UI thread only.
        unsafe {
            GdiFlush();
        }
        if self.bar && self.band.is_none() && d.enhanced() {
            self.band = self.prepare_band(d);
        }
        let bits =
            unsafe { std::slice::from_raw_parts_mut(self.surface.bits, stride * self.h as usize) };
        let (top, count) = if let Some(band) = &mut self.band {
            if band.layout(&self.cells, &d.motion, self.scale) {
                let row = band.width as usize * 4;
                for (y, line) in bits.chunks_exact_mut(stride).enumerate() {
                    let index = y.wrapping_sub(band.top as usize);
                    if index < band.base.len() / row {
                        line[..row].copy_from_slice(&band.base[index * row..(index + 1) * row]);
                    } else {
                        line[..row].fill(0);
                    }
                }
                band.pad_hits(bits, stride, self.scale as f64);
                band.separators(&self.cells, bits, stride, self.scale as f64);
                let region = r(0, -band.top, self.w, self.h);
                for (s, c) in band.slots.iter().zip(&self.cells) {
                    if let Some((b, img)) = &c.icon {
                        img.paint_shifted(bits, region, *b, self.scale, s.zoom, (s.dx, s.dy));
                    }
                }
                self.dirty.get_or_insert(RECT {
                    left: 0,
                    top: 0,
                    right: band.width,
                    bottom: self.h,
                });
            }
            (band.top, band.slots.len())
        } else {
            (0, 0)
        };
        let bits = &mut bits[top as usize * stride..];
        for cell in &mut self.cells[count..] {
            let b = cell.bounds;
            let action = cell.action;
            let tile = self.bar && cell.icon.is_some() && !matches!(action, Running(_));
            let (zoom, alpha) = if tile {
                (d.motion.scale(cell.index), d.motion.glow(cell.index))
            } else {
                moving |= motion::fade(&mut cell.hot, hover == action, dt, snap);
                moving |= motion::fade(&mut cell.down, d.pressed == action, dt, snap);
                let strength = if matches!(action, TrayApp(_)) {
                    48.
                } else {
                    25.
                };
                (
                    1. + 0.045 * cell.hot - 0.08 * cell.down,
                    (cell.hot * strength + cell.down * 18.).round() as u32,
                )
            };
            let state = Some((zoom, alpha));
            if cell.last == state || (cell.icon.is_none() && cell.last.is_none() && alpha == 0) {
                continue;
            }
            cell.last = state;
            let p = cell.area;
            let changed = RECT {
                left: p.x,
                top: p.y + top,
                right: p.x + p.w,
                bottom: p.y + p.h + top,
            };
            let dirty = self.dirty.get_or_insert(changed);
            dirty.left = dirty.left.min(changed.left);
            dirty.top = dirty.top.min(changed.top);
            dirty.right = dirty.right.max(changed.right);
            dirty.bottom = dirty.bottom.max(changed.bottom);
            let row = p.w as usize * 4;
            let start = p.y as usize * stride + p.x as usize * 4;
            if cell.base.is_empty() {
                cell.base.reserve_exact(row * p.h as usize);
                for y in 0..p.h as usize {
                    let i = start + y * stride;
                    cell.base.extend_from_slice(&bits[i..i + row]);
                }
            }
            let mut pixels = cell.base.clone();
            if alpha > 0 {
                let mut patch = Canvas::from_pixels(
                    p,
                    self.scale as f64,
                    typography::selected(&d.data),
                    pixels,
                    None,
                );
                unsafe {
                    GdipTranslateWorldTransform(
                        patch.g,
                        -(p.x as f32) / self.scale,
                        -(p.y as f32) / self.scale,
                        MatrixOrderPrepend,
                    );
                }
                if tile {
                    patch.press_light(b, alpha);
                } else {
                    let color = if matches!(action, Network | Blue | Mute | GameMode) {
                        0x3264aa
                    } else {
                        0xffffff
                    };
                    patch.gradient(
                        b,
                        if matches!(action, Network | Blue) {
                            22
                        } else {
                            13
                        },
                        alpha << 24 | color,
                        (alpha * 2 / 3) << 24 | color,
                    );
                }
                unsafe {
                    GdipFlush(patch.g, FlushIntentionSync);
                }
                pixels = std::mem::take(&mut patch.pixels);
            }
            if let Some((icon, image)) = &cell.icon {
                image.paint(&mut pixels, p, *icon, self.scale, zoom);
            }
            for (y, src) in pixels.chunks_exact(row).enumerate() {
                let i = start + y * stride;
                bits[i..i + row].copy_from_slice(src);
            }
            if cell.icon.is_none() && alpha == 0 {
                cell.base = vec![];
                cell.last = None;
            }
        }
        moving
    }
}

//! Composite the two cached glass surfaces and draw each moving icon only once.
use super::*;

impl Frame {
    pub(crate) fn restore_bar_background(&mut self) {
        let stride = self.w as usize * 4;
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.surface.bits, stride * self.h as usize)
        };
        if let Some(band) = &self.band {
            let n = band.width as usize * 4;
            if n > 0 {
                for (row, src) in pixels
                    .chunks_exact_mut(stride)
                    .skip(band.top as usize)
                    .zip(band.base.chunks_exact(n))
                {
                    row[..n].copy_from_slice(src);
                }
            }
        } else {
            for c in &self.cells {
                let n = c.area.w as usize * 4;
                let start = c.area.y as usize * stride + c.area.x as usize * 4;
                for (row, src) in pixels[start..]
                    .chunks_mut(stride)
                    .zip(c.base.chunks_exact(n))
                {
                    row[..n].copy_from_slice(src);
                }
            }
        }
    }

    pub(super) fn moving_icons(&mut self, from: &Frame, to: &Frame, area: R, progress: f32) {
        let surface = r(0, 0, self.w, area.h);
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.surface.bits, self.w as usize * area.h as usize * 4)
        };
        let mix = |a: f64, b: f64| a + (b - a) * f64::from(progress);
        let centre = |b: R, scale: f32| (b.x as f64 + b.w as f64 / 2.) * f64::from(scale);
        for cell in &to.cells {
            let Some((end, icon)) = &cell.icon else {
                continue;
            };
            let (x, size) = from
                .cells
                .get(cell.index)
                .filter(|old| old.action == cell.action)
                .and_then(|old| old.icon.as_ref())
                .map_or((centre(*end, to.scale), 0.), |(b, _)| {
                    (centre(*b, from.scale), b.w as f32 * from.scale)
                });
            let width = size + (end.w as f32 * to.scale - size) * progress;
            if width < 1. {
                continue;
            }
            let shift = (
                mix(x, centre(*end, to.scale)) - 0.5,
                (area.h - 1) as f64 / 2.,
            );
            icon.paint_shifted(pixels, surface, r(0, 0, 1, 1), 1., width, shift);
        }
    }
    pub(super) fn status_width(&self) -> i32 {
        self.cells
            .iter()
            .find(|c| c.action == Go(Center))
            .map_or((10. * self.scale) as i32, |c| {
                self.w - c.area.x + (3. * self.scale).round() as i32
            })
            .clamp(1, self.w)
    }
    pub(super) fn icon_end(&self) -> i32 {
        let limit = self.w - self.status_width();
        self.cells
            .iter()
            .take_while(|c| motion::magnifiable(c.action) || matches!(c.action, MoreRunning(_)))
            .last()
            .map_or((12. * self.scale) as i32, |c| c.area.x + c.area.w)
            .min((limit - 1).max(0))
    }
    // Align the icon rows before blending, with a separate, native-size
    // status block on the right. Only the gap takes up the extra width.
    pub(super) unsafe fn blend_bar(
        &self,
        source: &Frame,
        area: R,
        alpha: BLENDFUNCTION,
        left: i32,
        right: i32,
    ) {
        let top = source.band.as_ref().map_or(0, |b| b.top);
        let height = source.h - top;
        let end = source.icon_end();
        let status = source.status_width();
        let draw = |dst: R, src: R| {
            if dst.w > 0 && src.w > 0 && dst.h > 0 && src.h > 0 {
                GdiAlphaBlend(
                    self.surface.dc,
                    dst.x,
                    dst.y,
                    dst.w,
                    dst.h,
                    source.surface.dc,
                    src.x,
                    top + src.y,
                    src.w,
                    src.h,
                    alpha,
                );
            }
        };
        draw(r(0, 0, left, area.h), r(0, 0, end, height));
        draw(
            r(left, 0, area.w - left - right, area.h),
            r(end, 0, source.w - end - status, height),
        );
        // Only resize the top and bottom margins around the clock and labels.
        let h = (area.h.min(height) - 6).max(1);
        let y = (area.h - h) / 2;
        let sy = (height - h) / 2;
        let status_band = |y, h, sy, sh| {
            draw(
                r(area.w - right, y, right, h),
                r(source.w - status, sy, status, sh),
            )
        };
        status_band(0, y, 0, sy);
        status_band(y, h, sy, h);
        status_band(y + h, area.h - y - h, sy + h, height - sy - h);
    }
}

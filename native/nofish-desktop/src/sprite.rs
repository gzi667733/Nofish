//! Resample premultiplied BGRA at a fixed physical centre. Quantizing a new
//! destination rectangle on every frame makes an otherwise smooth zoom wobble.
use super::R;
pub struct Sprite {
    pub pixels: Vec<u8>,
    pub w: usize,
    pub h: usize,
}

struct Axis {
    start: usize,
    spans: Vec<(usize, usize)>,
    taps: Vec<(usize, f32)>,
}
impl Axis {
    fn new(src: usize, limit: usize, centre: f64, extent: f64) -> Self {
        let left = centre - extent * 0.5;
        let step = src as f64 / extent;
        let width = step.max(1.);
        let start = ((left - 1.).floor() as usize).min(limit);
        let end = ((left + extent + 1.).ceil() as usize).min(limit);
        let mut spans = Vec::with_capacity(end - start);
        let mut taps = Vec::with_capacity(src + 2 * (end - start));
        for out in start..end {
            // Integrate the source area under each output pixel. At greater than
            // 1:1 magnification a one-texel footprint gives bilinear filtering.
            let mid = (out as f64 + 0.5 - left) * step;
            let (lo, hi) = (mid - 0.5 * width, mid + 0.5 * width);
            let begin = taps.len();
            for i in (lo.floor() as usize)..(hi.ceil() as usize).min(src) {
                let fraction = (hi.min(i as f64 + 1.) - lo.max(i as f64)) / width;
                taps.push((i, fraction as f32));
            }
            spans.push((begin, taps.len()));
        }
        Self { start, spans, taps }
    }
    fn weights(&self, index: usize) -> &[(usize, f32)] {
        let (start, end) = self.spans[index];
        &self.taps[start..end]
    }
}
impl Sprite {
    pub fn paint(&self, dst: &mut [u8], area: R, b: R, scale: f32, zoom: f32) {
        self.paint_shifted(dst, area, b, scale, zoom, (0., 0.));
    }
    pub fn paint_shifted(
        &self,
        dst: &mut [u8],
        area: R,
        b: R,
        scale: f32,
        zoom: f32,
        shift: (f64, f64),
    ) {
        let axis = |src, limit, pos: i32, size: i32, offset: i32, delta: f64| {
            let centre = (pos as f64 + size as f64 * 0.5 + delta) * scale as f64 - offset as f64;
            Axis::new(src, limit, centre, size as f64 * scale as f64 * zoom as f64)
        };
        let x = axis(self.w, area.w as usize, b.x, b.w, area.x, shift.0);
        let y = axis(self.h, area.h as usize, b.y, b.h, area.y, shift.1);
        // Reuse the last horizontal scanline across adjacent footprints.
        let mut line = vec![[0f32; 4]; x.spans.len()];
        let mut sum = vec![[0f32; 4]; x.spans.len()];
        let mut last = usize::MAX;
        for row in 0..y.spans.len() {
            sum.fill([0.; 4]);
            for &(sy, wy) in y.weights(row) {
                if sy != last {
                    let src = &self.pixels[sy * self.w * 4..(sy + 1) * self.w * 4];
                    let src = src.as_chunks::<4>().0;
                    for (i, out) in line.iter_mut().enumerate() {
                        *out = [0.; 4];
                        for &(sx, wx) in x.weights(i) {
                            let pixel = src[sx];
                            for k in 0..4 {
                                out[k] += pixel[k] as f32 * wx;
                            }
                        }
                    }
                    last = sy;
                }
                for (out, pixel) in sum.iter_mut().zip(&line) {
                    for k in 0..4 {
                        out[k] += pixel[k] * wy;
                    }
                }
            }
            let start = ((row + y.start) * area.w as usize + x.start) * 4;
            for (dst, src) in dst[start..start + sum.len() * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&sum)
            {
                if src[3] == 0. {
                    continue;
                }
                let bg = 1. - src[3] / 255.;
                for k in 0..4 {
                    dst[k] = (src[k] + bg * dst[k] as f32 + 0.5) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_both_edges_centred() {
        let mut sprite = Sprite {
            pixels: vec![0; 192 * 192 * 4],
            w: 192,
            h: 192,
        };
        for y in 0..192 {
            for x in (14..24).chain(168..178) {
                let i = (y * 192 + x) * 4;
                sprite.pixels[i..i + 4].fill(255);
            }
        }
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let mut prev = 0.;
            for f in 0..=60 {
                let zoom = 1. + 0.15 * f as f32 / 60.;
                let mut dst = vec![0; 128 * 128 * 4];
                let b = super::super::r(67, 12, 34, 34);
                let area = super::super::r((60. * scale) as i32, 0, 128, 128);
                sprite.paint(&mut dst, area, b, scale, zoom);
                let centre = 84. * scale - area.x as f32;
                let mut sum = [0.; 2];
                let mut weight = [0.; 2];
                let y = (29. * scale) as usize;
                for x in 0..128 {
                    let a = dst[(y * 128 + x) * 4 + 3] as f32;
                    let side = usize::from(x as f32 + 0.5 > centre);
                    sum[side] += (x as f32 + 0.5) * a;
                    weight[side] += a;
                }
                let left = sum[0] / weight[0];
                let right = sum[1] / weight[1];
                assert!(((left + right) * 0.5 - centre).abs() < 0.06);
                assert!(right - left >= prev - 0.005);
                prev = right - left;
            }
        }
    }
}

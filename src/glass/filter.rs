// SPDX-License-Identifier: AGPL-3.0-only
//! 桌面壁纸滤镜。饱和度权重、边界钳制参考 Kyant 的 AndroidLiquidGlass
//! (Copyright 2025 Kyant，Apache-2.0)。在 CPU 上使用降采样、高斯卷积和线性重建。
//! 修改与许可详见 docs/third-party/android-liquid-glass。

// 把 BGRA 的相邻通道拆到 4 个 16 位槽中（顺序为 BRGA）。
// 每步权重总和最多 256，最大累加值为 255 × 256 + 128，槽之间不会进位。
const MASK: u64 = 0x00ff_00ff_00ff_00ff;
const ONES: u64 = 0x0001_0001_0001_0001;

#[inline]
fn unpack(pixel: [u8; 4]) -> u64 {
    let x = u64::from(u32::from_le_bytes(pixel));
    (x | (x << 24)) & MASK
}

#[inline]
fn pack(v: u64) -> [u8; 4] {
    ((v | (v >> 24)) as u32).to_le_bytes()
}

#[inline]
fn mean(v: u64, bits: u32) -> u64 {
    if bits == 0 {
        return v;
    }
    ((v + (ONES << (bits - 1))) >> bits) & MASK
}

#[derive(Clone, Copy)]
struct BlurGrid {
    step: usize,
    radius: usize,
    variance: f64,
}

impl BlurGrid {
    fn new(sigma: f64) -> Self {
        let step = match sigma {
            s if s >= 32. => 16,
            s if s >= 12. => 8,
            s if s >= 5.5 => 4,
            s if s >= 1.6 => 2,
            _ => 1,
        };
        // 扣除像素块平均及双线性重建带来的方差，避免多次平滑使边缘过软。
        let area = (step * step) as f64;
        let variance = (sigma * sigma - (area - 1.) * 0.25).max(0.) / area;
        let radius = (3. * variance.sqrt()).ceil() as usize;
        Self {
            step,
            radius,
            variance,
        }
    }

    // 局部重算与整张壁纸使用同一采样原点，并为重建保留额外一个网格。
    fn span(self, first: usize, last: usize, limit: usize) -> (usize, usize) {
        let padding = self.radius + 1;
        let start = (first / self.step).saturating_sub(padding) * self.step;
        let end = ((last / self.step + 1 + padding) * self.step).min(limit);
        (start, end)
    }

    // 仅保存对称核的一侧，余数由中心权重吸收，纯色区域保持恒定。
    fn weights(self) -> Vec<u64> {
        if self.radius == 0 {
            return vec![256];
        }
        let density = |i: usize| (-((i * i) as f64) / (2. * self.variance)).exp();
        let norm = 256. / (1. + 2. * (1..=self.radius).map(density).sum::<f64>());
        let mut k = vec![0; self.radius + 1];
        let mut accum = 0.;
        let mut total = 0;
        for (i, weight) in k.iter_mut().enumerate().skip(1) {
            accum += norm * density(i);
            let rounded = accum.round() as u64;
            *weight = rounded - total;
            total = rounded;
        }
        k[0] = 256 - 2 * total;
        k
    }
}

pub(super) fn wallpaper_span(sigma: f64, first: i32, last: i32, limit: i32) -> (i32, i32) {
    if limit <= 0 {
        return (0, 0);
    }
    let lo = first.clamp(0, limit - 1);
    let hi = last.clamp(lo, limit - 1);
    let (start, end) =
        BlurGrid::new(sigma.clamp(0., 62.)).span(lo as usize, hi as usize, limit as usize);
    (start as i32, (end - start) as i32)
}

fn buffer(size: usize) -> Option<Vec<u64>> {
    let mut values = Vec::new();
    values.try_reserve_exact(size).ok()?;
    values.resize(size, 0);
    Some(values)
}

fn reduce<const N: usize>(src: &[[u8; 4]], width: usize, dst: &mut [u64]) {
    let columns = width.div_ceil(N);
    for (rows, block) in src.chunks(width * N).zip(dst.chunks_mut(columns)) {
        for row in rows.chunks_exact(width) {
            let (full, tail) = row.as_chunks::<N>();
            for (value, group) in block.iter_mut().zip(full) {
                *value += group.iter().map(|&p| unpack(p)).sum::<u64>();
            }
            if let Some(&last) = tail.last() {
                block[columns - 1] += tail.iter().map(|&p| unpack(p)).sum::<u64>()
                    + unpack(last) * (N - tail.len()) as u64;
            }
        }
        // 不足一个块的最后几行复制边界像素。
        for _ in rows.len() / width..N {
            let last = &rows[rows.len() - width..];
            for (i, value) in block.iter_mut().enumerate() {
                *value += (0..N)
                    .map(|j| unpack(last[(i * N + j).min(width - 1)]))
                    .sum::<u64>();
            }
        }
        for v in block {
            *v = mean(*v, (N * N).ilog2());
        }
    }
}

// 两次相同的一维卷积。写入时转置，第二次仍沿连续地址读取。
fn convolve(input: &[u64], output: &mut [u64], width: usize, kernel: &[u64], line: &mut [u64]) {
    let height = input.len() / width;
    let r = kernel.len() - 1;
    for (y, row) in input.chunks_exact(width).enumerate() {
        line[..r].fill(row[0]);
        line[r..r + width].copy_from_slice(row);
        line[r + width..width + 2 * r].fill(row[width - 1]);
        for (x, tap) in line[..width + 2 * r].windows(2 * r + 1).enumerate() {
            let mut sum = tap[r] * kernel[0];
            for (d, &q) in kernel.iter().enumerate().skip(1) {
                sum += (tap[r - d] + tap[r + d]) * q;
            }
            output[x * height + y] = mean(sum, 8);
        }
    }
}

struct Color {
    extra: i32,
    tint: u64,
}

impl Color {
    fn boost(&self, v: u64) -> u64 {
        let [b, g, r, a] = pack(v);
        let gray = (213 * r as i32 + 715 * g as i32 + 72 * b as i32 + 500) / 1000;
        let channel = |c: u8| {
            let n = c as i32;
            (n + (((n - gray) * self.extra + 512) >> 10)).clamp(0, 255) as u8
        };
        unpack([channel(b), channel(g), channel(r), a])
    }
    fn shade(&self, v: u64) -> u64 {
        const RGB: u64 = 0x0000_00ff_00ff_00ff;
        let gray = 0x0000_0017_0017_0017;
        mean((v & RGB) * (256 - self.tint) + gray * self.tint, 8) | (v & !RGB)
    }
}
// 网格的采样点位于每个像素块中心，边界像素直接延伸。
fn sample_axis(i: usize, step: usize, size: usize) -> (usize, usize, u64) {
    let unit = 2 * step;
    let pos = (2 * i + 1).saturating_sub(step);
    let base = pos / unit;
    (base, (base + 1).min(size - 1), (pos % unit) as u64)
}

fn expand<const N: usize>(
    src: &[u64],
    cols: usize,
    dst: &mut [[u8; 4]],
    width: usize,
    row: &mut [u64],
) {
    let step = N;
    if step == 1 {
        for (out, &v) in dst.iter_mut().zip(src) {
            *out = pack(v);
        }
        return;
    }
    let height = src.len() / cols;
    let unit = (step * 2) as u64;
    let shift = unit.ilog2();
    for (y, target) in dst.chunks_exact_mut(width).enumerate() {
        let (a, b, t) = sample_axis(y, step, height);
        for ((v, &p), &q) in row.iter_mut().zip(&src[a * cols..]).zip(&src[b * cols..]) {
            *v = mean(p * (unit - t) + q * t, shift);
        }
        let half = step / 2;
        let (head, rest) = target.split_at_mut(half.min(width));
        head.fill(pack(row[0]));
        for (out, pair) in rest.chunks_mut(step).zip(row.windows(2)) {
            let mut value = pair[0] * (unit - 1) + pair[1];
            // 用整字环绕差分推进插值，每个实际输出均为非负的分槽加权和。
            let increment = pair[1].wrapping_sub(pair[0]).wrapping_mul(2);
            for pixel in out {
                *pixel = pack(mean(value, shift));
                value = value.wrapping_add(increment);
            }
        }
        let start = (half + (cols - 1) * step).min(width);
        target[start..].fill(pack(row[cols - 1]));
    }
}

pub(super) fn filter_wallpaper(
    dst: &mut [u8],
    width: i32,
    sigma: f64,
    saturation: f64,
    opacity: f64,
) -> bool {
    if width <= 0
        || dst.is_empty()
        || dst.len() > i32::MAX as usize
        || !dst.len().is_multiple_of(4 * width as usize)
        || !(0.0..=62.0).contains(&sigma)
        || !(1.0..=1.5).contains(&saturation)
        || !(0.0..=1.0).contains(&opacity)
    {
        return false;
    }
    let width = width as usize;
    let pixels = dst.as_chunks_mut::<4>().0;
    let grid = BlurGrid::new(sigma);
    match grid.step {
        16 => apply::<16>(pixels, width, grid, saturation, opacity),
        8 => apply::<8>(pixels, width, grid, saturation, opacity),
        4 => apply::<4>(pixels, width, grid, saturation, opacity),
        2 => apply::<2>(pixels, width, grid, saturation, opacity),
        _ => apply::<1>(pixels, width, grid, saturation, opacity),
    }
}

fn apply<const N: usize>(
    pixels: &mut [[u8; 4]],
    width: usize,
    grid: BlurGrid,
    saturation: f64,
    opacity: f64,
) -> bool {
    let cols = width.div_ceil(N);
    let rows = (pixels.len() / width).div_ceil(N);
    let size = cols * rows;
    let Some(mut reduced) = buffer(size) else {
        return false;
    };
    let Some(mut scratch) = buffer(size) else {
        return false;
    };
    let Some(mut line) = buffer(cols.max(rows) + 2 * grid.radius) else {
        return false;
    };
    reduce::<N>(pixels, width, &mut reduced);
    let color = Color {
        extra: ((saturation - 1.) * 1024.).round() as i32,
        tint: (opacity * 256.).round() as u64,
    };
    if saturation != 1. {
        for p in &mut reduced {
            *p = color.boost(*p);
        }
    }
    let kernel = grid.weights();
    if kernel.len() > 1 {
        convolve(&reduced, &mut scratch, cols, &kernel, &mut line);
        convolve(&scratch, &mut reduced, rows, &kernel, &mut line);
    }
    if opacity != 0. {
        for p in &mut reduced {
            *p = color.shade(*p);
        }
    }
    expand::<N>(&reduced, cols, pixels, width, &mut line[..cols]);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_weights_and_exact_solid_colors() {
        for i in 0..=620 {
            let sigma = f64::from(i) * 0.1;
            let k = BlurGrid::new(sigma).weights();
            assert_eq!(k[0] + 2 * k[1..].iter().sum::<u64>(), 256);
            let mut data = [255, 0, 219, 254].repeat(11 * 7);
            assert!(filter_wallpaper(&mut data, 11, sigma, 1., 0.));
            assert!(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&p| p == [255, 0, 219, 254])
            );
        }
    }

    #[test]
    fn no_cross_channel_bleeding_on_odd_images() {
        for (w, h) in [(1, 1), (1, 41), (37, 1), (77, 63)] {
            for sigma in [0., 1.5, 2., 5.5, 12., 32., 62.] {
                let mut image: Vec<_> = (0..w * h)
                    .flat_map(|x| [0, (x * 43) as u8, 255, 127])
                    .collect();
                assert!(filter_wallpaper(&mut image, w, sigma, 1., 0.));
                for p in image.as_chunks::<4>().0 {
                    assert_eq!((p[0], p[2], p[3]), (0, 255, 127));
                }
            }
        }
    }

    #[test]
    fn validates_before_writing_and_preserves_alpha() {
        let mut image = [240, 145, 56, 124];
        for (width, sigma) in [(0, 2.), (-1, 6.), (2, 5.), (1, f64::NAN), (1, 63.)] {
            assert!(!filter_wallpaper(&mut image, width, sigma, 1., 0.));
            assert_eq!(image, [240, 145, 56, 124]);
        }
        assert!(filter_wallpaper(&mut image, 1, 0., 1.5, 1.));
        assert_eq!(image, [23, 23, 23, 124]);
    }
}

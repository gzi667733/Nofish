//! 圆角距离和透镜曲线依据 Kyant 的 AndroidLiquidGlass (Apache-2.0,
//! Copyright 2025 Kyant)。改为 Windows 屏幕坐标、逐行采样和预乘 BGRA 合成。
//! 详见 docs/third-party/android-liquid-glass。
use super::*;

type Pixel = [u8; 4];

struct Axis {
    origin: f64,
    ratio: f64,
    offset: i32,
    length: i32,
}

impl Axis {
    fn locate(&self, p: f64) -> usize {
        let raw = ((self.origin + p) * self.ratio) as i32;
        (raw.clamp(self.offset, self.offset + self.length - 1) - self.offset) as usize
    }
}

struct Texture<'a> {
    samples: &'a [Pixel],
    horizontal: Axis,
    vertical: Axis,
    columns: Vec<usize>,
}

impl<'a> Texture<'a> {
    fn new(rect: R, layer: &wallpaper::Layer<'a>) -> Self {
        let frame = layer.screen;
        let tile = layer.crop;
        let horizontal = Axis {
            origin: rect.x as f64 - frame.x as f64,
            ratio: layer.width as f64 / frame.w as f64,
            offset: tile.x,
            length: tile.w,
        };
        let vertical = Axis {
            origin: rect.y as f64 - frame.y as f64,
            ratio: layer.height as f64 / frame.h as f64,
            offset: tile.y,
            length: tile.h,
        };
        let columns = (0..rect.w).map(|i| horizontal.locate(i as f64)).collect();
        Self {
            samples: layer.pixels.as_chunks::<4>().0,
            horizontal,
            vertical,
            columns,
        }
    }

    fn row(&self, y: f64) -> &[Pixel] {
        let stride = self.horizontal.length as usize;
        let start = self.vertical.locate(y) * stride;
        &self.samples[start..start + stride]
    }
}

struct Pane {
    radius: f64,
    lens: f64,
    shine: f64,
    flush: bool,
    base: Pixel,
}

impl Pane {
    fn displacement(&self, inset: f64) -> f64 {
        if inset >= self.lens || self.lens == 0. {
            return 0.;
        }
        let radial = 1. - inset.max(0.) / self.lens;
        // 以圆弧为基础压低最外缘的斜率，使窄边框上的文字背景不过度拉伸。
        let sag = 1. - (1. - radial * radial).sqrt();
        let fade = if self.radius > 0. {
            1. - inset.max(0.) / self.radius
        } else {
            0.
        };
        self.lens * 0.70 * sag * (1.8 - 0.8 * sag) * fade.max(0.)
    }

    fn finish(&self, mut color: Pixel, inset: f64, direction: f64) -> Pixel {
        if inset < self.shine && self.shine > 0. {
            let remaining = 1. - inset.max(0.) / self.shine;
            let strength = (0.34 - direction * 0.238) * remaining * remaining;
            for channel in &mut color[..3] {
                *channel += ((255 - *channel) as f64 * strength) as u8;
            }
        }
        if inset < 0.5 || color[3] != 255 {
            let alpha = color[3] as f64 * (inset + 0.5).clamp(0., 1.);
            color[3] = alpha as u8;
            for channel in &mut color[..3] {
                *channel = (*channel as f64 * (alpha / 255.)) as u8;
            }
        }
        color
    }

    fn paint(&self, dst: &mut [Pixel], w: usize, source: Option<Texture<'_>>) {
        let h = dst.len() / w;
        let side = (self.radius.max(self.lens).max(self.shine).ceil() as usize).min(w / 2);
        let right = w - side;
        let flat = self.finish(self.base, f64::INFINITY, 0.);
        for (y, line) in dst.chunks_exact_mut(w).enumerate() {
            let top = y as f64 + 0.5;
            let bottom = h as f64 - top;
            let (dy, sign_y) = if self.flush || bottom <= top {
                (bottom, 1.)
            } else {
                (top, -1.)
            };
            let y_ratio = top / h as f64 - 1.;
            // 直边的法线完全垂直，折射后整行仍在同一纹理行内。
            let center = &mut line[side..right];
            if let Some(map) = &source {
                let samples = map.row(y as f64 - sign_y * self.displacement(dy));
                for (pixel, &col) in center.iter_mut().zip(&map.columns[side..right]) {
                    *pixel = samples[col];
                    pixel[3] = 255;
                }
            } else {
                center.fill(flat);
            }
            if dy < self.shine {
                for (i, pixel) in center.iter_mut().enumerate() {
                    let direction = y_ratio + (side as f64 + i as f64 + 0.5) / w as f64;
                    *pixel = self.finish(
                        if source.is_some() { *pixel } else { self.base },
                        dy,
                        direction,
                    );
                }
            }
            // 只在两端求圆角距离。直角区和圆角区共用一对镜像采样点。
            for i in 0..side {
                let dx = i as f64 + 0.5;
                let (inset, nx, ny) = if dx < self.radius && dy < self.radius {
                    let a = self.radius - dx;
                    let b = self.radius - dy;
                    let length = (a * a + b * b).sqrt();
                    (self.radius - length, a / length, b / length)
                } else if dx < dy {
                    (dx, 1., 0.)
                } else {
                    (dy, 0., 1.)
                };
                if inset <= -0.5 {
                    continue;
                }
                let bend = self.displacement(inset);
                let sample = |x: usize, offset: f64| {
                    let mut color = self.base;
                    if let Some(map) = &source {
                        let row = map.row(y as f64 - sign_y * ny * bend);
                        color = row[map.horizontal.locate(x as f64 + offset)];
                        color[3] = 255;
                    }
                    self.finish(color, inset, y_ratio + (x as f64 + 0.5) / w as f64)
                };
                line[i] = sample(i, nx * bend);
                line[w - 1 - i] = sample(w - 1 - i, -nx * bend);
            }
        }
    }
}

impl Canvas {
    pub fn new(rect: R, scale: f64, data: &Data, kind: usize, radius: f64) -> Self {
        Self::with_glass(
            rect,
            scale,
            data,
            kind,
            radius,
            wallpaper::glass(data, kind),
        )
    }

    pub fn with_glass(
        rect: R,
        scale: f64,
        data: &Data,
        kind: usize,
        radius: f64,
        material: (u8, f64),
    ) -> Self {
        let mut output = Self::blank(rect, scale, data);
        if rect.w <= 0 || rect.h <= 0 {
            return output;
        }
        let (mode, clarity) = material;
        let mut cache = data.wallpaper.borrow_mut();
        let texture = if mode < 3 {
            let bounds = display::at(rect.x + rect.w / 2, rect.y + rect.h / 2).map(|m| m.bounds);
            cache
                .layer(kind, rect, material, bounds)
                .as_ref()
                .map(|layer| Texture::new(rect, layer))
        } else {
            None
        };
        let alpha = 1. - clarity;
        let pane = Pane {
            radius: (radius * scale).clamp(0., rect.w.min(rect.h) as f64 / 2.),
            lens: if mode == 0 && texture.is_some() {
                10. * scale
            } else {
                0.
            },
            shine: if mode < 3 { 2. * scale } else { 0. },
            flush: rect.y == 0 && matches!(kind, island::LAYER | island::EXPANDED),
            base: match mode {
                4 => [0, 0, 0, 255],
                3 => [31, 26, 23, (alpha * 255.) as u8],
                2 => [250, 241, 231, (alpha * 65.) as u8],
                _ => [255, 251, 248, (alpha * 32.) as u8],
            },
        };
        pane.paint(
            output.background().as_chunks_mut::<4>().0,
            rect.w as usize,
            texture,
        );
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_island_rounds_only_bottom_corners() {
        let pane = Pane {
            radius: 5.,
            lens: 0.,
            shine: 0.,
            flush: true,
            base: [0, 0, 0, 255],
        };
        let mut image = [[0; 4]; 20 * 10];
        pane.paint(&mut image, 20, None);
        assert!(image[..20].iter().all(|&p| p == pane.base));
        assert_eq!(image[180], [0; 4]);
        assert_eq!(image[199], [0; 4]);
        assert_eq!(image[190], pane.base);
    }

    #[test]
    fn fallback_glass_preserves_premultiplied_alpha() {
        let pane = Pane {
            radius: 4.5,
            lens: 0.,
            shine: 2.,
            flush: false,
            base: [255, 231, 198, 65],
        };
        let mut image = [[0; 4]; 19 * 9];
        pane.paint(&mut image, 19, None);
        assert!(
            image
                .iter()
                .all(|p| p[..3].iter().all(|&v| v <= p[3]) && p[3] <= 65)
        );
        assert_eq!(image[9 + 4 * 19][3], 65);
        assert!(image.iter().any(|p| p[3] > 0 && p[3] < 65));
    }
}

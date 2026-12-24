// SPDX-License-Identifier: AGPL-3.0-only
//! 圆角距离和透镜曲线依据 Kyant 的 AndroidLiquidGlass (Apache-2.0,
//! Copyright 2025 Kyant)。改为 Windows 屏幕坐标、逐行采样和预乘 BGRA 合成。
//! 详见 docs/third-party/android-liquid-glass。
use crate::{R, r};
mod filter;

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
    fn new(rect: R, layer: &Layer<'a>) -> Self {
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

// 统一绘制玻璃的边缘位移、圆角和高光。
fn draw(
    pixels: &mut [u8],
    rect: R,
    scale: f64,
    radius: f64,
    flush: bool,
    material: (u8, f64),
    texture: Option<Texture<'_>>,
) {
    let (mode, clarity) = material;
    let alpha = 1. - clarity;
    let pane = Pane {
        radius: (radius * scale).clamp(0., rect.w.min(rect.h) as f64 / 2.),
        lens: if mode == 0 && texture.is_some() {
            10. * scale
        } else {
            0.
        },
        shine: if mode < 3 { 2. * scale } else { 0. },
        flush,
        base: match mode {
            4 => [0, 0, 0, 255],
            3 => [31, 26, 23, (alpha * 255.) as u8],
            // 缺图期间先保护白色文字的可读性；正常玻璃直接取纹理像素。
            2 => [76, 66, 61, (183. + alpha * 52.) as u8],
            _ => [75, 60, 52, (154. + alpha * 72.) as u8],
        },
    };
    pane.paint(pixels.as_chunks_mut::<4>().0, rect.w as usize, texture);
}

fn optics(mode: u8, clarity: f64) -> (f64, f64) {
    if mode == 2 {
        (18. - clarity * 12., 1.04)
    } else {
        (9. - clarity * 7., 1.15)
    }
}

struct Layer<'a> {
    pub pixels: &'a [u8],
    pub screen: R,
    pub width: i32,
    pub height: i32,
    pub crop: R,
}

/// 玻璃、半透明底色与灵动岛纯黑背景。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Material {
    Liquid,
    Frosted,
    Transparent,
    Black,
}

/// 调用方提供的 BGRA 原图，按行连续存放，不访问系统壁纸。
#[derive(Clone, Copy)]
pub struct Background<'a> {
    pub pixels: &'a [u8],
    pub width: i32,
    pub height: i32,
    pub screen: R,
}

/// 圆角半径使用逻辑像素。flush_top 仅取消上方的两处圆角。
#[derive(Clone, Copy)]
pub struct Surface {
    pub rect: R,
    pub scale: f64,
    pub radius: f64,
    pub flush_top: bool,
    pub material: Material,
    pub transparency: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidGeometry,
    InvalidBackground,
    InvalidBuffer,
    FilterFailed,
}

fn bytes(w: i32, h: i32) -> Option<usize> {
    if w <= 0 || h <= 0 {
        return None;
    }
    w.checked_mul(h)?.checked_mul(4).map(|n| n as usize)
}

impl Surface {
    /// 在 dst 中生成预乘 BGRA。无底图时保留可读性底色。成功后四角之外是透明像素。
    pub fn render(self, dst: &mut [u8], background: Option<Background<'_>>) -> Result<(), Error> {
        let rect = self.rect;
        if !(self.scale.is_finite()
            && self.scale > 0.
            && self.radius.is_finite()
            && self.radius >= 0.
            && (0.0..=1.0).contains(&self.transparency))
        {
            return Err(Error::InvalidGeometry);
        }
        if bytes(rect.w, rect.h).ok_or(Error::InvalidGeometry)? != dst.len() {
            return Err(Error::InvalidBuffer);
        }
        let mode = match self.material {
            Material::Liquid => 0,
            Material::Frosted => 2,
            Material::Transparent => 3,
            Material::Black => 4,
        };
        let mut tile = Vec::new();
        let texture = if let Some(bg) = background.filter(|_| mode < 3) {
            if bytes(bg.width, bg.height) != Some(bg.pixels.len())
                || bg.screen.w <= 0
                || bg.screen.h <= 0
            {
                return Err(Error::InvalidBackground);
            }
            let (sigma, saturation) = optics(mode, self.transparency);
            let span = |start: i32, origin: i32, extent: i32, screen: i32, size: i32| {
                let a = i64::from(start) - i64::from(origin);
                let pixel = |v: i64| {
                    (v.clamp(0, i64::from(screen)) * i64::from(size) / i64::from(screen))
                        .min(i64::from(size - 1)) as i32
                };
                filter::wallpaper_span(sigma, pixel(a), pixel(a + i64::from(extent)), size)
            };
            let (x, w) = span(rect.x, bg.screen.x, rect.w, bg.screen.w, bg.width);
            let (y, h) = span(rect.y, bg.screen.y, rect.h, bg.screen.h, bg.height);
            tile.try_reserve_exact(bytes(w, h).ok_or(Error::InvalidGeometry)?)
                .map_err(|_| Error::FilterFailed)?;
            for row in y..y + h {
                let start = ((row * bg.width + x) * 4) as usize;
                tile.extend_from_slice(&bg.pixels[start..start + w as usize * 4]);
            }
            if !filter::filter_wallpaper(
                &mut tile,
                w,
                sigma,
                saturation,
                0.18 * (1. - self.transparency),
            ) {
                return Err(Error::FilterFailed);
            }
            Some(Texture::new(
                rect,
                &Layer {
                    pixels: &tile,
                    screen: bg.screen,
                    width: bg.width,
                    height: bg.height,
                    crop: r(x, y, w, h),
                },
            ))
        } else {
            None
        };
        dst.fill(0);
        draw(
            dst,
            rect,
            self.scale,
            self.radius,
            self.flush_top,
            (mode, self.transparency),
            texture,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Pane;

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

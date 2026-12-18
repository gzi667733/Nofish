use super::*;
use std::io;
use windows_sys::Win32::Graphics::GdiPlus::*;

pub fn glass(data: &Data, index: usize) -> (u8, f64) {
    params(&data.settings, index)
}
pub fn params(settings: &serde_json::Value, index: usize) -> (u8, f64) {
    let a = &settings["appearance"];
    let prefix = settings::TARGETS[index];
    if index == island::EXPANDED && a["islandOpenGlassMaterial"].is_null() {
        let previous = params(settings, island::LAYER);
        return if previous.0 == 4 {
            params(settings, 0)
        } else {
            previous
        };
    }
    let material = &a[format!("{prefix}GlassMaterial")];
    let alpha = &a[format!("{prefix}GlassTransparency")];
    let inherit = index == island::LAYER;
    let mode = match text(if inherit && material.is_null() {
        &a["dockGlassMaterial"]
    } else {
        material
    }) {
        "FrostedGlass" => 2,
        "PlainGlass" => 3,
        "PureBlack" if index == island::LAYER => 4,
        _ => 0,
    };
    let clarity = number(
        if inherit && alpha.is_null() {
            &a["dockGlassTransparency"]
        } else {
            alpha
        },
        0.2,
    )
    .clamp(0., 1.);
    (mode, clarity)
}
// Snapshot initial values before the first appearance edit. Future Console
// changes must not silently change the island's independent material.
pub fn init_island(v: &mut serde_json::Value) {
    let expanded = params(v, island::EXPANDED);
    let a = &mut v["appearance"];
    if a["islandOpenGlassMaterial"].is_null() {
        a["islandOpenGlassMaterial"] = serde_json::json!(match expanded.0 {
            2 => "FrostedGlass",
            3 => "PlainGlass",
            _ => "AndroidLiquidGlass",
        });
        a["islandOpenGlassTransparency"] = expanded.1.into();
    }
    for (key, source, default) in [
        (
            "islandGlassMaterial",
            "dockGlassMaterial",
            serde_json::json!("AndroidLiquidGlass"),
        ),
        (
            "islandGlassTransparency",
            "dockGlassTransparency",
            serde_json::json!(0.2),
        ),
    ] {
        if a[key].is_null() {
            a[key] = if a[source].is_null() {
                default
            } else {
                a[source].clone()
            };
        }
    }
}
fn wallpaper(screen: R) -> io::Result<(i32, i32, Vec<u8>)> {
    let mut path = vec![0u16; 32768];
    let factor = (1280. / screen.w as f64)
        .min(1080. / screen.h as f64)
        .min(1.);
    let w = (screen.w as f64 * factor).round().max(1.) as i32;
    let h = (screen.h as f64 * factor).round().max(1.) as i32;
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    // Read the configured wallpaper file only. Never capture application windows.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            path.as_mut_ptr().cast(),
            0,
        ) == 0
            || path[0] == 0
        {
            return Err(io::Error::other("无法读取 Windows 静态壁纸"));
        }
        let mut img = null_mut();
        if GdipLoadImageFromFile(path.as_ptr(), &mut img) != 0 {
            return Err(io::Error::other("无法打开壁纸文件"));
        }
        let mut bmp = null_mut();
        let mut g = null_mut();
        let (mut iw, mut ih) = (0, 0);
        let ok = GdipGetImageWidth(img, &mut iw) == 0
            && GdipGetImageHeight(img, &mut ih) == 0
            && iw > 0
            && ih > 0
            && GdipCreateBitmapFromScan0(w, h, w * 4, 0xe200b, pixels.as_mut_ptr(), &mut bmp) == 0
            && GdipGetImageGraphicsContext(bmp.cast(), &mut g) == 0;
        let drawn = if ok {
            let zoom = (w as f32 / iw as f32).max(h as f32 / ih as f32);
            let (dw, dh) = (iw as f32 * zoom, ih as f32 * zoom);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
            GdipDrawImageRect(g, img, (w as f32 - dw) / 2., (h as f32 - dh) / 2., dw, dh) == 0
        } else {
            false
        };
        if !g.is_null() {
            GdipDeleteGraphics(g);
        }
        if !bmp.is_null() {
            GdipDisposeImage(bmp.cast());
        }
        GdipDisposeImage(img);
        if !drawn {
            return Err(io::Error::other("壁纸缩放失败"));
        }
    }
    Result::Ok((w, h, pixels))
}

fn primary_screen() -> R {
    unsafe {
        r(
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
        )
    }
}

fn optics(mode: u8, clarity: f64) -> (f64, f64) {
    if mode == 2 {
        (18. - clarity * 12., 1.04)
    } else {
        (9. - clarity * 7., 1.15)
    }
}

// 从原图裁剪后处理，避免重复模糊。
fn filter(pixels: &mut [u8], width: i32, mode: u8, clarity: f64) -> bool {
    let (sigma, saturation) = optics(mode, clarity);
    rt::filter_wallpaper(pixels, width, sigma, saturation, 0.18 * (1. - clarity))
}

pub struct Layer<'a> {
    pub pixels: &'a [u8],
    pub screen: R,
    pub width: i32,
    pub height: i32,
    pub crop: R,
}
struct Tile {
    area: R,
    material: (u8, f64),
    crop: R,
    pixels: Vec<u8>,
}
struct Source {
    screen: R,
    width: i32,
    height: i32,
    raw: Vec<u8>,
    tiles: [Option<Tile>; settings::TARGETS.len()],
}
impl Source {
    fn tile(&mut self, kind: usize, area: R, material: (u8, f64)) -> Option<Layer<'_>> {
        let slot = &mut self.tiles[kind];
        if !slot
            .as_ref()
            .is_some_and(|t| t.area == area && t.material == material)
        {
            // 让局部滤镜对齐整张壁纸的网格，窗口移动时保持采样原点一致。
            let sigma = optics(material.0, material.1).0;
            let range = |start: i32, extent: i32, screen: i32, size: i32| {
                let pixel = |p: i64| {
                    (p * i64::from(size) / i64::from(screen)).clamp(0, i64::from(size - 1)) as i32
                };
                rt::wallpaper_span(
                    sigma,
                    pixel(start.into()),
                    pixel(i64::from(start) + i64::from(extent)),
                    size,
                )
            };
            let (x, w) = range(area.x, area.w, self.screen.w, self.width);
            let (y, h) = range(area.y, area.h, self.screen.h, self.height);
            let crop = r(x, y, w, h);
            let mut pixels = Vec::with_capacity((w * h * 4) as usize);
            for row in y..y + h {
                let offset = ((row * self.width + x) * 4) as usize;
                pixels.extend_from_slice(&self.raw[offset..offset + (w * 4) as usize]);
            }
            if !filter(&mut pixels, w, material.0, material.1) {
                return None;
            }
            *slot = Some(Tile {
                area,
                material,
                crop,
                pixels,
            });
        }
        let tile = slot.as_ref()?;
        Some(Layer {
            pixels: &tile.pixels,
            screen: self.screen,
            width: self.width,
            height: self.height,
            crop: tile.crop,
        })
    }
}

// One scaled source per wallpaper, one bounded patch per visible component.
// No screenshots or disk writes, and no decoding during steady-state redraws.
#[derive(Default)]
pub struct Cache {
    source: Option<Source>,
    failed: Option<std::time::Instant>,
}
impl Cache {
    pub fn unavailable(&self) -> bool {
        self.failed.is_some()
    }

    pub fn layer(
        &mut self,
        kind: usize,
        area: R,
        material: (u8, f64),
        monitor: Option<R>,
    ) -> Option<Layer<'_>> {
        if self.source.is_none() {
            if self.failed.is_some_and(|t| t.elapsed().as_secs() < 10) {
                return None;
            }
            let screen = primary_screen();
            if screen.w <= 0 || screen.h <= 0 {
                return None;
            }
            let Result::Ok((width, height, raw)) = wallpaper(screen) else {
                self.failed = Some(std::time::Instant::now());
                return None;
            };
            self.failed = None;
            self.source = Some(Source {
                screen,
                width,
                height,
                raw,
                tiles: Default::default(),
            });
        }
        let source = self.source.as_mut()?;
        let bounds = monitor.unwrap_or(source.screen);
        let crop = project(area, bounds, source.screen);
        let mut layer = source.tile(kind, crop, material)?;
        layer.screen = bounds;
        Some(layer)
    }
}

fn project(area: R, from: R, to: R) -> R {
    let unit = |x: i32, n: i32, d: i32| (i64::from(x) * i64::from(n) / i64::from(d.max(1))) as i32;
    r(
        unit(area.x - from.x, to.w, from.w),
        unit(area.y - from.y, to.h, from.h),
        unit(area.w, to.w, from.w).max(1),
        unit(area.h, to.h, from.h).max(1),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_tiles_follow_material_and_match_full_image() {
        for (w, h) in [(400, 260), (403, 261)] {
            verify_tile_sampling(w, h);
        }
    }

    fn verify_tile_sampling(w: i32, h: i32) {
        let raw: Vec<_> = (0..w * h)
            .flat_map(|i| [(i % 217) as u8, (i / 121 % 187) as u8, 201, 255])
            .collect();
        let mut source = Source {
            screen: r(0, 0, w * 2, h * 2),
            width: w,
            height: h,
            raw: raw.clone(),
            tiles: Default::default(),
        };
        let mut samples = vec![];
        for mode in [0, 2] {
            for clarity in [0., 0.2, 1.] {
                let mut full = raw.clone();
                assert!(filter(&mut full, w, mode, clarity));
                for (x, y) in [(125, 110), (126, 111), (0, 0), (w - 50, h - 25)] {
                    let area = r(2 * x, 2 * y, 100, 50);
                    let t = source.tile(0, area, (mode, clarity)).unwrap();
                    let b = t.crop;
                    assert!(t.pixels.len() < full.len());
                    for row in y..y + 25 {
                        let a = ((row * w + x) * 4) as usize;
                        let start = (((row - b.y) * b.w + x - b.x) * 4) as usize;
                        assert_eq!(&t.pixels[start..start + 200], &full[a..a + 200]);
                    }
                    if x == 125 {
                        samples.push(t.pixels.to_vec());
                    }
                }
            }
        }
        assert_ne!(samples[1], samples[4]);
        assert_ne!(samples[0], samples[2]);
    }
}

#[test]
fn map_secondary_screen_to_wallpaper() {
    let a = r(-1920, -120, 1920, 1080);
    let b = r(0, 0, 2560, 1440);
    assert_eq!(
        project(r(-1440, 150, 960, 540), a, b),
        r(640, 360, 1280, 720)
    );
    assert_eq!(project(a, a, b), b);
}

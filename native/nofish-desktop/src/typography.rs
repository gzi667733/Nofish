//! Compose glyphs at the monitor's DPI. Grayscale coverage keeps the transparent
//! edges free of ClearType color fringes when Windows composites the window.
use super::{R, wide};
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::{PCWSTR, Result, w},
};
pub struct Label {
    pub rect: R,
    pub text: Vec<u16>,
    pub family: String,
    pub size: f32,
    pub color: u32,
    pub align: i32,
    pub bold: bool,
}

pub const OPPO: &str = "OPPO Sans 4.0";
pub const CHOICES: [(&str, &str); 6] = [
    (OPPO, OPPO),
    ("Microsoft YaHei UI", "微软雅黑 UI · 原版"),
    ("Source Han Sans CN", "思源黑体"),
    ("Noto Sans SC", "Noto Sans SC"),
    ("DengXian", "等线"),
    ("Segoe UI", "Segoe UI"),
];
pub fn display_name(name: &str) -> &str {
    CHOICES
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(name, |(_, label)| label)
}
pub fn selected(data: &super::Data) -> &'static str {
    let name = super::text(&data.settings["appearance"]["interfaceFont"]);
    let requested = if name.is_empty() { OPPO } else { name };
    CHOICES
        .iter()
        .find(|(n, _)| *n == requested && available(n))
        .map_or(super::FONT, |(n, _)| *n)
}
pub fn available(name: &str) -> bool {
    FONTS.with_borrow(|f| f.as_ref().is_some_and(|f| f.supported.contains(&name)))
}
fn contains(collection: &IDWriteFontCollection, name: &str) -> bool {
    let mut idx = 0;
    let mut found = windows::core::BOOL::default();
    unsafe {
        collection
            .FindFamilyName(PCWSTR(wide(name).as_ptr()), &mut idx, &mut found)
            .is_ok()
            && found.as_bool()
    }
}
unsafe fn bundled(factory: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    use windows::core::Interface;
    #[cfg(feature = "single-exe")]
    let dir = super::distribution::home().ok()?.join("fonts");
    #[cfg(not(feature = "single-exe"))]
    let dir = std::env::current_exe().ok()?.parent()?.join("fonts");
    let path = dir.join("OPPO Sans 4.0.ttf");
    if !path.is_file() {
        return None;
    }
    let builder = factory
        .cast::<IDWriteFactory5>()
        .ok()?
        .CreateFontSetBuilder()
        .ok()?;
    let file = factory
        .CreateFontFileReference(PCWSTR(wide(path).as_ptr()), None)
        .ok()?;
    builder.AddFontFile(&file).ok()?;
    let set = builder.CreateFontSet().ok()?;
    let collection: IDWriteFontCollection = factory
        .cast::<IDWriteFactory3>()
        .ok()?
        .CreateFontCollectionFromFontSet(&set)
        .ok()?
        .cast()
        .ok()?;
    contains(&collection, OPPO).then_some(collection)
}

struct Fonts {
    private: Option<IDWriteFontCollection>,
    supported: Vec<&'static str>,
    factory: IDWriteFactory,
    draw: ID2D1Factory,
    params: Option<IDWriteRenderingParams>,
    formats: HashMap<(String, u32, i32, bool), IDWriteTextFormat>,
}
impl Fonts {
    unsafe fn new() -> Result<Self> {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let private = bundled(&factory);
        let mut system = None;
        factory.GetSystemFontCollection(&mut system, false)?;
        let supported = CHOICES
            .into_iter()
            .map(|(n, _)| n)
            .filter(|n| {
                (*n == OPPO && private.is_some()) || system.as_ref().is_some_and(|s| contains(s, n))
            })
            .collect();
        // Symmetric grayscale coverage keeps fine diagonals and Chinese strokes smooth on glass.
        let params = factory
            .CreateCustomRenderingParams(
                1.8,
                0.,
                0.,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            )
            .ok();
        Ok(Self {
            params,
            factory,
            private,
            supported,
            draw: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
            formats: HashMap::new(),
        })
    }
    unsafe fn format(&mut self, l: &Label) -> Result<IDWriteTextFormat> {
        let key = (l.family.clone(), l.size.to_bits(), l.align, l.bold);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let name = wide(&l.family);
        let format = self.factory.CreateTextFormat(
            PCWSTR(name.as_ptr()),
            if l.family == OPPO {
                self.private.as_ref()
            } else {
                None
            },
            if l.bold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            l.size,
            w!("zh-CN"),
        )?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetTextAlignment(match l.align {
            1 => DWRITE_TEXT_ALIGNMENT_CENTER,
            2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
            _ => DWRITE_TEXT_ALIGNMENT_LEADING,
        })?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let mark = self.factory.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &mark,
        )?;
        if self.formats.len() > 64 {
            self.formats.clear();
        }
        self.formats.insert(key, format.clone());
        Ok(format)
    }
    unsafe fn paint(
        &mut self,
        dc: HDC,
        w: i32,
        h: i32,
        scale: f32,
        labels: &[Label],
        shadow: f32,
    ) -> Result<()> {
        let surface = self
            .draw
            .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                // Text is composed into a CPU DIB once per layout, never per animation frame.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96. * scale,
                dpiY: 96. * scale,
                ..Default::default()
            })?;
        let brush = surface.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        surface.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        if let Some(params) = &self.params {
            surface.SetTextRenderingParams(params);
        }
        let formats = labels
            .iter()
            .map(|l| self.format(l))
            .collect::<Result<Vec<_>>>()?;
        // Bind only the strips containing text. A large translucent launcher can be
        // mostly empty, and a second full-size text surface wastes several MiB.
        let mut bands = labels
            .iter()
            .map(|l| {
                let top = (l.rect.y as f32 * scale).floor() as i32;
                let bottom = ((l.rect.y + l.rect.h) as f32 * scale).ceil() as i32;
                (top.max(0), bottom.min(h))
            })
            .filter(|(top, bottom)| top < bottom)
            .collect::<Vec<_>>();
        bands.sort_unstable();
        let mut bands = bands.into_iter().peekable();
        while let Some((top, mut bottom)) = bands.next() {
            while let Some(&(_, end)) = bands.peek().filter(|(y, _)| *y <= bottom + 6) {
                bottom = bottom.max(end);
                bands.next();
            }
            surface.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top,
                    right: w,
                    bottom,
                },
            )?;
            surface.BeginDraw();
            for (l, format) in labels.iter().zip(&formats) {
                if ((l.rect.y as f32 * scale).floor() as i32).max(0) < top
                    || (l.rect.y as f32 * scale) >= bottom as f32
                {
                    continue;
                }

                let b = l.rect;
                let offset = top as f32 / scale;
                let draw = |dx: f32, dy: f32, color: u32, opacity: f32| {
                    let ch = |n: u32| ((color >> n) & 255) as f32 / 255.;
                    brush.SetColor(&D2D1_COLOR_F {
                        r: ch(16),
                        g: ch(8),
                        b: ch(0),
                        a: ch(24) * opacity,
                    });
                    surface.DrawText(
                        &l.text,
                        format,
                        &D2D_RECT_F {
                            left: b.x as f32 + dx,
                            right: (b.x + b.w) as f32 + dx,
                            top: b.y as f32 - offset + dy,
                            bottom: (b.y + b.h) as f32 - offset + dy,
                        },
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                };
                if shadow > 0. {
                    // 浅色壁纸和全透明玻璃都需要字缘对比。阴影只随文字绘制，不采集桌面。
                    draw(0., -0.45, 0x48101a2c, shadow);
                    draw(-0.5, 0.55, 0x70101a2c, shadow);
                    draw(0.5, 0.55, 0x70101a2c, shadow);
                }
                draw(0., 0., l.color, 1.);
            }
            surface.EndDraw(None, None)?;
        }
        Ok(())
    }
}
thread_local! {static FONTS:std::cell::RefCell<Option<Fonts>>=std::cell::RefCell::new(unsafe{Fonts::new().ok()});}
// Keep caret placement in the same font, size and logical units as DrawText.
pub(super) fn stops(label: &Label, value: &str) -> Vec<i32> {
    FONTS
        .with_borrow_mut(|f| unsafe {
            let fonts = f.as_mut()?;
            let format = fonts.format(label).ok()?;
            let layout = fonts
                .factory
                .CreateTextLayout(&label.text, &format, 65536., 64.)
                .ok()?;
            let mut positions = vec![0];
            let mut utf16 = 0;
            for ch in value.chars() {
                let (mut x, mut y) = (0., 0.);
                layout
                    .HitTestTextPosition(utf16, true, &mut x, &mut y, &mut Default::default())
                    .ok()?;
                positions.push(x.round() as i32);
                utf16 += ch.len_utf16() as u32;
            }
            Some(positions)
        })
        .unwrap_or_else(|| {
            let mut x = 0;
            std::iter::once(0)
                .chain(value.chars().map(|ch| {
                    x += if ch.is_ascii() {
                        label.size as i32 / 2
                    } else {
                        label.size as i32
                    };
                    x
                }))
                .collect()
        })
}

pub fn paint(
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    w: i32,
    h: i32,
    scale: f32,
    labels: &[Label],
    shadow: f32,
) -> bool {
    FONTS.with_borrow_mut(|f| {
        f.as_mut()
            .is_some_and(|f| unsafe { f.paint(HDC(dc), w, h, scale, labels, shadow).is_ok() })
    })
}

pub fn shutdown() {
    FONTS.with_borrow_mut(|f| {
        f.take();
    });
}

//! Shared pixel buffers, composition and frame ownership. Coordinates are logical
//! until a surface is frozen, then dirty regions refer to device pixels.
use super::*;
use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::{Gdi::*, GdiPlus::*};
const PARGB: i32 = 0x000e200b;
pub const WHITE: u32 = 0xfffafbff;
pub const MUTED: u32 = 0xffc6ceda;
pub const INK: u32 = 0xff203047;
pub const DIM: u32 = 0xff455d77;
pub const SYMBOL: &str = "Segoe Fluent Icons";
pub const FONT: &str = "Microsoft YaHei UI";
use crate::sprite::Sprite;
use std::rc::Rc;
type Picture = Rc<Sprite>;
mod animation;
mod glass;
mod images;
mod menu;
pub(crate) mod sponsor;
pub(crate) use menu::{game_menu, menu};
mod paint;
mod present;
mod text;
mod transition;
pub(crate) use images::Images;
// Full windows share a single top-down DIB between GDI+, DirectWrite and the
// compositor. A small hover patch needs only an ordinary byte buffer.
struct Surface {
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
}
impl Surface {
    fn new(w: i32, h: i32) -> Option<Self> {
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let dib = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, dib);
            if old.is_null() {
                DeleteObject(dib);
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                dib,
                old,
                bits: bits.cast(),
            })
        }
    }
}
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub width: i32,
    pub height: i32,
    pub(super) status_width: i32,
    pixels: Vec<u8>,
    surface: Option<Surface>,
    bmp: *mut GpBitmap,
    g: *mut GpGraphics,
    ui_font: &'static str,
    scale: f32,
    pub(super) cursor: Option<usize>,
    input: Option<input::Input>,
    clip: Option<(i32, i32)>,
    labels: Vec<typography::Label>,
    pub(super) adaptive_text: bool,
    icons: Vec<(Action, R, Picture)>,
    separators: Vec<(usize, R, u8)>,
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            GdipDisposeImage(self.bmp.cast());
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.dib);
            DeleteDC(self.dc);
        }
    }
}
impl Canvas {
    pub fn settings(rect: R, scale: f64, data: &Data) -> Self {
        let canvas = Self::blank(rect, scale, data);
        canvas.fill(r(0, 0, canvas.width, canvas.height), 24, 0xff000000);
        canvas
    }
    pub(super) fn blank(rect: R, scale: f64, data: &Data) -> Self {
        Self::with_font(rect, scale, typography::selected(data))
    }
    fn with_font(rect: R, scale: f64, font: &'static str) -> Self {
        let surface = Surface::new(rect.w, rect.h);
        let pixels = if surface.is_some() {
            vec![]
        } else {
            vec![0; rect.w as usize * rect.h as usize * 4]
        };
        let mut c = Self::from_pixels(rect, scale, font, pixels, surface);
        c.background().fill(0);
        c
    }
    pub(super) fn background(&mut self) -> &mut [u8] {
        if let Some(surface) = &self.surface {
            // Call before issuing graphics commands or after a synchronous flush.
            unsafe {
                std::slice::from_raw_parts_mut(surface.bits, self.w as usize * self.h as usize * 4)
            }
        } else {
            &mut self.pixels
        }
    }
    fn from_pixels(
        rect: R,
        scale: f64,
        font: &'static str,
        mut pixels: Vec<u8>,
        surface: Option<Surface>,
    ) -> Self {
        let (w, h) = (rect.w, rect.h);
        unsafe {
            let mut bmp = null_mut();
            let mut g = null_mut();
            let bits = surface.as_ref().map_or(pixels.as_mut_ptr(), |s| s.bits);
            assert_eq!(
                GdipCreateBitmapFromScan0(w, h, w * 4, PARGB, bits, &mut bmp),
                0
            );
            assert_eq!(GdipGetImageGraphicsContext(bmp.cast(), &mut g), 0);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
            GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
            GdipScaleWorldTransform(g, scale as f32, scale as f32, MatrixOrderPrepend);
            Self {
                w,
                h,
                width: (w as f64 / scale).round() as i32,
                height: (h as f64 / scale).round() as i32,
                status_width: 10,
                pixels,
                surface,
                bmp,
                g,
                ui_font: font,
                scale: scale as f32,
                cursor: None,
                input: None,
                clip: None,
                labels: vec![],
                adaptive_text: false,
                icons: vec![],
                separators: vec![],
            }
        }
    }
    pub fn separator(&mut self, enhanced: bool, index: usize, b: R, alpha: u8) {
        if enhanced {
            self.separators.push((index, b, alpha));
        } else {
            self.fill(b, 0, (alpha as u32) << 24 | 0xffffff);
        }
    }
    fn flush_labels(&mut self) {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            if self.labels.is_empty() {
                return;
            }
            let shadow = if self.adaptive_text {
                self.glass_text_shadow()
            } else {
                0.
            };
            if let Some(surface) = &self.surface
                && !typography::paint(surface.dc, self.w, self.h, self.scale, &self.labels, shadow)
            {
                GdiFlush();
                for l in &self.labels {
                    self.fallback(l);
                }
                GdipFlush(self.g, FlushIntentionSync);
            }
            GdiFlush();
            self.labels.clear();
        }
    }
    // File icons, text and animated app icons use different renderers. Preserve
    // just the fixed margins for partial rows and clip deferred cells separately.
    pub(super) fn begin_rows(&mut self, top: i32, bottom: i32) -> (Vec<u8>, Vec<u8>) {
        self.flush_labels();
        let px = |n: i32| ((n as f32 * self.scale).round() as i32).clamp(0, self.h);
        let (top, bottom) = (px(top), px(bottom));
        self.clip = Some((top, bottom));
        let stride = self.w as usize * 4;
        let bits = self.background();
        (
            bits[..top as usize * stride].to_vec(),
            bits[bottom as usize * stride..].to_vec(),
        )
    }
    pub(super) fn end_rows(&mut self, (head, foot): (Vec<u8>, Vec<u8>)) {
        self.flush_labels();
        let bits = self.background();
        let end = bits.len() - foot.len();
        bits[..head.len()].copy_from_slice(&head);
        bits[end..].copy_from_slice(&foot);
    }
    pub fn freeze(mut self, hits: &[(R, Action)], bar: bool) -> Option<Frame> {
        self.flush_labels();
        {
            let cells = hits
                .iter()
                .enumerate()
                .filter_map(|(index, &(hit, action))| {
                    if matches!(action, Blank | Search | Volume) {
                        return None;
                    }
                    let icon = self
                        .icons
                        .iter()
                        .find(|(a, _, _)| *a == action)
                        .map(|t| (t.1, t.2.clone()));
                    let bounds = if bar && icon.is_none() {
                        r(hit.x + 3, hit.y + hit.h / 2 - 16, hit.w - 6, 32)
                    } else if !bar && icon.is_some() {
                        r(hit.x, hit.y - 3, hit.w, hit.h + 5)
                    } else {
                        hit
                    };
                    let px = |n: i32| (n as f32 * self.scale).round() as i32;
                    let x = px(bounds.x).max(0);
                    let (top, bottom) = if matches!(action, Item(_)) {
                        self.clip.unwrap_or((0, self.h))
                    } else {
                        (0, self.h)
                    };
                    let y = px(bounds.y).max(top);
                    let area = r(
                        x,
                        y,
                        px(bounds.x + bounds.w).min(self.w) - x,
                        px(bounds.y + bounds.h).min(bottom) - y,
                    );
                    (area.w > 0 && area.h > 0).then_some(Cell {
                        index,
                        separator: self
                            .separators
                            .iter()
                            .find(|(i, _, _)| *i == index)
                            .map(|&(_, b, a)| (b, a)),
                        action,
                        icon,
                        bounds,
                        area,
                        base: vec![],
                        last: None,
                        hot: 0.,
                        down: 0.,
                    })
                })
                .collect();
            let mut frame = Frame {
                input: self.input.take(),
                band: None,
                eyes: None,
                surface: self.surface.take()?,
                dirty: Some(RECT {
                    left: 0,
                    top: 0,
                    right: self.w,
                    bottom: self.h,
                }),
                w: self.w,
                h: self.h,
                scale: self.scale,
                bar,
                status_width: ((self.status_width as f32 * self.scale).round() as i32)
                    .clamp(1, self.w),
                cells,
            };
            frame.caret(true);
            Some(frame)
        }
    }
}
// Keep one composed DIB while visible. Only animated cells need underlying pixels.
struct Cell {
    index: usize,
    separator: Option<(R, u8)>,
    action: Action,
    icon: Option<(R, Picture)>,
    bounds: R,
    area: R,
    base: Vec<u8>,
    last: Option<(f32, u32)>,
    hot: f32,
    down: f32,
}
struct EyesPatch {
    rect: R,
    base: Vec<u8>,
    cx: f32,
    cy: f32,
    height: f32,
    color: u32,
    look: (f32, f32),
}
// Shared backing for icons which can rise outside the glass and cross slot edges.
// The glass and indicators are captured once per layout, never per tick.
struct IconBand {
    top: i32,
    width: i32,
    base: Vec<u8>,
    slots: Vec<Slot>,
}
struct Slot {
    b: R,
    zoom: f32,
    dx: f64,
    dy: f64,
}
impl Slot {
    fn centre(&self) -> f64 {
        self.b.x as f64 + self.b.w as f64 * 0.5
    }
    fn growth(&self) -> f64 {
        self.b.w as f64 * (self.zoom as f64 - 1.)
    }
    fn radius(&self) -> f64 {
        self.b.w as f64 * self.zoom as f64 * 0.5
    }
}
pub struct Frame {
    pub(super) input: Option<input::Input>,
    band: Option<IconBand>,
    eyes: Option<EyesPatch>,
    surface: Surface,
    dirty: Option<RECT>,
    w: i32,
    h: i32,
    scale: f32,
    bar: bool,
    status_width: i32,
    cells: Vec<Cell>,
}

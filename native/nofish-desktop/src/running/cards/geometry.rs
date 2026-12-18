use super::*;
// Fill each card without stretching. Keep the top of portrait windows visible.
pub(super) fn crop(w: i32, h: i32, b: R) -> RECT {
    let scale = (w as f64 / b.w as f64).min(h as f64 / b.h as f64);
    let width = (scale * b.w as f64).round().clamp(1., w as f64) as i32;
    let height = (scale * b.h as f64).round().clamp(1., h as f64) as i32;
    let left = (w - width) / 2;
    let top = (h - height) / 5;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}
pub(super) fn physical(b: R, scale: f64) -> R {
    let px = |x: i32| (x as f64 * scale).round() as i32;
    r(
        px(b.x),
        px(b.y),
        px(b.x + b.w) - px(b.x),
        px(b.y + b.h) - px(b.y),
    )
}

// Sample the same curve for the window region, visible border and preview.
pub(super) fn outline(b: R) -> Vec<(f32, f32)> {
    const SAMPLES: usize = 12;
    let radius = 13.0_f32.min(b.w.min(b.h) as f32 / 2.);
    let mut points = Vec::with_capacity(4 * (SAMPLES + 1));
    for corner in 0..4 {
        let cx = if corner == 0 || corner == 3 {
            b.w as f32 - radius
        } else {
            radius
        };
        let cy = if corner <= 1 {
            b.h as f32 - radius
        } else {
            radius
        };
        for i in 0..=SAMPLES {
            let t = (corner as f32 + i as f32 / SAMPLES as f32) * std::f32::consts::FRAC_PI_2;
            let x = cx + radius * t.cos();
            let y = cy + radius * t.sin();
            points.push((b.x as f32 + x, b.y as f32 + y));
        }
    }
    points
}
pub(super) fn clip_bands(edge: &[(f32, f32)], bounds: R, scale: f64) -> Vec<R> {
    let mut bands: Vec<R> = Vec::new();
    let scale = scale as f32;
    for y in bounds.y..bounds.y + bounds.h {
        let line = (y as f32 + 0.5) / scale;
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        for (&(x0, y0), &(x1, y1)) in edge.iter().zip(edge.iter().cycle().skip(1)) {
            if (y0 <= line) != (y1 <= line) {
                let x = (x0 + (x1 - x0) * (line - y0) / (y1 - y0)) * scale;
                left = left.min(x);
                right = right.max(x);
            }
        }
        let x = (left.round() as i32).max(bounds.x);
        let end = (right.round() as i32).min(bounds.x + bounds.w);
        if end <= x {
            continue;
        }
        if let Some(last) = bands.last_mut()
            && last.x == x
            && last.w == end - x
            && last.y + last.h == y
        {
            last.h += 1;
        } else {
            bands.push(r(x, y, end - x, 1));
        }
    }
    bands
}
pub(super) fn map_source(src: RECT, full: R, part: R) -> RECT {
    let axis = |start: i32, end: i32, offset: i32, length: i32, total: i32| {
        let at = |v: i32| start + ((v as f64 * (end - start) as f64 / total as f64).round() as i32);
        let lo = at(offset).min(end - 1);
        (lo, at(offset + length).max(lo + 1).min(end))
    };
    let (left, right) = axis(src.left, src.right, part.x - full.x, part.w, full.w);
    let (top, bottom) = axis(src.top, src.bottom, part.y - full.y, part.h, full.h);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

// DWM ignores the host region and can composite thumbnails in registration
// order. Remove covered pixels from rear previews before mapping to the source.
pub(super) fn uncovered(mut bands: Vec<R>, masks: &[R]) -> Vec<R> {
    let mut out = Vec::new();
    for m in masks {
        for b in bands.drain(..) {
            let top = b.y.max(m.y);
            let end = (b.y + b.h).min(m.y + m.h);
            if top >= end || m.x >= b.x + b.w || b.x >= m.x + m.w {
                out.push(b);
                continue;
            }
            if top > b.y {
                out.push(r(b.x, b.y, b.w, top - b.y));
            }
            if b.x < m.x {
                out.push(r(b.x, top, m.x - b.x, end - top));
            }
            if b.x + b.w > m.x + m.w {
                out.push(r(m.x + m.w, top, b.x + b.w - m.x - m.w, end - top));
            }
            if end < b.y + b.h {
                out.push(r(b.x, end, b.w, b.y + b.h - end));
            }
        }
        std::mem::swap(&mut bands, &mut out);
    }
    bands
}

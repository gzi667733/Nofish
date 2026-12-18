use crate::shell::Rect;

pub fn place(area: Rect, side: i32, x: f64, y: f64, size: (i32, i32), dpi: u32) -> Rect {
    let (w, h) = size;
    let dw = area.w as i64 - w as i64;
    let dh = area.h as i64 - h as i64;
    let (ax, ay) = match side {
        1 => (0, dh),
        2 => (dw, dh),
        3 => (dw / 2, 0),
        4 => (0, dh / 2),
        5 => (dw, dh / 2),
        _ => (dw / 2, dh),
    };
    let offset = |d: f64| (d * dpi as f64 / 96.0).round() as i32 as i64;
    area.fit(
        area.x as i64 + ax + offset(x),
        area.y as i64 + ay + offset(y),
        w.min(area.w),
        h.min(area.h),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_and_scaled_offset() {
        let area = Rect {
            x: 30,
            y: 10,
            w: 640,
            h: 360,
        };
        assert_eq!(
            place(area, 0, 0., 0., (200, 40), 96),
            Rect {
                x: 250,
                y: 330,
                w: 200,
                h: 40
            }
        );
        assert_eq!(place(area, 1, -20., 0., (200, 40), 144).x, 30);
    }
}

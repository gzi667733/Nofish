use super::*;
impl Canvas {
    // The foreground thumbnail must not inherit the rear border or shadow.
    pub(crate) fn card_surface(&self, points: &[(f32, f32)]) {
        unsafe {
            GdipSetCompositingMode(self.g, CompositingModeSourceCopy);
            self.card_fill(points, 0x01000000);
            GdipSetCompositingMode(self.g, CompositingModeSourceOver);
        }
    }
    pub(crate) fn card_fill(&self, points: &[(f32, f32)], color: u32) {
        let path: Vec<_> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut brush = null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 {
                GdipFillPolygon(
                    self.g,
                    brush.cast(),
                    path.as_ptr(),
                    path.len() as i32,
                    FillModeWinding,
                );
                GdipDeleteBrush(brush.cast());
            }
        }
    }
    pub(crate) fn card_stroke(&self, points: &[(f32, f32)], width: f32, color: u32) {
        let path: Vec<_> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 {
                GdipDrawPolygon(self.g, pen, path.as_ptr(), path.len() as i32);
                GdipDeletePen(pen);
            }
        }
    }
    fn stroke(&self, points: &[(f32, f32)], width: f32, color: u32) {
        unsafe {
            let mut pen = null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) != 0 {
                return;
            }
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            for pair in points.windows(2) {
                GdipDrawLine(self.g, pen, pair[0].0, pair[0].1, pair[1].0, pair[1].1);
            }
            GdipDeletePen(pen);
        }
    }
    pub fn wear_icons(&self, x: i32, y: i32, sun: i32) {
        let trace = |x: i32, points: &[(i32, i32)]| {
            let path: Vec<_> = points
                .iter()
                .map(|(a, b)| ((x + a) as f32, (y + b) as f32))
                .collect();
            self.stroke(&path, 1.25, 0xffdae5f3);
        };
        trace(
            x,
            &[
                (0, 2),
                (4, 0),
                (5, 2),
                (8, 2),
                (9, 0),
                (13, 2),
                (12, 6),
                (10, 5),
                (10, 12),
                (3, 12),
                (3, 5),
                (1, 6),
                (0, 2),
            ],
        );
        trace(sun, &[(0, 10), (14, 10)]);
        trace(sun, &[(3, 9), (4, 7), (6, 6), (8, 6), (10, 7), (11, 9)]);
        trace(sun, &[(7, 0), (7, 3)]);
        trace(sun, &[(1, 3), (2, 4)]);
        trace(sun, &[(12, 4), (13, 3)]);
    }
    pub fn weather_icon(&self, b: R, code: i32, size: i32, mono: bool) {
        let k = size as f32 / 24.;
        let x = (b.x + (b.w - size) / 2) as f32;
        let y = (b.y + (b.h - size) / 2) as f32;
        let color = |v| if mono { WHITE } else { v };
        let line = |x1: f32, y1: f32, x2: f32, y2: f32, weight: f32, col| {
            self.stroke(
                &[(x + k * x1, y + k * y1), (x + k * x2, y + k * y2)],
                k * weight,
                color(col),
            )
        };
        let sun = 0xffffcc53;
        if code <= 2 {
            let (a, t, r) = if code == 0 {
                (12., 12., 5.5)
            } else {
                (8., 8., 4.)
            };
            line(a - 0.1, t, a + 0.1, t, 2. * r, sun);
            for n in 0..8 {
                let (s, c) = (std::f32::consts::FRAC_PI_4 * n as f32).sin_cos();
                line(
                    a + c * (r + 2.),
                    t + s * (r + 2.),
                    a + c * (r + 4.),
                    t + s * (r + 4.),
                    1.8,
                    sun,
                );
            }
            if code == 0 {
                return;
            }
        }
        let base = match code {
            1 | 2 => 17.,
            3 => 15.,
            _ => 11.5,
        };
        let cloud = match code {
            1 | 2 => 0xfff0f7ff,
            3 => 0xffd3ddeb,
            _ => 0xffb4c8e1,
        };
        line(5., base, 19., base, 7.5, cloud);
        line(8., base - 2., 9., base - 2., 8., cloud);
        line(13., base - 3.5, 14., base - 3.5, 10.5, cloud);
        match code {
            45 | 48 => {
                for y in [18., 21.5] {
                    line(5., y, 19., y, 1.7, cloud);
                }
            }
            71..=77 | 85 | 86 => {
                for (a, b) in [(6., 18.), (16., 18.), (11., 21.)] {
                    line(a, b, a + 0.1, b, 2.6, WHITE);
                }
            }
            95..=99 => {
                line(13., 14., 10., 18., 2.1, sun);
                line(10., 18., 14., 18., 2.1, sun);
                line(14., 18., 11., 22., 2.1, sun);
            }
            51..=67 | 80..=82 => {
                for a in [7., 12., 17.] {
                    let y = if a == 12. { 19. } else { 17. };
                    line(a, y, a - 1.4, y + 3., 1.9, 0xff69c9ff);
                }
            }
            _ => {}
        }
    }
    pub(super) fn press_light(&self, b: R, alpha: u32) {
        // Soft white falloff, strongest just above the centre of the icon.
        let cx = b.x as f32 + b.w as f32 * 0.5;
        let cy = b.y as f32 + b.h as f32 * 0.48;
        let radius = b.w.min(b.h) as f32 * 0.50;
        let mut previous = 0;
        for n in (1..=16).rev() {
            let t = n as f32 / 16.;
            let level = (alpha as f32 * 0.30 * (1. - t).powf(1.4)).round() as u32;
            if level > previous {
                let mut brush = null_mut();
                let radius = radius * t;
                unsafe {
                    GdipCreateSolidFill((level - previous) << 24 | 0xffffff, &mut brush);
                    GdipFillEllipse(
                        self.g,
                        brush.cast(),
                        cx - radius,
                        cy - radius,
                        radius * 2.,
                        radius * 2.,
                    );
                    GdipDeleteBrush(brush.cast());
                }
                previous = level;
            }
        }
    }
    pub fn fill(&self, b: R, r: i32, color: u32) {
        self.gradient(b, r, color, color);
    }
    pub fn gradient(&self, b: R, r: i32, a: u32, z: u32) {
        unsafe {
            if b.w < 1 || b.h < 1 {
                return;
            }

            let brush: *mut GpBrush = if a == z {
                let mut solid = null_mut();
                GdipCreateSolidFill(a, &mut solid);
                solid.cast::<GpBrush>()
            } else {
                let mut line = null_mut();
                GdipCreateLineBrushFromRectI(
                    &Rect {
                        X: b.x,
                        Y: b.y,
                        Width: b.w,
                        Height: b.h,
                    },
                    a,
                    z,
                    LinearGradientModeForwardDiagonal,
                    WrapModeTileFlipXY,
                    &mut line,
                );
                line.cast()
            };
            self.fill_brush(b, r, brush);
        }
    }
    pub fn island_indicator(&self, b: R, eye: u32) {
        const BLACK: u32 = 0xff000000;
        let edge = 0xff000000 | eye;
        let radius = b.h / 2;
        unsafe {
            let mut line = null_mut();
            let bounds = Rect {
                X: b.x,
                Y: b.y,
                Width: b.w,
                Height: b.h,
            };
            if GdipCreateLineBrushFromRectI(
                &bounds,
                edge,
                edge,
                LinearGradientModeHorizontal,
                WrapModeTileFlipXY,
                &mut line,
            ) != 0
            {
                self.fill(b, radius, BLACK);
                return;
            }
            // Keep both rounded ends saturated and the centre genuinely black.
            let colors = [edge, edge, BLACK, BLACK, edge, edge];
            let stops = [0.0, 0.04, 0.28, 0.72, 0.96, 1.0];
            if GdipSetLinePresetBlend(line, colors.as_ptr(), stops.as_ptr(), colors.len() as i32)
                != 0
            {
                GdipDeleteBrush(line.cast());
                self.fill(b, radius, BLACK);
                return;
            }
            self.fill_brush(b, radius, line.cast());
        }
    }
    // Consumes the GDI+ brush after drawing the rounded rectangle.
    unsafe fn fill_brush(&self, b: R, r: i32, brush: *mut GpBrush) {
        unsafe {
            let d = (r * 2).min(b.w).min(b.h);
            if d <= 1 {
                GdipFillRectangleI(self.g, brush, b.x, b.y, b.w, b.h);
            } else {
                let mut path = null_mut();
                GdipCreatePath(FillModeWinding, &mut path);
                for (x, y, angle) in [
                    (b.x, b.y, 180.),
                    (b.x + b.w - d, b.y, 270.),
                    (b.x + b.w - d, b.y + b.h - d, 0.),
                    (b.x, b.y + b.h - d, 90.),
                ] {
                    GdipAddPathArcI(path, x, y, d, d, angle, 90.);
                }
                GdipClosePathFigure(path);
                GdipFillPath(self.g, brush, path);
                GdipDeletePath(path);
            }
            GdipDeleteBrush(brush);
        }
    }
    pub fn battery(&self, x: i32, mid: i32, value: i32) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(0xd9ffffff, 1.2, UnitPixel, &mut pen);
            let mut path = null_mut();
            GdipCreatePath(FillModeWinding, &mut path);
            for (dx, dy, a) in [(0, -5, 180.), (15, -5, 270.), (15, 1, 0.), (0, 1, 90.)] {
                GdipAddPathArcI(path, x + dx, mid + dy, 4, 4, a, 90.);
            }
            GdipClosePathFigure(path);
            GdipDrawPath(self.g, pen, path);
            GdipDeletePath(path);
            GdipDeletePen(pen);
        }
        self.fill(r(x + 20, mid - 2, 2, 5), 1, 0xb0ffffff);
        self.fill(
            r(x + 2, mid - 3, (value.clamp(0, 100) * 15 + 50) / 100, 6),
            1,
            WHITE,
        );
    }
}

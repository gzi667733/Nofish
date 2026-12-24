// SPDX-License-Identifier: AGPL-3.0-only
//! 静态灵动岛草图。坐标单位为逻辑像素，颜色为 ARGB。
use crate::Rect;

/// 一个带填充色的圆角矩形。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: i32,
    pub color: u32,
}

/// 依次返回黑色胶囊和两只静态眼睛。尺寸不足时按最小草图尺寸绘制。
pub fn sketch(width: i32, height: i32, accent: u32) -> [Shape; 3] {
    let height = height.clamp(24, 80);
    let width = width.max(height + 32);
    let eye_height = (height * 35 / 100).clamp(10, 16);
    let eye = |x| Shape {
        rect: Rect::new(x, (height - eye_height) / 2, 7, eye_height),
        radius: 3,
        color: accent,
    };
    [
        Shape {
            rect: Rect::new(0, 0, width, height),
            radius: height / 2,
            color: 0xff000000,
        },
        eye(height / 2),
        eye(height / 2 + 15),
    ]
}

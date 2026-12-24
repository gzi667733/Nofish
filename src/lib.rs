// SPDX-License-Identifier: AGPL-3.0-only
//! Nofish 的 Console 材质与静态灵动岛草图。
#![forbid(unsafe_code)]
#![doc=include_str!("../docs/COMPONENTS.md")]

pub mod glass;
pub mod island;

/// 位置和尺寸。材质使用物理像素，灵动岛布局使用逻辑像素。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
}

use Rect as R;
const fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w, h)
}

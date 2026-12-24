# Nofish 视觉组件

`nofish-visuals` 是从 Nofish 0.2.8 桌面端独立整理的 Rust 库，包含 Console 材质和灵动岛静态草图两部分。它只处理宿主传入的像素、几何尺寸和颜色，零外部依赖。需要直接使用桌面软件，请下载 [Windows 版 Nofish.exe](https://github.com/gzi667733/Nofish/releases/latest)。

## 构建与测试

使用 Rust 1.88 或更高版本，在仓库根目录运行以下命令。

```sh
cargo build --release --locked --offline
cargo test --locked --offline
cargo doc --no-deps --locked --offline
```

构建结果是 Rust 库。可在自己的 Cargo 项目中通过路径依赖接入。

```toml
[dependencies]
nofish-visuals = { path = "../Nofish" }
```

## Console 材质

`Surface::render` 使用物理像素坐标，半径按逻辑像素指定。传入连续的 BGRA 底图，函数只截取需要的区域，按整张壁纸的网格做模糊、调色和重建，再处理圆角、折射和高光。返回预乘 BGRA。若底图不可用，玻璃有独立的回退底色。`Transparent` 可直接叠加到宿主背景。玻璃模式的透明度参与调节模糊和着色，和普通透明的 Alpha 不同。

```rust
use nofish_visuals::{Rect, glass::{Background, Material, Surface}};

let pixels = [155, 90, 55, 255].repeat(640 * 160);
let wallpaper = Background {
    pixels: &pixels, width: 640, height: 160,
    screen: Rect::new(0, 0, 640, 160),
};
let bar = Surface {
    rect: Rect::new(40, 50, 560, 70), scale: 1.25, radius: 28.0,
    flush_top: false, material: Material::Liquid, transparency: 0.8,
};
let mut image = vec![0; 560 * 70 * 4];
bar.render(&mut image, Some(wallpaper)).unwrap();
assert_eq!(image[3], 0);
assert_eq!(image[(35 * 560 + 280) * 4 + 3], 255);
```

## 灵动岛静态草图

按顺序绘制三个圆角矩形即可看到黑色胶囊与两只眼睛。坐标使用逻辑像素，颜色使用 ARGB。高度限制在 24 至 80 之间，宽度至少比高度多 32。示例不需要窗口、网络、时钟或输入事件。

```rust
use nofish_visuals::{Rect, island::sketch};

let [body, left, right] = sketch(350, 40, 0xffa827f0);
assert_eq!(body.rect, Rect::new(0, 0, 350, 40));
assert_eq!(body.radius, 20);
assert_eq!(left.color, right.color);
assert_eq!(right.rect.x - left.rect.x, 15);
```

此快照只提供静态草图接口。原来的动态绘制接口已移出公开库，使用旧接口的项目升级前请核对依赖。完整桌面应用的页面切换、动画、通知、天气、窗口管理、左侧卡片等实现均未随库提供。

## 使用许可

组件按 [AGPL-3.0-only](../LICENSE) 提供，允许商用。分发受许可约束的修改版时，请保留适用声明，按协议许可并提供相应源码。若修改版支持远程网络交互，还需遵守第 13 条。请同时阅读[来源和第三方声明](../NOTICE.md)。

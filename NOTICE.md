# Nofish 视觉组件许可与来源

Copyright © 2026 不吃鱼pro

[GNU Affero General Public License 第 3 版](LICENSE)（`AGPL-3.0-only`）适用于本仓库中 `nofish-visuals` 的自有代码、测试、构建清单与配套组件文档。作者对有权授权的部分单独提供此许可。第三方内容保留其原有权利和声明。

## 组件范围

- Console 材质包括滤镜、局部采样、玻璃折射、圆角、高光和透明背景。
- 灵动岛仅含静态黑色胶囊和双眼的几何与配色示例。

## 第三方

材质参考并改编了 Kyant 的 AndroidLiquidGlass，Copyright 2025 Kyant，遵循 [Apache License 2.0](docs/third-party/android-liquid-glass/LICENSE)。[来源及修改记录](docs/third-party/android-liquid-glass/NOTICE.md)随库保留。此次独立整理将原有滤镜和透镜绘制移至 `src/glass/filter.rs` 与 `src/glass.rs`，并增加不依赖桌面应用的像素接口。

## Windows 桌面产品

Releases 中的 Nofish.exe 是独立的完整桌面应用。[0.2.8 附带许可 1.2](docs/DESKTOP-LICENSE-1.2.txt)与[0.2.9 正式版、先行版及 0.2.10 正式版许可 1.3](docs/DESKTOP-LICENSE.txt)分别适用于相应版本。页面切换、左侧卡片、灵动岛动画与业务面板等桌面端实现、产品标识、软件截图、动图及指针美术资源不属于公开组件授权范围。详见[许可与第三方声明](docs/LICENSING.md)。既有版本的许可不受影响，桌面版条款不缩减 AGPLv3 授予的权利。

# 组件与桌面应用的许可

仅 Console 材质、灵动岛静态草图及配套代码和组件文档采用 [GNU AGPL 第 3 版](../LICENSE)，其材质沿用下列 AndroidLiquidGlass 署名与许可。请阅读[范围与来源声明](../NOTICE.md)。

## Windows 桌面版

所有个人用户都可以为非商业目的免费安装、运行及更新官方 EXE。允许分享官方下载链接，未经授权不得转载成品、改名销售或换码传播。

- **0.2.8 正式版**保留[随包许可 1.2](DESKTOP-LICENSE-1.2.txt)和[隐私说明](PRIVACY-0.2.8.txt)。此前取得的源码仍按取得时附带的许可使用。
- **0.2.9 正式版、先行版及 0.2.10 正式版**随附[桌面版许可 1.3](DESKTOP-LICENSE.txt)。完整桌面程序闭源，除法律另有不可排除的规定外，未经授权不得修改、二次开发或再分发其专有部分。
- 历史隐私说明可查看 [0.2.9 正式版](PRIVACY-0.2.9.txt)和 [0.2.9 先行版](PRIVACY-0.2.9-preview.1.txt)。
- 公开组件沿用 AGPL-3.0-only。桌面版许可不限制已获得的开源权利。

单文件版首次启动时将许可与说明写入本机的 %LOCALAPPDATA%\Nofish\Licenses 目录。下表列出桌面端的第三方声明，公开视觉库不依赖这些字体文件、天气数据和桌面端 Rust 依赖。

| 用途 | 文件 |
| --- | --- |
| OPPO Sans 4.0 字体 | [字体原始许可](third-party/oppo-sans.txt) |
| 中文拼音检索 | [Unicode 数据许可](third-party/unicode-license-v3.txt) |
| 玻璃渲染 | [改动说明](third-party/android-liquid-glass/NOTICE.md) 与 [Apache-2.0 许可](third-party/android-liquid-glass/LICENSE) |
| Rust 依赖 | [版本与许可原文](third-party/rust-notices.txt) |
| 微信和 Codex 消息来源标识 | [本机应用图标说明](third-party/brands.txt) |
| 天气与离线地名 | [MET Norway 与 GeoNames 数据来源和许可](third-party/weather.txt) |

桌面端依赖变化时需核对 Cargo.lock、包元数据和随附许可，打包脚本会检查锁文件与声明中的校验值。图标记录的是来源和用途，不代表另获品牌授权。

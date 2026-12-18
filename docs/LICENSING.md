# Nofish 许可与第三方资源

[个人非商业使用许可](../LICENSE)仅覆盖 Nofish 自有部分。个人可自行修改、编译和测试。公开分享二次开发的源码时，注明原项目 Nofish 和原作者不吃鱼pro即可，无需另行申请。署名不授予商用权或成品分发权。

禁止商用。对外分发原版或修改版 EXE、安装包等成品须事先取得作者书面授权。未经授权不得换码传播或重定向赞助款，即使免费提供也适用。第三方组件继续遵循各自许可。

单文件版在首次启动时把许可和说明写入 %LOCALAPPDATA%\Nofish\Licenses，同级 fonts 目录保存字体和字体许可。独立发布使用 build/Package-Nofish.ps1。本机开发构建从项目目录查阅以下文件。

| 用途 | 文件 |
| --- | --- |
| OPPO Sans 4.0 字体 | [字体原始许可](../native/nofish-desktop/fonts/OPPO%20Sans%204.0%20License%20Notice.txt) |
| 中文拼音检索 | [Unicode 数据许可](third-party/unicode-license-v3.txt) |
| 玻璃渲染 | [改动说明](third-party/android-liquid-glass/NOTICE.md) 与 [Apache-2.0 许可](third-party/android-liquid-glass/LICENSE) |
| Rust 依赖 | [版本与许可原文](../native/nofish-desktop/assets/rust-notices.txt) |
| 微信和 Codex 消息来源标识 | [本机应用图标说明](third-party/brands.txt) |
| 天气与离线地名 | [MET Norway 与 GeoNames 数据来源和许可](third-party/weather.txt) |

桌面端依赖变化时需核对 Cargo.lock、包元数据和随附许可，打包脚本会检查锁文件与声明中的校验值。图标记录的是来源和用途，不代表另获品牌授权。

## 玻璃渲染来源核对 · 2026-12-17

- 透镜曲线和饱和度系数直接参考 [AndroidLiquidGlass 固定版本](https://github.com/Kyant0/AndroidLiquidGlass/tree/65ab177e90e5c1d8c62e70cf7755841982da65f6) 的 Shaders.kt 和 ColorFilter.kt。上游采用 Apache-2.0，随包保留许可、版权及修改说明。
- [壁纸采样](../native/nofish-desktop/src/wallpaper.rs)按滤镜半径计算裁剪范围，让移动窗口与全图滤镜使用同一采样原点。[Rust 滤镜](../native/nofish-runtime/src/glass.rs)按模糊强度降采样，执行水平和垂直高斯卷积，再用双线性插值恢复分辨率。
- [窗口合成](../native/nofish-desktop/src/canvas/glass.rs)逐行计算圆角、边缘折射和高光，输出预乘透明度的 BGRA 像素。Windows 版本不加载 Android 框架或 C# 渲染器。

## 其他核对范围

本次重写的 PowerShell 工具只用于开发，未随 EXE 分发。微信未读数从 Windows 辅助功能提供的会话文字中解析。通知图标通过 Windows 读取本机应用，发布包不内置微信、ChatGPT 或 Codex 的品牌图。

## 天气数据维护

预报和地名数据的许可独立于 Nofish 自有代码。公开发布前请阅读并确认 [MET Norway 的使用条件](https://api.met.no/doc/TermsOfService)。构建时可设置 NOFISH_WEATHER_CONTACT 为公开的项目联络网址或邮箱，随应用标识一起发送。请勿填写私密信息或密钥。未提供时仅发送应用名、版本和平台用途。若应用总流量接近每秒 20 次请求，请先与服务方协商。

重新生成离线表时，使用 [数据来源说明](third-party/weather.txt)中的两份 GeoNames 压缩包，在项目根目录运行 `python tools/weather-cities.py cities15000.zip CN.zip` 并更新数据提取日期。

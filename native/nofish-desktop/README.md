# Nofish 桌面端源码导航

Rust 入口在 [src/main.rs](src/main.rs)。`Desk` 持有窗口和共享状态，`Page` 表示当前弹窗，`Action` 表示点击目标。每个功能的入口文件声明子模块，同名目录负责具体实现。

## 按改动查找文件

| 要修改的内容 | 从这里开始 | 相关实现 |
| --- | --- | --- |
| 灵动岛 | [island.rs](src/island.rs) 管理展开、刷新、动画和通知监听 | [布局和点击范围](src/island/layout.rs) · [胶囊绘制](src/island/render.rs) · [通知和天气面板](src/island/panel.rs) · [点击和拖动](src/island/interaction.rs) · [隐藏规则](src/island/visibility.rs) |
| 天气预报 | [weather.rs](src/weather.rs) 负责后台刷新和状态 | [地名与时区](src/weather/city.rs) · [查询间隔与缓存](src/weather/cache.rs) · [HTTP 与解压](src/weather/http.rs) · [预报汇总](src/weather/forecast.rs) |
| Console 和弹窗事件 | [events.rs](src/events.rs) 分派 Windows 消息和键盘输入 | [鼠标和拖放](src/events/pointer.rs) · [动作和菜单](src/events/actions.rs) · [弹窗切换和刷新](src/events/popup.rs) · [定时器](src/events/timers.rs) |
| 快速添加 | [quick.rs](src/quick.rs) 管理勾选和各分类的添加状态 | [入口筛选](src/quick/scan.rs) · [安装信息](src/quick/scan/registered.rs) · [表格](src/quick/table.rs) · [快捷方式](src/files/shortcut.rs) |
| 软件更新 | [update.rs](src/update.rs) 处理检查周期、提醒和忽略的版本 | [正式版与附件校验](src/update/release.rs) · [下载与替换](src/update/install.rs) · [网络连接](src/https.rs) |
| 设置页 | [settings.rs](src/settings.rs) 定义设置项、范围和开关默认值 | [页面布局](src/settings/panel.rs) · [输入、保存和生效](src/settings/changes.rs) · [初始配置和恢复](src/data.rs) |
| 控制中心 | [controls.rs](src/controls.rs) 管理设备查询线程、快照和请求状态 | [操作](src/controls/actions.rs) · [面板](src/controls/panel.rs) · [开发预览](src/controls/preview.rs) |
| 左侧窗口卡片 | [running/cards.rs](src/running/cards.rs) 管理卡片顺序、滚动和选中 | [裁剪和遮挡](src/running/cards/geometry.rs) · [DWM 缩略图生命周期](src/running/cards/thumbnails.rs) · [卡片绘制](src/running/cards/render.rs) |
| 绘图 | [canvas.rs](src/canvas.rs) 管理像素缓冲和帧 | [材质](src/canvas/glass.rs) · [图形](src/canvas/paint.rs) · [文字](src/canvas/text.rs) · [图标](src/canvas/images.rs) · [悬停动画](src/canvas/animation.rs) · [窗口更新和导出](src/canvas/present.rs) |

## 跨模块改动

- **窗口定位**由 [display.rs](src/display.rs) 处理坐标和缩放。[coverage.rs](src/display/coverage.rs) 判断窗口是否覆盖屏幕。[console_hide.rs](src/console_hide.rs) 和灵动岛各自决定如何显示。
- **新增点击动作**时，先在绘制代码里登记命中区域，再处理对应动作。设置和控制中心分别使用自己的 `Op`。灵动岛使用 `Slot`，布局和点击判断共用 `slots()`。
- **修改消息来源**时查看 [feed.rs](src/feed.rs)、[wechat.rs](src/wechat.rs) 和 [weather.rs](src/weather.rs)。面板使用已有的数据绘图。
- **修改启动台搜索**时查看 [launcher_search.rs](src/launcher_search.rs)。全盘索引在 [file_index.rs](src/file_index.rs) 和 [index_service.rs](src/index_service.rs)，映射文件操作在 [files.rs](src/files.rs)。

## 本地验证

在本目录运行以下命令。涉及原生窗口的测试按顺序执行，避免多个测试争用窗口类。

```powershell
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
cargo test --locked --release --all-features -- --test-threads=1
```

只检查天气时，运行 `cargo test --offline --locked --features single-exe weather:: -- --test-threads=1`。默认使用本地预报样例和回环 HTTP 服务，真实气象服务测试需单独指定。图标放大和回弹的时间曲线在[图标动效](src/motion/icons.rs)中。

仅在开发构建中启用 `dev-preview` 生成离屏截图。下面的命令使用独立数据目录，模拟窗口和设备仅用于预览。时间、显示器和字体会影响截图。

```powershell
cargo build --locked --features dev-preview
$dir = Join-Path $env:TEMP ("Nofish-preview-" + [guid]::NewGuid())
& .\target\debug\Nofish.exe --data "$dir\Data" --preview "$dir\frames" | Out-Null
```

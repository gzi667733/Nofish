![Nofish，给打工人和开发者的简洁桌面。顶部是灵动岛，底部是 Console。](docs/screenshots/desktop.png)

<p align="center">
  <strong><a href="https://github.com/gzi667733/Nofish/releases/download/v0.2.1/Nofish.exe">下载 Nofish 0.2.1 · Windows x64</a></strong>
  &nbsp; · &nbsp; <a href="https://github.com/gzi667733/Nofish/releases/tag/v0.2.1">发布说明与校验值</a>
  &nbsp; · &nbsp; <a href="CONTRIBUTING.md">更新日志</a>
  &nbsp; · &nbsp; <a href="docs/PRIVACY.txt">隐私说明</a>
  &nbsp; · &nbsp; <a href="LICENSE">使用许可</a>
</p>

# Nofish

Nofish 是用 Rust 写的 Windows 桌面工具。写代码、查文件、回消息时，常用操作都在屏幕边缘，中间留给正在做的事。

底部的 **Console** 可以固定应用、整理文件夹、切换窗口。顶部的**灵动岛**显示时间、天气和未读消息。你可以保留 Windows 任务栏，也可以让 Console 接手。

**第一次用**，下载上方的 `Nofish.exe`，双击运行，在 Console 空白处右键打开「设置」。默认保留系统任务栏和 Win 键的原有行为。个人非商业使用免费。

## 界面一览

以下界面由 Nofish 的 Windows 原生预览程序渲染，使用演示壁纸和示例数据。点击图片可查看原图。

### 一个搜索框，找软件也找文件

| 启动台 | 全盘搜索 |
| :--- | :--- |
| [![启动台中固定的常用应用和系统工具](docs/screenshots/launcher.png)](docs/screenshots/launcher.png) | [![打开全盘搜索后，按文件名查询不同磁盘中的文件和目录](docs/screenshots/search.png)](docs/screenshots/search.png) |
| 输入名称或拼音启动应用，拖动图标调整顺序。 | 打开「全盘」开关，输入文件名就能看到匹配项和所在目录。 |

首次开启全盘搜索需要管理员授权安装 Nofish File Search。服务仅在全盘搜索期间运行，文件名索引保存在本机。关闭全盘搜索后，右键开关可卸载服务并清除索引。

### 抬头看天气，点开看未读

![灵动岛的天气预报、微信和 Codex 未读列表，以及有消息和无消息时的收起状态](docs/screenshots/island.png)

点击天气图标可查看逐日预报。点击铃铛只看未读的微信与 Codex 消息，选择一条即可跳转。全屏时，灵动岛可收成一条细线，新消息会让边缘闪动。详见[灵动岛使用说明](docs/灵动岛.md)。

### 单独调低一个应用的声音

<img src="docs/screenshots/controls.png" width="740" alt="控制中心中的 Wi-Fi、蓝牙、游戏模式与分应用音量调节">

从控制中心切换 Wi-Fi、蓝牙或音频设备，也能只调低浏览器音量。开启游戏模式后，Nofish 桌面进程退出，系统任务栏恢复。默认按 `Ctrl + Alt + G` 返回。

### 按自己的习惯布置桌面

| 外观与窗口动画 | Console 位置与布局 |
| :--- | :--- |
| [![选择液态玻璃、磨砂玻璃或普通透明材质](docs/screenshots/appearance.png)](docs/screenshots/appearance.png) | [![调整 Console 大小、间距、偏移和左侧窗口卡片](docs/screenshots/console-settings.png)](docs/screenshots/console-settings.png) |

可以为 Console、启动台与灵动岛分别选择材质。开启左侧窗口卡片后，滚轮可浏览更多窗口，点击卡片即可切换。

## 快速上手

1. 双击单文件版 `Nofish.exe`。首次启动时，程序会准备字体、许可文件和数据目录。
2. 在 Console 空白处右键选择「设置」。在「Console」里固定软件、调整位置和大小，在「启动台」里设置应用入口。
3. 想用 Console 替代系统任务栏时，建议先在 Windows 设置中开启「自动隐藏任务栏」，再打开「设置 → Console → 停用 Windows 任务栏」。这个选项对所有屏幕生效，关闭该选项或退出 Nofish 后恢复系统任务栏。
4. 在「设置 → 关于」查看版本、开发者、隐私说明和天气来源。
5. GitHub Releases 的官方 EXE 在「设置 → 赞助」提供微信赞助码。赞助完全自愿，不影响任何功能。公开源码不含该页面和收款资料，自行编译时不会出现赞助入口。

| 想做什么 | 如何操作 |
| --- | --- |
| 启动或切换软件 | 在 Console 固定常用应用，点击运行中的图标切换或最小化窗口。左侧卡片支持滚轮切换。 |
| 关闭应用 | 右键 Console 上运行中的应用，可关闭一个窗口或该应用的全部窗口。「彻底退出应用」会在确认后强制结束相关窗口所属的进程，未保存的内容可能丢失。 |
| 创建桌面快捷方式 | 从启动台或分类中把应用、文件或文件夹拖到桌面空白处。原件留在原处，同名快捷方式会自动加序号。按 `Esc` 可取消拖动。 |
| 查找文件 | 启动台默认搜索应用。打开「全盘搜索」后可按文件名搜索本地磁盘。 |
| 整理文件 | 在文件分类里映射目录。拖入或删除会直接操作磁盘文件。启动台的「移除」仅移除入口。 |
| 查看消息 | 点击灵动岛的铃铛，选择一条微信或 Codex 未读通知。全屏时可点击顶部细线恢复显示。 |
| 调整玻璃效果 | 在「设置 → 外观」中调整材质和透明度。液态玻璃和磨砂玻璃自动跟随系统静态壁纸。 |
| 进入游戏模式 | 从控制中心开启，桌面进程退出，Windows 任务栏恢复。点击托盘图标、重新运行程序或按 `Ctrl + Alt + G` 唤醒。 |

游戏模式的恢复快捷键可在「设置 → Console → 游戏恢复键」中更改。

## 常用设置

- **窗口切换**　在「设置 → Console」开启「常驻左侧窗口卡片」。最多同时展示三张，滚动鼠标滚轮切换。应用最大化或全屏时，可以让底部 Console 贴边显示任务栏，或收为可点击的细线。
- **系统状态**　在「设置 → 信息栏」里打开「显示 CPU 和内存」。如果只想看占用，可关掉「点击 CPU 和内存打开任务管理器」。
- **天气**　在「设置 → 灵动岛 → 天气城市」输入城市名或拼音，保存后点击灵动岛的天气图标。点击「清除」可停止后续查询。天气使用 [MET Norway 预报和 GeoNames 离线城市表](docs/third-party/weather.txt)，无需密钥，通常可查看约 9 天预报。
- **预报刷新**　同一地点的联网查询至少间隔 3 小时。服务方指定的有效期更长时，以较晚时间为准。期间点击「刷新」会从本地预报读取当前时段，面板底部的联网时间可能不变。断网时若仍有可用预报，面板会标记「离线缓存」。

## 程序与数据

| 版本 | 程序路径 | 默认数据目录 |
| --- | --- | --- |
| 单文件版 | `dist\Nofish.exe` | `%LOCALAPPDATA%\Nofish\Data` |
| 本机构建版 | `bin\Nofish\Nofish.exe` | `bin\Nofish\Data` |

从旧版升级时，先退出 Nofish，再用对应版本的 `Nofish.exe` 替换旧程序。保留原数据目录即可沿用设置。也可以用 `--data` 指定目录。配置损坏时程序会尝试读取恢复副本。

## 0.2.1 更新重点

- **双微信登录**　两个微信都收进托盘后，可以从「后台应用」分别打开。点击灵动岛通知时，Nofish 会尝试唤醒收到消息的账号，两个账号的未读提醒分开处理。
- **窗口动画**　优化从 Console 和左侧卡片收起、还原窗口的效果，减少闪白、重影和 Edge 等应用的重复缩放。

[完整更新日志](CONTRIBUTING.md)

## 从源码构建

自行构建时，可用 `NOFISH_WEATHER_CONTACT` 提供公开的项目联系网址或邮箱，详见[天气服务说明](docs/LICENSING.md)。

在 Windows 上安装 Rust MSVC 工具链、Visual Studio C++ 生成工具和 Windows SDK。在项目根目录打开 PowerShell，按需要选择构建命令。

```powershell
# 生成单文件版
.\build\Package-Nofish.ps1

# 生成本机版，执行前先退出正在使用该路径的 Nofish
.\build\Build-Nofish.ps1
```

[版本与优化记录](CONTRIBUTING.md) · [灵动岛使用说明](docs/灵动岛.md) · [源码导航与测试](native/nofish-desktop/README.md) · [第三方资源](docs/LICENSING.md)

## 使用许可

Nofish 供个人免费、非商业使用。你可以自行修改、编译和测试，无需另行申请。公开分享二次开发后的源码时，注明原项目和原作者即可，署名格式不限。下面是一种写法。

> 本项目基于 Nofish 修改，原作者为不吃鱼pro。

欢迎分享官方下载链接。对外分发原版或修改版 EXE、安装包等成品仍须禁止商业化。禁止将 Nofish 的自有代码或程序改名转卖、收费打包或用于商业服务。

**禁止擅自添加、替换或覆盖收款码、改动赞助链接后传播，即使软件免费下载。** 请勿冒用作者名义收款。详见[软件使用许可](LICENSE)和[第三方资源说明](docs/LICENSING.md)。

下载后可在文件所在目录运行 `Get-FileHash .\Nofish.exe -Algorithm SHA256`，将结果与作者在官方发布渠道单独公布的校验值核对。若校验值不符或收款人信息异常，请勿运行可疑版本或付款。

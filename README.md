# MCHOSE 2.4G 迈从鼠标电量托盘 · Rust 版

<p align="center">
  <b>简体中文</b> | <a href="README.en.md">English</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/language-Rust-DEA584" alt="Rust">
  <img src="https://img.shields.io/badge/license-MIT-green" alt="MIT">
  <a href="https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/latest"><img src="https://img.shields.io/badge/release-v2.4.1-blue" alt="release v2.4.1"></a>
  <img src="https://img.shields.io/badge/verified%20on-MCHOSE%20A7%20Pro-orange" alt="A7 Pro">
</p>

一个不依赖厂商套件的 Windows 托盘程序：在任务栏通知区域常驻显示迈从（MCHOSE）无线鼠标的电量，并支持切换 DPI 档位、开机自启、按天查看电量变化记录。所有通信都走官方固件的厂商自定义 HID 通道，无需安装 MCHOSE M HUB。

**v2.4.1 为 Rust 重写版**（自 v2.1.0 起）：单个 exe 约 1.03 MiB，无需 Python 或 VC 运行库；配置与电量历史与旧 Python 版完全兼容，直接沿用 `%APPDATA%\MchoseBattery` 下的数据。

<p align="center">
  <img src="rust/docs/panel.png" width="330" alt="电量面板">
  &nbsp;&nbsp;
  <img src="rust/docs/menu.png" width="330" alt="现代右键菜单">
</p>
<p align="center">
  <img src="rust/docs/history.png" width="450" alt="电量记录窗口">
  &nbsp;&nbsp;
  <img src="rust/docs/about.png" width="300" alt="关于窗口">
</p>
<p align="center">
  <img src="rust/docs/troubleshoot.png" width="430" alt="鼠标识别不到？窗口">
</p>

## 📦 下载

从 [Releases](https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/latest) 下载 `MCHOSE-Battery-Tray-v2.4.1.exe`，双击即可运行。程序不联网，数据只保存在 `%APPDATA%\MchoseBattery`。

> 旧 Python 版（v1.0.x）仍可在历史 Release 中获取；当前主分支为 Rust 重写版本。

## ✨ v2.4.1 更新

- **全新文字渲染方案**：自绘界面统一改为 DirectWrite 灰度抗锯齿，透明 / 半透明窗口不再使用带 RGB 彩边的 ClearType；读取系统 gamma 与增强对比度做混色，并按 4 档水平子像素位置缓存字形，小字号更干净、笔画更均匀
- **中文按系统择优、英文数字内嵌 Inter**：中文 UI 字体从系统已安装字体中按优先级选择（Noto Sans SC → 思源黑体 → 苹方 → 鸿蒙 / 小米 / 更纱黑体 → 微软雅黑 UI → …；本机命中 Noto Sans SC）；英文与数字使用内嵌 Inter 精简字库（Regular / SemiBold，仅保留界面用到的 96 个码位）；字重按 Medium 500 / SemiBold 600 校准，避免 Windows 小字号合成粗体发糊
- **更小更快**：精简字库只增加约 83 KB（exe 991,744 → 1,076,736 字节）；启动耗时基本持平，空闲内存约多 2 MB，连续悬停重绘 CPU 明显下降（电量记录列表约 −60%，右键菜单约 −40%）

## ✨ v2.4.0 更新

- **电量记录按日期折叠**：点击日期标题整行即可折叠 / 展开该日明细（松开鼠标才触发），左侧箭头指示当前状态；打开窗口时默认展开最近三天，更早的日期折叠成一行，仍显示「N 条变化 · 掉电 M」摘要。标题行右侧提供「全部收起 / 全部展开」，顶部统计卡片始终统计全部记录，不受折叠影响（[折叠效果预览](rust/docs/history_folded.png)）
- **概览卡片更紧凑**：总变化 / 充电次数 / 循环次数三张卡片改为单行布局——标签在左、数字和「次」靠右，并去掉卡片右侧的装饰图标；卡片变矮后，下方「最近掉电」条与记录列表整体上移，同屏能看到更多记录
- **记录明细更易读**：时间列与日期标题左对齐；时间、电量变化与百分比、幅度徽标、类型与连接方式整体放大并加粗（「掉电 / 充电 / 回升」使用加粗小一号字号），行高略增；同时修复滚动后隐藏的记录行可能挡住日期折叠、「全部收起」等按钮的问题

## ✨ v2.3.1 更新

- **DPI 当前档位即时刷新**：在鼠标本体上切换 DPI 档位后，右键打开托盘菜单会立即重新读取 DPI 配置，不再等下一次电量刷新，也取消了原先最多 30 秒才读取一次的限制；菜单显示期间读到新档位会就地刷新勾选与托盘提示，平时每次电量读取成功后同样会刷新 DPI

## ✨ v2.3.0 更新

- **新增「鼠标识别不到？」窗口**：右键菜单「关于」上方新增入口，打开引导窗口（跟随系统深浅色）。可一键复制给 AI Agent 的排查提示词：自动带上当前版本号，引导先只读排查（不发送未经确认的写入 / 控制型载荷），附 6 个同类开源项目参考与向本仓库提交 PR 的贡献指引；也可直接打开 GitHub 仓库，按钮同样松开鼠标才触发。提示词不含电量记录或其他个人数据
- **右键菜单高亮更跟手**：缓存主面板阴影与内容、整窗底图与子菜单阴影，悬停或切换子菜单时只重画受影响的行，不再整窗重绘
- **贡献文档**：新增 CONTRIBUTING.md、PR 模板与同类开源项目参考清单，欢迎提交新鼠标型号的适配 PR

## ✨ v2.2.2 更新

- **新增「关于」窗口**：右键菜单底部新增「关于」项（右侧显示版本号），打开后显示程序名、版本号、简介与「发布仓库：GitHub.com」链接，点击链接用默认浏览器打开；支持「关闭」按钮与 Esc 关闭
- **改为松开鼠标才触发**：右键菜单项（打开面板、电量记录… 等）、点击菜单外部关闭与右键关闭、面板的关闭 / 立即刷新按钮、电量记录窗口的最小化 / 最大化 / 关闭 / 清空按钮和滚动条翻页，全部改为鼠标左键松开时执行；按下后移到其他项、空白处或窗口外再松开不会触发。滚动条滑块仍为按下开始拖动、松开结束

## ✨ v2.2.1 更新

- **修复首次打开右键菜单时鼠标转圈**：菜单首次弹出时不再沿用系统的「启动中 / 忙碌」光标，菜单显示并激活后立即固定为普通箭头；面板与电量记录窗口首次显示时同样清理系统反馈光标

## ✨ v2.2.0 更新

- **文字更清晰**：自绘界面全部改用 GDI ClearType 子像素抗锯齿（按 R/G/B 子像素逐通道混合），并提高次要文字颜色对比度
- **排版重调**：右键菜单放大字号并收紧行距（320px 宽 / 32px 行高 / 14px 标签，主菜单更矮更紧凑）；电量记录窗口移除大标题、收紧表头与日期分组，标签、日期、时间、数值和按钮文字整体放大一档
- **双语 README**：默认简体中文，可切换 English
- **Rust 重写版**：单个 exe 约 0.90 MiB，无需 Python / VC 运行库；数据与旧版完全兼容
- **全新的现代右键菜单**：自绘分层窗口，圆角 + 柔和阴影、矢量图标、悬停高亮、开关与选中勾选、子菜单；支持方向键 / 回车 / Esc 键盘操作。去掉「诊断设备」菜单项（排查仍可用 `--scan`）
- **全新的电量记录窗口**：无边框圆角、自绘标题栏（拖动 / 边缘缩放 / 最小化 / 最大化 / 关闭）、概览卡片、最近掉电提示条、按天分组列表、行悬停与滚动条；适配系统深浅色
- **修正统计口径**：
  - **充电次数** = 充电周期数：一次「充电 → 拔线后第一次掉电」记 1 次，同一轮充电里的 +1% 不重复计
  - **循环次数** = 累计掉电百分比 ÷ 100：每累计耗电 100% 记 1 次
  - 顶部卡片 = 总变化 / 充电次数 / 循环次数

## 🧩 功能

**电量与面板**

- 托盘图标四种样式：鼠标、电池、数字、圆环；深浅色任务栏自动反色，低电量变红
- 悬停提示：设备名、电量、充电状态、当前 DPI、连接方式、更新时间
- 左键面板：无边框圆角、截屏模糊 + 半透明蒙层的「亚克力」观感，大号电量、状态标签、进度条、更新时间与最近掉电时间

**DPI 与设置**

- 右键菜单 6 档 DPI（默认 400 / 800 / 1600 / 3200 / 6400 / 26000），写入后自动读回校验；USB / 2.4G 两路均支持；在鼠标本体上切换档位后，打开右键菜单会立即重读当前档位并刷新显示，平时每次电量刷新后也会同步 DPI
- 刷新间隔 30 秒 ~ 10 分钟，插线充电时自动切到 10 秒快轮询
- 低电量阈值（10% ~ 40% 可调）、开机自启（HKCU Run）

**电量记录**

- 每变化 1% 记录一条，时间精确到秒；按天分组查看（带星期与统计），点击日期标题可折叠 / 展开（默认展开最近三天，支持全部收起 / 全部展开），支持清空
- 支持滚轮、滚动条拖动、方向键 / PageUp / PageDown / Home / End、Esc 关闭
- 历史脏数据过滤、跳变二次确认、大跨度静默更新基准等逻辑与旧版一致

**文字渲染**

- 自绘界面统一使用 DirectWrite 灰度抗锯齿：中文从系统已安装字体中按候选顺序选择（Noto Sans SC / 思源黑体 / 微软雅黑 UI / …；本机为 Noto Sans SC），英文与数字使用内嵌 Inter 精简字库（Regular / SemiBold），字重采用 Medium / SemiBold；按系统 gamma 与增强对比度混色，透明窗口无 RGB 彩边

**其他**

- 单实例互斥量、资源管理器重启后自动重建托盘图标、Per-Monitor V2 DPI 感知
- 兼容 `%APPDATA%\MchoseBattery\tray.json`、`history.json` 与 `tray.log`
- 右键菜单「关于」：显示版本号与简介，可点击打开 GitHub 仓库
- 右键菜单「鼠标识别不到？」：打开引导窗口，一键复制给 AI Agent 的排查提示词（自动带当前版本号、只读排查步骤、6 个同类开源项目参考和面向本仓库的 PR 贡献指引），也可直接打开 GitHub 仓库；提示词不含电量记录或其他个人数据
- 协议逆向笔记：[rust/docs/PROTOCOL.md](rust/docs/PROTOCOL.md)

## 🚀 使用

| 操作 | 功能 |
|---|---|
| **左键** 托盘图标 | 弹出 / 收起电量面板 |
| **右键 → 打开面板 / 立即刷新** | 无需左键即可刷新电量 |
| **右键 → 电量记录…** | 打开全新的电量记录窗口 |
| **右键 → DPI 档位** | 切换 DPI 档位（单选打勾即当前档） |
| **右键 → 刷新间隔** | 30 秒 / 1 / 2 / 5 / 10 分钟 |
| **右键 → 低电量阈值** | 10% ~ 40%，低于阈值图标变红 |
| **右键 → 图标样式** | 鼠标 / 电池 / 数字 / 圆环 |
| **右键 → 开机自启** | 写入 HKCU Run 键（仅当前用户） |
| **右键 → 鼠标识别不到？** | 复制给 AI Agent 的排查提示词（含同类开源项目参考与 PR 贡献指引） |
| **右键 → 关于** | 查看版本号、简介与 GitHub 仓库链接 |

命令行参数（排查用）：

```bat
MCHOSE-Battery-Tray-v2.4.1.exe --cli          :: 读一次电量后退出
MCHOSE-Battery-Tray-v2.4.1.exe --panel        :: 启动并直接打开面板
MCHOSE-Battery-Tray-v2.4.1.exe --history      :: 启动并直接打开电量记录窗口
MCHOSE-Battery-Tray-v2.4.1.exe --menu         :: 启动并直接打开右键菜单
MCHOSE-Battery-Tray-v2.4.1.exe --scan         :: 打印候选 HID 接口与原始回包
MCHOSE-Battery-Tray-v2.4.1.exe --dpi          :: 读取 DPI 配置
MCHOSE-Battery-Tray-v2.4.1.exe --set-dpi N    :: 切换到第 N 档（0-5）
MCHOSE-Battery-Tray-v2.4.1.exe --version      :: 显示版本
```

## 🗂 数据位置

所有数据在 `%APPDATA%\MchoseBattery\`：

| 文件 | 内容 |
|---|---|
| `tray.json` | 设置（间隔 / 阈值 / 样式 / 自启） |
| `history.json` | 电量变化记录 |
| `tray.log` | 运行日志（读数失败、切档结果等） |
| `crash.log` | Rust panic 日志（如有） |

## 🔨 从源码构建

环境要求：Windows 10/11 x64、Rust stable（MSVC 工具链）、Windows SDK（`rc.exe`）。

```powershell
cd rust
cargo build --release
```

产物为 `rust/target/release/mchose-battery-tray.exe`。也可以运行 `rust\build.cmd` 一步构建并复制到 `dist\`。更多细节、源码结构与验证记录见 [rust/README.md](rust/README.md)。

## 🧪 兼容性

| 设备 | 状态 |
|---|---|
| MCHOSE A7 Pro（PAW3395，2.4G + 有线） | ✅ 完整验证（电量 / 记录 / DPI / 充电切换） |
| 其他 MCHOSE A7 系 / A5 系 | 协议同源，理论上可用，欢迎反馈 |

## 🤝 贡献

- 如果鼠标识别不到或读不到电量：右键托盘图标 →「鼠标识别不到？」，复制排查提示词交给能访问本机命令行的 AI Agent，按提示先做只读排查。
- 确认需要新增型号支持或修复后，欢迎向本仓库提交 PR。贡献流程、构建命令与协议安全规则见 [CONTRIBUTING.md](CONTRIBUTING.md)，同类开源项目参考见 [rust/docs/COMMUNITY_PROJECTS.md](rust/docs/COMMUNITY_PROJECTS.md)。

## 🙏 致谢

- [marsuyone/mchose-battery-tray](https://github.com/marsuyone/mchose-battery-tray) —— 项目的起点；A7 电量协议（`0x11` + `0x06`、65 字节 XOR 帧）来自它对迈从官方网页驱动的逆向
- [FerrisPulse](https://github.com/Ferris-echo/FerrisPulse) —— 配置通道框架与 A5 V2 协议参考

## License

[MIT](LICENSE) © 2026 Sanye233

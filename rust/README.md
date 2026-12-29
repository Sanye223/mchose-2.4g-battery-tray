# 2.4G 电量托盘 · Rust 版

这是「2.4G 电量托盘」的 Rust 重写版（v2.4.1），当前主分支只保留 Rust 实现。
旧的 Python 版仍可从 v1.x 的 Git 标签与 [历史 Release](https://github.com/Sanye223/mchose-2.4g-battery-tray/releases) 获取。

当前版本：**v2.4.1**

- 发布文件：[GitHub Releases](https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/latest)（`MCHOSE-Battery-Tray-v2.4.1.exe`）
- 体积：约 **1.03 MiB**（单文件、静态 CRT，不依赖 Python / VC 运行库）
- 界面预览：[面板](docs/panel.png) · [右键菜单](docs/menu.png) · [DPI 子菜单](docs/menu_submenu.png) · [电量记录窗口](docs/history.png) · [浅色记录窗口](docs/history_light.png) · [日期折叠效果](docs/history_folded.png) · [关于窗口](docs/about.png) · [鼠标识别不到？窗口](docs/troubleshoot.png)

## 已完成的功能

- 托盘图标四种样式：鼠标、电池、数字、圆环；深浅色任务栏自动反色，低电量变红
- 左键面板：无边框圆角、截屏模糊 + 半透明蒙层的「亚克力」观感、大号电量、状态标签、进度条、充电角标、更新时间和最近掉电时间
- 面板交互：关闭按钮 / 立即刷新按钮 / 悬停反馈 / Esc / 点击别处自动收起 / 120ms 淡入
- 右键现代菜单（自绘分层窗口，320px 宽、32px 行高、14px 标签）：圆角 + 柔和阴影、矢量图标、悬停高亮、开关与选中勾选、子菜单、方向键/回车/Esc 键盘导航；包含打开面板、立即刷新、电量记录…、DPI 档位（6 档）、刷新间隔、低电量阈值、图标样式、开机自启、鼠标识别不到？、关于、退出。原「诊断设备」菜单项已移除（排查仍可用 `--scan`）
- 菜单渲染缓存（v2.3.0）：主面板阴影与内容、整窗底图、子菜单阴影按需缓存，菜单打开后空闲预热；悬停或切换子菜单只重画受影响的行，不再整窗重绘
- 悬停提示（Tooltip）：设备名、电量、充电状态、当前 DPI（XY）、连接方式、更新时间
- 电量读取：与 Python 版相同的 MCHOSE 0x11 Feature Report 协议，候选接口放宽 + 快扫 + 深扫，兼容有线/充电链路
- 电量记录窗口（v2.1 重新设计，v2.2 放大字号）：无边框圆角、自绘标题栏（拖动、边缘缩放、最小化/最大化/关闭）、概览卡片、最近掉电条、按天分组列表（行悬停、细滚动条）、清空确认、Esc 关闭
- 日期折叠（v2.4.0）：点击日期标题整行折叠 / 展开该日明细（松开鼠标才触发），左侧箭头指示状态；打开窗口默认展开最近三天，更早日期折叠成一行并保留当日摘要；标题右侧「全部收起 / 全部展开」；折叠状态只在本次窗口打开期间保留，不写入 `tray.json`；顶部统计卡片始终统计全部记录
- 紧凑概览卡片（v2.4.0）：总变化 / 充电次数 / 循环次数改为单行「标签在左、数字与次靠右」，去掉卡片右侧装饰图标；卡片高度 66 → 44 逻辑像素，窄窗口时数字自动缩小，下方「最近掉电」条与记录列表整体上移
- 记录明细字体（v2.4.0，v2.4.1 换用 DirectWrite 字体）：时间列与日期标题文字左对齐（距列表左缘 22 逻辑像素）；时间、电量变化、百分比、幅度与数值用内嵌 Inter SemiBold 或 UI 字体 SemiBold，类型与连接方式用 UI 粗体（Medium 500 / SemiBold 600 体系）；行高 30 → 32，各列起点按加宽后的字宽重新排布（v2.4.1 为 `col_change = 94.0k`、`col_delta = 205.0k`、`col_kind = 262.5k`），窄窗口下连接方式仍尽量完整显示；日期行命中与悬停裁剪在列表可视区内，避免滚动后隐藏行拦截标题栏、日期折叠与「全部收起」按钮
- 概览统计口径：**总变化** = 记录条数；**充电次数** = 充电周期数（一次「充电 → 拔线后第一次掉电」记 1 次，同一轮充电的 +1% 不重复计）；**循环次数** = 累计掉电百分比 ÷ 100（每累计耗电 100% 记 1 次），旁边显示累计耗电百分比
- 历史脏数据过滤、跳变二次确认、大跨度静默更新基准等逻辑，与 Python 版逐条对应
- DPI 配置与当前档位（v2.3.1）：每次电量读取成功后都会刷新 DPI 配置（USB / 2.4G 各自一路档位），打开右键菜单时还会立即后台重读一次；菜单显示期间读到新档位会就地更新菜单与托盘提示，不必等下一次电量轮询；写入后自动读回校验（0x12 / 0x67 读、0x40 写）
- 配置/历史兼容：直接复用 `%APPDATA%\MchoseBattery\tray.json`、`history.json`（JSON 字段和取值兼容）
- 单实例互斥量、开机自启（HKCU Run）、Win11 托盘图标常驻（NotifyIconSettings IsPromoted）
- 日志：继续写 `%APPDATA%\MchoseBattery\tray.log`（200 KB 轮转）；panic 写 `crash.log`
- Per-Monitor V2 DPI 感知（清单 + API 双保险）：2K@125% 下文字/图标/截图/面板坐标均按物理像素 1:1
- 文字渲染（v2.4.1）：改用 DirectWrite 排版与灰度抗锯齿（透明 / 半透明窗口无 RGB 子像素彩边），按系统 gamma 与增强对比度做 LUT 混色；中文 UI 字体从系统已安装字体按候选顺序选择（Noto Sans SC → Noto Sans CJK SC → 思源黑体 → 苹方 → HarmonyOS Sans → MiSans → 更纱黑体 → Microsoft YaHei UI → 微软雅黑 → 等线 → 文泉驿 → Inter），英文 / 数字使用内嵌 Inter 精简字库（Regular / SemiBold，96 个码位，共 67,172 字节，连同 OFL 许可放在 `assets/fonts/`）；UI 字重为 Medium 500 / SemiBold 600；字形按 4 档水平子像素位置缓存。旧 v2.2.0 GDI ClearType 的对比图仍保留在 [整窗对比](docs/font_compare_full.png) / [3× 放大对比](docs/font_compare_zoom.png)
- 纯 Win32 托盘窗口：支持资源管理器重启后的 `TaskbarCreated` 重新注册
- 点击交互（v2.2.2）：菜单项、菜单外点击 / 右键关闭、面板的关闭与立即刷新按钮、电量记录窗口的最小化 / 最大化 / 关闭 / 清空按钮及滚动条翻页都在鼠标松开时触发；按下后移开再松开不会触发。滚动条滑块仍为按下开始拖动、松开结束
- 关于窗口（v2.2.2）：右键菜单底部「关于」项，左上角为满电鼠标图标，显示程序名、版本号（来自 `CARGO_PKG_VERSION`）、简介与「发布仓库：GitHub.com」链接（MIT License · © 2026 Sanye233 署名）；点击链接用 `ShellExecuteW` 以默认浏览器打开；「关闭」按钮 / Esc 关闭，同样松开鼠标才触发；跟随系统深浅色
- 鼠标识别不到？窗口（v2.3.0）：右键菜单「关于」上方新增「鼠标识别不到？」；自绘窗口与「关于」同风格，提供「复制排查提示词」（写入系统剪贴板，提示「已复制到剪贴板」，自动带 `CARGO_PKG_VERSION`）、「打开 GitHub 仓库」（复用「关于」的 GitHub 链接）与「关闭」三个按钮，均为松开同一目标才触发；提示词引导 AI Agent 先只读排查、参考 6 个同类开源项目（见 [docs/COMMUNITY_PROJECTS.md](docs/COMMUNITY_PROJECTS.md)），确认后再向本仓库提交 PR；不含电量记录或个人数据，也不写协议专属的固定载荷

## 命令行

```text
mchose-battery-tray.exe                启动托盘
mchose-battery-tray.exe --panel        启动并直接打开面板
mchose-battery-tray.exe --history      启动并直接打开电量记录窗口
mchose-battery-tray.exe --menu         启动并直接打开右键菜单
mchose-battery-tray.exe --cli          打印一次电量后退出
mchose-battery-tray.exe --scan         打印候选 HID 接口和原始回包（诊断用）
mchose-battery-tray.exe --dpi          读取并打印 DPI 配置
mchose-battery-tray.exe --set-dpi N    切换到第 N 档（0-5），写回并校验
mchose-battery-tray.exe --interval N   本次运行使用 N 秒刷新间隔（不写入配置）
mchose-battery-tray.exe --version      显示版本
```

说明：发布版是 GUI 子系统程序，`--cli` 等输出在重定向/管道下可用；直接在部分终端里
调用 GUI 子系统 exe 时，终端可能不等待进程结束。排查请用 `cmd /c`、重定向或直接在
PowerShell 里传给管道。

## 旧数据与迁移

- 旧 Python 版源码、`tkpy` / `tkvenv`、PyInstaller 构建目录、依赖 whl、备份、旧 exe 和旧截图均已从工作区清理（仍可在 v1.x 标签中查看）。
- `%APPDATA%\MchoseBattery` 下的 `tray.json`、`history.json`、`tray.log` 保留，Rust 版直接使用，历史记录不丢。
- 原 Python 版写入的 `HKCU\…\Run\MchoseBatteryTray` 自启项已改为指向本工作区的 Rust exe。
- Win11 托盘常驻项按 exe 路径记录；Rust 版首次运行会自动把自己设为常驻显示。
- 单实例互斥量沿用 `MchoseBatteryTray_SingleInstance_v1`。

## 相对原 Python 版的差异

- 历史窗口的文本不支持鼠标选区/Ctrl+C 复制（Python 的 Tk Text 支持）；但支持滚轮、滚动条拖动、
  PageUp/PageDown/Home/End / Esc，以及拖动标题栏、拖拽边缘缩放。
- Python 的 tkinter 面板/历史窗口由 Tk 绘制；Rust 版改为 Win32 分层窗口 + tiny-skia 自绘 +
  DirectWrite 灰度文字（v2.4.1 起）。中文 UI 字体按系统可用择优（本机 Noto Sans SC），
  英文 / 数字为内嵌 Inter，图标仍用 Segoe Fluent Icons / Segoe MDL2 Assets；v2.2–v2.4.0
  曾使用 GDI ClearType + 微软雅黑 / Segoe UI。个别像素级间距与 Tk 版略有差别；右键菜单和
  记录窗口标题栏为自绘的现代样式。
- 历史窗口的滚动条是自绘的（无上下箭头按钮）。
- Rust 版附加了几个排查参数：`--history`、`--menu`、`--scan`、`--dpi`、`--set-dpi`、`--version`、`--help`。

## 构建

环境要求：Windows 10/11 x64、Rust stable（MSVC 工具链）、Windows SDK（`rc.exe`）。
`build.rs` 会自动在 Windows Kits 目录里找 `rc.exe`（也可用环境变量 `RC_EXE` 指定）。

```powershell
cd rust
cargo build --release
```

产物：`rust/target/release/mchose-battery-tray.exe`。复制到 `dist\2.4G电量托盘-Rust.exe`
就是发布文件名；也可以运行 `build.cmd`（或 `powershell -ExecutionPolicy Bypass -File build.ps1`）
一步完成。Windows 默认可能禁止直接运行 `.ps1`，所以同时提供了 `.cmd` 入口。

`.cargo/config.toml` 启用了 `+crt-static`，运行时不依赖 `VCRUNTIME140.dll`。
资源脚本 `assets/app.rc` 嵌入 app.ico、PerMonitorV2 清单和版本信息。

界面预览（`png-tools` 特性，离屏渲染，不需要真实托盘）：

```powershell
cargo run --features png-tools -- --preview-ui .\ui-preview
```

## 源码结构

| 文件 | 职责 |
|---|---|
| `src/main.rs` | 入口、CLI、单实例互斥量、日志/panic 钩子 |
| `src/app.rs` | 托盘宿主窗口、菜单命令处理、轮询调度、状态机、电量变化记录 |
| `src/menu.rs` | 现代自绘右键菜单（布局、绘制、子菜单、悬停/键盘交互） |
| `src/about.rs` | 关于窗口（版本号、简介、GitHub 链接、自绘深浅色） |
| `src/troubleshoot.rs` | 「鼠标识别不到？」窗口：生成排查提示词、写入剪贴板、打开仓库，自绘深浅色 |
| `src/hid.rs` | SetupAPI + HID 原生枚举，电量/DPI 协议（对照 `mchose_hid.py`） |
| `src/gfx.rs` | tiny-skia 图形、DirectWrite 文字排版与灰度蒙版、四种托盘图标、模糊、缩放 |
| `src/panel.rs` | 面板窗口、亚克力背景、交互与计时器 |
| `src/history_ui.rs` | 电量记录窗口（自绘标题栏/卡片/列表、滚动、统计、清空） |
| `src/preview.rs` | `png-tools` 下的离屏界面预览与开发截屏 |
| `src/config.rs` | `tray.json` / `history.json` 兼容读写及过滤常量 |
| `src/win_util.rs` | DPI、HICON、屏幕抓取、分层窗口、自启、主题、托盘常驻 |
| `src/util.rs` | 数据目录、时间、日志、宽字符工具 |
| `assets/` | app.ico、app.manifest、app.rc（版本/图标/清单）与 `fonts/`（内嵌 Inter 精简字重 + OFL 许可） |

## 已做的验证（截至 v2.4.1；2026-12-30，本机 2K@125%）

- `cargo test`：32 项全过（含：菜单命中/松开触发 2 项、电量记录窗口松开触发 1 项、面板按钮松开触发 1 项、关于窗口松开触发 1 项、鼠标识别不到？窗口提示词与松开触发 2 项、菜单缓存与悬停渲染一致性 2 项、DPI 当前档位选择与菜单就地刷新 3 项、日期折叠默认状态与最近日期选择 2 项）
- 真机 MCHOSE A7 Pro（VID 0x5253 / PID 0x1021）：`--cli` 读到 `93%`；`--dpi` 读到两路都是档位 1、
  X/Y 六档 400/800/1600/3200/6400/26000；`--set-dpi 1` 写回并校验成功；`--scan` 与 Python 版逐接口一致
- 面板：启动/弹出/关闭按钮/立即刷新/刷新中…/Esc/悬停/淡入 均已截图验证；
  `--panel` 在 2K@125% 的位置为物理像素 `(2092,1067)`、大小 `450×295`
- 右键菜单：`--menu`/托盘消息实际弹出并截屏核对；悬停展开子菜单（DPI/阈值）、键盘方向键 + 回车切换刷新间隔、
  点击「打开面板」、Esc 关闭均已验证
- 电量记录窗口：实际窗口 650×825（520×660@125%）渲染；行悬停、滚轮、最小化/最大化/还原/关闭、
  Esc、四边与四角命中测试（可拖拽缩放）均验证；最大化后内容限宽居中
- 新统计口径：本机当前 575 条记录 → 充电次数 `10`、循环次数 `3`（累计耗电 `363%`）
- 字体清晰度（历史，v2.2.0）：GDI ClearType 子像素渲染（逐通道混合）+ 次要文字对比度提升；真实窗口 650×825 截图核对，改前 / 改后对比见 [整窗](docs/font_compare_full.png) / [3× 放大](docs/font_compare_zoom.png)
- 字体方案（v2.4.1）：GDI ClearType → DirectWrite 灰度抗锯齿 + 系统 gamma / 增强对比度混色；中文候选命中 Noto Sans SC，英文 / 数字用内嵌 Inter 子集；字重 Medium 500 / SemiBold 600。隔离实例实拍（650×825 历史窗口、450×623 菜单、450×295 面板）对比 v2.4.0 旧版，2× 放大可见无彩边、笔画更匀；精简前后 12 张预览逐字节一致，与完整四字重版 3 张实拍逐像素 0 差异
- 字体改造性能 / 占用（隔离实例、Release、3 次中位数）：启动到窗口可见变化在噪声内（历史 +0.39%、面板 −1.50%、菜单 +0.34%）；Working Set：空闲 12.22→14.09 MB、历史打开 20.13→22.29 MB、面板 20.39→22.54 MB、菜单 22.56→24.40 MB（Private 相应 +0.45–0.64 MB）；连续 80 次悬停 CPU：历史 1187.5→468.8 ms（−60.5%）、菜单 234.4→140.6 ms（−40.0%）；exe 991,744→1,076,736 字节（+83 KB，+8.6%）
- 发布构建（v2.4.1）：`cargo test` 32 项全过；`cargo check --features png-tools` 通过；`cargo build --release` 无警告；`--version` 输出 `2.4G 电量托盘 Rust 版 2.4.1`，FileVersion / ProductVersion 均为 `2.4.1.0`，图标资源存在；exe 1,076,736 字节，SHA-256 `3d8921a16e46cbd0bb10fc6cebb06128ab7957063b7330b2d63ae578581bf73f`。`docs` 里的菜单、菜单子菜单、历史窗口、浅色历史窗口与折叠效果由 v2.4.1 的 `--preview-ui` 重新生成；面板、关于窗口、鼠标识别不到？窗口由隔离实例实拍（关于窗口显示 v2.4.1；真实鼠标只读轮询，未写 DPI）
- 光标修复（v2.2.1）：菜单、面板、记录窗口首次显示并激活后明确设置箭头光标并处理 `WM_SETCURSOR`，同时清理系统启动反馈；隔离实例实测首次打开菜单后光标为普通箭头、菜单无卡顿
- 松开触发（v2.2.2）：隔离实例用 Win32 消息验证——菜单项按下不打开面板、松开后打开；菜单外部点击与右键关闭、面板关闭按钮、电量记录窗口标题栏关闭按钮均为按下后不触发、松开后执行
- 关于窗口（v2.2.2，v2.3.0 重新截图）：隔离实例从右键菜单「关于」打开，窗口 475×343@125%，实机截图见 [关于窗口](docs/about.png)；链接显示「发布仓库：GitHub.com」，按下「关闭」按钮后仍显示、松开后销毁；v2.3.0 版本号显示 `v2.3.0`
- 鼠标识别不到？窗口：隔离实例从右键菜单「鼠标识别不到？」打开，@125% 客户区 775×425，实机截图见 [鼠标识别不到？窗口](docs/troubleshoot.png)；菜单项按下后不打开窗口、松开后打开；「复制排查提示词」按下后剪贴板不变、松开后复制成功（2485 字符，含版本号、6 个仓库与 PR 指引），「关闭」按下后仍打开、松开后关闭
- DPI 刷新时机：打开右键菜单时会立即后台读取一次 DPI 配置，每次电量读取成功后也会刷新；读到不同档位时日志记录 `DPI 配置更新：…`，已打开的菜单会就地重建模型并保持当前子菜单与悬停项。隔离实例（真实鼠标只读，未做 DPI 写入）冒烟测试确认菜单打开时触发了 DPI 读取
- DPI 刷新时机（v2.3.1）：用户已在真机上复测通过——在鼠标本体上切换 DPI 档位后，右键打开托盘菜单，当前档位显示立即更新
- 日期折叠（v2.4.0）：离屏预览更新了深色 / 浅色历史窗口与折叠效果（`--preview-ui`，使用临时数据目录）；默认展开最近三天、其余日期折叠为摘要行。隔离实例（650×825@125%，通过 Win32 消息而非真实鼠标）实测：日期行按下不切换、松开后折叠、再点恢复；滚轮下滚后按「全部收起」按下不变、松开后全部折叠且滚动回到顶部，再按「全部展开」全部展开；滚动后隐藏行不再拦截按钮（日期行命中与悬停已裁剪到列表可视区）
- 托盘图标：`Shell_NotifyIconGetRect` 返回有效矩形；各种图标样式和深浅任务栏配色对照过 Python 版
- 内存（Release，面板打开，125% 缩放，v2.4.1）：Working Set 约 22.5 MB；私有内存约 4.4 MB
- 单文件 exe：约 1.03 MiB（1,076,736 字节，v2.4.1）

## 已知限制 / 后续可做

- 未做代码签名（Python 版也没有），SmartScreen 首次运行可能提示未知发行者。
- 未实现 Python 版的 faulthandler 级线程堆栈转储；Rust panic 会写 `crash.log`。
- 外设只针对已逆向验证的迈从 A7 Pro 协议做了回归；其他型号沿用同一套 VID/USAGE 策略但未在本机验证。
- 历史文本的鼠标框选复制、滚动条上下箭头属于未迁移的小交互。
- 自绘菜单/窗口目前只跟随系统深浅色（`SystemUsesLightTheme`），未适配高对比度主题。
- 没有自动化 UI 测试框架；目前界面回归靠 `--preview-ui` 离屏预览 + 实际窗口截图 + Win32 消息脚本。

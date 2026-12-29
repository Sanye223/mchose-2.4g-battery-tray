# 交接说明 · 2.4G 电量托盘

最后更新：2026-12-30

这份文档写给接手这个仓库的人（或后续 AI 代理），用来快速了解当前状态、约定和容易踩的坑。项目规则以 [AGENTS.md](AGENTS.md) 为准，功能说明见 [README.md](README.md)（中文）与 [README.en.md](README.en.md)（English），开发细节见 [rust/README.md](rust/README.md)。

## 一句话现状

**v2.4.1 已发布**，GitHub Release 为 2.4.1，没有已知的阻塞问题。本版本把自绘界面的文字渲染从 GDI ClearType 换成 DirectWrite 灰度抗锯齿，中文 UI 从系统已安装字体中择优（本机 Noto Sans SC），英文 / 数字使用内嵌 Inter 精简字库（Regular / SemiBold），字重校准为 Medium 500 / SemiBold 600；详见下文「最近改动：v2.4.1」。

## 当前发布状态

| 项目 | 值 |
|---|---|
| 版本 | v2.4.1 |
| 主分支 HEAD | `9fce6f5`（`release: v2.4.1 — DirectWrite 灰度字体与内嵌 Inter`）及其后的文档提交（以 `git log -1` 为准） |
| 远程 | https://github.com/Sanye223/mchose-2.4g-battery-tray （`origin`，`main`） |
| 标签 | `v2.4.1`（附注标签 annotated tag，标签对象 `c416313`，指向 `9fce6f5`），已推送；v2.4.0 及更早标签不要改动 |
| Release | https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/tag/v2.4.1 （非 draft、非 prerelease，已设为 latest；release id `502694032`） |
| 发布附件 | `MCHOSE-Battery-Tray-v2.4.1.exe`，**1,076,736 字节** |
| SHA-256 | `3d8921a16e46cbd0bb10fc6cebb06128ab7957063b7330b2d63ae578581bf73f` |
| 发布附件验证 | 已重新下载发布附件：1,076,736 字节，SHA-256 与上一致；附件 id `966235049` |
| 本地运行文件 | `dist\2.4G电量托盘-Rust.exe`，与发布附件同哈希，正在运行（PID 11200，v2.4.1） |

本地工作目录：`C:\Users\22386\Desktop\2.4G电量托盘`。

`git status` 预期干净（若 `video/` 仍存在则只有 `?? video/`）。`video/` 不要检查、修改、提交或删除，用户投稿后会自行删除。

## 最近改动：v2.4.1（2026-12-30）

- **字体渲染方案**（参考 GXSZone/ClipboardX；完整方案笔记在桌面 `字体渲染方案-ClipboardX.md`，不进仓库）：
  - `rust/src/gfx.rs`：移除 GDI ClearType 文字，改用 `windows` crate 的 DirectWrite 做排版与光栅化（`IDWriteTextLayout` + `IDWriteGlyphRunAnalysis`，`DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE` / `DWRITE_TEXTURE_ALIASED_1x1`）；生产 `draw_text` 按系统 `IDWriteRenderingParams1` 的 gamma 与 `GetGrayscaleEnhancedContrast()` 做 LUT 混色，模仿 ClipboardX / GPUI；字形覆盖率只有单通道，透明 / 半透明窗口无 RGB 子像素彩边。
  - 中文 UI 字体：运行时从已安装字体按候选顺序选择（Noto Sans SC → Noto Sans CJK SC → 思源黑体 → 苹方 → HarmonyOS Sans → MiSans → 更纱黑体 → Microsoft YaHei UI → 微软雅黑 → 等线 → 文泉驿 → Inter）；本机命中 **Noto Sans SC**。
  - 英文 / 数字：内嵌 Inter Regular / SemiBold 子集（各 96 个码位，含 ASCII 与 `→`，合计 67,172 字节），字体与 OFL 许可在 `rust/assets/fonts/`；UI 字重 Medium 500 / SemiBold 600（不再用 GDI 合成 700 粗体）。
  - 其余 UI 文件（`menu.rs`、`panel.rs`、`history_ui.rs`、`about.rs`、`troubleshoot.rs`）只做字体字段替换（`yahei_bold→ui_bold`、`yahei→ui`、`seguisb→latin_bold`、`segoe→latin`、`segmdl→icons`）；`history_ui.rs` 列宽为适配更宽的 Inter 调整为 `col_change = 94.0k`、`col_delta = 205.0k`、`col_kind = 262.5k`。
  - 依赖：`Cargo.toml` 增加 `windows = 0.61.3`（`Win32_Foundation`、`Win32_Graphics_DirectWrite`、`Win32_Graphics_Gdi`）与 `windows-core = 0.61.2`；保留 `windows-sys 0.52` 处理其余 Win32。
- **验证**：
  - `cargo test` **32 项全过**（字体改造未新增单测）；`cargo check --features png-tools` 通过；`cargo build --release` 无警告；`--version` 输出 `2.4G 电量托盘 Rust 版 2.4.1`，FileVersion / ProductVersion 均为 `2.4.1.0`，图标资源存在。
  - 隔离实例实拍（650×825 历史、450×623 菜单、450×295 面板）对比 v2.4.0 旧版：新版 DirectWrite 灰度无彩边、笔画更匀；精简前后 12 张预览逐字节一致，与完整 Inter 四字重版 3 张实拍逐像素 0 差异。
  - 性能 / 占用（隔离实例、Release、3 次中位数，2K@125%）：启动到窗口可见变化在噪声内（历史 +0.39%、面板 −1.50%、菜单 +0.34%）；Working Set：空闲 12.22→14.09 MB、历史打开 20.13→22.29 MB、面板 20.39→22.54 MB、菜单 22.56→24.40 MB；Private 相应 +0.45–0.64 MB；连续 80 次悬停 CPU：历史 1187.5→468.8 ms（−60.5%）、菜单 234.4→140.6 ms（−40.0%）；空闲 6 秒 CPU 均低于计时精度。
  - exe：991,744 → 1,076,736 字节（+84,992 字节，约 +8.6%，主要来自 DirectWrite 文本系统与 Inter 子集；完整四字重曾达 2,678,784 字节，已精简掉 Medium / Bold 及未用码位）。
  - 隔离实例实拍（真实鼠标只读轮询，未写 DPI）：面板（450×295）、关于（475×343，显示版本 v2.4.1）、鼠标识别不到？（775×425）截图已更新；菜单 / 子菜单 / 历史窗口 / 浅色 / 折叠效果由 v2.4.1 `--preview-ui` 生成。
  - **用户已确认采用该字体外观**，并已生成完整方案笔记到桌面。真实鼠标仅只读轮询（新实例日志显示读到 83%，USB / 2.4G 档位 1），未做任何实时 DPI 写入。
- **版本号与部署**：`2.4.1` 已同步到 `rust/Cargo.toml`、`rust/Cargo.lock`、`rust/assets/app.rc`（`2.4.1.0`）、两份根 README（徽章、下载名、CLI 示例、更新日志）与 `rust/README.md`；旧 dist 实例 PID 30956 已停止，复制到 `dist\` 并启动新实例 PID 11200；dist 与 `target\release` 均为 1,076,736 字节、SHA-256 同上。
- **文档**：README 中英文、`rust/README.md`、`AGENTS.md` 均更新为 DirectWrite 灰度 + 系统择优中文字体 + 内嵌 Inter；`rust/docs/` 里菜单、子菜单、历史窗口、浅色历史、折叠效果预览与面板、关于、鼠标识别不到？实拍共 8 张截图已更新；`font-compare/`（对比截图与 `benchmark.md`）保留为本地未跟踪交付物，不纳入 git。

## 历史改动：v2.4.0（2026-12-29）

- **电量记录按日期折叠**（`rust/src/history_ui.rs`）：
  - 点击日期标题整行即可折叠 / 展开该日明细，左侧自绘箭头指示当前状态（展开向下、折叠向右）。
  - 打开窗口默认展开最近三天（`DEFAULT_EXPANDED_DAYS = 3`；`recent_history_days` + `ensure_recent_expanded`），更早日期折叠成摘要行，仍显示「N 条变化 · 掉电 M」；用户手动切换过的日期不覆盖。
  - 标题行右侧新增「全部收起 / 全部展开」文字按钮（`HOVER_FOLD_ALL`、`history_fold_all`）：有任一天展开则全部收起，否则全部展开；两种操作都回到列表顶部（`scroll = 0`）。
  - 日期标题与按钮沿用松开鼠标且在同一目标上才触发（`pressed_day` / `release_activates`）；折叠状态只保留在 `HistoryState.fold_state`（窗口打开期间，不写入 `tray.json`）；顶部统计卡片始终统计全部记录；清空记录 / 数据刷新会重置折叠状态。
- **紧凑概览卡片**：卡片区域上移（间距 13 → 10 逻辑像素），卡片高度 66 → 44；总变化 / 充电次数 / 循环次数改为单行布局——标签在左、数字与「次」靠右；数字用 21 逻辑像素字号（窄窗口自动缩到 13），去掉卡片内的圆形装饰图标。
- **记录明细字体**：时间列与日期标题文字左对齐（`col_time = 22k`），列起点重排为 `col_change = 88.5k`、`col_delta = 197.5k`、`col_kind = 251.5k`；时间 14.5k、电量变化 / 百分比 15k、幅度徽标 13.5k 使用 Segoe UI Semibold；类型「掉电 / 充电 / 回升」用微软雅黑粗体 13k（颜色仍按类型），连接方式用微软雅黑粗体 13.5k、次要文字色；行高 30 → 32。
- **修复：滚动后隐藏行拦截点击 / 悬停**：新增 `HistoryState.list_view`，日期行命中 `history_day_at` 与鼠标悬停的 `row_rects` 查找都裁剪到列表可视区。此前滚出列表可视区的日期标题行会命中标题栏、「全部收起」或底部按钮所在区域（e2e 中滚轮下滚后点「全部收起」被隐藏的 12-28 行截获）；现在只命中当前可见行。
- **验证**：`cargo test` **32 项全过**（新增日期折叠默认状态与最近日期选择 2 项）；`cargo check --features png-tools` 通过；`cargo build --release` 无警告，991,744 字节，SHA-256 `de4649edc343199338337d1f999d5ec24319a10f66677da6f728c9ad610aea10`；`--version` 输出 `2.4G 电量托盘 Rust 版 2.4.0`，FileVersion / ProductVersion 均为 `2.4.0.0`，图标资源存在。
- **隔离实例端到端验证**（临时数据目录、唯一互斥量、`--history`、650×825@125%，通过 Win32 `PostMessage` 而非真实鼠标；测试后已关闭实例）：默认只展开最近三天；点击日期标题按下不折叠、松开后折叠、再点恢复；滚轮下滚后按「全部收起」按下不变化、松开后全部折叠并回到顶部；再按「全部展开」全部展开；裁剪修复后按钮不再被隐藏行拦截。预览图（`--preview-ui`，隔离数据目录）已更新 `rust/docs/history.png`、`history_light.png`，新增 `rust/docs/history_folded.png`。
- **版本号与部署**：`2.4.0` 已同步到 `rust/Cargo.toml`、`rust/Cargo.lock`、`rust/assets/app.rc`（`2.4.0.0`）、两份根 README（徽章、下载名、CLI 示例、更新日志）与 `rust/README.md`；旧 dist 实例 PID 9528 已停止，复制到 `dist\` 并启动新实例 PID 30956；dist 与 `target\release` 均为 991,744 字节、SHA-256 同上。真实鼠标仅只读轮询（新实例日志显示读到 83%，USB / 2.4G 档位 1），未做任何实时 DPI 写入。

## 历史改动：v2.3.1（2026-12-29）

- 背景：用户把刷新间隔调长（如 2 分钟）后在鼠标本体上切换 DPI，右键菜单仍显示旧档位。原因是 DPI 配置只随电量轮询刷新，且最多 30 秒才读一次，菜单用的是缓存。
- `rust/src/hid.rs`：新增 `DpiConfig::current_stage(wired)`，按连接形态返回 USB / 2.4G 档位索引，越界（>=6）返回 `None`；托盘提示与菜单共用。
- `rust/src/app.rs`：新增 `start_dpi_refresh()`（已有读数在途或正在写 DPI 时跳过）；每次电量读取成功后都刷新 DPI 配置（不再额外 30 秒限流，移除 `dpi_checked_at`）；`UiEvent::DpiConfig` 读到变化时写日志 `DPI 配置更新：USB 档位 X，2.4G 档位 Y`，更新托盘提示，菜单显示期间调用 `menu_refresh_model()` 就地刷新。
- `rust/src/menu.rs`：`show_tray_menu()` 打开菜单时立即触发一次后台 DPI 读取；新增 `menu_refresh_model()` 重建菜单模型、失效主菜单内容缓存（保留子菜单阴影缓存）并重新布局，保留当前展开子菜单与悬停项。
- 验证：`cargo test` **30 项全过**（新增 3 项 DPI 相关测试）；`cargo check --features png-tools` 通过；release 构建无警告；隔离实例（真实鼠标只读，未写入 DPI）打开菜单正常，日志显示读到 `USB 档位 1，2.4G 档位 1`；**用户已实机复测通过**（在鼠标本体切换 DPI 档位后右键打开托盘菜单，当前档位显示立即更新）。没有做任何实时 DPI 写入。
- **版本号**：`2.3.1` 已同步到 `rust/Cargo.toml`、`rust/Cargo.lock`、`rust/assets/app.rc`（文件 / 产品版本 `2.3.1.0`）、两份根 README（徽章、下载名、CLI 示例、更新日志）与 `rust/README.md`。
- **本地部署**：已停止旧实例（PID 25468），复制到 `dist\` 并重新启动（PID 9528）；`dist` 与 `target\release` 均为 978,432 字节，SHA-256 `9b0302cb5a7764c2d302c564f696cd30c91e2157f9671437ffec5172692696ba`；`--version` 输出 `2.4G 电量托盘 Rust 版 2.3.1`，FileVersion / ProductVersion 均为 `2.3.1.0`。

## 历史改动：v2.3.0（2026-12-29）

- **「鼠标识别不到？」窗口**（新增 `rust/src/troubleshoot.rs`，命令 `CMD_TROUBLESHOOT = 161`）：右键菜单「关于」上方新增「鼠标识别不到？」；自绘窗口（逻辑 620×340，@125% 为 775×425），三个按钮「复制排查提示词」「打开 GitHub 仓库」「关闭」均为松开同一目标才触发；提示词自动带 `CARGO_PKG_VERSION`，包含只读排查步骤、6 个同类开源项目链接（与 `rust/docs/COMMUNITY_PROJECTS.md` 同步）、PR 贡献指引与通用安全规则。**按用户要求，通用提示词里不写 `F4 55` 这条协议专属载荷**；`CONTRIBUTING.md` 与 PR 模板里仍保留本仓库的协议安全规则。
- **菜单悬停高亮优化**（`rust/src/menu.rs`）：主面板阴影 / 内容分层缓存、整窗底图按激活子菜单缓存、子菜单阴影按尺寸缓存、打开后空闲预热、悬停只重画受影响的菜单行；用户已实测通过。
- **贡献文档**：新增 `CONTRIBUTING.md`、`.github/PULL_REQUEST_TEMPLATE.md`、`rust/docs/COMMUNITY_PROJECTS.md`；更新 `README.md`、`README.en.md`、`rust/README.md` 与 `rust/docs/menu.png`、`menu_submenu.png`、`about.png`，新增 `rust/docs/troubleshoot.png`。
- **版本号**：`2.3.0` 已同步到 `rust/Cargo.toml`、`rust/Cargo.lock`、`rust/assets/app.rc`（文件 / 产品版本 `2.3.0.0`）、两份根 README（徽章、下载名、CLI 示例、更新日志）与 `rust/README.md`。
- **验证**：`cargo test` 27 项全过；`cargo check --features png-tools` 通过；release 构建无警告；隔离实例端到端验证了菜单项 / 复制 / 关闭的松开触发行为与剪贴板内容（2485 字符）；`--version` 输出 `2.4G 电量托盘 Rust 版 2.3.0`。

## 历史改动：v2.2.2

- **松开鼠标才触发**：自绘界面的按钮与命令全部改为「按下只记录目标，松开且仍在同一目标上才执行」，按下后移到其他项、空白处或窗口外再松开不触发。
  - `rust/src/menu.rs`：主菜单 / 子菜单项；点击菜单外空白、右键 / 中键关闭也都改为松开时生效。文字分隔线不触发；悬停展开子菜单与键盘回车 / Esc 不变。
  - `rust/src/panel.rs`：关闭、立即刷新按钮（新增 `pressed` 状态）。
  - `rust/src/history_ui.rs`：标题栏最小化 / 最大化 / 关闭、底部清空 / 关闭按钮、滚动条空白处上 / 下翻页（新增 `pressed` 状态）；滚动条滑块仍是按下开始拖动、松开结束。
  - `rust/src/about.rs`：关闭按钮与仓库链接同样是松开同一目标才触发。
  - `rust/src/app.rs`：托盘左键 / 右键原本就是 `WM_LBUTTONUP` / `WM_RBUTTONUP`，未改。鼠标滚轮、系统标题栏拖动和系统 MessageBox（清空确认）保持系统行为。
- **关于窗口**（新增 `rust/src/about.rs`）：右键菜单分隔线后、退出前新增「关于」项，右侧显示 `v2.2.2`（命令 `CMD_ABOUT = 160`）。窗口为 WS_POPUP + 自绘，跟随系统深浅色；左上角是**满电鼠标图标**（`mouse_photo(..., Some(100))`，与菜单头部同一套），显示程序名、版本（`CARGO_PKG_VERSION`）、两行简介、可点击的「发布仓库：GitHub.com」（`ShellExecuteW("open", GITHUB_URL)` 用默认浏览器打开）、`MIT License · © 2026 Sanye233` 与「关闭」按钮；Esc 关闭。标题 16px 粗体、正文 / 按钮 14px（与右键菜单项字号对齐），@125% 客户区 475×343。
- `LICENSE` 文件仍为上游历史版权信息，未改；如需修改先征询用户。
- **截图与文档**：`rust/docs/menu.png` 重新生成（含「关于 v2.2.2」）；`rust/docs/about.png` 为本机实机截图（含「发布仓库：GitHub.com」与满电图标）。版本号 `2.2.2` 已同步到 `rust/Cargo.toml`、`rust/Cargo.lock`、`rust/assets/app.rc`（文件 / 产品版本 `2.2.2.0`）、两份根 README（徽章、下载名、CLI 示例、更新日志）与 `rust/README.md`。

v2.4.1 的 DirectWrite 灰度字体与内嵌 Inter，v2.4.0 的日期折叠、紧凑卡片与记录明细，v2.3.1 的 DPI 刷新改进，v2.3.0 的新窗口与菜单渲染缓存，v2.2.2 的松开触发与关于窗口，v2.2.1 的光标修复与 v2.2.0 及更早的内容（自绘现代菜单、电量记录窗口、统计口径、双语 README）仍在，不要回退。完整版本历史见 `git log` 与 GitHub Releases。

## 功能与架构速览

纯 Win32（`windows-sys` 0.52）+ `tiny-skia` 自绘界面，DirectWrite 排版并生成灰度文字覆盖率蒙版（按系统 gamma / 增强对比度 LUT 混色）；单个 Rust crate，位于 `rust/`，二进制名 `mchose-battery-tray`。

| 路径 | 职责 |
|---|---|
| `rust/src/main.rs` | 入口、CLI、单实例互斥量、panic/日志钩子 |
| `rust/src/app.rs` | 托盘宿主、轮询状态机、电量记录规则、菜单命令 |
| `rust/src/menu.rs` | 自绘右键菜单：布局、绘制、子菜单、悬停/键盘 |
| `rust/src/history_ui.rs` | 电量记录窗口、统计、列表滚动、清空 |
| `rust/src/panel.rs` | 左键电量面板 |
| `rust/src/about.rs` | 关于窗口（版本、简介、发布仓库链接、满电鼠标图标、深浅色） |
| `rust/src/troubleshoot.rs` | 「鼠标识别不到？」窗口：排查提示词复制、仓库链接、深浅色 |
| `rust/src/gfx.rs` | tiny-skia 图形、DirectWrite 文字排版 / 灰度蒙版与缓存、托盘图标、模糊 |
| `rust/src/hid.rs` | SetupAPI/HID 枚举、电量与 DPI 协议（协议敏感） |
| `rust/src/config.rs` | `tray.json` / `history.json` 兼容读写与过滤阈值 |
| `rust/src/win_util.rs` | DPI、图标、截图、分层窗口、主题、自启、托盘辅助 |
| `rust/src/util.rs` | 数据目录覆盖、时间、日志、宽字符 |
| `rust/src/preview.rs` | 仅 `png-tools` 特性：离屏预览与开发截屏 |
| `rust/docs/` | 协议笔记与 README 用的界面截图 |
| `rust/assets/fonts/` | 内嵌 Inter Regular / SemiBold 子集（96 个码位）与 OFL 许可 |

统计口径（用户明确要求，不要擅自改）：

- **总变化** = 记录条数，掉电 / 充电 / 回升都算。
- **充电次数** = 充电周期数：充电中上升开启一轮，拔线后第一次未充电的掉电记 1 次（`charge_cycle_count`）。
- **循环次数** = 所有掉电记录的下降幅度之和 ÷ 100，向下取整（`discharged_percent / 100`）。
- 记录规则在 `src/app.rs` 的 `handle_battery`：成功后与上次已记录电量比较，跨度 1–10% 记 1 条；>10% 不记、静默更新基准；异常读数需连续两次确认。阈值在 `src/config.rs`。

## 构建、测试与预览

Cargo：`C:\Users\22386\.cargo\bin\cargo.exe`（在 `rust/` 目录下运行）。

```powershell
cd rust
cargo test                        # 当前 32 项，全部通过
cargo check
cargo check --features png-tools
cargo build --release             # 生成 target\release\mchose-battery-tray.exe
```

一步构建并复制到 `dist\`：`rust\build.cmd` 或 `rust\build.ps1`。本机为 PowerShell 5.1、Windows 11、2K@125%。

离屏预览（不启动托盘、不碰真实数据）：

```powershell
cargo run --release --features png-tools -- --preview-ui "$env:TEMP\mchose-preview"
```

其他 `png-tools` 工具：`--capture-rect`、`--dump-icons`。

**注意**：`cargo run --release --features png-tools` 会把 `rust\target\release\mchose-battery-tray.exe` 覆盖成带 `png-tools` 的开发构建，与正式发布文件不同。发新版本前务必重新运行 `cargo build --release`，并用 `--version`、文件版本、文件大小、哈希核对，不要直接拿预览构建发布。当前 `target\release\mchose-battery-tray.exe` 与 `dist` 均为正式版 v2.4.1（1,076,736 字节，SHA-256 以 `3d8921a1` 开头）。

## 隔离测试与真实数据保护

**不要修改或删除用户真实数据目录** `%APPDATA%\MchoseBattery\`（`tray.json`、`history.json`、`tray.log`、`crash.log`），也不要提交它们。

真实 GUI 测试使用临时的数据和互斥量：

```powershell
$data = Join-Path $env:TEMP 'mchose-test-data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
Copy-Item "$env:APPDATA\MchoseBattery\history.json" $data
Copy-Item "$env:APPDATA\MchoseBattery\tray.json" $data
$env:MCHOSE_BATTERY_DATA_DIR = $data
$env:MCHOSE_BATTERY_MUTEX = 'MchoseBatteryTray_Test_v1'
rust\target\release\mchose-battery-tray.exe --history
```

每个测试实例用独立互斥量名，结束后停止，只清理自己创建的临时目录。`%TEMP%\mchose-rust-test` 是用户自己的旧目录，不要删。

**协议安全**：绝对不要发送 `F4 55` 电量载荷（会重载鼠标板载配置、改变 DPI）；A7 Pro 的 DPI 写帧与读帧不同构；自动化测试禁止执行实时 DPI 写入（`--set-dpi`、菜单 DPI 项）。`--cli` / `--scan` / `--dpi` 只读。仅 MCHOSE A7 Pro 做了完整硬件验证。

## 发布流程（手动，无 CI）

不要改写已推送的提交、标签或 Release 资产。用户没有明确要求时，不要自行升级版本或发布。

1. 确认 `git status` 干净、`cargo test`（当前 32 项）全部通过；改了 `png-tools` 代码再跑 `cargo check --features png-tools`。
2. 同步版本号：`rust/Cargo.toml`、`rust/Cargo.lock`（Cargo 自动更新）、`rust/assets/app.rc`（`FILEVERSION`、`PRODUCTVERSION`、`FileVersion`、`ProductVersion`）、根目录中英文 README 的徽章 / 下载文件名 / CLI 示例 / 更新日志、`rust/README.md`。
3. `cargo build --release`；核对 `--version`、文件版本、图标资源、文件大小与 SHA-256。不要用带 `png-tools` 的构建发布。
4. 部署到本地运行位置：确认并停止旧的 `dist\2.4G电量托盘-Rust.exe` 实例，复制新 exe 到 `dist\`，重新启动并检查进程、日志和托盘。**正在运行的 dist exe 被锁定不能作为上传源。**
5. 提交并推送 `main`；创建附注标签 `vX.Y.Z` 并推送。
6. 用 GitHub API 创建非 draft Release，上传 `MCHOSE-Battery-Tray-vX.Y.Z.exe`，记录字节数与 SHA-256；下载附件重新计算哈希验证。

GitHub 账号 `Sanye223`，本机凭据由 Git Credential Manager 提供（`git credential fill` 可取用，不要把令牌写进文件或日志）；没有安装 `gh` CLI，Release 通过 REST API 操作。

## 视频投稿（未完成的事项）

`video/` 目录是 B 站投稿视频的交付物，目前**未纳入 git**（有意保留为本地目录，因此下面的文件在 GitHub 上不存在）。详细说明见本地文件 `video/HANDOFF.md` 与 `video/bilibili-publish.md`。

- 成片：`video/mchose-v2.2.1-bilibili-1080p.mp4`（有中文 AI 旁白）、`...-no-voice.mp4`（无旁白版）；封面 `video/cover.png`。
- 状态：已制作并检查完成，**尚未上传 B 站**（由用户本人投稿，不要代为上传）。
- 未验证：旁白没有人工试听，投稿前建议完整听一遍；BGM/点击音效为脚本合成；画面是真实界面素材的动效演示，不是真机录屏，投稿文案已声明，不要改成「实机录屏」。
- 视频制作期间未改正式程序与已发布版本；`video/_build/` 可复现。

## 已知限制

- 仅 Windows 10/11 x64；UI 只有简体中文（README 有中英文）。
- 未做代码签名，SmartScreen 可能提示未知发行者。
- 仅 MCHOSE A7 Pro 完整验证，其他 A7/A5 系列协议同源但未在本机验证。
- 自绘菜单 / 窗口跟随系统深浅色，不适配高对比度主题。
- 历史窗口不支持鼠标框选复制和 Ctrl+C，滚动条没有上下箭头。
- 无自动化 UI 测试框架，界面回归靠离屏预览、Win32 消息脚本和实机截图。

## 接手后建议先做的事

1. 读 `AGENTS.md`（规则）、`README.md`（用户视角）和本文件。
2. `git status` / `git log -5 --oneline --decorate` 确认在 `v2.4.1` 对应提交或之后的新提交；不要误处理 `video/`。
3. 如需改代码：先 `cargo test`，改完再测；涉及 UI 时重新生成 `rust/docs/` 截图并同步两份 README。
4. 如用户要发新版本：按上面的发布流程走，不要复用 v2.4.1 的标签或资产。
5. 如用户要处理视频：先看本地 `video/HANDOFF.md`，上传由用户完成。

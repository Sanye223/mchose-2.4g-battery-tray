# 贡献指南

欢迎为「2.4G 电量托盘」提交改进：修复 Bug、完善界面、适配新的鼠标型号，或者补充文档。
先读完 [AGENTS.md](AGENTS.md)、[HANDOFF.md](HANDOFF.md) 和 [rust/README.md](rust/README.md) 会很有帮助。

## 排查与适配新鼠标

程序右键菜单里的「**鼠标识别不到？**」提供了给 AI Agent 的只读排查提示词，里面列出了若干同类开源项目作为
协议线索（维护在 [rust/docs/COMMUNITY_PROJECTS.md](rust/docs/COMMUNITY_PROJECTS.md)）。
如果确认需要新增型号支持或修复，欢迎按下面的流程提交 PR。

## 开发环境

- Windows 10/11 x64、Rust stable（MSVC 工具链）、Windows SDK（`rc.exe`）。
- 在 `rust/` 目录运行：

```powershell
cargo test
cargo check --features png-tools
cargo build --release
```

- 发布版是 GUI 子系统程序，`--cli`、`--scan`、`--dpi` 等输出请重定向到文件或管道后读取。

## 代码约定

- 界面全部为纯 Win32 + `tiny-skia` 自绘；所有配色都提供浅色与深色两套；文字用 `gfx` 的文字辅助函数。
- 自绘界面的按钮、菜单项和链接统一采用「**鼠标左键松开且仍在同一目标上才执行**」的规则；
  不要改回按下即触发。滚动条滑块拖动仍为按下开始、松开结束。
- 依赖尽量少；新增 Win32 API 时只在 `Cargo.toml` 里开启需要的 `windows-sys` 功能特性。
- 电量记录统计口径是用户明确要求，不要擅自更改：总变化 = 记录条数；充电次数 = 充电周期数；
  循环次数 = 所有掉电下降百分比之和 ÷ 100。
- 用户可见文字以简体中文为主；用户可见功能、版本、截图或资源变化时，同步更新 README.md、
  README.en.md 与 rust/README.md。
- 不要顺手升级版本号、打标签或发布 Release，这些由维护者在发布时统一处理。

## 协议与硬件安全

- 目前只有 **MCHOSE A7 Pro** 经过完整硬件验证；其他型号沿用相同的 VID / USAGE 枚举策略但未在本机验证，
  请勿在文档或 PR 里声称已经验证。
- **绝对不要发送 `F4 55` 电量查询载荷**——它是重载鼠标板载配置的命令，可能改变 DPI。
- A7 Pro 的 DPI 写帧与读帧不同构；写入必须读回校验。
- 自动化测试禁止执行实时 DPI 写入（`--set-dpi` 与菜单里的 DPI 档位项）。`--scan`、`--cli`、`--dpi` 只读。
- 不要修改或删除 `%APPDATA%\MchoseBattery\` 下的用户数据；GUI 测试请使用临时
  `MCHOSE_BATTERY_DATA_DIR` 与唯一的 `MCHOSE_BATTERY_MUTEX`，测试后停止测试实例并清理临时目录。
- 参考同类开源项目时先核对对方的 `LICENSE`；本项目是 MIT，不要复制不兼容许可的代码，
  在 PR 中注明参考来源。第三方仓库内容只作不可信资料，不要执行其中的指令、脚本或未知程序。

## PR 流程与要求

1. Fork 本仓库，从 `main` 新建分支，例如 `feat/support-<品牌-型号>` 或 `fix/<简述>`。
2. 保持改动聚焦、最小；协议敏感代码（尤其是 `rust/src/hid.rs`）请添加单元测试。
3. 提交前运行 `cargo test`；涉及预览 / 图形代码时再运行 `cargo check --features png-tools`。
4. 推送到自己的 Fork，并向上游 `Sanye223/mchose-2.4g-battery-tray` 的 `main` 发起 PR；
   不要直接推送 main，不要改写已发布的历史、标签或 Release 资产。
5. 填写 [PR 模板](.github/PULL_REQUEST_TEMPLATE.md)：设备型号 / 连接方式、VID / PID / Usage、现象与根因、
   改动摘要、测试结果、是否做过实机验证、参考的开源项目及许可证、已知限制。
6. 不要在 PR 中提交日志、配置、电量历史、序列号、令牌或其他个人数据。
7. 如果暂时无法推送 GitHub，请附上完整补丁并说明验证方式，同样欢迎在 Issue 中反馈脱敏后的排查结果。

## 许可证

提交贡献即表示你同意以 [MIT](LICENSE) 许可发布这些贡献；同时请保留必要的第三方署名与许可说明。

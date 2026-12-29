# MCHOSE 2.4G Mouse Battery Tray · Rust Edition

<p align="center">
  <a href="README.md">简体中文</a> | <b>English</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/language-Rust-DEA584" alt="Rust">
  <img src="https://img.shields.io/badge/license-MIT-green" alt="MIT">
  <a href="https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/latest"><img src="https://img.shields.io/badge/release-v2.4.1-blue" alt="release v2.4.1"></a>
  <img src="https://img.shields.io/badge/verified%20on-MCHOSE%20A7%20Pro-orange" alt="A7 Pro">
</p>

A Windows tray utility that needs no vendor suite: it keeps your MCHOSE wireless mouse battery level in the notification area, and also supports switching DPI profiles, starting with Windows and viewing a day-by-day battery history. All communication goes through the vendor-defined HID channel of the official firmware, so there is no need to install MCHOSE M HUB.

**v2.4.1 is a Rust rewrite** (since v2.1.0): a single ~1.03 MiB exe with no Python or VC runtime dependency. Configuration and battery history are fully compatible with the previous Python version and reuse the data under `%APPDATA%\MchoseBattery`.

<p align="center">
  <img src="rust/docs/panel.png" width="330" alt="Battery panel">
  &nbsp;&nbsp;
  <img src="rust/docs/menu.png" width="330" alt="Modern context menu">
</p>
<p align="center">
  <img src="rust/docs/history.png" width="450" alt="Battery history window">
  &nbsp;&nbsp;
  <img src="rust/docs/about.png" width="300" alt="About window">
</p>
<p align="center">
  <img src="rust/docs/troubleshoot.png" width="430" alt="Mouse not detected? window">
</p>

## 📦 Download

Download `MCHOSE-Battery-Tray-v2.4.1.exe` from [Releases](https://github.com/Sanye223/mchose-2.4g-battery-tray/releases/latest) and double-click to run. The app makes no network connections; data is stored only under `%APPDATA%\MchoseBattery`.

> The old Python version (v1.0.x) is still available in earlier Releases. The current main branch is the Rust rewrite.

## ✨ What's new in v2.4.1

- **New text rendering pipeline**: all custom-drawn UI now uses DirectWrite grayscale antialiasing instead of RGB-fringed ClearType on transparent / translucent windows. Glyphs are blended with the system gamma and enhanced contrast, cached at four horizontal subpixel positions, and look cleaner and more even at small sizes.
- **CJK chosen from installed fonts, embedded Inter for Latin and numerals**: the UI family is resolved at runtime by priority from installed fonts (Noto Sans SC → Source Han Sans → PingFang → HarmonyOS / MiSans / Sarasa → Microsoft YaHei UI → …; Noto Sans SC on this machine). Latin and digits use a lean embedded Inter (Regular / SemiBold, only the 96 codepoints the UI uses). Weights are calibrated to Medium 500 / SemiBold 600 to avoid blurry synthetic bold at small sizes on Windows.
- **Smaller and faster**: the lean font resources add only about 83 KB (exe 991,744 → 1,076,736 bytes). Launch time is essentially unchanged, idle memory grows by about 2 MB, and repeated hover redraws use much less CPU (history list about −60%, context menu about −40%).

## ✨ What's new in v2.4.0

- **Collapsible date groups in battery history**: click a date header row to collapse or expand that day's entries (the action fires on mouse release), with a chevron showing the current state. When the window opens, the most recent three days are expanded and older days are collapsed to a single summary row that still shows "N changes · M drops". The title row has 全部收起 / 全部展开; the summary cards always count all records regardless of collapsing ([collapsed preview](rust/docs/history_folded.png)).
- **More compact summary cards**: the three cards (total changes / charge cycles / battery cycles) now use a single-line layout — label on the left, number and 次 on the right — with the decorative icons removed. Shorter cards move the last-drop banner and history list up, showing more records at once.
- **More legible history rows**: the time column is left-aligned with the date labels; time, battery changes and percentages, the delta badge, type and connection are larger and bolder (掉电 / 充电 / 回升 use a slightly smaller bold size), with a little more row height. Also fixed an issue where rows scrolled out of view could intercept clicks on date headers, 全部收起 and other buttons.

## ✨ What's new in v2.3.1

- **Instant DPI stage refresh**: after switching DPI profiles on the mouse itself, opening the tray context menu immediately re-reads the DPI configuration instead of waiting for the next battery poll, and the old 30-second throttle is gone. If a new stage is read while the menu is open, the menu and tray tooltip are refreshed in place; every successful battery refresh also updates the DPI profile.

## ✨ What's new in v2.3.0

- **New "鼠标识别不到？" window**: a new entry above 关于 in the context menu opens a guided custom-drawn window that follows the system light/dark theme. It copies a troubleshooting prompt for an AI Agent with one click: the current version is filled in automatically, read-only diagnostics come first (no unconfirmed write or control payloads), and it includes six similar open-source projects plus PR guidance for this repository. You can also open the GitHub repository directly; buttons act on mouse release. The prompt contains no battery history or other personal data.
- **Snappier menu hover highlighting**: the main panel's shadow and content, the window backdrop and submenu shadows are cached; hovering or switching submenus redraws only the affected rows instead of the whole window.
- **Contribution docs**: added CONTRIBUTING.md, a PR template and a reference list of similar open-source projects; contributions adapting new mouse models are welcome.

## ✨ What's new in v2.2.2

- **New "About" window**: the bottom of the context menu now has an 关于 item (with the version on the right). It shows the app name, version, a short description and a clickable "发布仓库：GitHub.com" link that opens in your default browser; close it with the 关闭 button or Esc.
- **Click actions now fire on mouse release**: context-menu items (打开面板, 电量记录…, etc.), dismissing the menu by clicking outside or right-clicking, the panel's close / 立即刷新 buttons, the history window's minimize / maximize / close / clear buttons, and scrollbar paging now all act when the left mouse button is released. Pressing and then moving to another item, blank space or outside the window before releasing cancels the action. Dragging the scrollbar thumb still starts on press and ends on release.

## ✨ What's new in v2.2.1

- **Fix for the spinning cursor when the context menu is opened for the first time**: the menu no longer inherits Windows' "starting / busy" cursor. It now switches to the normal arrow as soon as the menu is shown and activated; the panel and battery history window do the same cleanup on first display.

## ✨ What's new in v2.2.0

- **Crisper text**: all custom-drawn UI now uses GDI ClearType subpixel antialiasing (blended per R/G/B subpixel) with higher contrast for secondary text.
- **Retuned typography**: the context menu has larger labels and tighter rows (320 px width, 32 px row height, 14 px labels), making it shorter and denser; the history window dropped its large title, tightened its column headers and day groups, and enlarged labels, dates, times, values and buttons by one notch.
- **Bilingual README**: Simplified Chinese by default, with an English version.
- **Rust rewrite**: a single ~0.90 MiB exe with no Python or VC runtime dependency; fully compatible with the old data format.
- **A brand-new modern context menu**: a custom-drawn layered window with rounded corners and soft shadows, vector icons, hover highlights, switches and check marks, and submenus; it supports arrow keys, Enter and Esc. The "Diagnose device" menu item was removed (the `--scan` CLI is still available for troubleshooting).
- **A brand-new battery history window**: frameless and rounded, with a custom title bar (drag / edge resize / minimize / maximize / close), overview cards, a latest-drop banner, a day-grouped list with row hover and a scrollbar; it adapts to the system light/dark theme.
- **Corrected statistics**:
  - **Charges** = charge cycles: one "charge → first drop after unplugging" counts as 1; the +1% steps within the same charge session are not counted again.
  - **Cycles** = total discharged percentage ÷ 100: every accumulated 100% of discharge counts as 1 cycle.
  - Top cards = Total changes / Charges / Cycles.

## 🧩 Features

**Battery & panel**

- Four tray icon styles: mouse, battery, number and ring; automatically contrasts with dark/light taskbars and turns red at low battery.
- Tooltip: device name, battery level, charging state, current DPI, connection mode and update time.
- Left-click panel: frameless and rounded, screenshot blur plus a translucent overlay for an "acrylic" look, a large battery reading, status badge, progress bar, update time and last drop time.

**DPI & settings**

- Six DPI profiles in the context menu (defaults: 400 / 800 / 1600 / 3200 / 6400 / 26000), with automatic read-back verification after writing; supported over both USB and 2.4G. After switching profiles on the mouse itself, opening the context menu re-reads the current stage immediately, and every battery refresh also updates DPI.
- Refresh interval from 30 seconds to 10 minutes; automatically switches to 10-second fast polling while charging over cable.
- Low battery threshold (10%–40% adjustable) and start with Windows (HKCU Run).

**Battery history**

- One record per 1% change, timestamps to the second; day-grouped view with weekday and daily stats, with collapsible date headers (the most recent three days expanded by default, plus collapse all / expand all); can be cleared.
- Supported controls: mouse wheel, scrollbar drag, arrow keys / PageUp / PageDown / Home / End, and Esc to close.
- History dirty-data filtering, confirmation on large jumps and silent baseline updates for large gaps — the same logic as the previous version.

**Text rendering**

- All custom-drawn UI uses DirectWrite grayscale antialiasing. The CJK family is chosen by priority from installed fonts (Noto Sans SC / Source Han Sans / Microsoft YaHei UI / …; Noto Sans SC here); Latin and numerals use the embedded lean Inter (Regular / SemiBold) with Medium / SemiBold weights. Blending follows the system gamma and enhanced contrast, so transparent windows have no RGB fringes.

**Other**

- Single-instance mutex, automatic tray icon recreation after Explorer restarts, Per-Monitor V2 DPI awareness.
- Compatible with `%APPDATA%\MchoseBattery\tray.json`, `history.json` and `tray.log`.
- Context-menu "关于": shows the version and a short description, with a clickable GitHub repository link.
- Context-menu "鼠标识别不到？": opens a guided window that copies a troubleshooting prompt for an AI Agent (with the current version, read-only diagnostic steps, six similar open-source projects to consult, and PR contribution guidance for this repository) or opens the GitHub repository directly; the prompt contains no battery history or other personal data.
- Protocol reverse-engineering notes: [rust/docs/PROTOCOL.md](rust/docs/PROTOCOL.md) (Chinese).

## 🚀 Usage

| Action | What it does |
|---|---|
| **Left-click** the tray icon | Show / hide the battery panel |
| **Right-click → 打开面板 / 立即刷新** | Open the panel / refresh the battery without left-clicking |
| **Right-click → 电量记录…** | Open the new battery history window |
| **Right-click → DPI 档位** | Switch DPI profile (the radio check mark shows the active one) |
| **Right-click → 刷新间隔** | 30 s / 1 / 2 / 5 / 10 min |
| **Right-click → 低电量阈值** | 10%–40%; the icon turns red below the threshold |
| **Right-click → 图标样式** | Mouse / Battery / Number / Ring |
| **Right-click → 开机自启** | Write to the HKCU Run key (current user only) |
| **Right-click → 鼠标识别不到？** | Copy a troubleshooting prompt for an AI Agent (including similar open-source projects and PR guidance) |
| **Right-click → 关于** | Show the version, description and GitHub repository link |

Command-line options (for troubleshooting):

```bat
MCHOSE-Battery-Tray-v2.4.1.exe --cli          :: read battery once and exit
MCHOSE-Battery-Tray-v2.4.1.exe --panel        :: start and open the panel
MCHOSE-Battery-Tray-v2.4.1.exe --history      :: start and open the history window
MCHOSE-Battery-Tray-v2.4.1.exe --menu         :: start and open the context menu
MCHOSE-Battery-Tray-v2.4.1.exe --scan         :: list candidate HID interfaces and raw replies
MCHOSE-Battery-Tray-v2.4.1.exe --dpi          :: read DPI configuration
MCHOSE-Battery-Tray-v2.4.1.exe --set-dpi N    :: switch to profile N (0-5)
MCHOSE-Battery-Tray-v2.4.1.exe --version      :: print the version
```

## 🗂 Data location

All data lives under `%APPDATA%\MchoseBattery\`:

| File | Contents |
|---|---|
| `tray.json` | Settings (interval / threshold / style / autostart) |
| `history.json` | Battery change history |
| `tray.log` | Runtime log (read failures, DPI switch results, etc.) |
| `crash.log` | Rust panic log (if any) |

## 🔨 Build from source

Requirements: Windows 10/11 x64, Rust stable (MSVC toolchain) and the Windows SDK (`rc.exe`).

```powershell
cd rust
cargo build --release
```

The output is `rust/target/release/mchose-battery-tray.exe`. You can also run `rust\build.cmd` to build and copy it to `dist\` in one step. See [rust/README.md](rust/README.md) for details, source layout and verification notes (Chinese).

## 🧪 Compatibility

| Device | Status |
|---|---|
| MCHOSE A7 Pro (PAW3395, 2.4G + wired) | ✅ Fully verified (battery / history / DPI / charging switch) |
| Other MCHOSE A7 / A5 series | Same protocol family, expected to work; feedback welcome |

## 🤝 Contributing

- If your mouse is not detected or its battery level cannot be read: right-click the tray icon → "鼠标识别不到？", copy the troubleshooting prompt and hand it to an AI Agent that can run commands on your PC; the prompt starts with read-only diagnostics.
- If a fix or support for a new model is needed, pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow, build commands and protocol safety rules, and [rust/docs/COMMUNITY_PROJECTS.md](rust/docs/COMMUNITY_PROJECTS.md) for the list of similar open-source projects.

## 🙏 Credits

- [marsuyone/mchose-battery-tray](https://github.com/marsuyone/mchose-battery-tray) — the starting point of this project; the A7 battery protocol (`0x11` + `0x06`, 65-byte XOR frames) comes from its reverse engineering of MCHOSE's official web driver.
- [FerrisPulse](https://github.com/Ferris-echo/FerrisPulse) — configuration-channel framework and A5 V2 protocol reference.

## License

[MIT](LICENSE) © 2026 Sanye233

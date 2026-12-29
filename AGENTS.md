# AGENTS.md

Guidance for AI coding agents working in this repository. Apply it to the whole repository unless a more specific `AGENTS.md` exists in a subdirectory.

## Project overview

MCHOSE 2.4G Battery Tray is a Windows 10/11 x64 notification-area utility written in Rust. It shows the battery level of MCHOSE wireless mice and provides DPI profile switching, refresh-interval and low-battery settings, tray icon styles, autostart, and a battery history window.

- Windows-only. The UI is custom-drawn with pure Win32 (`windows-sys` 0.52) + `tiny-skia`; text is laid out and rasterized with DirectWrite into grayscale coverage masks, blended with a system gamma / enhanced-contrast LUT.
- One Rust crate in `rust/`; binary name `mchose-battery-tray`; Rust edition 2021.
- Current version is defined in `rust/Cargo.toml` (check there before changing it).
- No network access, telemetry, installer, or elevated privileges. User data lives in `%APPDATA%\MchoseBattery\` (`tray.json`, `history.json`, `tray.log`, `crash.log`).
- Hardware protocol verified only on MCHOSE A7 Pro; treat `src/hid.rs` as protocol-sensitive code.
- License: MIT.

## Repository layout

| Path | Purpose |
|---|---|
| `README.md` | Default README, Simplified Chinese |
| `README.en.md` | English README; keep in sync with `README.md` |
| `rust/README.md` | Developer documentation, structure and verification notes (Chinese) |
| `CONTRIBUTING.md`, `.github/PULL_REQUEST_TEMPLATE.md` | Contribution workflow, protocol safety rules and PR checklist |
| `rust/Cargo.toml`, `rust/Cargo.lock` | Package manifest and pinned dependencies |
| `rust/build.rs` | Locates `rc.exe`, compiles and links the Win32 resource script |
| `rust/assets/` | Icon, manifest and `app.rc` (version resource) |
| `rust/assets/fonts/` | Embedded Inter Regular / SemiBold subsets (96 codepoints) and their OFL license |
| `rust/src/main.rs` | Entry point, CLI flags, single-instance mutex, panic hook |
| `rust/src/app.rs` | Tray host window, polling state machine, recording rules, menu commands |
| `rust/src/menu.rs` | Custom-drawn modern context menu (layout, hit-testing, rendering, submenus) |
| `rust/src/history_ui.rs` | Battery history window, statistics, list rendering, scrolling |
| `rust/src/panel.rs` | Left-click battery panel |
| `rust/src/about.rs` | About window (version, description, GitHub link) |
| `rust/src/troubleshoot.rs` | "鼠标识别不到？" window: troubleshooting prompt, clipboard copy, repo link |
| `rust/src/gfx.rs` | tiny-skia drawing, DirectWrite text layout / grayscale masks and caches, tray icons, blur |
| `rust/src/hid.rs` | SetupAPI/HID enumeration, battery and DPI protocol |
| `rust/src/config.rs` | `tray.json` / `history.json` compatible load/save and limits |
| `rust/src/win_util.rs` | DPI, icons, screen capture, layered windows, theme, autostart, tray helpers |
| `rust/src/util.rs` | Data directory override, time/log helpers, UTF-16 helpers |
| `rust/src/preview.rs` | `png-tools` only: offscreen UI previews and dev capture helpers |
| `rust/docs/` | Protocol notes and UI screenshots used by README |
| `rust/docs/COMMUNITY_PROJECTS.md` | Reference list of similar open-source projects (kept in sync with the troubleshooting prompt) |
| `rust/build.cmd`, `rust/build.ps1` | Build release and copy to `dist\2.4G电量托盘-Rust.exe` |

`dist/`, `rust/target/` and `*.log` are gitignored. Release binaries are distributed through GitHub Releases, not committed.

## Prerequisites

- Windows 10/11 x64.
- Rust stable with the MSVC toolchain (`x86_64-pc-windows-msvc`).
- Windows SDK `rc.exe` for embedding the icon, manifest and version resource. `build.rs` looks under `Windows Kits\10\bin\*\x64\rc.exe`; set `RC_EXE` to override. Without `rc.exe` the build still succeeds, but the exe has no resources — do not ship such a build.
- `.cargo/config.toml` enables `+crt-static`, so the release exe has no VC runtime dependency.

## Commands

Run Cargo commands from `rust/`:

```powershell
cd rust
cargo check
cargo test                      # unit tests; currently 32 tests
cargo check --features png-tools
cargo build --release
cargo build --release --features png-tools
```

One-step release build and copy to the local run location:

```powershell
cd rust
.\build.cmd                     # cmd
# or: powershell -ExecutionPolicy Bypass -File .\build.ps1
```

This produces `dist\2.4G电量托盘-Rust.exe`.

The release binary is a GUI-subsystem executable. When running diagnostic commands such as `--cli`, `--scan`, `--dpi` or `--version` from a terminal, redirect output or run the exe through a pipe if the terminal does not wait for it. `--help` lists all flags.

### UI preview and dev-only tools (`png-tools` feature)

```powershell
cd rust
cargo run --release --features png-tools -- --preview-ui "$env:TEMP\mchose-preview"
```

This offscreen-renders menus and the history window at 125% scale into PNGs without touching real tray data. It writes `menu_dark.png`, `menu_dark_dpi.png`, `menu_light.png`, `menu_light_dpi.png`, `history_dark.png`, `history_dark_hover.png`, `history_dark_scrolled.png`, `history_dark_empty.png`, `history_light.png`, `history_light_hover.png`, `history_light_empty.png`.

Other `png-tools` helpers: `--capture-rect X Y W H out.png` (dev screen capture) and `--dump-icons <dir>` (tray icon dump).

After UI changes, update the screenshots in `rust/docs/` from fresh previews when appropriate, and keep both READMEs in sync.

## Working safely with real user data and hardware

The app normally runs against the logged-in user's real data and a single-instance mutex. A dev build started normally will exit immediately if the installed tray app is running; without isolation it would read/write real settings and history.

For UI/debug runs, isolate both data and mutex:

```powershell
$data = Join-Path $env:TEMP "mchose-test-data"
New-Item -ItemType Directory -Force -Path $data | Out-Null
Copy-Item "$env:APPDATA\MchoseBattery\history.json" $data
Copy-Item "$env:APPDATA\MchoseBattery\tray.json" $data
$env:MCHOSE_BATTERY_DATA_DIR = $data
$env:MCHOSE_BATTERY_MUTEX = "MchoseBatteryTray_Test_v1"
rust\target\release\mchose-battery-tray.exe --history
```

`MCHOSE_BATTERY_DATA_DIR` overrides the data directory and `MCHOSE_BATTERY_MUTEX` overrides the mutex name (implemented in `src/util.rs` and `src/main.rs`). Use a unique mutex per test run, stop test instances when done, and clean up only temp files you created.

Do not modify or delete the user's real `%APPDATA%\MchoseBattery` data or logs, and never commit them. Do not move/resize/close the user's own windows or call UI automation on the production instance unless the user asked for it.

### HID / DPI protocol cautions

- Protocol details and pitfalls: `rust/docs/PROTOCOL.md`.
- **Never send payload `F4 55` to query battery** — it is a profile-reload command and can change the mouse's DPI.
- On A7 Pro the DPI write frame is **not** the same layout as the read frame; do not "simplify" it by echoing the read frame. Writes must be read back and verified.
- Automated tests must not perform live DPI writes (`--set-dpi` or DPI menu items). `--scan`/`--cli`/`--dpi` are read-only.
- Only MCHOSE A7 Pro is hardware-verified; other models use the same VID/USAGE strategy without local verification.

## UI and code conventions

- All UI is custom-drawn. Logical sizes are multiplied by the DPI scale `k`; keep hit-test rectangles, scrollbar bounds and row layout in sync with what is rendered. `layout_menu` unit tests cover work-area flipping and hit geometry.
- Use the `gfx::draw_text*` helpers. Text is DirectWrite grayscale coverage (no RGB subpixel) blended with a gamma / enhanced-contrast LUT over premultiplied RGBA; `gfx::text_bounds` uses ink bounds. Do not bypass this with raw GDI or DirectWrite text calls. The UI family is chosen at runtime from installed-font candidates (Noto Sans SC → … → Microsoft YaHei UI → … → Inter); Latin/numeral text uses the embedded Inter Regular / SemiBold subsets; UI weights are Medium 500 / SemiBold 600.
- Every custom palette (menu, history window, panel) has light and dark branches — add new colors to both.
- History statistics are user-visible and intentional: `charge_cycle_count` counts one charge cycle per "charging rise → first drop after unplug"; `discharged_percent` sums drops only and cycles are `discharged / 100`. Don't change these semantics unless explicitly requested. Recording thresholds live in `src/config.rs` (`MAX_HISTORY`, `MAX_JUMP`, `RECORD_MAX_DELTA`) and `App::handle_battery` in `src/app.rs`.
- Unit tests live in `#[cfg(test)] mod tests` beside the code (`app`, `config`, `gfx`, `hid`, `history_ui`, `menu`, `panel`, `about`, `troubleshoot`). Add pure-logic tests for parsers, statistics, blending, geometry, DPI stage selection and click-on-release behavior. Run `cargo test` before reporting done.
- Keep dependencies minimal. When adding Win32 APIs, enable only the required `windows-sys` feature in `Cargo.toml`.
- Follow the existing rustfmt-like style; avoid drive-by reformatting. Code comments and user-visible UI strings are predominantly Simplified Chinese; identifiers and commit scopes are English.
- No CI is configured. All verification is local, so report what was actually run and seen (including whether real hardware was involved).

## Documentation and versioning

- `README.md` is the default (Simplified Chinese), `README.en.md` is English, `rust/README.md` is the developer reference. When changing features, versions, asset names or screenshots, update all relevant docs in the same change.
- Version lives in several places: `rust/Cargo.toml`, `rust/Cargo.lock` (updated by Cargo), `rust/assets/app.rc` (`FILEVERSION`, `PRODUCTVERSION`, `FileVersion`, `ProductVersion`), both root READMEs (badges, download name, CLI examples) and `rust/README.md`. Search for the old version string before releasing.
- Release checklist (manual; no CI):
  1. `cargo test` (all tests green) and, if the feature-gated code changed, `cargo check --features png-tools`.
  2. `cargo build --release`; verify `--version` and the exe's FileVersion/ProductVersion.
  3. Confirm embedded resources exist (icon/version), then publish the exe as `MCHOSE-Battery-Tray-vX.Y.Z.exe`.
  4. Commit/push `main`, create annotated tag `vX.Y.Z`, push the tag.
  5. Create a non-draft GitHub Release for that tag, attach the exe, record its byte size and SHA-256; download and verify the asset. Update the README release badge if needed.
- Keep the local run copy at `dist\2.4G电量托盘-Rust.exe` in sync when deploying for the user; it is not committed.
- Commit messages use concise prefixes such as `feat:`, `fix:`, `docs:` (often with Chinese descriptions). Do not rewrite published history, tags or release assets. Never commit build outputs, logs, tokens or user data.
- Known limitations (do not "fix" silently as part of unrelated work): Chinese-only UI, no text selection/copy in history, no scrollbar arrows, follows system light/dark only (no high-contrast theme), unsigned binary (SmartScreen may warn), no Python-version faulthandler equivalent beyond `crash.log`.

@echo off
setlocal
cd /d "%~dp0"
cargo build --release
if errorlevel 1 exit /b 1
if not exist "..\dist" mkdir "..\dist"
copy /Y "target\release\mchose-battery-tray.exe" "..\dist\2.4G电量托盘-Rust.exe" >nul
if errorlevel 1 exit /b 1
echo Built: %~dp0..\dist\2.4G电量托盘-Rust.exe
endlocal

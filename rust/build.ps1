$ErrorActionPreference = "Stop"
Set-Location -LiteralPath $PSScriptRoot

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

$dist = Join-Path (Split-Path -Parent $PSScriptRoot) "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$dst = Join-Path $dist "2.4G电量托盘-Rust.exe"
Copy-Item -LiteralPath (Join-Path $PSScriptRoot "target\release\mchose-battery-tray.exe") -Destination $dst -Force
Write-Host ""
Write-Host "Built: $dst"
Write-Host ("Size : {0:N0} bytes ({1:N2} MiB)" -f (Get-Item -LiteralPath $dst).Length, ((Get-Item -LiteralPath $dst).Length / 1MB))

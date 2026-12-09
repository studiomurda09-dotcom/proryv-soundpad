# Сборка Proryv Soundpad и установщика: dist\ProryvSoundpad-Setup-<версия>.exe
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot

# Короткий путь для сборки: у Windows ограничение в 260 символов на путь.
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $env:TEMP "proryv-soundpad-target" }

Write-Host "1/2 Сборка программы..."
Push-Location $root
npx tauri build --no-bundle
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "Сборка программы не удалась" }
Pop-Location

Write-Host "2/2 Сборка установщика..."
$env:PAYLOAD = Join-Path $env:CARGO_TARGET_DIR "release\proryv-soundpad.exe"
Push-Location (Join-Path $root "installer")
npx tauri build --no-bundle
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "Сборка установщика не удалась" }
Pop-Location

$ver = (Get-Content (Join-Path $root "package.json") -Raw | ConvertFrom-Json).version
$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force $dist | Out-Null
$out = Join-Path $dist "ProryvSoundpad-Setup-$ver.exe"
Copy-Item (Join-Path $env:CARGO_TARGET_DIR "release\proryv-soundpad-setup.exe") $out -Force
Write-Host "Готово: $out ($([math]::Round((Get-Item $out).Length / 1MB, 1)) МБ)"

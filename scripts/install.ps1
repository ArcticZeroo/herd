# scripts/install.ps1 — Build and install herd binaries via cargo install.
#
# Usage:
#   .\scripts\install.ps1              # release install to ~/.cargo/bin
#   .\scripts\install.ps1 -Debug       # debug profile (faster compile)
#
# Binaries are installed to ~/.cargo/bin (already on PATH for Rust users).

param(
    [switch]$Debug
)

$ErrorActionPreference = "Stop"

# Ensure protoc is available
if (-not $env:PROTOC) {
    $defaultProtoc = Join-Path $env:USERPROFILE ".local\protoc\bin\protoc.exe"
    if (Test-Path $defaultProtoc) {
        $env:PROTOC = $defaultProtoc
        Write-Host "Using protoc: $env:PROTOC" -ForegroundColor DarkGray
    }
}

# Find workspace root (script is in scripts/)
$workspaceRoot = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path (Join-Path $workspaceRoot "Cargo.toml"))) {
    $workspaceRoot = Get-Location
}

$profileArgs = @()
if ($Debug) {
    $profileArgs += "--debug"
}

Write-Host "Installing herd-tui (herd)..." -ForegroundColor Cyan
& cargo install --force --path (Join-Path $workspaceRoot "crates\herd-tui") @profileArgs
if ($LASTEXITCODE -ne 0) {
    Write-Host "Failed to install herd-tui!" -ForegroundColor Red
    exit 1
}

Write-Host "Installing herd-daemon..." -ForegroundColor Cyan
& cargo install --force --path (Join-Path $workspaceRoot "crates\herd-daemon") @profileArgs
if ($LASTEXITCODE -ne 0) {
    Write-Host "Failed to install herd-daemon!" -ForegroundColor Red
    exit 1
}

Write-Host ""
Write-Host "Done! Both 'herd' and 'herd-daemon' are now in ~/.cargo/bin" -ForegroundColor Green
Write-Host "Run 'herd --help' to get started." -ForegroundColor Cyan

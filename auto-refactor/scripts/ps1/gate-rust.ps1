<#
.SYNOPSIS
    auto-refactor Rust Workspace Quality Gate (PowerShell 7+)
.DESCRIPTION
    Pins the Rust toolchain once for all three stages (clippy -D warnings, rustfmt --check,
    and workspace unit tests) over auto-refactor/crates/Cargo.toml.
    Adheres strictly to CRLF line endings, explicit working directories, and non-interactive guards.
#>
[CmdletBinding()]
param(
    [switch]$Fast,
    [switch]$Help
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

if ($Help) {
    Write-Output "用法: pwsh -NoProfile -File auto-refactor/scripts/ps1/gate-rust.ps1 [-Fast] [-Help]"
    Write-Output "选项:"
    Write-Output "  -Fast   限制测试线程数以缩短本地回归耗时"
    Write-Output "  -Help   显示此帮助信息"
    exit 0
}

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ScriptsParent = Split-Path -Parent $ScriptDir
$ProjectRoot = Split-Path -Parent $ScriptsParent
$CratesDir = Join-Path $ProjectRoot "crates"
$ManifestPath = Join-Path $CratesDir "Cargo.toml"

Write-Host "=================================================================" -ForegroundColor Cyan
Write-Host "  auto-refactor Rust Workspace Quality Gate (PowerShell 7+)" -ForegroundColor Cyan
Write-Host "=================================================================" -ForegroundColor Cyan

if (-not (Test-Path -LiteralPath $ManifestPath -PathType Leaf)) {
    Write-Warning "BLOCK  Cargo.toml 缺失: $ManifestPath"
    exit 1
}

$RepoRoot = Split-Path -Parent $ProjectRoot
$gateRuntime = Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1"
if (-not (Test-Path -LiteralPath $gateRuntime -PathType Leaf)) {
    Write-Warning "BLOCK  gate-runtime.ps1 缺失，无法解析 cargo 路径。"
    exit 1
}
. $gateRuntime

$cargoCmd = Resolve-GateCargoCommand
if (-not $cargoCmd) {
    Write-Warning "BLOCK  cargo 工具链缺失，Rust 质量门禁无法执行。"
    exit 1
}

$isWin = $IsWindows -or ($env:OS -match "Windows")
$toolchainArgs = if ($isWin -and ($cargoCmd -notmatch '[\\/]\.rustup[\\/]toolchains[\\/]')) {
    @("+stable-x86_64-pc-windows-gnu")
} else {
    @()
}

$testArgs = if ($Fast) {
    @("test", "--workspace", "--manifest-path", $ManifestPath, "--", "--test-threads=4")
} else {
    @("test", "--workspace", "--manifest-path", $ManifestPath)
}

$stages = @(
    @{
        Label = "clippy (-D warnings)"
        Args = @("clippy", "--workspace", "--all-targets", "--manifest-path", $ManifestPath, "--", "-D", "warnings")
    },
    @{
        Label = "rustfmt --check"
        Args = @("fmt", "--all", "--manifest-path", $ManifestPath, "--", "--check")
    },
    @{
        Label = "unit tests"
        Args = $testArgs
    }
)

foreach ($stage in $stages) {
    $stepArgs = @($toolchainArgs) + @($stage.Args)
    Write-Host "`n=== [gate:rust] $($stage.Label) ===" -ForegroundColor Gray
    Write-Host "> cargo $($stepArgs -join ' ')" -ForegroundColor DarkGray
    $proc = Start-Process -FilePath $cargoCmd -ArgumentList $stepArgs -WorkingDirectory $CratesDir -NoNewWindow -PassThru -Wait
    if ($proc.ExitCode -ne 0) {
        Write-Host "✖ BLOCK $($stage.Label) — see the output above." -ForegroundColor Red
        exit 1
    }
    Write-Host "✔ $($stage.Label)" -ForegroundColor Green
}

Write-Host "`n=== ALL AUTO-REFACTOR RUST GATE STAGES PASSED SUCCESSFULLY ===" -ForegroundColor Green
exit 0

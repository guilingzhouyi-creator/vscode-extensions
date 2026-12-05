<#
.SYNOPSIS
    Fractal Git Windows PowerShell Rust Industrial Gate Runner
.DESCRIPTION
    Runs clippy (-D warnings), rustfmt (--check), unit tests, and zero-allocation boundary checks.
    Adheres strictly to CRLF line endings, explicit working directories, and non-interactive guards.
#>
[CmdletBinding()]
param(
    [switch]$Fast
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ScriptsParent = Split-Path -Parent $ScriptDir
$ProjectRoot = Split-Path -Parent $ScriptsParent

Write-Host "=================================================================" -ForegroundColor Cyan
Write-Host "  Fractal Git Rust Industrial Quality Gate (PowerShell 7+)" -ForegroundColor Cyan
Write-Host "=================================================================" -ForegroundColor Cyan

$RepoRoot = Split-Path -Parent $ProjectRoot
$gateRuntime = Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1"
if (-not (Test-Path $gateRuntime)) {
    Write-Warning "BLOCK  gate-runtime.ps1 缺失，无法解析 cargo 路径。"
    exit 1
}
. $gateRuntime

$cargoCmd = Resolve-GateCargoCommand
if (-not $cargoCmd) {
    # 缺少原生工具链时不得静默放行：未执行审查与审查通过必须可区分 (GUARD-SYS-001)。
    Write-Warning "BLOCK  cargo 工具链缺失，Rust 质量门禁无法执行。"
    exit 1
}

$manifestPath = Join-Path $ProjectRoot "Cargo.toml"

# 格式检查 (rustfmt)
Write-Host "`n=== [gate:rust 1/4] Code Formatting Check (rustfmt --check) ===" -ForegroundColor Gray
$procFmt = Start-Process -FilePath $cargoCmd -ArgumentList @("fmt", "--all", "--manifest-path", $manifestPath, "--", "--check") -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
if ($procFmt.ExitCode -ne 0) {
    Write-Error "✖ BLOCK rustfmt check failed. Run 'cargo fmt --all' to fix formatting."
    exit 1
}
Write-Host "✔ rustfmt clean." -ForegroundColor Green

# 静态检查 (clippy -D warnings)
Write-Host "`n=== [gate:rust 2/4] Linter & Static Audit (clippy -D warnings) ===" -ForegroundColor Gray
$procClippy = Start-Process -FilePath $cargoCmd -ArgumentList @("clippy", "--workspace", "--all-targets", "--features", "dev-ops,testing", "--manifest-path", $manifestPath, "--", "-D", "warnings") -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
if ($procClippy.ExitCode -ne 0) {
    Write-Error "✖ BLOCK cargo clippy reported warnings or errors."
    exit 1
}
Write-Host "✔ clippy clean with zero warnings." -ForegroundColor Green

# 零分配与并发边界扫描（纯 Rust 原生内核自审）
Write-Host "`n=== [gate:rust 3/4] Native Topology & Zero-Allocation Boundary Scanner ===" -ForegroundColor Gray
$procAlloc = Start-Process -FilePath $cargoCmd -ArgumentList @("run", "--quiet", "--manifest-path", $manifestPath, "--features", "dev-ops", "--bin", "taxis-dev", "--", "audit", "kernel", "--topology", "--boundary", "--project-root", $ProjectRoot) -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
if ($procAlloc.ExitCode -ne 0) {
    Write-Error "✖ BLOCK Native kernel topology or zero-allocation boundary audit failed."
    exit 1
}

# 单元与集成测试 (优先使用 cargo-nextest 并发加速 + doctest 补齐)
Write-Host "`n=== [gate:rust 4/4] Multi-Crate Regression Tests ===" -ForegroundColor Gray
if ($env:CI -and -not $env:CARGO_INCREMENTAL) {
    $env:CARGO_INCREMENTAL = "0"
}
$testThreads = [Math]::Max(1, [Environment]::ProcessorCount - 1)
$cargoBinDir = Split-Path -Parent $cargoCmd
$nextestBin = if ($cargoBinDir) { Join-Path $cargoBinDir "cargo-nextest.exe" } else { $null }
$hasNextest = ($null -ne (Get-Command cargo-nextest -ErrorAction SilentlyContinue)) -or ($nextestBin -and (Test-Path -LiteralPath $nextestBin -PathType Leaf))
if ($hasNextest) {
    Write-Host "  -> Using cargo-nextest (--test-threads=$testThreads) + cargo test --doc" -ForegroundColor DarkCyan
    $nextestArgs = @("nextest", "run", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $manifestPath, "--test-threads", [string]$testThreads, "--status-level", "fail")
    $procTest = Start-Process -FilePath $cargoCmd -ArgumentList $nextestArgs -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
    if ($procTest.ExitCode -ne 0) {
        Write-Error "✖ BLOCK Cargo nextest suite regression detected."
        exit 1
    }
    $procDoc = Start-Process -FilePath $cargoCmd -ArgumentList @("test", "--doc", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $manifestPath) -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
    if ($procDoc.ExitCode -ne 0) {
        Write-Error "✖ BLOCK Cargo doctest regression detected."
        exit 1
    }
} else {
    $testArgs = if ($Fast) {
        @("test", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $manifestPath, "--", "--test-threads=$testThreads")
    } else {
        @("test", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $manifestPath)
    }
    $procTest = Start-Process -FilePath $cargoCmd -ArgumentList $testArgs -WorkingDirectory $ProjectRoot -NoNewWindow -PassThru -Wait
    if ($procTest.ExitCode -ne 0) {
        Write-Error "✖ BLOCK Cargo test suite regression detected."
        exit 1
    }
}
Write-Host "✔ All kernel subsystem unit and integration tests passed." -ForegroundColor Green

Write-Host "`n=== ALL FRACTAL GIT RUST GATE STAGES PASSED SUCCESSFULLY ===" -ForegroundColor Green
exit 0

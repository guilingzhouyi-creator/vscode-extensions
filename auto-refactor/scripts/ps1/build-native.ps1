<#
.SYNOPSIS
    auto-refactor Rust Native Acceleration Core Builder (PowerShell 7+)
.DESCRIPTION
    Compiles crates/auto-refactor-core release cdylib and deploys the newest native dynamic
    library to crates/auto-refactor-core/index.node for Node.js consumption.
#>
[CmdletBinding()]
param(
    [switch]$Help
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

if ($Help) {
    Write-Output "用法: pwsh -NoProfile -File auto-refactor/scripts/ps1/build-native.ps1 [-Help]"
    exit 0
}

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ScriptsParent = Split-Path -Parent $ScriptDir
$ProjectRoot = Split-Path -Parent $ScriptsParent
$CratesDir = Join-Path $ProjectRoot "crates"
$CrateDir = Join-Path $CratesDir "auto-refactor-core"
$DestIndexNode = Join-Path $CrateDir "index.node"

$RepoRoot = Split-Path -Parent $ProjectRoot
$gateRuntime = Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1"
if (-not (Test-Path -LiteralPath $gateRuntime -PathType Leaf)) {
    Write-Warning "BLOCK  gate-runtime.ps1 缺失，无法解析 cargo 路径。"
    exit 1
}
. $gateRuntime

$cargoCmd = Resolve-GateCargoCommand
if (-not $cargoCmd) {
    Write-Warning "BLOCK  cargo 工具链缺失，无法编译 auto-refactor-core。"
    exit 1
}

$isWin = $IsWindows -or ($env:OS -match "Windows")
$buildArgs = if ($isWin -and ($cargoCmd -notmatch '[\\/]\.rustup[\\/]toolchains[\\/]')) {
    @("+stable-x86_64-pc-windows-gnu", "build", "--release")
} else {
    @("build", "--release")
}

Write-Host "--- Building Rust Native Acceleration Core ---" -ForegroundColor Cyan
Write-Host "Crate directory: $CrateDir" -ForegroundColor Gray
Write-Host "Executing: cargo $($buildArgs -join ' ')" -ForegroundColor DarkGray

$proc = Start-Process -FilePath $cargoCmd -ArgumentList $buildArgs -WorkingDirectory $CrateDir -NoNewWindow -PassThru -Wait
if ($proc.ExitCode -ne 0) {
    Write-Host "✖ BLOCK Failed to compile Rust native core (exit code $($proc.ExitCode))." -ForegroundColor Red
    exit 1
}

$targetRoots = [System.Collections.Generic.List[string]]::new()
if ($env:CARGO_TARGET_DIR) { $targetRoots.Add($env:CARGO_TARGET_DIR) }
$targetRoots.Add((Join-Path $CratesDir "target"))
$targetRoots.Add((Join-Path $CrateDir "target"))

$binaryNames = @("auto_refactor_core.dll", "libauto_refactor_core.so", "libauto_refactor_core.dylib")
$existing = [System.Collections.Generic.List[System.IO.FileInfo]]::new()

foreach ($root in $targetRoots) {
    foreach ($sub in @("x86_64-pc-windows-gnu/release", "release")) {
        $base = Join-Path $root $sub
        foreach ($bin in $binaryNames) {
            $candidate = Join-Path $base $bin
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $existing.Add((Get-Item -LiteralPath $candidate))
            }
        }
    }
}

if ($existing.Count -eq 0) {
    Write-Host "✖ BLOCK Compiled native dynamic library not found in target directories." -ForegroundColor Red
    exit 1
}

$builtArtifact = ($existing | Sort-Object -Property LastWriteTimeUtc -Descending | Select-Object -First 1).FullName
Write-Host "Deploying artifact from $builtArtifact to $DestIndexNode" -ForegroundColor Gray
Copy-Item -LiteralPath $builtArtifact -Destination $DestIndexNode -Force

$sizeKb = [Math]::Round(((Get-Item -LiteralPath $DestIndexNode).Length / 1024), 1)
Write-Host "✔ Native binary deployed successfully." -ForegroundColor Green
Write-Host ("Size: {0:F1} KB" -f $sizeKb) -ForegroundColor Gray
exit 0

<#
.SYNOPSIS
    Taxis Local Native Microarchitecture (x86-64-v3) + LLVM PGO Release Builder (PowerShell 7+)
.DESCRIPTION
    Builds a host-tuned `taxis.exe` using `-C target-cpu=x86-64-v3` and 2-stage LLVM PGO
    (`cargo pgo instrument` -> training run -> `cargo pgo optimize`), isolated from portable
    `x86-64-v2` release distributions (`build-dist.ps1`).
#>
[CmdletBinding()]
param(
    [switch]$Install,
    [switch]$SkipBench,
    [switch]$NoPgo,
    [switch]$Help
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

if ($Help) {
    Write-Output "用法: pwsh -NoProfile -File fractal-git/scripts/ps1/build-pgo-native.ps1 [-Install] [-SkipBench] [-NoPgo] [-Help]"
    Write-Output "选项:"
    Write-Output "  -Install    将生成的原生优化版 taxis.exe 安装到 CARGO_HOME\bin"
    Write-Output "  -SkipBench  跳过 PGO 训练中的 bench 负载（仅用 kernel 审计与自举校验训练）"
    Write-Output "  -NoPgo      跳过 PGO，直接构建 x86-64-v3 + Fat LTO 版 taxis.exe"
    Write-Output "  -Help       显示此帮助信息"
    exit 0
}

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$RepoRoot = Split-Path -Parent $ProjectRoot
$ManifestPath = Join-Path $ProjectRoot "Cargo.toml"

$gateRuntime = Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1"
if (-not (Test-Path -LiteralPath $gateRuntime -PathType Leaf)) {
    throw "gate-runtime.ps1 missing: $gateRuntime"
}
. $gateRuntime

$cargoCmd = Resolve-GateCargoCommand -Required
$cargoBinDir = Split-Path -Parent $cargoCmd
$pgoExe = if ($cargoBinDir) { Join-Path $cargoBinDir "cargo-pgo.exe" } else { $null }
if (-not ($pgoExe -and (Test-Path -LiteralPath $pgoExe -PathType Leaf)) -and -not (Get-Command cargo-pgo -ErrorAction SilentlyContinue)) {
    throw "cargo-pgo 未安装，请先执行 `cargo binstall cargo-pgo` 与 `rustup component add llvm-tools-preview`。"
}

$prevIncremental = $env:CARGO_INCREMENTAL
$prevEncoded = $env:CARGO_ENCODED_RUSTFLAGS
$prevRustFlags = $env:RUSTFLAGS
$prevLlvmProf = $env:LLVM_PROFILE_FILE
$v3ConfigArg = "target.'cfg(any(target_arch = `"x86_64`", target_arch = `"x86`"))'.rustflags=['-C','target-cpu=x86-64-v3']"
try {
    $env:CARGO_INCREMENTAL = '0'
    Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue

    Push-Location $ProjectRoot
    try {
        $meta = (& $cargoCmd metadata --no-deps --format-version 1 --manifest-path $ManifestPath | Out-String | ConvertFrom-Json)
        $targetDir = $meta.target_directory
        $profilesDir = Join-Path $targetDir "pgo-profiles"

        $rustcExe = (Get-Command rustc -ErrorAction SilentlyContinue).Source
        $sysroot = if ($rustcExe) { (& $rustcExe --print sysroot 2>$null | Select-Object -First 1) } else { $null }
        $hostLine = if ($rustcExe) { (& $rustcExe -vV | Select-String '^host:' | Select-Object -First 1).ToString() } else { '' }
        $hostTriple = if ($hostLine -match '^host:\s*(\S+)') { $Matches[1] } else { '' }
        $profilerGlob = if ($sysroot -and $hostTriple) { Join-Path $sysroot "lib\rustlib\$hostTriple\lib\*profiler_builtins*" } else { $null }
        $hasProfiler = [bool]($profilerGlob -and (Get-ChildItem $profilerGlob -ErrorAction SilentlyContinue))
        $hasPgoBin = [bool](($pgoExe -and (Test-Path -LiteralPath $pgoExe -PathType Leaf)) -or (Get-Command cargo-pgo -ErrorAction SilentlyContinue))
        $usePgo = (-not $NoPgo) -and $hasPgoBin -and $hasProfiler

        if ($usePgo) {
            Write-Host "=== [PGO 1/3] Cleaning stale PGO profiles ===" -ForegroundColor Cyan
            & $cargoCmd pgo clean
            if ($LASTEXITCODE -ne 0) { throw "cargo pgo clean failed" }

            Write-Host "=== [PGO 2/3] Instrumenting & collecting workload profile (x86-64-v3) ===" -ForegroundColor Cyan
            & $cargoCmd pgo build -- --manifest-path $ManifestPath --config $v3ConfigArg --bin taxis-dev --features dev-ops
            if ($LASTEXITCODE -ne 0) { throw "cargo pgo build failed" }

            $instBin = Join-Path $targetDir "x86_64-pc-windows-gnu\release\taxis-dev.exe"
            if (-not (Test-Path -LiteralPath $instBin -PathType Leaf)) {
                $instBin = Join-Path $targetDir "release\taxis-dev.exe"
            }
            if (-not (Test-Path -LiteralPath $instBin -PathType Leaf)) {
                throw "Instrumented taxis-dev.exe not found under $targetDir"
            }

            New-Item -ItemType Directory -Path $profilesDir -Force | Out-Null
            $env:LLVM_PROFILE_FILE = Join-Path $profilesDir "taxis_%m_%p.profraw"

            Write-Host "  Training profile via kernel audit ..." -ForegroundColor Gray
            & $instBin audit kernel --topology --boundary --git-parity --require-git --contract-check --bridge --project-root $ProjectRoot
            if ($LASTEXITCODE -ne 0) { throw "Training audit failed" }

            if (-not $SkipBench) {
                Write-Host "  Training profile via SIMD & revset benchmarks ..." -ForegroundColor Gray
                & $instBin bench --level 1 --iterations 1 | Out-Null
                if ($LASTEXITCODE -ne 0) { throw "Training bench failed" }
            }

            Write-Host "=== [PGO 3/3] Building PGO-optimized native taxis-dev.exe (x86-64-v3) ===" -ForegroundColor Cyan
            & $cargoCmd pgo optimize -- --manifest-path $ManifestPath --config $v3ConfigArg --bin taxis-dev --features dev-ops
            if ($LASTEXITCODE -ne 0) { throw "cargo pgo optimize failed" }
            $builtBin = $instBin
        } else {
            if (-not $NoPgo -and -not $hasProfiler) {
                Write-Host "INFO  Target '$hostTriple' lacks libprofiler_builtins; building non-PGO x86-64-v3 Fat LTO release." -ForegroundColor Yellow
            }
            Write-Host "=== [Native v3] Building x86-64-v3 + Fat LTO taxis-dev.exe ===" -ForegroundColor Cyan
            & $cargoCmd build --release --manifest-path $ManifestPath --config $v3ConfigArg --bin taxis-dev --features dev-ops
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
            $builtBin = Join-Path $targetDir "release\taxis-dev.exe"
            if (-not (Test-Path -LiteralPath $builtBin -PathType Leaf)) {
                $builtBin = Join-Path $targetDir "x86_64-pc-windows-gnu\release\taxis.exe"
            }
        }

        if (-not (Test-Path -LiteralPath $builtBin -PathType Leaf)) {
            throw "Built taxis.exe not found at $builtBin"
        }

        $outTag = if ($usePgo) { "taxis-native-v3-pgo.exe" } else { "taxis-native-v3.exe" }
        $outNative = Join-Path $targetDir "dist\$outTag"
        New-Item -ItemType Directory -Path (Split-Path -Parent $outNative) -Force | Out-Null
        Copy-Item -LiteralPath $builtBin -Destination $outNative -Force
        Write-Host "✔ Built native v3 binary -> $outNative" -ForegroundColor Green

        if ($Install) {
            $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
            $destBin = Join-Path $cargoHome "bin\taxis.exe"
            Copy-Item -LiteralPath $outNative -Destination $destBin -Force
            Write-Host "✔ Installed native v3 taxis.exe -> $destBin" -ForegroundColor Green
        }
    } finally {
        Pop-Location
    }
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    if ($null -ne $prevLlvmProf) { $env:LLVM_PROFILE_FILE = $prevLlvmProf } else { Remove-Item Env:LLVM_PROFILE_FILE -ErrorAction SilentlyContinue }
    if ($null -ne $prevIncremental) { $env:CARGO_INCREMENTAL = $prevIncremental } else { Remove-Item Env:CARGO_INCREMENTAL -ErrorAction SilentlyContinue }
    if ($null -ne $prevEncoded) { $env:CARGO_ENCODED_RUSTFLAGS = $prevEncoded }
    if ($null -ne $prevRustFlags) { $env:RUSTFLAGS = $prevRustFlags }
}
exit 0

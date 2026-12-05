# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Formal Stage Runners)
# 文件路径: scripts/ps1/lib/formal-stage-runners.ps1
# 架构定位: 形式化验证五阶段执行器库 (Windows PowerShell 点源库)
# 依赖与触发: 触发方: scripts/ps1/verify-formal.ps1 | 上游: formal-toolchain-probe.ps1 | 下游: cargo/miri/kani
# 职责说明: 执行 DST、Proptest、Loom、Miri 与 Kani 阶段并将每步遥测汇总至结果集合
# 退出语义与设计依据: 无独立退出码（点源库，失败通过返回布尔值并向结果列表追加 FAIL 条目通知调用方）
# ==============================================================================

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Add-FormalResult {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]$Results,
        [string]$ScopeName,
        [string]$StageName,
        [string]$TargetName,
        [string]$Status,
        [int64]$DurationMs,
        [string]$Detail
    )
    $Results.Add([pscustomobject]@{
        scope      = $ScopeName
        stage      = $StageName
        target     = $TargetName
        status     = $Status
        durationMs = $DurationMs
        detail     = $Detail
    })
}

function Invoke-FormalFastStages {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$ScopeName,
        [Parameter(Mandatory = $true)][object]$ScopeCfg,
        [Parameter(Mandatory = $true)][string]$ManifestPath,
        [Parameter(Mandatory = $true)][string]$ScopeDir,
        [Parameter(Mandatory = $true)][string]$CargoCmd,
        [Parameter(Mandatory = $true)][string[]]$SelectedStages,
        [Parameter(Mandatory = $true)]$Results
    )
    $ok = $true
    if ($SelectedStages -contains 'dst') {
        foreach ($item in @($ScopeCfg.dst)) {
            Write-FormalLog "=== [$ScopeName / dst] $($item.package) --test $($item.test) ===" 'Cyan'
            $res = Invoke-CapturedProcess -FilePath $CargoCmd -ArgumentList @('test', '--manifest-path', $ManifestPath, '-p', [string]$item.package, '--test', [string]$item.test) -WorkingDirectory $ScopeDir
            $status = if ($res.ExitCode -eq 0) { 'PASS' } else { $ok = $false; 'FAIL' }
            Add-FormalResult $Results $ScopeName 'dst' "$($item.package)::$($item.test)" $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
            if (-not $ok) { return $false }
        }
    }

    if ($SelectedStages -contains 'proptest') {
        foreach ($item in @($ScopeCfg.proptest)) {
            Write-FormalLog "=== [$ScopeName / proptest] --test $($item.test) ===" 'Cyan'
            $res = Invoke-CapturedProcess -FilePath $CargoCmd -ArgumentList @('test', '--manifest-path', $ManifestPath, '--test', [string]$item.test) -WorkingDirectory $ScopeDir
            $status = if ($res.ExitCode -eq 0) { 'PASS' } else { $ok = $false; 'FAIL' }
            Add-FormalResult $Results $ScopeName 'proptest' ([string]$item.test) $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
            if (-not $ok) { return $false }
        }
    }

    if ($SelectedStages -contains 'loom') {
        $loomItems = @($ScopeCfg.loom)
        if ($loomItems.Count -gt 0) {
            $stableBin = Resolve-ToolchainRootBin ''
            foreach ($item in $loomItems) {
                Write-FormalLog "=== [$ScopeName / loom] $($item.package) --test $($item.test) (--cfg loom) ===" 'Cyan'
                $loomArgs = @('test', '--manifest-path', $ManifestPath)
                if ($stableBin) {
                    $loomArgs += @('--config', "target.x86_64-pc-windows-gnu.rustflags=['--cfg','loom','-C','link-self-contained=yes','-C','link-arg=-B$stableBin/gcc-ld','-C','link-arg=-fuse-ld=lld']")
                }
                $loomArgs += @('-p', [string]$item.package, '--test', [string]$item.test)
                $extraEnv = if ($stableBin) { @{} } else { @{ RUSTFLAGS = '--cfg loom' } }
                $res = Invoke-CapturedProcess -FilePath $CargoCmd -ArgumentList $loomArgs -WorkingDirectory $ScopeDir -ExtraEnv $extraEnv
                $status = if ($res.ExitCode -eq 0) { 'PASS' } else { $ok = $false; 'FAIL' }
                Add-FormalResult $Results $ScopeName 'loom' "$($item.package)::$($item.test)" $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
                if (-not $ok) { return $false }
            }
        }
    }
    return $ok
}

function Invoke-FormalMiriStage {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$ScopeName,
        [Parameter(Mandatory = $true)][object]$ScopeCfg,
        [Parameter(Mandatory = $true)][object]$Manifest,
        [Parameter(Mandatory = $true)][string]$ManifestPath,
        [Parameter(Mandatory = $true)][string]$ScopeDir,
        [Parameter(Mandatory = $true)][string]$CargoCmd,
        [Parameter(Mandatory = $true)][object]$Diag,
        [switch]$SkipMiri,
        [Parameter(Mandatory = $true)]$Results
    )
    $miriItems = @($ScopeCfg.miri)
    if ($miriItems.Count -eq 0) { return $true }
    if ($SkipMiri) {
        Write-FormalLog "SKIPPED (by -SkipMiri): [$ScopeName / miri]" 'Yellow'
        Add-FormalResult $Results $ScopeName 'miri' $ScopeName 'SKIPPED' 0 'Skipped via -SkipMiri'
        return $true
    }
    if (-not $Diag.miriOk) {
        Add-FormalResult $Results $ScopeName 'miri' $ScopeName 'FAIL' 0 "Miri toolchain unavailable ($($Diag.miriToolchain))"
        return $false
    }
    $miriFlags = if (-not [string]::IsNullOrWhiteSpace($env:MIRIFLAGS)) { $env:MIRIFLAGS } else { [string]$Manifest.defaults.miriFlags }
    $miriCfgs = @(
        '--config', "build.rustc-wrapper=''",
        '--config', "target.x86_64-pc-windows-gnu.linker='$($Diag.miriSysrootBin)/self-contained/x86_64-w64-mingw32-gcc.exe'",
        '--config', "target.x86_64-pc-windows-gnu.rustflags=['-C','link-self-contained=yes','-C','link-arg=-B$($Diag.miriSysrootBin)/gcc-ld','-C','link-arg=-fuse-ld=lld']"
    )
    foreach ($item in $miriItems) {
        $filterDesc = if ([string]::IsNullOrWhiteSpace([string]$item.filter)) { '<all>' } else { [string]$item.filter }
        Write-FormalLog "=== [$ScopeName / miri] (+$($Diag.miriToolchain)) $($item.package) --$($item.target) $filterDesc ===" 'Cyan'
        $miriArgs = @("+$($Diag.miriToolchain)", 'miri', 'test', '--manifest-path', $ManifestPath) + $miriCfgs + @('-p', [string]$item.package, "--$($item.target)")
        if (-not [string]::IsNullOrWhiteSpace([string]$item.filter)) {
            $miriArgs += [string]$item.filter
        }
        $res = Invoke-CapturedProcess -FilePath $CargoCmd -ArgumentList $miriArgs -WorkingDirectory $ScopeDir -ExtraEnv @{ MIRIFLAGS = $miriFlags }
        $status = if ($res.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
        Add-FormalResult $Results $ScopeName 'miri' "$($item.package)::$filterDesc" $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
        if ($status -ne 'PASS') { return $false }
    }
    return $true
}

function Invoke-FormalKaniStage {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$ScopeName,
        [Parameter(Mandatory = $true)][object]$ScopeCfg,
        [Parameter(Mandatory = $true)][object]$Manifest,
        [Parameter(Mandatory = $true)][string]$ManifestPath,
        [Parameter(Mandatory = $true)][string]$ScopeDir,
        [Parameter(Mandatory = $true)][string]$RepoRoot,
        [Parameter(Mandatory = $true)][object]$Diag,
        [switch]$SkipKani,
        [Parameter(Mandatory = $true)]$Results
    )
    $kaniItems = @($ScopeCfg.kani)
    if ($kaniItems.Count -eq 0) { return $true }
    if ($SkipKani) {
        Write-FormalLog "SKIPPED (by -SkipKani): [$ScopeName / kani]" 'Yellow'
        Add-FormalResult $Results $ScopeName 'kani' $ScopeName 'SKIPPED' 0 'Skipped via -SkipKani'
        return $true
    }
    if (-not $Diag.kaniOk) {
        Add-FormalResult $Results $ScopeName 'kani' $ScopeName 'FAIL' 0 "Kani verifier unavailable ($($Diag.kaniMode))"
        return $false
    }
    $jobs = if (-not [string]::IsNullOrWhiteSpace($env:FORMAL_KANI_JOBS)) {
        [int]$env:FORMAL_KANI_JOBS
    } else {
        [Math]::Min([int]$Manifest.defaults.kaniMaxJobs, [Math]::Max(1, [Environment]::ProcessorCount - 1))
    }
    $timeoutSec = [int]$Manifest.defaults.kaniHarnessTimeoutSec
    $outFmt = [string]$Manifest.defaults.kaniOutputFormat
    $pkgList = @($kaniItems | ForEach-Object { [string]$_.package })

    if ($Diag.kaniMode -eq 'native') {
        foreach ($pkg in $pkgList) {
            Write-FormalLog "=== [$ScopeName / kani] native -p $pkg (-j $jobs) ===" 'Cyan'
            $res = Invoke-CapturedProcess -FilePath 'cargo' -ArgumentList @('kani', '--manifest-path', $ManifestPath, '-p', $pkg, '-j', [string]$jobs, '--output-format', $outFmt, '-Z', 'unstable-options', '--harness-timeout', "${timeoutSec}s") -WorkingDirectory $ScopeDir
            $status = if ($res.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
            Add-FormalResult $Results $ScopeName 'kani' $pkg $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
            if ($status -ne 'PASS') { return $false }
        }
        return $true
    }

    $wslManifest = Convert-ToWslPath $manifestPath
    $cacheRoot = [string]$Manifest.defaults.kaniCacheRoot
    $pkgBash = ($pkgList | ForEach-Object { "'$_'" }) -join ' '
    $bashScript = @(
        'set -euo pipefail',
        'export PATH="$HOME/.cargo/bin:$PATH"',
        ('export CARGO_TARGET_DIR="' + $cacheRoot + '/' + $scopeName + '"'),
        ('for pkg in ' + $pkgBash + '; do'),
        ('  echo "=== [' + $scopeName + ' / kani] wsl2 -p $pkg (-j ' + $jobs + ') ==="'),
        ('  cargo kani --manifest-path ''' + $wslManifest + ''' -p "$pkg" -j ' + $jobs + ' --output-format ' + $outFmt + ' -Z unstable-options --harness-timeout ' + $timeoutSec + 's'),
        'done'
    ) -join "`n"
    $bashB64 = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($bashScript + "`n"))
    Write-FormalLog "=== [$ScopeName / kani] WSL2 batch ($($pkgList -join ', ')) ===" 'Cyan'
    $res = Invoke-CapturedProcess -FilePath 'wsl' -ArgumentList @('-d', $Diag.wslDistro, '--', 'bash', '-lc', "echo $bashB64 | base64 -d | bash") -WorkingDirectory $RepoRoot
    $status = if ($res.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
    Add-FormalResult $Results $ScopeName 'kani' ($pkgList -join ',') $status $res.DurationMs ($(if ($status -eq 'PASS') { 'ok' } else { $res.Output }))
    return ($status -eq 'PASS')
}

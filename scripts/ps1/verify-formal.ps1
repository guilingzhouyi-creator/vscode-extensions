# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Unified Formal Verification Runner)
# 文件路径: scripts/ps1/verify-formal.ps1
# 架构定位: 跨工作区集中式形式化验证 Runner (DST / Property / Loom / Miri / Kani)
# 依赖与触发: 消费 scripts/common/formal-toolchain-manifest.json、gate-runtime.ps1 与 formal-* 库
# 职责说明: 解析 CLI 参数、调度 Doctor 体检或五阶段正式验证流水线并输出 JSON/文本报告
# 退出语义与设计依据: 退出码: 0=全部选定阶段通过(含 -Doctor 体检或 -Help); 非0=失败或缺少必选工具
# ==============================================================================
[CmdletBinding()]
param(
    [ValidateSet('fast', 'full')]
    [string]$Profile = 'full',
    [ValidateSet('all', 'fractal-git', 'auto-refactor')]
    [string]$Scope = 'all',
    [string]$Only = '',
    [switch]$SkipMiri,
    [switch]$SkipKani,
    [switch]$Doctor,
    [switch]$Json,
    [switch]$Help
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

if ($Help) {
    Write-Output "用法: pwsh -NoProfile -File scripts/ps1/verify-formal.ps1 [选项]"
    Write-Output "选项:"
    Write-Output "  -Profile <fast|full>              fast=DST+Property+Loom; full=全五阶段(默认 full)"
    Write-Output "  -Scope <all|fractal-git|auto-refactor> 选择目标 Cargo 工作区(默认 all)"
    Write-Output "  -Only <stage1,stage2>             仅运行指定阶段 (dst,proptest,loom,miri,kani)"
    Write-Output "  -SkipMiri                         显式跳过 Miri 阶段"
    Write-Output "  -SkipKani                         显式跳过 Kani 阶段"
    Write-Output "  -Doctor                           执行只读形式化工具链健康检查"
    Write-Output "  -Json                             输出单一机器可读 JSON 报告"
    Write-Output "  -Help                             显示帮助信息"
    exit 0
}

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$ManifestFile = Join-Path $RepoRoot "scripts/common/formal-toolchain-manifest.json"
$GateRuntimeFile = Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1"
$ProbeLibFile = Join-Path $RepoRoot "scripts/ps1/lib/formal-toolchain-probe.ps1"
$RunnerLibFile = Join-Path $RepoRoot "scripts/ps1/lib/formal-stage-runners.ps1"

foreach ($reqPath in @($ManifestFile, $GateRuntimeFile, $ProbeLibFile, $RunnerLibFile)) {
    if (-not (Test-Path -LiteralPath $reqPath -PathType Leaf)) {
        throw "Missing required formal verification dependency: $reqPath"
    }
}

$script:GateRepoRoot = $RepoRoot
$script:GateSuppressOutput = [bool]$Json
$script:FormalJsonMode = [bool]$Json
. $GateRuntimeFile
. $ProbeLibFile
. $RunnerLibFile

$Manifest = Get-Content -LiteralPath $ManifestFile -Raw -Encoding utf8 | ConvertFrom-Json
$AllStages = @('dst', 'proptest', 'loom', 'miri', 'kani')

$totalSw = [System.Diagnostics.Stopwatch]::StartNew()
$diag = Get-ToolchainDiagnostics -Manifest $Manifest -RepoRoot $RepoRoot

if ($Doctor) {
    $totalSw.Stop()
    $doctorOk = $diag.cargoOk -and $diag.miriOk -and $diag.kaniOk
    if ($Json) {
        [pscustomobject]@{
            ok              = $doctorOk
            mode            = 'doctor'
            toolchains      = $diag
            results         = @()
            totalDurationMs = [int64]$totalSw.ElapsedMilliseconds
        } | ConvertTo-Json -Depth 6
    } else {
        Write-FormalLog "=== Formal Verification Toolchain Doctor ===" 'Cyan'
        Write-FormalLog ("  Cargo : {0} ({1})" -f $diag.cargoOk, $diag.cargoVersion)
        Write-FormalLog ("  Miri  : {0} ({1} / {2})" -f $diag.miriOk, $diag.miriToolchain, $diag.miriVersion)
        Write-FormalLog ("  Kani  : {0} ({1} / {2} / {3})" -f $diag.kaniOk, $diag.kaniMode, $diag.kaniVersion, $diag.cbmcVersion)
    }
    if (-not $doctorOk) { exit 1 }
    exit 0
}

if (-not $diag.cargoOk) {
    throw "cargo toolchain could not be resolved."
}
$cargoCmd = Resolve-GateCargoCommand -Required

$selectedStages = if (-not [string]::IsNullOrWhiteSpace($Only)) {
    @($Only -split ',' | ForEach-Object { $_.Trim().ToLowerInvariant() } | Where-Object { $_ })
} elseif ($Profile -eq 'fast') {
    @('dst', 'proptest', 'loom')
} else {
    @($AllStages)
}

foreach ($st in $selectedStages) {
    if ($AllStages -notcontains $st) {
        throw "Unknown stage '$st'. Expected one of: $($AllStages -join ', ')"
    }
}

$selectedScopes = if ($Scope -eq 'all') {
    @('fractal-git', 'auto-refactor')
} else {
    @($Scope)
}

$results = [System.Collections.Generic.List[object]]::new()
$overallOk = $true

foreach ($scopeName in $selectedScopes) {
    $scopeCfg = $Manifest.scopes.$scopeName
    $manifestPath = Join-Path $RepoRoot ([string]$scopeCfg.manifest)
    $scopeDir = Split-Path -Parent $manifestPath

    $fastOk = Invoke-FormalFastStages -ScopeName $scopeName -ScopeCfg $scopeCfg -ManifestPath $manifestPath -ScopeDir $scopeDir -CargoCmd $cargoCmd -SelectedStages $selectedStages -Results $results
    if (-not $fastOk) { $overallOk = $false; break }

    if ($selectedStages -contains 'miri') {
        $miriOk = Invoke-FormalMiriStage -ScopeName $scopeName -ScopeCfg $scopeCfg -Manifest $Manifest -ManifestPath $manifestPath -ScopeDir $scopeDir -CargoCmd $cargoCmd -Diag $diag -SkipMiri:$SkipMiri -Results $results
        if (-not $miriOk) { $overallOk = $false; break }
    }

    if ($selectedStages -contains 'kani') {
        $kaniOk = Invoke-FormalKaniStage -ScopeName $scopeName -ScopeCfg $scopeCfg -Manifest $Manifest -ManifestPath $manifestPath -ScopeDir $scopeDir -RepoRoot $RepoRoot -Diag $diag -SkipKani:$SkipKani -Results $results
        if (-not $kaniOk) { $overallOk = $false; break }
    }
}

$totalSw.Stop()
if ($Json) {
    [pscustomobject]@{
        ok              = $overallOk
        profile         = $Profile
        scope           = $Scope
        stages          = $selectedStages
        toolchains      = $diag
        results         = $results
        totalDurationMs = [int64]$totalSw.ElapsedMilliseconds
    } | ConvertTo-Json -Depth 6
} else {
    if ($overallOk) {
        Write-FormalLog ("Formal verification suite PASSED in {0:F2}s." -f ($totalSw.ElapsedMilliseconds / 1000.0)) 'Green'
    } else {
        Write-FormalLog ("Formal verification suite FAILED in {0:F2}s." -f ($totalSw.ElapsedMilliseconds / 1000.0)) 'Red'
    }
}

if (-not $overallOk) { exit 1 }
exit 0

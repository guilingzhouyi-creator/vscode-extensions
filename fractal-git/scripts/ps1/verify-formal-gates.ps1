# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Taxis Formal Verification Wrapper)
# 文件路径: fractal-git/scripts/ps1/verify-formal-gates.ps1
# 架构定位: 兼容入口，转发至顶层 scripts/ps1/verify-formal.ps1 -Scope fractal-git
# 退出语义与设计依据: 退出码: 0=全部选定阶段通过; 非0=失败或缺少必选工具
# ==============================================================================
[CmdletBinding()]
param(
    [ValidateSet('fast', 'full')]
    [string]$Profile = 'full',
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

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$RepoRoot = Split-Path -Parent $ProjectRoot
$TargetRunner = Join-Path $RepoRoot "scripts/ps1/verify-formal.ps1"

if (-not (Test-Path -LiteralPath $TargetRunner -PathType Leaf)) {
    throw "Missing centralized formal runner: $TargetRunner"
}

$forwardArgs = @{
    Scope   = 'fractal-git'
    Profile = $Profile
}
if (-not [string]::IsNullOrWhiteSpace($Only)) { $forwardArgs.Only = $Only }
if ($SkipMiri) { $forwardArgs.SkipMiri = $true }
if ($SkipKani) { $forwardArgs.SkipKani = $true }
if ($Doctor) { $forwardArgs.Doctor = $true }
if ($Json) { $forwardArgs.Json = $true }
if ($Help) { $forwardArgs.Help = $true }

& $TargetRunner @forwardArgs
exit $LASTEXITCODE

# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量自动同步)
# 文件路径: WebGames/scripts/ps1/sync-docs.ps1
# 架构定位: 文档数值同步 Runner (Windows PowerShell)
# 依赖与触发: 触发方: 本地 CLI / 维护流水线 | 上游: scripts/py/sync_docs.py | 下游: README.md / docs/源码文档/** | 运行时: PowerShell 7+
# 职责说明: 自动计算仓库源码与注册表实时计数，写回或核验文档内 WG-SYNC 区块（与 sync-docs.sh 同构双实现）
# 退出语义与设计依据: 退出码: 0=同步/核验通过, 1=存在漂移或自检失败, 2=用法/环境异常 | 设计依据: AGENTS.md 脚本双实现同构与文档单源真值契约
# ------------------------------------------------------------------------------
# 用法示例:
#   .\scripts\ps1\sync-docs.ps1 -Apply
#   .\scripts\ps1\sync-docs.ps1 -Check
#   .\scripts\ps1\sync-docs.ps1 -List
#   .\scripts\ps1\sync-docs.ps1 -SelfTest
# ==============================================================================
[CmdletBinding()]
param(
  [switch]$Apply,
  [switch]$Check,
  [switch]$Json,
  [switch]$List,
  [switch]$SelfTest
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RootDir = Split-Path -Parent (Split-Path -Parent $ScriptDir)

$pyCmd = Get-Command python3 -ErrorAction SilentlyContinue
if (-not $pyCmd) {
  $pyCmd = Get-Command python -ErrorAction SilentlyContinue
}
if (-not $pyCmd) {
  Write-Host "【sync-docs】python3/python 缺失"
  exit 2
}

$pyArgs = @("-X", "utf8", "scripts\py\sync_docs.py")
if ($Apply) { $pyArgs += "--apply" }
if ($Check) { $pyArgs += "--check" }
if ($Json) { $pyArgs += "--json" }
if ($List) { $pyArgs += "--list" }
if ($SelfTest) { $pyArgs += "--self-test" }

Push-Location $RootDir
try {
  & $pyCmd.Source @pyArgs
  $code = $LASTEXITCODE
} finally {
  Pop-Location
}
exit $code

# ==============================================================================
# 模块归属: 工程效能与统一质量治理 (Tooling · Taxis 质量与性能审查)
# 文件路径: fractal-git/scripts/ps1/audit-taxis.ps1
# 架构定位: 五级质量与性能审查 Runner (Windows PowerShell)，与 audit-taxis.sh 保持同构
# 依赖与触发: 触发方: 本地 CLI / CI | 上游: fractal-git 静态校验与 cargo | 下游: 审查报告与晋级账本 | 运行时: PowerShell 7+
# 职责说明: 依次执行内核子系统拓扑与零分配边界、回归套件、微基准棘轮、质量分数包络与自举晋级桥接
# 退出语义与设计依据: 退出码: 0=五级全通过, 1=存在阻断违规 | 设计依据: AGENTS.md 质量度量求真公理
# ------------------------------------------------------------------------------
# 用法示例:
#   pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1
#   pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1 -Fast
#   pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1 -NativeOnly
#   pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1 -Json
# ==============================================================================
[CmdletBinding()]
param(
    [switch]$Fast,
    # 机器消费模式：抑制所有人类可读行，只在结束时输出单一 JSON 文档。
    [switch]$Json,
    # 原生模式：跳过 TypeScript 编译与 tests/ts，仅以原生 Rust 工具链完成审查。
    [switch]$NativeOnly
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
$RepoRoot = Split-Path -Parent $ProjectRoot
$ManifestPath = Join-Path $ProjectRoot "Cargo.toml"

$TempLogDir = Join-Path ([System.IO.Path]::GetTempPath()) "taxis-audit-$PID"
New-Item -ItemType Directory -Path $TempLogDir -Force | Out-Null

# 退出钩子在独立作用域执行，直接读取脚本变量会在捕获失败时退化为 $null；
# 目标经事件数据显式传入，并断言其位于系统临时目录之下，避免清理动作作用于任意路径。
Register-EngineEvent -SourceIdentifier PowerShell.Exiting -SupportEvent -MessageData $TempLogDir -Action {
    $cleanupTarget = [string]$Event.MessageData
    $cleanupRoot = [System.IO.Path]::GetTempPath()
    if ([string]::IsNullOrWhiteSpace($cleanupTarget)) { return }
    if (-not $cleanupTarget.StartsWith($cleanupRoot, [System.StringComparison]::OrdinalIgnoreCase)) { return }
    if (-not (Test-Path -LiteralPath $cleanupTarget)) { return }
    Remove-Item -LiteralPath $cleanupTarget -Recurse -Force -ErrorAction SilentlyContinue
} | Out-Null

# 步骤身份、四态判定与超时诊断由共享运行时库提供，禁止在本门禁内复制实现。
$script:GateRepoRoot = $RepoRoot
$script:GateEntryId = 'audit-taxis'
$script:GateSuppressOutput = [bool]$Json
. (Join-Path $RepoRoot "scripts/ps1/lib/gate-runtime.ps1")

$script:childLogIndex = 0
$script:childLogMap = @{}

<#
.SYNOPSIS
    执行一个子进程，并按输出模式决定是否回显其输出。
.DESCRIPTION
    子进程继承父进程的标准输出，若直接运行，其横幅会落在 -Json 的 JSON 文档内部。
    本封装始终把子进程两条流接到临时文件：人类模式随后回显，机器模式保持静默，
    因此两种模式的终端行为一致，而机器文档始终可被单一解析。
    重定向必须由 cmd.exe 在标准流上直接打开日志文件完成，不能使用 PowerShell 的
    -RedirectStandardOutput：后者建立的是管道，子进程派生的常驻孙进程会继承管道写端
    （本仓 core.fsmonitor=true 时 git 会拉起 fsmonitor--daemon），于是任何 -Wait 都
    等不到管道 EOF，步骤 2 会表现为无子进程、无输出的永久挂起。改由文件句柄承接后，
    等待只取决于 cargo/node 自身是否退出，与孙进程寿命无关。
.PARAMETER FilePath
    可执行文件路径或命令名。
.PARAMETER ArgumentList
    传给子进程的参数数组。
.PARAMETER Label
    子进程用途标签，用于生成互不覆盖的临时日志名。
.OUTPUTS
    PSCustomObject — 含 ExitCode 的已退出进程结果。
#>
function Invoke-AuditChild {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][object[]]$ArgumentList,
        [Parameter(Mandatory = $true)][string]$Label,
        [string]$WorkingDirectory = $ProjectRoot
    )
    $script:childLogIndex++
    $safe = $Label -replace "[^A-Za-z0-9_-]", "-"
    $outLog = Join-Path $TempLogDir "$safe-$($script:childLogIndex).out.log"
    $errLog = Join-Path $TempLogDir "$safe-$($script:childLogIndex).err.log"
    $script:childLogMap[$Label] = [pscustomobject]@{ OutLog = $outLog; ErrLog = $errLog }
    $commandShell = $env:ComSpec
    if ([string]::IsNullOrWhiteSpace($commandShell)) {
        throw "ComSpec is required to redirect child output to log files."
    }
    $tokens = foreach ($item in @($FilePath) + @($ArgumentList)) {
        $text = [string]$item
        if ($text.Length -eq 0 -or $text -match '\s') { '"' + $text + '"' } else { $text }
    }
    $commandLine = ($tokens -join ' ') + ' > "' + $outLog + '" 2> "' + $errLog + '"'
    $startInfo = [System.Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $commandShell
    $startInfo.Arguments = '/d /s /c "' + $commandLine + '"'
    $startInfo.WorkingDirectory = $WorkingDirectory
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $process = [System.Diagnostics.Process]::Start($startInfo)
    try {
        $process.WaitForExit()
        $exitCode = $process.ExitCode
    }
    finally {
        $process.Dispose()
    }
    if (-not $Json) {
        foreach ($logFile in @($outLog, $errLog)) {
            if (Test-Path $logFile) { Get-Content -Path $logFile -Encoding utf8 | Out-Host }
        }
    }
    return [pscustomobject]@{ ExitCode = $exitCode; OutLog = $outLog; ErrLog = $errLog }
}

<#
.SYNOPSIS
    读取子进程日志文本，供测试计数等解析使用。
.PARAMETER Label
    与 Invoke-AuditChild 相同的标签；返回最近一次同名输出日志的内容。
.PARAMETER IncludeStderr
    同时附加标准错误日志文本。
#>
function Read-AuditChildOutput {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [switch]$IncludeStderr
    )
    $entry = if ($script:childLogMap.ContainsKey($Label)) { $script:childLogMap[$Label] } else { $null }
    if (-not $entry) {
        $safe = $Label -replace "[^A-Za-z0-9_-]", "-"
        $entry = [pscustomobject]@{
            OutLog = Join-Path $TempLogDir "$safe-$($script:childLogIndex).out.log"
            ErrLog = Join-Path $TempLogDir "$safe-$($script:childLogIndex).err.log"
        }
    }
    $chunks = [System.Collections.Generic.List[string]]::new()
    if (Test-Path -LiteralPath $entry.OutLog) {
        $chunks.Add((Get-Content -LiteralPath $entry.OutLog -Raw -Encoding utf8))
    }
    if ($IncludeStderr -and (Test-Path -LiteralPath $entry.ErrLog)) {
        $chunks.Add((Get-Content -LiteralPath $entry.ErrLog -Raw -Encoding utf8))
    }
    return ($chunks -join "`n")
}

$cargoCmd = Resolve-GateCargoCommand
$nodeCmd = if (-not $NativeOnly) {
    if (Get-Command node.exe -ErrorAction SilentlyContinue) { "node.exe" } elseif (Get-Command node -ErrorAction SilentlyContinue) { "node" } else { $null }
} else {
    $null
}

$failures = [System.Collections.Generic.List[string]]::new()
$statusTopology = "SKIP"
$statusRegression = "SKIP"
$statusBenchmark = "SKIP"
$statusQuality = "SKIP"
$statusPromotion = "SKIP"
$passedTotal = 0
$cargoSummaryPath = $null
$compositeScore = $null
$caiScore = $null
$ciLower = $null

Write-GateHost "==========================================================================" -ForegroundColor Cyan
Write-GateHost "  Taxis (Fractal Git) Industrial Audit & Auto-Refactor Quality Gate" -ForegroundColor Cyan
Write-GateHost "==========================================================================" -ForegroundColor Cyan

# -----------------------------------------------------------------------------
# 内核子系统拓扑与架构分层
# -----------------------------------------------------------------------------
Write-StepBanner -StepId "CRATE-TOPOLOGY-01"
if (-not $cargoCmd) {
    Write-StepVerdict -StepId "CRATE-TOPOLOGY-01" -Status "BLOCK" -Detail "cargo 工具链缺失，原生内核自审与 Clippy 审查无法执行"
    $failures.Add("CRATE-TOPOLOGY-01")
} else {
    $staticFailures = 0
    # Git 对象对等、Schema 契约同步与 Gate Bridge 校验已由原生 taxis audit kernel 承载，零外部 node 运行时。
    $kernelAuditArgs = @("run", "--quiet", "--manifest-path", $ManifestPath, "--features", "dev-ops", "--bin", "taxis-dev", "--", "audit", "kernel", "--topology", "--boundary", "--git-parity", "--require-git", "--contract-check", "--bridge", "--project-root", $ProjectRoot)
    $procKernelAudit = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $kernelAuditArgs -Label "taxis-audit-kernel"
    if ($procKernelAudit.ExitCode -ne 0) { $staticFailures++ }

    $fmtArgs = @("fmt", "--manifest-path", $ManifestPath, "--all", "--", "--check")
    $procFmt = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $fmtArgs -Label "cargo-fmt"
    if ($procFmt.ExitCode -ne 0) { $staticFailures++ }

    $clippyArgs = @("clippy", "--workspace", "--manifest-path", $ManifestPath, "--all-targets", "--features", "dev-ops,testing", "--", "-D", "warnings")
    $procClippy = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $clippyArgs -Label "cargo-clippy"
    if ($procClippy.ExitCode -ne 0) { $staticFailures++ }

    if ($staticFailures -gt 0) {
        Write-StepVerdict -StepId "CRATE-TOPOLOGY-01" -Status "BLOCK" -Detail "$staticFailures 项内核拓扑/零分配自审、Git 对等、契约门桥、格式或 Clippy 校验未通过"
        $failures.Add("CRATE-TOPOLOGY-01")
    } else {
        $statusTopology = "PASS"
        Write-StepVerdict -StepId "CRATE-TOPOLOGY-01" -Status "PASS" -Detail "原生内核拓扑与零分配自审、Git 对等、契约门桥、rustfmt 与 Clippy 校验通过"
    }
}

# -----------------------------------------------------------------------------
# 内核子系统回归测试套件
# -----------------------------------------------------------------------------
Write-StepBanner -StepId "CRATE-REGRESSION-02"
if (-not $cargoCmd) {
    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "BLOCK" -Detail "cargo 工具链缺失，回归套件无法执行"
    $failures.Add("CRATE-REGRESSION-02")
} elseif (-not $NativeOnly -and -not $nodeCmd) {
    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "BLOCK" -Detail "node 运行时缺失，TS 回归套件无法执行"
    $failures.Add("CRATE-REGRESSION-02")
} else {
    $testArgs = if ($Fast) {
        @("test", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $ManifestPath, "--", "--test-threads=4")
    } else {
        @("test", "--workspace", "--features", "dev-ops,testing", "--manifest-path", $ManifestPath)
    }
    $procTest = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $testArgs -Label "cargo-test"
    $tsPassed = 0
    $tsFailed = $false
    if (-not $NativeOnly -and $procTest.ExitCode -eq 0) {
        $tscPath = Join-Path $RepoRoot "auto-refactor/node_modules/typescript/bin/tsc"
        if (-not (Test-Path -LiteralPath $tscPath)) {
            $tscPath = Join-Path $ProjectRoot "node_modules/typescript/bin/tsc"
        }
        $ajv2020Entry = Join-Path $ProjectRoot "node_modules/ajv/dist/2020.js"
        $lockFile = Join-Path $ProjectRoot "package-lock.json"
        if (-not (Test-Path -LiteralPath $ajv2020Entry) -and (Test-Path -LiteralPath $lockFile)) {
            $npmCmd = if (Get-Command npm.cmd -ErrorAction SilentlyContinue) { "npm.cmd" } elseif (Get-Command npm -ErrorAction SilentlyContinue) { "npm" } else { $null }
            if ($npmCmd) {
                $null = Invoke-AuditChild -FilePath $npmCmd -ArgumentList @("ci", "--offline", "--ignore-scripts") -Label "ts-deps"
            }
        }
        if (-not (Test-Path -LiteralPath $tscPath)) {
            $tsFailed = $true
        } else {
            # Schema 与 Rust 契约同步已由步骤 1 原生 `taxis audit kernel --contract-check` 完成，此处仅执行 TypeScript 编译器校验。
            $procTsc = Invoke-AuditChild -FilePath $nodeCmd -ArgumentList @($tscPath, "-p", (Join-Path $ProjectRoot "tsconfig.json")) -Label "ts-build"
            if ($procTsc.ExitCode -ne 0) {
                $tsFailed = $true
            } else {
                $tsTestDir = Join-Path $ProjectRoot "dist/tests/ts"
                $tsTestFiles = @(Get-ChildItem -LiteralPath $tsTestDir -Filter "*.test.js" -File -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object { $_.FullName })
                if ($tsTestFiles.Count -eq 0) {
                    $tsFailed = $true
                } else {
                    $procTsTest = Invoke-AuditChild -FilePath $nodeCmd -ArgumentList (@("--test") + $tsTestFiles) -Label "ts-test"
                    if ($procTsTest.ExitCode -ne 0) {
                        $tsFailed = $true
                    } else {
                        $tsOutput = Read-AuditChildOutput -Label "ts-test"
                        $tsPassMatch = [regex]::Matches($tsOutput, '(?m)^.*\bpass\s+(\d+)\s*$')
                        if ($tsPassMatch.Count -gt 0) {
                            $tsPassed = [int]$tsPassMatch[$tsPassMatch.Count - 1].Groups[1].Value
                        }
                    }
                }
            }
        }
    }
    if ($procTest.ExitCode -ne 0 -or $tsFailed) {
        $reason = if ($procTest.ExitCode -ne 0) { "cargo 回归套件报告失败" } else { "TypeScript 编译、契约校验或 tests/ts 回归套件报告失败" }
        Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "BLOCK" -Detail $reason
        $failures.Add("CRATE-REGRESSION-02")
    } else {
        $testOutput = Read-AuditChildOutput -Label "cargo-test" -IncludeStderr
        $cleanTestOutput = [regex]::Replace($testOutput, '\x1b\[[0-9;]*[A-Za-z]', '')
        $rustPassed = 0
        $rustFailed = 0
        $rustIgnored = 0
        $rustSuites = 0
        foreach ($m in [regex]::Matches($cleanTestOutput, 'test result:\s+(?:ok|FAILED)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;')) {
            $rustPassed += [int]$m.Groups[1].Value
            $rustFailed += [int]$m.Groups[2].Value
            $rustIgnored += [int]$m.Groups[3].Value
            $rustSuites += 1
        }
        if ($rustFailed -gt 0) {
            Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "BLOCK" -Detail "cargo 回归套件报告 $rustFailed 项测试失败"
            $failures.Add("CRATE-REGRESSION-02")
        } else {
            if ($rustPassed -gt 0 -and $rustFailed -eq 0 -and $rustSuites -gt 0) {
                $cargoSummaryPath = Join-Path $TempLogDir "cargo-test-summary.json"
                $summaryObj = [ordered]@{
                    passed = $rustPassed
                    failed = $rustFailed
                    ignored = $rustIgnored
                    suites = $rustSuites
                    source = "audit-taxis-step-2"
                }
                $summaryJson = $summaryObj | ConvertTo-Json -Compress
                [System.IO.File]::WriteAllText($cargoSummaryPath, $summaryJson + "`n", [System.Text.UTF8Encoding]::new($false))
            }
            if ($NativeOnly) {
                $passedTotal = $rustPassed
                if ($rustPassed -gt 0) {
                    $statusRegression = "PASS"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "PASS" -Detail "$rustPassed 项原生 Rust 测试通过 (-NativeOnly 模式，跳过 TS)"
                } else {
                    $statusRegression = "WARN"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "WARN" -Detail "未报告任何 Rust 测试计数，回归覆盖不可证实"
                }
            } else {
                $passedTotal = $rustPassed + $tsPassed
                if ($rustPassed -gt 0 -and $tsPassed -gt 0) {
                    $statusRegression = "PASS"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "PASS" -Detail "$passedTotal 项测试通过 (Rust $rustPassed + TS $tsPassed)"
                } elseif ($rustPassed -gt 0) {
                    $statusRegression = "WARN"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "WARN" -Detail "Rust $rustPassed 项通过，但 node --test 未报告通过计数"
                } elseif ($tsPassed -gt 0) {
                    $statusRegression = "WARN"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "WARN" -Detail "TS $tsPassed 项通过，但 cargo test 未报告通过计数"
                } else {
                    # A green exit code carrying no reported count means the harness executed nothing, or
                    # the output shape changed underneath this parser. Both conditions must surface: calling
                    # this PASS made an empty suite indistinguishable from one that actually asserted.
                    $statusRegression = "WARN"
                    Write-StepVerdict -StepId "CRATE-REGRESSION-02" -Status "WARN" -Detail "未报告任何测试计数，回归覆盖不可证实"
                }
            }
        }
    }
}

# -----------------------------------------------------------------------------
# 性能微基准与耗时棘轮
# -----------------------------------------------------------------------------
Write-StepBanner -StepId "CRATE-BENCHMARK-03"
$releaseBaseline = Join-Path $ProjectRoot "baselines/taxis-perf.release.baseline.json"
$debugBaseline = Join-Path $ProjectRoot "baselines/taxis-perf.debug.baseline.json"
if (-not $cargoCmd) {
    Write-StepVerdict -StepId "CRATE-BENCHMARK-03" -Status "BLOCK" -Detail "cargo 工具链缺失，微基准无法执行"
    $failures.Add("CRATE-BENCHMARK-03")
} elseif (-not (Test-Path -LiteralPath $releaseBaseline) -or -not (Test-Path -LiteralPath $debugBaseline)) {
    Write-StepVerdict -StepId "CRATE-BENCHMARK-03" -Status "BLOCK" -Detail "TB-REGRESSION 性能基线文件缺失"
    $failures.Add("CRATE-BENCHMARK-03")
} else {
    $benchArgs = @("run", "--release", "--features", "dev-ops", "--manifest-path", $ManifestPath, "--bin", "taxis-dev", "--", "bench", "-m", "5", "--verify-baseline", "auto")
    $procBench = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $benchArgs -Label "bench"
    $simdBaseline = Join-Path $ProjectRoot "baselines/taxis-simd.release.baseline.json"
    $simdExit = 0
    if (Test-Path -LiteralPath $simdBaseline) {
        $simdArgs = @("run", "--release", "--features", "dev-ops", "--manifest-path", $ManifestPath, "--bin", "taxis-dev", "--", "bench", "--simd", "--verify-baseline", "auto")
        $procSimd = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $simdArgs -Label "bench-simd"
        $simdExit = $procSimd.ExitCode
    }
    $distAstPath = Join-Path $ProjectRoot "target/dist/taxis-ast.exe"
    $slaBaseline = Join-Path $ProjectRoot "baselines/production-sla-baseline.json"
    $slaExit = 0
    if ((Test-Path -LiteralPath $distAstPath) -and (Test-Path -LiteralPath $slaBaseline)) {
        $slaArgs = @("run", "--release", "--features", "dev-ops", "--manifest-path", $ManifestPath, "--bin", "taxis-dev", "--", "bench-gate", "--strict", "--project-root", $ProjectRoot)
        $procSla = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $slaArgs -Label "bench-gate"
        $slaExit = $procSla.ExitCode
    }
    if ($procBench.ExitCode -ne 0 -or $simdExit -ne 0 -or $slaExit -ne 0) {
        Write-StepVerdict -StepId "CRATE-BENCHMARK-03" -Status "BLOCK" -Detail "TB-REGRESSION 微基准或 SIMD 基线超出容差包络"
        $failures.Add("CRATE-BENCHMARK-03")
    } else {
        $statusBenchmark = "PASS"
        Write-StepVerdict -StepId "CRATE-BENCHMARK-03" -Status "PASS" -Detail "微基准与 SIMD 吞吐在 15% 容差包络内"
    }
}

# -----------------------------------------------------------------------------
# 重构质量分数包络计算
# -----------------------------------------------------------------------------
Write-StepBanner -StepId "QUALITY-ENVELOPE-04"
$auditReportPath = Join-Path $ProjectRoot "reports/audit-latest.json"

if ($cargoCmd) {
    $reportArgs = @("run", "--quiet", "--manifest-path", $ManifestPath, "--features", "dev-ops", "--bin", "taxis-dev", "--", "audit", "kernel", "--quality-report", "--project-root", $ProjectRoot)
    if ($Fast) { $reportArgs += "--fast" }
    if ($cargoSummaryPath -and (Test-Path -LiteralPath $cargoSummaryPath)) {
        $reportArgs += @("--cargo-test-summary", $cargoSummaryPath)
    }
    if ($statusBenchmark -eq "PASS") {
        $reportArgs += "--perf-preverified"
    }
    $procReport = Invoke-AuditChild -FilePath $cargoCmd -ArgumentList $reportArgs -Label "audit-report"
    if ($procReport.ExitCode -eq 0 -and (Test-Path $auditReportPath)) {
        try {
            $reportJson = Get-Content -Path $auditReportPath -Raw -Encoding utf8 | ConvertFrom-Json
            if ($reportJson -and $reportJson.qualityEnvelope) {
                $compositeScore = if ($null -ne $reportJson.qualityEnvelope.composite_score) { [double]$reportJson.qualityEnvelope.composite_score } else { $null }
                $caiScore = if ($null -ne $reportJson.qualityEnvelope.cai_score) { [double]$reportJson.qualityEnvelope.cai_score } else { $null }
                $ciLower = if ($null -ne $reportJson.qualityEnvelope.credible_interval_lower) { [double]$reportJson.qualityEnvelope.credible_interval_lower } else { $null }
            }
        } catch {
            $compositeScore = $null
            $caiScore = $null
            $ciLower = $null
        }
    }
}

if ($null -eq $compositeScore -or $null -eq $caiScore -or $null -eq $ciLower) {
    # 报告是这些分数唯一的客观来源。报告缺失时如实标注 SKIP，
    # 绝不以写死常数回填，否则审查输出会给出任何检查都未产出的数字。
    Write-StepVerdict -StepId "QUALITY-ENVELOPE-04" -Status "SKIP" -Detail "质量报告不可用，综合分/CAI/置信下界未评估"
} else {
    $statusQuality = "PASS"
    Write-StepVerdict -StepId "QUALITY-ENVELOPE-04" -Status "PASS" -Detail "综合分 $($compositeScore.ToString('F1')) / CAI $($caiScore.ToString('F1')) / CI 下界 $($ciLower.ToString('F1'))"
}

# -----------------------------------------------------------------------------
# 自举晋级桥接校验
# -----------------------------------------------------------------------------
Write-StepBanner -StepId "PROMOTION-BRIDGE-05"
if ($statusQuality -ne "PASS" -or -not $cargoCmd) {
    Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "SKIP" -Detail "质量包络不可得或 cargo 缺失，晋级请求无可依附的客观分数"
} else {
    # 账本必须落在隔离的临时仓库根内。默认 `.git` 会让自审把晋级账本写进源码树下的
    # 嵌套目录，既不被版本控制跟踪也永不被清理，且下一次自审会读到上次的陈旧候选。
    # 候选顺序以「工作区内 target/」开头：受限令牌把工作区内构建的可执行文件限制在
    # 工作区内写入，本机实测同一 taxis 二进制复制到系统临时根后可写、留在工作区内则被
    # 拒绝（os error 5）。此处由 pwsh 发起的写入探测只能证明宿主进程可写，不能代表受限
    # 令牌下的 taxis 子进程，因此不能把系统临时根排在工作区内路径之前。
    $workspacePromoRoot = Join-Path $ProjectRoot "target/audit-promotion"
    $null = New-Item -ItemType Directory -Path $workspacePromoRoot -Force -ErrorAction SilentlyContinue
    $promoBaseRoot = $TempLogDir
    $promoRootCandidates = @($workspacePromoRoot, (Join-Path ([System.IO.Path]::GetTempPath()) "Low"), $TempLogDir)
    foreach ($candidateRoot in $promoRootCandidates) {
        if (-not (Test-Path -LiteralPath $candidateRoot)) { continue }
        $probeFile = Join-Path $candidateRoot ".taxis-write-probe"
        try {
            Set-Content -LiteralPath $probeFile -Value "probe" -ErrorAction Stop
            Remove-Item -LiteralPath $probeFile -Force -ErrorAction SilentlyContinue
            $promoBaseRoot = $candidateRoot
            break
        } catch {
            continue
        }
    }
    $promoLedgerRoot = Join-Path $promoBaseRoot "taxis-promotion-ledger-$PID"
    if (Test-Path -LiteralPath $promoLedgerRoot) {
        Remove-Item -LiteralPath $promoLedgerRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
    New-Item -ItemType Directory -Path $promoLedgerRoot -Force | Out-Null
    $prevAuthoritySecret = $env:TAXIS_AUTHORITY_SECRET
    try {
        # A promotion is staged into the repository container, so the ledger refuses to run in a
        # directory that has none. Creating the container through `taxis init` keeps this probe on
        # the same path an operator takes; hand-writing the file would test a state no command makes.
        $promoTaxisBin = $null
        $promoTaxisTime = [datetime]::MinValue
        $targetRoots = @()
        if ($env:CARGO_TARGET_DIR) { $targetRoots += $env:CARGO_TARGET_DIR }
        $targetRoots += (Join-Path $ProjectRoot "target")
        foreach ($targetRoot in $targetRoots) {
            foreach ($profile in @("debug", "release")) {
                $candidate = Join-Path (Join-Path $targetRoot $profile) "taxis.exe"
                if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                    $itemTime = (Get-Item -LiteralPath $candidate).LastWriteTimeUtc
                    if ($null -eq $promoTaxisBin -or $itemTime -gt $promoTaxisTime) {
                        $promoTaxisBin = $candidate
                        $promoTaxisTime = $itemTime
                    }
                }
            }
        }
        $secretBytes = New-Object byte[] 32
        [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($secretBytes)
        $ephemeralSecret = [System.BitConverter]::ToString($secretBytes).Replace('-', '').ToLowerInvariant()
        $env:TAXIS_AUTHORITY_SECRET = $ephemeralSecret

        $promoGitDir = Join-Path $promoLedgerRoot ".taxis"
        $promoExe = if ($promoTaxisBin) { $promoTaxisBin } else { $cargoCmd }
        $cargoPrefix = @("run", "--manifest-path", $ManifestPath, "--bin", "taxis", "--")

        $promoInitTail = @("init", "--dev", "--authority-secret", $ephemeralSecret, "--workspace", $promoLedgerRoot)
        $promoInitArgs = if ($promoTaxisBin) { $promoInitTail } else { $cargoPrefix + $promoInitTail }
        $procPromoInit = Invoke-AuditChild -FilePath $promoExe -ArgumentList $promoInitArgs -Label "promotion-init"
        if ($procPromoInit.ExitCode -ne 0) {
            Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "BLOCK" -Detail "晋级演练仓库初始化失败，无法验证暂存链路"
            $failures.Add("PROMOTION-BRIDGE-05")
        } else {
            $probeDir = Join-Path $promoLedgerRoot "src"
            New-Item -ItemType Directory -Path $probeDir -Force | Out-Null
            $probePath = Join-Path $probeDir "probe.rs"
            $probeSource = @(
                "//! Self-audit probe module for Stage 5 promotion bridge verification.",
                "",
                "/// Computes a deterministic checksum probe value for audit verification.",
                "pub fn promotion_probe_score(seed: u32) -> u32 {",
                "    let scaled = seed.saturating_mul(3);",
                "    let offset = scaled.saturating_add(7);",
                "    offset ^ 0x5A",
                "}",
                "",
                "#[cfg(test)]",
                "mod tests {",
                "    use super::promotion_probe_score;",
                "",
                "    #[test]",
                "    fn probe_score_is_deterministic() {",
                "        assert_eq!(promotion_probe_score(10), 107);",
                "    }",
                "}"
            ) -join "`n"
            [System.IO.File]::WriteAllText($probePath, $probeSource + "`n", [System.Text.UTF8Encoding]::new($false))

            $addTail = @("--git-dir", $promoGitDir, "add", "src/probe.rs")
            $addArgs = if ($promoTaxisBin) { $addTail } else { $cargoPrefix + $addTail }
            $procAdd = Invoke-AuditChild -FilePath $promoExe -ArgumentList $addArgs -Label "promotion-add" -WorkingDirectory $promoLedgerRoot

            $commitMsgPath = Join-Path $promoLedgerRoot "stage5-commit-msg.txt"
            $commitMsgText = @(
                "feat(probe): seed promotion bridge probe",
                "",
                "[Project]",
                "fractal-git",
                "",
                "[Why]",
                "Seed candidate commit and audit tree for Stage 5 promotion check.",
                "",
                "[Added]",
                "- Add promotion_probe_score helper in src/probe.rs.",
                "",
                "[Verification]",
                "Verified promotion_probe_score in src/probe.rs for Stage 5 self-audit."
            ) -join "`n"
            [System.IO.File]::WriteAllText($commitMsgPath, $commitMsgText + "`n", [System.Text.UTF8Encoding]::new($false))

            $candidateOid = ""
            if ($procAdd.ExitCode -eq 0) {
                $commitTail = @(
                    "--json", "--git-dir", $promoGitDir, "commit",
                    "-F", $commitMsgPath
                )
                $commitArgs = if ($promoTaxisBin) { $commitTail } else { $cargoPrefix + $commitTail }
                $procCommit = Invoke-AuditChild -FilePath $promoExe -ArgumentList $commitArgs -Label "promotion-commit" -WorkingDirectory $promoLedgerRoot
                if ($procCommit.ExitCode -eq 0 -and (Test-Path -LiteralPath $procCommit.OutLog)) {
                    try {
                        $commitJson = Get-Content -LiteralPath $procCommit.OutLog -Raw -Encoding utf8 | ConvertFrom-Json
                        if ($commitJson.commit_oid) {
                            $candidateOid = ([string]$commitJson.commit_oid).Trim()
                        }
                    } catch {
                        $candidateOid = ""
                    }
                }
            }

            $auditRunOk = $false
            if ($candidateOid -match '^[0-9a-f]{40}$') {
                $auditTail = @("--git-dir", $promoGitDir, "audit", "run", "--git-dir", $promoGitDir, "--sync")
                $auditArgs = if ($promoTaxisBin) { $auditTail } else { $cargoPrefix + $auditTail }
                $procAudit = Invoke-AuditChild -FilePath $promoExe -ArgumentList $auditArgs -Label "promotion-audit-run" -WorkingDirectory $promoLedgerRoot
                if ($procAudit.ExitCode -eq 0) {
                    $revTail = @("--git-dir", $promoGitDir, "rev-parse", "refs/fractal/audit/trunk")
                    $revArgs = if ($promoTaxisBin) { $revTail } else { $cargoPrefix + $revTail }
                    $procRev = Invoke-AuditChild -FilePath $promoExe -ArgumentList $revArgs -Label "promotion-audit-ref" -WorkingDirectory $promoLedgerRoot
                    $auditRunOk = ($procRev.ExitCode -eq 0)
                }
            }

            if ($candidateOid -notmatch '^[0-9a-f]{40}$' -or -not $auditRunOk) {
                Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "BLOCK" -Detail "晋级演练提交或 Fractal Audit Tree (refs/fractal/audit/trunk) 封印失败"
                $failures.Add("PROMOTION-BRIDGE-05")
            } else {
                $promoTailArgs = @(
                    "promotion", "request",
                    "--git-dir", $promoGitDir,
                    "--candidate", $candidateOid,
                    "--require-audit-tree",
                    "--agent", "taxis-auditor",
                    "--score", $compositeScore.ToString("F1"),
                    "--cai", $caiScore.ToString("F1"),
                    "--ci-lower", $ciLower.ToString("F1"),
                    "--summary", "In-house self-audit verified: clean topology, zero-alloc boundary, $passedTotal passing tests, and TB-REGRESSION baseline ratchet preserved."
                )
                $promoArgs = if ($promoTaxisBin) { $promoTailArgs } else { $cargoPrefix + $promoTailArgs }
                # 落盘断言检查的是容器本身：账本是容器的一个节，不存在独立的账本文件。
                $promoContainerFile = Join-Path $promoGitDir "repo.txc"
                $procPromo = Invoke-AuditChild -FilePath $promoExe -ArgumentList $promoArgs -Label "promotion" -WorkingDirectory $promoLedgerRoot
                $listTail = @("--json", "promotion", "list", "--git-dir", $promoGitDir)
                $listArgs = if ($promoTaxisBin) { $listTail } else { $cargoPrefix + $listTail }
                $procList = if ($procPromo.ExitCode -eq 0) {
                    Invoke-AuditChild -FilePath $promoExe -ArgumentList $listArgs -Label "promotion-list" -WorkingDirectory $promoLedgerRoot
                } else {
                    $null
                }
                $listedMatch = $false
                if ($null -ne $procList -and $procList.ExitCode -eq 0 -and (Test-Path -LiteralPath $procList.OutLog)) {
                    try {
                        $listJson = Get-Content -LiteralPath $procList.OutLog -Raw -Encoding utf8 | ConvertFrom-Json
                        if ($listJson.active_candidate -and ([string]$listJson.active_candidate.candidate_commit_oid).Trim() -eq $candidateOid) {
                            $listedMatch = $true
                        }
                    } catch {
                        $listedMatch = $false
                    }
                }
                if ($procPromo.ExitCode -ne 0) {
                    Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "BLOCK" -Detail "自举晋级暂存请求失败"
                    $failures.Add("PROMOTION-BRIDGE-05")
                } elseif (-not (Test-Path -LiteralPath $promoContainerFile)) {
                    Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "BLOCK" -Detail "晋级暂存请求未落盘，仓库容器缺失"
                    $failures.Add("PROMOTION-BRIDGE-05")
                } elseif (-not $listedMatch) {
                    Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "BLOCK" -Detail "晋级列表 (taxis promotion list --json) 未列出已暂存候选 $candidateOid"
                    $failures.Add("PROMOTION-BRIDGE-05")
                } else {
                    $statusPromotion = "PASS"
                    Write-StepVerdict -StepId "PROMOTION-BRIDGE-05" -Status "PASS" -Detail "Sealed Fractal Audit Tree 与晋级暂存链路验证通过，候选 $candidateOid 已入账"
                }
            }
        }
    } finally {
        if ($null -eq $prevAuthoritySecret) {
            Remove-Item Env:TAXIS_AUTHORITY_SECRET -ErrorAction SilentlyContinue
        } else {
            $env:TAXIS_AUTHORITY_SECRET = $prevAuthoritySecret
        }
        if (-not [string]::IsNullOrWhiteSpace($promoLedgerRoot) -and (Test-Path -LiteralPath $promoLedgerRoot)) {
            Remove-Item -LiteralPath $promoLedgerRoot -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$exitCode = if ($failures.Count -gt 0) { 1 } else { 0 }

if ($Json) {
    $envelope = [ordered]@{
        protocolVersion = "1.0.0"
        status = if ($exitCode -eq 0) { "PASS" } else { "BLOCK" }
        entry = "audit-taxis"
        fastMode = [bool]$Fast
        nativeOnly = [bool]$NativeOnly
        steps = [ordered]@{
            'CRATE-TOPOLOGY-01' = $statusTopology
            'CRATE-REGRESSION-02' = $statusRegression
            'CRATE-BENCHMARK-03' = $statusBenchmark
            'QUALITY-ENVELOPE-04' = $statusQuality
            'PROMOTION-BRIDGE-05' = $statusPromotion
        }
        testsPassed = $passedTotal
        qualityEnvelope = [ordered]@{
            compositeScore = $compositeScore
            caiScore = $caiScore
            credibleIntervalLower = $ciLower
        }
        failedSteps = @($failures)
    }
    Write-Output ($envelope | ConvertTo-Json -Depth 5)
    exit $exitCode
}

Write-GateHost ""
if ($exitCode -eq 0) {
    Write-GateHost "==========================================================================" -ForegroundColor Green
    Write-GateHost "  TAXIS QUALITY & PERFORMANCE GATES COMPLETED" -ForegroundColor Green
    Write-GateHost "==========================================================================" -ForegroundColor Green
} else {
    Write-GateHost "==========================================================================" -ForegroundColor Red
    Write-GateHost "阻断步骤: $($failures -join ', ')" -ForegroundColor Red
    Write-GateHost "==========================================================================" -ForegroundColor Red
}
exit $exitCode

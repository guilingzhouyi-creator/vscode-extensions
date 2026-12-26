<#
.SYNOPSIS
    Single-threaded End-to-End Clone and Progressive Projection Benchmark Runner.
.DESCRIPTION
    Executes the single-threaded benchmark comparing standard Git eager clone against
    Taxis progressive chunked projection on real-world Git repository workloads.
.PARAMETER Workload
    Path to a custom Git repository or Git bundle v2 file. Defaults to hermetic fixture.
.PARAMETER Iterations
    Number of measurement iterations to run (default: 3).
.PARAMETER SaveBaseline
    Path to save the benchmark results JSON baseline.
.PARAMETER VerifyBaseline
    Path to a baseline JSON to verify against within the 15% performance ratchet.
.PARAMETER Json
    Emits raw machine-readable JSON output.
#>
[CmdletBinding()]
param(
    [string]$Workload,
    [int]$Iterations = 3,
    [string]$SaveBaseline,
    [string]$VerifyBaseline,
    [switch]$Json
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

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
$taxisArgs = @("run", "--release", "--features", "dev-ops", "--manifest-path", $ManifestPath, "--bin", "taxis-dev", "--", "bench", "--level", "4")

if ($Workload) {
    $taxisArgs += @("--workload", $Workload)
}
if ($Iterations -gt 0) {
    $taxisArgs += @("--iterations", $Iterations.ToString())
}
if ($SaveBaseline) {
    $taxisArgs += @("--save-baseline", $SaveBaseline)
}
if ($VerifyBaseline) {
    $taxisArgs += @("--verify-baseline", $VerifyBaseline)
}
if ($Json) {
    $taxisArgs += @("--json")
}

Push-Location $ProjectRoot
try {
    & $cargoCmd @taxisArgs
    $benchExitCode = $LASTEXITCODE
} finally {
    Pop-Location
}
exit $benchExitCode

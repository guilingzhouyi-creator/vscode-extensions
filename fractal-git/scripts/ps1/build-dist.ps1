<#
.SYNOPSIS
    Taxis Dual-Distribution Compact Release Packager (Windows PowerShell)
.DESCRIPTION
    Builds both stripped release-compact TAXC v2 distributions into target/dist/:
      - taxis-ast.exe  (--no-default-features --features dist-ast)
      - taxis-slim.exe (--no-default-features --features dist-slim)
    Both distributions include mimalloc, network, and archive while excluding bench and debug symbols.
#>
[CmdletBinding()]
param(
    [ValidateSet("all", "ast", "slim")]
    [string]$Variant = "all",
    [switch]$SkipVerify
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$PSNativeCommandUseErrorActionPreference = $true
$PSNativeCommandArgumentPassing = 'Standard'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$ManifestPath = Join-Path $ProjectRoot "Cargo.toml"
$TargetRoot = if ($env:CARGO_TARGET_DIR -and $env:CARGO_TARGET_DIR.Trim()) {
    $env:CARGO_TARGET_DIR.Trim()
} else {
    Join-Path $ProjectRoot "target"
}
$DistDir = Join-Path $TargetRoot "dist"
$CompactBin = Join-Path $TargetRoot "release-compact\taxis.exe"

# Disable incremental compilation during release packaging so sccache hits cleanly.
$env:CARGO_INCREMENTAL = '0'

New-Item -ItemType Directory -Path $DistDir -Force | Out-Null

function Build-TaxisDistVariant {
    param(
        [Parameter(Mandatory = $true)][string]$FeatureBundle,
        [Parameter(Mandatory = $true)][string]$OutputName
    )

    Write-Host "Building [$FeatureBundle] -> target/dist/$OutputName ..." -ForegroundColor Cyan
    & cargo build --manifest-path $ManifestPath --profile release-compact --no-default-features --features $FeatureBundle --bin taxis
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed for feature bundle '$FeatureBundle' (exit=$LASTEXITCODE)"
    }

    $destPath = Join-Path $DistDir $OutputName
    Copy-Item -LiteralPath $CompactBin -Destination $destPath -Force
    $info = Get-Item -LiteralPath $destPath
    $verOut = (& $destPath --version | Out-String)
    $verLine = ($verOut -split "`r?`n" | Select-String "build_features:" | Select-Object -First 1).ToString().Trim()
    if ($verLine -notmatch 'profile=release' -or $verLine -notmatch 'bench=false') {
        throw "Release hygiene gate failed for '$OutputName': expected profile=release and bench=false, got '$verLine'"
    }

    $prevNativePref = $PSNativeCommandUseErrorActionPreference
    $PSNativeCommandUseErrorActionPreference = $false
    try {
        & $destPath bench 2>&1 | Out-Null
        $benchExit = $LASTEXITCODE
    } finally {
        $PSNativeCommandUseErrorActionPreference = $prevNativePref
    }
    if ($benchExit -eq 0) {
        throw "Release hygiene gate failed for '$OutputName': 'bench' subcommand exited 0"
    }

    $asciiBody = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($destPath))
    foreach ($forbidden in @('TaxisBenchmarkSuite', 'generate_monorepo_trees', 'generate_diamond_dag', 'E2eBenchmarkRunner', 'test_support')) {
        if ($asciiBody.Contains($forbidden)) {
            throw "Release hygiene gate failed for '$OutputName': forbidden test/bench symbol '$forbidden' found in binary"
        }
    }

    $sha256 = (Get-FileHash -LiteralPath $destPath -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host ("  PASS {0} ({1:N2} MiB / {2:N0} bytes) | sha256={3} | {4} | hygiene=PASS" -f $OutputName, ($info.Length / 1MB), $info.Length, $sha256.Substring(0, 16), $verLine) -ForegroundColor Green
}

if ($Variant -eq "all" -or $Variant -eq "ast") {
    Build-TaxisDistVariant -FeatureBundle "dist-ast" -OutputName "taxis-ast.exe"
}
if ($Variant -eq "all" -or $Variant -eq "slim") {
    Build-TaxisDistVariant -FeatureBundle "dist-slim" -OutputName "taxis-slim.exe"
}
if ($Variant -eq "all") {
    foreach ($legacyName in @("taxis.exe", "taxis.d")) {
        $legacyDistPath = Join-Path $DistDir $legacyName
        if (Test-Path -LiteralPath $legacyDistPath) {
            Remove-Item -LiteralPath $legacyDistPath -Force
        }
    }
}
if (-not $SkipVerify) {
    Write-Host "Running stripped PE32+ & binary volume audit (taxis-dev verify-prod) ..." -ForegroundColor Cyan
    & cargo run --quiet --release --manifest-path $ManifestPath --features dev-ops --bin taxis-dev -- verify-prod --dist-dir $DistDir --project-root $ProjectRoot
    if ($LASTEXITCODE -ne 0) {
        throw "taxis-dev verify-prod failed (exit=$LASTEXITCODE)"
    }
}

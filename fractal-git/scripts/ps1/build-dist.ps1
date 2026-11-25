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
    [string]$Variant = "all"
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
$DistDir = Join-Path $ProjectRoot "target\dist"
$CompactBin = Join-Path $ProjectRoot "target\release-compact\taxis.exe"

New-Item -ItemType Directory -Path $DistDir -Force | Out-Null

function Build-TaxisDistVariant {
    param(
        [Parameter(Mandatory = $true)][string]$FeatureBundle,
        [Parameter(Mandatory = $true)][string]$OutputName
    )

    Write-Host "Building [$FeatureBundle] -> target/dist/$OutputName ..." -ForegroundColor Cyan
    & cargo build --manifest-path $ManifestPath --profile release-compact --no-default-features --features $FeatureBundle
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

    Write-Host ("  [OK] {0} ({1:N0} bytes) | {2} | hygiene=PASS" -f $OutputName, $info.Length, $verLine) -ForegroundColor Green
}

if ($Variant -eq "all" -or $Variant -eq "ast") {
    Build-TaxisDistVariant -FeatureBundle "dist-ast" -OutputName "taxis-ast.exe"
}
if ($Variant -eq "all" -or $Variant -eq "slim") {
    Build-TaxisDistVariant -FeatureBundle "dist-slim" -OutputName "taxis-slim.exe"
}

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
    $verLine = (& $destPath --version | Select-String "build_features:").ToString().Trim()
    Write-Host ("  [OK] {0} ({1:N0} bytes) | {2}" -f $OutputName, $info.Length, $verLine) -ForegroundColor Green
}

if ($Variant -eq "all" -or $Variant -eq "ast") {
    Build-TaxisDistVariant -FeatureBundle "dist-ast" -OutputName "taxis-ast.exe"
}
if ($Variant -eq "all" -or $Variant -eq "slim") {
    Build-TaxisDistVariant -FeatureBundle "dist-slim" -OutputName "taxis-slim.exe"
}

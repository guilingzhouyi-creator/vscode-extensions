# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Formal Toolchain Probe)
# 文件路径: scripts/ps1/lib/formal-toolchain-probe.ps1
# 架构定位: 形式化验证工具链探测与受控子进程捕获库 (Windows PowerShell 点源库)
# 依赖与触发: 触发方: scripts/ps1/verify-formal.ps1 | 上游: gate-runtime.ps1 | 下游: rustup/cargo/wsl
# 职责说明: 提供日志输出控制、WSL 路径转换、Miri/Kani 工具链探测及静默双流捕获执行原语
# 退出语义与设计依据: 无独立退出码（点源库，探测失败返回结构化诊断字段，缺少 ComSpec 时抛出）
# ==============================================================================

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Write-FormalLog {
    [CmdletBinding()]
    param([string]$Message, [string]$Color = 'White')
    if (-not $script:FormalJsonMode) {
        Write-Host $Message -ForegroundColor $Color
    }
}

function Convert-ToWslPath {
    [CmdletBinding()]
    param([string]$WindowsPath)
    $full = [System.IO.Path]::GetFullPath($WindowsPath)
    if ($full -match '^([A-Za-z]):[\\/](.*)$') {
        $drive = $Matches[1].ToLowerInvariant()
        $rest = $Matches[2].Replace('\', '/')
        return "/mnt/$drive/$rest"
    }
    throw "Cannot convert non-drive Windows path to WSL path: $full"
}

function Resolve-ToolchainRootBin {
    [CmdletBinding()]
    param([string]$Toolchain)
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        if ([string]::IsNullOrWhiteSpace($Toolchain)) {
            $rustcExe = (& rustup which rustc 2>$null | Select-Object -First 1)
        } else {
            $rustcExe = (& rustup which --toolchain $Toolchain rustc 2>$null | Select-Object -First 1)
        }
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevPref
    }
    if ($code -ne 0 -or [string]::IsNullOrWhiteSpace($rustcExe)) {
        return $null
    }
    $tcRoot = Split-Path -Parent (Split-Path -Parent $rustcExe.Trim())
    $binDir = Join-Path $tcRoot "lib\rustlib\x86_64-pc-windows-gnu\bin"
    if (Test-Path -LiteralPath $binDir -PathType Container) {
        return $binDir.Replace('\', '/')
    }
    return $null
}

function Resolve-NightlyMiriToolchain {
    [CmdletBinding()]
    param()
    if (-not [string]::IsNullOrWhiteSpace($env:FORMAL_MIRI_TOOLCHAIN)) {
        return $env:FORMAL_MIRI_TOOLCHAIN.Trim()
    }
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $toolchains = & rustup toolchain list 2>$null
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevPref
    }
    if ($code -ne 0) {
        return $null
    }
    foreach ($line in $toolchains) {
        $name = ($line -split '\s+')[0]
        if ($name -match '^nightly-x86_64-pc-windows-gnu$') {
            return $name
        }
    }
    foreach ($line in $toolchains) {
        $name = ($line -split '\s+')[0]
        if ($name -match '^nightly') {
            return $name
        }
    }
    return $null
}

function Format-CmdToken {
    [CmdletBinding()]
    param([string]$Token)
    if ($Token.Length -eq 0) { return '""' }
    if ($Token -match '[\s"&|<>^()]') {
        return '"' + ($Token -replace '"', '\"') + '"'
    }
    return $Token
}

function Invoke-CapturedProcess {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][string[]]$ArgumentList,
        [Parameter(Mandatory = $true)][string]$WorkingDirectory,
        [hashtable]$ExtraEnv = @{}
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $tempBase = Join-Path ([System.IO.Path]::GetTempPath()) ("formal-{0}-{1}" -f $PID, [Guid]::NewGuid().ToString('N').Substring(0, 8))
    $outLog = "$tempBase.out.log"
    $errLog = "$tempBase.err.log"

    $commandShell = $env:ComSpec
    if ([string]::IsNullOrWhiteSpace($commandShell)) {
        throw "ComSpec is required to redirect child output cleanly."
    }

    $tokens = @((Format-CmdToken $FilePath)) + @($ArgumentList | ForEach-Object { Format-CmdToken ([string]$_) })
    $commandLine = ($tokens -join ' ') + ' > "' + $outLog + '" 2> "' + $errLog + '"'

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $commandShell
    $psi.Arguments = '/d /s /c "' + $commandLine + '"'
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    foreach ($entry in $ExtraEnv.GetEnumerator()) {
        if ($null -eq $entry.Value) {
            [void]$psi.EnvironmentVariables.Remove([string]$entry.Key)
        } else {
            $psi.EnvironmentVariables[[string]$entry.Key] = [string]$entry.Value
        }
    }

    $proc = [System.Diagnostics.Process]::Start($psi)
    try {
        $proc.WaitForExit()
        $exitCode = $proc.ExitCode
    } finally {
        $proc.Dispose()
    }
    $sw.Stop()

    $stdout = if (Test-Path -LiteralPath $outLog) { [System.IO.File]::ReadAllText($outLog, [System.Text.Encoding]::UTF8) } else { '' }
    $stderr = if (Test-Path -LiteralPath $errLog) { [System.IO.File]::ReadAllText($errLog, [System.Text.Encoding]::UTF8) } else { '' }
    if (-not $script:FormalJsonMode) {
        if (-not [string]::IsNullOrWhiteSpace($stdout)) { Write-Host $stdout.TrimEnd() }
        if (-not [string]::IsNullOrWhiteSpace($stderr)) { Write-Host $stderr.TrimEnd() -ForegroundColor DarkGray }
    }
    $combined = ($stdout + "`n" + $stderr).Trim()
    Remove-Item -LiteralPath $outLog, $errLog -ErrorAction SilentlyContinue
    return [pscustomobject]@{
        ExitCode   = $exitCode
        DurationMs = [int64]$sw.ElapsedMilliseconds
        Output     = $combined
    }
}

function Get-ToolchainDiagnostics {
    [CmdletBinding()]
    param([Parameter(Mandatory = $true)][object]$Manifest, [Parameter(Mandatory = $true)][string]$RepoRoot)
    $cargoCmd = Resolve-GateCargoCommand
    $rustVer = ''
    if ($cargoCmd) {
        $res = Invoke-CapturedProcess -FilePath $cargoCmd -ArgumentList @('--version') -WorkingDirectory $RepoRoot
        $rustVer = ($res.Output -split "`r?`n" | Select-Object -First 1)
    }

    $miriTc = Resolve-NightlyMiriToolchain
    $miriVer = ''
    $miriSysrootBin = ''
    $miriOk = $false
    if ($cargoCmd -and -not [string]::IsNullOrWhiteSpace($miriTc)) {
        $mRes = Invoke-CapturedProcess -FilePath $cargoCmd -ArgumentList @("+$miriTc", 'miri', '--version') -WorkingDirectory $RepoRoot
        if ($mRes.ExitCode -eq 0) {
            $miriVer = ($mRes.Output -split "`r?`n" | Select-Object -First 1)
            $miriSysrootBin = Resolve-ToolchainRootBin $miriTc
            $miriOk = -not [string]::IsNullOrWhiteSpace($miriSysrootBin)
        }
    }

    $wslDistro = if (-not [string]::IsNullOrWhiteSpace($env:FORMAL_KANI_WSL_DISTRO)) {
        $env:FORMAL_KANI_WSL_DISTRO.Trim()
    } else {
        [string]$Manifest.defaults.kaniWslDistro
    }
    $nativeKani = Get-Command cargo-kani -ErrorAction SilentlyContinue
    $kaniMode = 'missing'
    $kaniVer = ''
    $cbmcVer = ''
    $kaniOk = $false
    if ($null -ne $nativeKani) {
        $kRes = Invoke-CapturedProcess -FilePath $nativeKani.Source -ArgumentList @('--version') -WorkingDirectory $RepoRoot
        if ($kRes.ExitCode -eq 0) {
            $kaniMode = 'native'
            $kaniVer = ($kRes.Output -split "`r?`n" | Select-Object -First 1)
            $kaniOk = $true
        }
    } else {
        $wslCmd = Get-Command wsl -ErrorAction SilentlyContinue
        if ($null -ne $wslCmd) {
            $kRes = Invoke-CapturedProcess -FilePath $wslCmd.Source -ArgumentList @('-d', $wslDistro, '--', 'bash', '-lc', 'export PATH="$HOME/.cargo/bin:$PATH"; command -v cargo-kani >/dev/null && cargo kani --version') -WorkingDirectory $RepoRoot
            if ($kRes.ExitCode -eq 0) {
                $lines = @($kRes.Output -split "`r?`n" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
                $kaniMode = "wsl2:$wslDistro"
                if ($lines.Count -ge 1) { $kaniVer = $lines[0].Trim() }
                if ($lines.Count -ge 2) { $cbmcVer = $lines[1].Trim() }
                $kaniOk = $true
            }
        }
    }

    return [pscustomobject]@{
        cargoOk        = ($null -ne $cargoCmd)
        cargoVersion   = $rustVer
        miriOk         = $miriOk
        miriToolchain  = [string]$miriTc
        miriVersion    = $miriVer
        miriSysrootBin = [string]$miriSysrootBin
        kaniOk         = $kaniOk
        kaniMode       = $kaniMode
        kaniVersion    = $kaniVer
        cbmcVersion    = $cbmcVer
        wslDistro      = $wslDistro
    }
}

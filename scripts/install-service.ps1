param(
    [ValidateSet("install", "start", "stop", "restart", "uninstall", "status")]
    [string]$Action = "install",

    [string]$BinaryPath = ""
)

$ErrorActionPreference = "Stop"
$ServiceName = "AuroraCoreService"
$DisplayName = "AuroraCore Thermal & Fan Service"
$Description = "Native thermal, fan curve, and power coordinator for Alienware 16 Aurora"

if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
    $ReleaseBin = Join-Path $RepoRoot "target\release\auroracore-service.exe"
    $LocalBin = Join-Path $PSScriptRoot "auroracore-service.exe"
    if (Test-Path $ReleaseBin) {
        $BinaryPath = $ReleaseBin
    } elseif (Test-Path $LocalBin) {
        $BinaryPath = $LocalBin
    } else {
        $BinaryPath = $ReleaseBin
    }
}

function Assert-Admin {
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw "Administrator privileges are required for action '$Action'."
    }
}

switch ($Action) {
    "install" {
        Assert-Admin
        if (-not (Test-Path $BinaryPath)) {
            throw "Service binary not found at: $BinaryPath. Build with 'cargo build --release -p auroracore-service' first."
        }
        $existing = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
        if ($existing) {
            if ($existing.Status -ne "Stopped") {
                Stop-Service -Name $ServiceName -Force
                $existing.WaitForStatus("Stopped", [TimeSpan]::FromSeconds(15))
            }
            sc.exe delete $ServiceName | Out-Null
            Start-Sleep -Seconds 1
        }
        $quotedBin = "`"$BinaryPath`""
        New-Service -Name $ServiceName -BinaryPathName $quotedBin -DisplayName $DisplayName -Description $Description -StartupType Automatic | Out-Null
        sc.exe description $ServiceName $Description | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "sc.exe description failed ($LASTEXITCODE)" }
        sc.exe failure $ServiceName reset= 86400 actions= restart/5000/restart/5000/restart/5000 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "sc.exe failure failed ($LASTEXITCODE)" }
        sc.exe start $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "sc.exe start failed ($LASTEXITCODE)" }
    }
    "start" {
        Assert-Admin
        sc.exe start $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "sc.exe start failed ($LASTEXITCODE)" }
    }
    "stop" {
        Assert-Admin
        sc.exe stop $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "sc.exe stop failed ($LASTEXITCODE)" }
    }
    "restart" {
        Assert-Admin
        $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
        if ($svc -and $svc.Status -ne "Stopped") {
            Stop-Service -Name $ServiceName -Force
            $svc.WaitForStatus("Stopped", [TimeSpan]::FromSeconds(15))
        }
        sc.exe start $ServiceName
        if ($LASTEXITCODE -ne 0) { throw "sc.exe start failed ($LASTEXITCODE)" }
    }
    "uninstall" {
        Assert-Admin
        $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
        if ($svc) {
            if ($svc.Status -ne "Stopped") {
                Stop-Service -Name $ServiceName -Force
                $svc.WaitForStatus("Stopped", [TimeSpan]::FromSeconds(15))
            }
            sc.exe delete $ServiceName
            if ($LASTEXITCODE -ne 0) { throw "sc.exe delete failed ($LASTEXITCODE)" }
        }
    }
    "status" {
        sc.exe query $ServiceName
    }
}

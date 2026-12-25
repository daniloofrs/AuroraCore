param(
    [switch]$SkipBuild,
    [double]$MaxCombinedPrivateMb = 10.0
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

if (-not $SkipBuild) {
    $runningLocked = Get-Process -Name "auroracore-service", "auroracore-tray" -ErrorAction SilentlyContinue
    if ($runningLocked) {
        Write-Host "Service/tray already running; skipping release build to avoid binary file lock (pass -SkipBuild to silence)." -ForegroundColor Yellow
    } else {
        Write-Host "Building workspace release binaries..."
        cargo build --manifest-path (Join-Path $RepoRoot "Cargo.toml") --workspace --release
        if ($LASTEXITCODE -ne 0) {
            throw "Workspace release build failed ($LASTEXITCODE)"
        }
    }
}

$uiProcs = Get-Process -Name "auroracore-ui" -ErrorAction SilentlyContinue
if ($uiProcs) {
    $uiPrivateMb = [math]::Round((($uiProcs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum / 1MB), 2)
    throw "RAM gate failed: auroracore-ui must not be resident in idle (found $uiPrivateMb MB Private Bytes)."
}

$targets = @("auroracore-service", "auroracore-tray")
$results = @()
$combinedPrivateBytes = [int64]0

foreach ($name in $targets) {
    $procs = Get-Process -Name $name -ErrorAction SilentlyContinue
    if (-not $procs) {
        throw "Process '$name' is not running. Start the service and tray in idle before running the RAM gate."
    }
    $priv = [int64]($procs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
    $ws = [int64]($procs | Measure-Object -Property WorkingSet64 -Sum).Sum
    $combinedPrivateBytes += $priv
    $results += [PSCustomObject]@{
        Process    = $name
        PrivateMB  = [math]::Round($priv / 1MB, 2)
        WorkingMB  = [math]::Round($ws / 1MB, 2)
    }
}

$combinedPrivateMb = [math]::Round($combinedPrivateBytes / 1MB, 2)
$results | Format-Table -AutoSize
Write-Host ("auroracore-ui (idle): 0.00 MB (not resident)")
Write-Host ("Combined Private Bytes (service + tray): {0:N2} MB (gate: < {1:N2} MB)" -f $combinedPrivateMb, $MaxCombinedPrivateMb)

if ($combinedPrivateMb -ge $MaxCombinedPrivateMb) {
    Write-Error ("RAM gate FAILED: {0:N2} MB >= {1:N2} MB" -f $combinedPrivateMb, $MaxCombinedPrivateMb)
    exit 1
}

Write-Host "RAM gate PASSED."
exit 0

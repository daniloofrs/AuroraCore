#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Pausa ou retoma os serviços Dell/Alienware de forma reversível durante testes de escrita do AuroraCore.
.EXAMPLE
    .\scripts\toggle-dell-services.ps1 -Mode status
    .\scripts\toggle-dell-services.ps1 -Mode pause
    .\scripts\toggle-dell-services.ps1 -Mode resume
#>
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('status', 'pause', 'resume')]
    [string]$Mode
)

$services = @('DellTechHub')
$subagentProcs = @(
    'AWCC',
    'AWCC.SCSubAgent',
    'AWCC.UCSubAgent',
    'AWPerformance.SCSubAgent',
    'AWPerformance.UCSubAgent',
    'OCControl.Service',
    'AlienFXSubAgent'
)

switch ($Mode) {
    'status' {
        Write-Host "=== Serviços ===" -ForegroundColor Cyan
        Get-Service -Name $services -ErrorAction SilentlyContinue | Format-Table Name, Status, StartType -AutoSize
        Write-Host "=== Processos AWCC/OCControl ===" -ForegroundColor Cyan
        Get-Process -Name $subagentProcs -ErrorAction SilentlyContinue |
            Select-Object ProcessName, Id, @{N='WorkingSetMB';E={[math]::Round($_.WorkingSet64/1MB,2)}} |
            Format-Table -AutoSize
    }
    'pause' {
        foreach ($s in $services) {
            $svc = Get-Service -Name $s -ErrorAction SilentlyContinue
            if ($svc -and $svc.Status -ne 'Stopped') {
                Write-Host "Parando serviço $s..." -ForegroundColor Yellow
                Stop-Service -Name $s -Force -ErrorAction SilentlyContinue
            }
        }
        foreach ($p in $subagentProcs) {
            Get-Process -Name $p -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        }
        Write-Host "Serviços/subagentes Dell pausados (StartType mantido intacto)." -ForegroundColor Green
    }
    'resume' {
        foreach ($s in $services) {
            $svc = Get-Service -Name $s -ErrorAction SilentlyContinue
            if ($svc -and $svc.Status -ne 'Running') {
                Write-Host "Iniciando serviço $s..." -ForegroundColor Yellow
                Start-Service -Name $s -ErrorAction SilentlyContinue
            }
        }
        Write-Host "Serviços Dell retomados." -ForegroundColor Green
    }
}

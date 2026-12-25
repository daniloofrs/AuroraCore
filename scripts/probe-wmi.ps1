<#
.SYNOPSIS
    Probe somente-leitura dos métodos WMI do AWCC e DDV no Alienware 16 Aurora AC16250.
.DESCRIPTION
    NÃO altera nenhum modo térmico, curva de fan ou configuração da BIOS.
    - Quando executado como Administrador: consulta diretamente AWCCWmiMethodFunction,
      DDVWmiMethodFunction e root\dcim\sysman.
    - Quando executado sem elevação (usuário padrão): exibe um aviso claro e extrai
      automaticamente o último /system/info e transições dos logs locais do OCControl.
#>

$ErrorActionPreference = 'Continue'

$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)

Write-Host "=== Plataforma ===" -ForegroundColor Cyan
Get-CimInstance Win32_ComputerSystem | Select-Object Manufacturer, Model, SystemSKUNumber | Format-List

if ($isAdmin) {
    $awcc = Get-CimInstance -Namespace root\WMI -ClassName AWCCWmiMethodFunction -ErrorAction SilentlyContinue
    if (-not $awcc) {
        Write-Host "AWCCWmiMethodFunction não encontrado em root\WMI." -ForegroundColor Red
        exit 1
    }

    function Invoke-Awcc([string]$Method, [uint32]$Arg2) {
        Start-Sleep -Milliseconds 5
        try {
            $res = Invoke-CimMethod -InputObject $awcc -MethodName $Method -Arguments @{ arg2 = $Arg2 } -ErrorAction Stop
            return [int64]$res.argr
        } catch {
            return -1
        }
    }

    Write-Host "=== AWCC Thermal_Information (Live WMI) ===" -ForegroundColor Cyan
    $cooling = Invoke-Awcc 'Thermal_Information' 1
    $counts  = Invoke-Awcc 'Thermal_Information' 2
    $b0 = $counts -band 0xFF
    $b1 = ($counts -shr 8) -band 0xFF
    $b2 = ($counts -shr 16) -band 0xFF
    $b3 = ($counts -shr 24) -band 0xFF
    $total = $b0 + $b1 + $b2 + $b3
    $defaultMode = Invoke-Awcc 'Thermal_Information' 10

    Write-Host ("CoolingSystem: {0} | DefaultThermalID: {1} (0x{1:X2})" -f $cooling, $defaultMode)
    Write-Host ("Counts raw=0x{0:X8} (b0={1}, b1={2}, b2={3}, b3={4}, total={5})" -f $counts, $b0, $b1, $b2, $b3, $total)

    for ($i = 0; $i -lt $total; $i++) {
        $r = Invoke-Awcc 'Thermal_Information' (([uint32]$i -shl 8) -bor 3)
        $id = $r -band 0xFF
        $ro = (($r -shr 8) -band 0xFF) -gt 0

        if ($id -ge 50 -and $id -le 99) {
            $rpm = Invoke-Awcc 'Thermal_Information' (([uint32]$id -shl 8) -bor 5)
            $pct = Invoke-Awcc 'Thermal_Information' (([uint32]$id -shl 8) -bor 6)
            $min = Invoke-Awcc 'Thermal_Information' (([uint32]$id -shl 8) -bor 8)
            $max = Invoke-Awcc 'Thermal_Information' (([uint32]$id -shl 8) -bor 9)
            $sc  = Invoke-Awcc 'GetFanSensors' (([uint32]$id -shl 8) -bor 1)
            $sids = @()
            for ($j = 0; $j -lt $sc; $j++) {
                $sids += Invoke-Awcc 'GetFanSensors' (([uint32]$j -shl 16) -bor ([uint32]$id -shl 8) -bor 2)
            }
            Write-Host ("  [{0:D2}] FAN    id={1} (0x{1:X2}) ro={2} rpm={3} pct={4}% min={5} max={6} sensors=[{7}]" -f $i, $id, $ro, $rpm, $pct, $min, $max, ($sids -join ','))
        } elseif ($id -ge 1 -and $id -le 48) {
            $temp = Invoke-Awcc 'Thermal_Information' (([uint32]$id -shl 8) -bor 4)
            Write-Host ("  [{0:D2}] SENSOR id={1} (0x{1:X2}) temp={2}C" -f $i, $id, $temp)
        } elseif ($id -ge 150 -and $id -le 199) {
            Write-Host ("  [{0:D2}] MODE   id={1} (0x{1:X2})" -f $i, $id)
        } else {
            Write-Host ("  [{0:D2}] OTHER  id={1} (0x{1:X2}) raw=0x{2:X8}" -f $i, $id, $r)
        }
    }

    Write-Host "`n=== Controles Avançados (Read-Only) ===" -ForegroundColor Cyan
    Write-Host ("TCC MaxTemp={0}C | MaxOffset={1}C | CurrentOffset={2}C" -f (Invoke-Awcc 'TccControl' 1), (Invoke-Awcc 'TccControl' 2), (Invoke-Awcc 'TccControl' 3))
    Write-Host ("MUXSwitch(1)={0} | IntelBoostSwitch(1)={1}" -f (Invoke-Awcc 'MUXSwitch' 1), (Invoke-Awcc 'IntelBoostSwitch' 1))
    Write-Host ("GameShiftStatus(2)={0}" -f (Invoke-Awcc 'GameShiftStatus' 2))
    Write-Host ("PowerAdapterCount={0} | Adapter0Watts={1}W | AdapterStatus={2}" -f (Invoke-Awcc 'PowerInformation' 1), (Invoke-Awcc 'PowerInformation' 2), (Invoke-Awcc 'PowerInformation' 4))

    Write-Host "`n=== DDV Bateria ===" -ForegroundColor Cyan
    $ddv = Get-CimInstance -Namespace root\WMI -ClassName DDVWmiMethodFunction -ErrorAction SilentlyContinue
    if ($ddv) {
        foreach ($m in @('BatteryDesignCapacity','BatteryFullChargeCapacity','BatteryRelativeStateOfCharge','BatteryCycleCount','BatteryTemperature','BatteryVoltage')) {
            try {
                $v = (Invoke-CimMethod -InputObject $ddv -MethodName $m -Arguments @{ arg2 = [uint32]0 }).argr
                Write-Host ("  {0}: {1}" -f $m, $v)
            } catch {}
        }
    } else {
        Write-Host "  DDVWmiMethodFunction não encontrado."
    }

    Write-Host "`n=== DCIM Sysman (Limite de Carga) ===" -ForegroundColor Cyan
    $dcim = Get-CimClass -Namespace root\dcim\sysman -ErrorAction SilentlyContinue | Where-Object { $_.CimClassName -notmatch '^__' }
    if ($dcim) {
        $dcim | Select-Object -ExpandProperty CimClassName
    } else {
        Write-Host "  Provedor Dell Command | Monitor (root\dcim\sysman) não instalado."
    }
} else {
    Write-Host "[AVISO] Executando sem privilégios de Administrador: root\WMI retorna Access Denied (0x80041003)." -ForegroundColor Yellow
    Write-Host "Para leitura WMI ao vivo, abra um PowerShell como Administrador e execute .\scripts\probe-wmi.ps1." -ForegroundColor Yellow
    Write-Host "Exibindo fallback automático via logs locais do OCControl..." -ForegroundColor Cyan

    $ocBase = 'C:\Program Files\Alienware\Alienware Command Center\Subsystems\Performance\SubAgent\SCSubAgent\OCControlService'
    $thermalLog = Get-ChildItem "$ocBase\OCControl.Service.Thermal.Logs\*.log" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 3

    Write-Host "`n=== Fallback: Thermal /system/info & Transições ===" -ForegroundColor Cyan
    $foundThermal = $false
    foreach ($log in $thermalLog) {
        $lines = Get-Content $log.FullName -ErrorAction SilentlyContinue
        for ($idx = $lines.Count - 1; $idx -ge 0; $idx--) {
            if ($lines[$idx] -match '"bios_support"\s*:') {
                Write-Host ("Fonte: {0}" -f $log.Name)
                Write-Host $lines[$idx].Trim()
                $foundThermal = $true
                break
            }
        }
        $transitions = $lines | Where-Object { $_ -match 'Activate(ThermalMode|GameMode|EnergySaverMode|StealthMode):' } | Select-Object -Last 8
        if ($transitions) {
            Write-Host "Últimas transições térmicas:"
            $transitions | ForEach-Object { Write-Host ("  {0}" -f $_) }
        }
        if ($foundThermal) { break }
    }
    if (-not $foundThermal) {
        Write-Host "  Nenhum log térmico com /system/info encontrado." -ForegroundColor Yellow
    }

    $ocLog = Get-ChildItem "$ocBase\OCControl.Service.Overclocking.Logs\*.log" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 3
    Write-Host "`n=== Fallback: Overclocking /system/info ===" -ForegroundColor Cyan
    $foundOc = $false
    foreach ($log in $ocLog) {
        $lines = Get-Content $log.FullName -ErrorAction SilentlyContinue
        for ($idx = $lines.Count - 1; $idx -ge 0; $idx--) {
            if ($lines[$idx] -match '"overclockable"\s*:') {
                Write-Host ("Fonte: {0}" -f $log.Name)
                Write-Host $lines[$idx].Trim()
                $foundOc = $true
                break
            }
        }
        if ($foundOc) { break }
    }
    if (-not $foundOc) {
        Write-Host "  Nenhum log de Overclocking com /system/info encontrado." -ForegroundColor Yellow
    }
}

# Especificação de Hardware e Protocolo — Alienware 16 Aurora (`AC16250`)

Documento clean-room derivado da análise estática dos binários locais do AWCC / OCControl / GameModeServicePlugin (mantidos fora do repositório em `.re-work/`).

---

## 1. Perfil da Plataforma (`Alienware 16 Aurora AC16250`)

- **Produto:** `Alienware 16 Aurora AC16250` (`Laptop`)
- **CPU alvo local:** Intel Core 5 210H (OC de CPU bloqueado pelo AWCC — apenas `Core 9 270H` está na whitelist de CPU OC; `CpuPowerDisabled = true`)
- **GPU alvo local:** NVIDIA RTX 4050 6GB (`Gpu = true`, `GpuPowerDisabled = true` -> clocks/offsets via NvAPI suportados conforme VBIOS; power limit travado pelo firmware)
- **Memória:** `MemInfo = true`, `IndependentMemOc = true`
- **Térmico:** USTT (`Thermal.Supported = true`) com 5 modos USTT + `Custom (0x00)` + `GMode (0xAB)`

### 1.1 Dados Reais Capturados da BIOS (`Alienware 16 Aurora AC16250`)

Valores verificados diretamente nos registros `/system/info` e transições de `OCControl.Service.Thermal.Logs` e `OCControl.Service.Overclocking.Logs` desta máquina:

- **Identificação:** `platform_name = "Alienware 16 Aurora AC16250"`, `SystemSKUNumber = 0D35`, `bios_support = true`, `service_version = 21533`.
- **Fans reais expostos pela BIOS:**
  - `id = 50` (`0x32`): CPU Cooler (`gpu_cooler = false`, `min_rpm = 0`, `max_rpm = 6000`, `readonly = false`, `sensor_ids = [1]`).
  - `id = 51` (`0x33`): GPU Cooler (`gpu_cooler = true`, `min_rpm = 0`, `max_rpm = 6000`, `readonly = false`, `sensor_ids = [6]`).
- **Modos térmicos reais expostos em `thermal_modes`:** `[160, 161, 162, 163, 164]` (`UsttBalanced = 160`, `UsttPerformance = 161`, `UsttCool = 162`, `UsttQuiet = 163`, `UsttFullSpeed = 164`), além de `Custom = 0` e `GMode = 171` (`0xAB`).
  - **Descoberta crítica:** `UsttBatterySaver (165)` aparece na tabela estática `ustt_star_ratings`, mas **não** é listado pela BIOS do `AC16250` em `thermal_modes`; o modo Energy Saver ativa `UsttCool (162)` (`ActivateEnergySaverMode: UsttCool`).
- **CPU real:** `Intel(R) Core(TM) 5 210H` (`8` cores, `12` logical processors, `max_frequency = 4.8 GHz`, `tj_max = 100 °C`, `overclockable = false`, `tunable = false`, `IsIntelBoostEnabled = false`).
- **GPU real:** `NVIDIA GeForce RTX 4050 Laptop GPU` (`device_id = "10DE 28A1 - 1028 0D35"`, `bus_number = 1`, `num_cores = 2560`, `max_frequency = 1470 MHz`, `overclockable = true`, `gpu_clock_offset_step = 1`, `memory_clock_offset_step = 1`, `GpuPowerDisabled = true`).
- **Memória:** `memory_overclockable = false`, `num_memory_profiles = 0`.

---

## 2. Interface WMI Principal (`AWCCWmiMethodFunction`)

- **Namespace:** `root\WMI`
- **Instância exata:** `AWCCWmiMethodFunction.InstanceName="ACPI\\PNP0C14\\AWCC_0"`
- **Privilégio:** Requer `Administrator` ou `LocalSystem` (chamadas não elevadas retornam `0x80041003` Access Denied).
- **Concorrência e cadência:** Chamadas devem ser serializadas (mutex) com `5 ms` de intervalo entre invocações WMI térmicas para estabilidade do EC/BIOS.
- **Assinatura padrão:** `arg2: UInt32` (entrada) -> `argr: UInt32` (saída, `-1` / `0xFFFFFFFF` indica erro/não suportado).

### 2.1 Enumeração e Telemetria (`Thermal_Information`)

| Subfunção | `arg2` | Retorno `argr` | Significado |
| :--- | :--- | :--- | :--- |
| Cooling System | `0x01` | `1`=Air, `2`=Liquid, `15`=Unknown | Tipo de resfriamento |
| Contagem de Controles | `0x02` | `b0 + b1 + b2 + b3` (soma dos 4 bytes) | Total de entradas (fans + sensores + modos) |
| Controle por Índice | `(index << 8) \| 0x03` | `id = argr & 0xFF`; `readOnly = ((argr >> 8) & 0xFF) > 0` | Faixas de `id`: `1..=48` sensor, `50..=99` fan (`51` = GPU), `150..=199` modo térmico |
| Temperatura do Sensor | `(sensorId << 8) \| 0x04` | `°C` (inteiro) | Leitura de temperatura do sensor `1..=48` |
| RPM do Fan | `(fanId << 8) \| 0x05` | `RPM` | Velocidade atual do fan `50..=99` |
| % do Fan | `(fanId << 8) \| 0x06` | `0..=100` | Percentual atual do fan |
| Min RPM | `(fanId << 8) \| 0x08` | `RPM` | RPM mínimo reportado pela BIOS |
| Max RPM | `(fanId << 8) \| 0x09` | `RPM` | RPM máximo reportado pela BIOS |
| Modo Térmico Padrão | `0x0A` (`10`) | `thermalModeId` | Perfil térmico default da BIOS |

### 2.2 Associação Fan -> Sensores (`GetFanSensors`)

| Subfunção | `arg2` | Retorno `argr` |
| :--- | :--- | :--- |
| Quantidade de sensores do fan | `(fanId << 8) \| 0x01` | `sensorCount` |
| Sensor `i` do fan | `(i << 16) \| (fanId << 8) \| 0x02` | `sensorId` (`1..=48`) |

> A temperatura efetiva de um fan no algoritmo oficial é `max(temp(s) for s in fan.sensor_ids)`.

### 2.3 Controle Térmico e Fans (`Thermal_Control`)

| Ação | `arg2` | Retorno `argr` | Observação |
| :--- | :--- | :--- | :--- |
| Aplicar Modo Térmico | `(modeId << 8) \| 0x01` | `0` = sucesso | Aceita `0` (Custom) ou `150..=199` |
| Definir Offset de Fan | `(addonPercent << 16) \| (fanId << 8) \| 0x02` | `0` = sucesso | `addonPercent` em `0..=100`, `fanId` em `50..=99`; ativo em modo `Custom (0x00)` |

#### Tabela de Modos Térmicos (`modeId`)

| Modo | Decimal | Hex | Suportado no AC16250 |
| :--- | :---: | :---: | :---: |
| `Custom` | `0` | `0x00` | Sim (habilita offset/curva manual) |
| `UsttBalanced` | `160` | `0xA0` | Sim (CPU 4, GPU 3, Thermal 3, Acoustic 3) |
| `UsttPerformance` | `161` | `0xA1` | Sim (CPU 3, GPU 4, Thermal 2, Acoustic 2) |
| `UsttCool` | `162` | `0xA2` | Verificar no probe ao vivo |
| `UsttQuiet` | `163` | `0xA3` | Sim (CPU 2, GPU 2, Thermal 4, Acoustic 5) |
| `UsttFullSpeed` | `164` | `0xA4` | Sim (CPU 4, GPU 5, Thermal 2, Acoustic 1) |
| `UsttBatterySaver` | `165` | `0xA5` | Sim (CPU 3, GPU 2, Thermal 5, Acoustic 4) |
| `GMode` | `171` | `0xAB` | Sim (`ApplyThermalMode(171)`) |

*(Modos legados `Quiet=150`, `Balanced=151`, `Performance=152`, `FullSpeed=153` mantidos apenas para fallback de enumeração.)*

### 2.4 Controle de Curva de Fan e Failsafe

- **AWCC oficial:** curva quadrática `clamp(A*T² + B*T + C, 0, 100)`, avaliada a cada `10 s` com histerese `|novo - anterior| > 10%`.
- **AuroraCore (melhoria):** curva piecewise-linear por pontos `(°C, %)` com histerese configurável (padrão `3%` / `2 °C`), polling de `1–2 s` e **failsafe obrigatório**:
  - Se o serviço parar, travar, ou temperatura >= `95 °C` (configurável), restaurar modo BIOS automático (`UsttBalanced` ou `UsttFullSpeed` em emergência).
  - Ao voltar de suspensão (`PBT_APMRESUMEAUTOMATIC` via `PowerRegisterSuspendResumeNotification`), aguardar `5 s` e reaplicar o perfil térmico ativo.

---

## 3. Controles Avançados de Energia, TCC e OC

### 3.1 TCC Offset (`TccControl` em `AWCCWmiMethodFunction`)

Controla o teto térmico da CPU (`TjMax - offset`), reduzindo temperatura máxima da Intel Core 5 210H sem perder estabilidade:

| Subfunção | `arg2` | Retorno `argr` |
| :--- | :--- | :--- |
| Max Temperature (`TjMax` base) | `1` | `°C` (fallback `100`) |
| Max Offset permitido | `2` | `°C` (ex.: `15`; `0` = não suportado) |
| Offset atual | `3` | `0..=maxOffset` |
| Definir Offset | `(offset << 8) \| 4` | status |

### 3.2 MUX Switch & Intel Boost (`AWCCWmiMethodFunction`)

- **`MUXSwitch`**:
  - Leitura: `arg2 = 1` -> `1` = desabilitado, `2` = habilitado, outro = não suportado.
  - Escrita: `arg2 = ((enable ? 2 : 1) << 8) | 2` -> `0` = aplicado, `1` = requer reboot.
- **`IntelBoostSwitch`**:
  - Leitura: `arg2 = 1` -> `1` = desabilitado, `2` = habilitado.
  - Escrita: chamar `Set_OCUIBIOSControl(1)`, `BiosOCKnobs(1)`, depois `IntelBoostSwitch(((enable ? 2 : 1) << 8) | 2)`.

### 3.3 Fonte de Energia (`PowerInformation`) e Bateria (`DDVWmiMethodFunction`)

- **`PowerInformation` (`AWCCWmiMethodFunction`):**
  - `1`: quantidade de adaptadores AC
  - `(idx << 8) | 2`: potência do adaptador (W)
  - `4`: status do adaptador AC
- **`DDVWmiMethodFunction` (`root\WMI`):**
  - Telemetria completa de bateria: `BatteryDesignCapacity`, `BatteryFullChargeCapacity`, `BatteryRelativeStateOfCharge`, `BatteryCycleCount`, `BatteryTemperature`, `BatteryCurrent`, `BatteryVoltage`, `BatteryDesignVoltage`.
  - Sensores extras: `FanSensorInformation`, `ThermalSensorInformation`.
- **Limite de carga da bateria (50–80% / Primarily AC):**
  - O AWCC não expõe limite de carga via `AWCCWmiMethodFunction`; em notebooks Dell/Alienware esse controle fica no BIOS/SMBIOS (`Dell Command | Configure` / `root\dcim\sysman` quando o provedor Dell BIOS WMI está instalado, ou SMBIOS token `PrimaryBattChargeCfg`). No v1, suportaremos telemetria completa via `DDVWmiMethodFunction` + detecção automática de `root\dcim\sysman` (ou fallback via BIOS/SMBIOS a validar no probe).

### 3.4 GPU RTX 4050 (Telemetria e OC via NvAPI / NVML)

- **Telemetria leve:** `nvml.dll` (inclusa no driver NVIDIA) para temperatura, uso, clocks, voltagem e consumo em watts (zero overhead).
- **Clock/Memory Offset (opcional v1.x):** `nvapi64.dll` (`NvAPI_GPU_GetPstates20` / `SetPstates20` no `PState P0`, respeitando `GpuPowerDisabled = true`).

---

## 4. Atalho Físico F9 / G-Key e Perfis por Jogo

### 4.1 Tecla G-Mode (F9) e Stealth Mode via Win32 Raw Input

- **Mecanismo oficial (`AWCC.RawInputManager` + `GameModeServicePlugin`):**
  - Registrar dispositivo HID Keyboard via `RegisterRawInputDevices` (`UsagePage = 0x01`, `Usage = 0x06`, `dwFlags = RIDEV_INPUTSINK`) em uma janela message-only (`HWND_MESSAGE`) no processo de bandeja (`auroracore-tray`, sessão do usuário).
  - **G-Mode / High Performance (F9 / G-Key):** `vKey == 128` (`0x80` = `VK_F17`).
  - **Stealth Mode:** `vKey == 131` (`0x83` = `VK_F20`) ou `vKey == 255 && makeCode == 18`.
  - **Filtro de disparo:** aceitar apenas keydown (`flags == 0 || flags == 2`) e ignorar eventos se `VK_LWIN (91)` tiver sido pressionado há menos de `200 ms` (evita falsos positivos de atalhos do Windows).
  - **Ação:** alternar `GMode (171)` <-> perfil anterior via IPC para `auroracore-service`.

### 4.2 Perfis Automáticos por Jogo/Executável

- No `auroracore-service` (ou `auroracore-tray`), monitorar criação/encerramento de processos com baixo custo:
  - Opção primária (zero polling pesado): WMI event `Win32_ProcessStartTrace` / `Win32_ProcessStopTrace` (mesmo padrão usado em `Alienware.Events.ProcessStop`) ou polling leve de `CreateToolhelp32Snapshot` a cada `2–3 s` filtrando contra a lista de executáveis cadastrados em `config.toml`.
  - Suporte a perfis distintos para **AC (tomada)** vs **DC (bateria)** (mesma semântica `AcPreset`/`DcPreset` do AWCC), retornando automaticamente ao perfil padrão do sistema ao encerrar o jogo.

---

## 5. Fronteiras Nativas e P/Invoke Auditadas via REA (`rea-agents@7.2.0`)

Auditoria estática executada com `rea inspect-managed-native-boundaries`, `inspect-managed-artifact`, `inspect-pe-imports` e `inspect-binary-hardening` (relatórios JSON salvos em `.re-work/rea-reports/`):

- **`OCControl.Service.Common.dll` (`x86`):** apenas 2 declarações P/Invoke (`Powrprof.dll::PowerRegisterSuspendResumeNotification` e `Powrprof.dll::PowerSettingRegisterNotification`). Confirma que 100% do controle térmico, fans, TCC, MUX e IntelBoost passa exclusivamente por WMI (`AWCCWmiMethodFunction`), sem driver proprietário oculto.
- **`OCControl.Service.Thermal.dll` (`x86`):** 0 P/Invokes; camada pura de controle HTTP/JSON sobre `Alienware.Thermal`.
- **`OCControl.Service.Overclocking.dll` (`x86`):** 6 P/Invokes (`advapi32.dll` `OpenProcessToken`/`AdjustTokenPrivileges`/`LookupPrivilegeValue`, `user32.dll::ExitWindowsEx`, `kernel32.dll::GlobalMemoryStatusEx`, `psapi.dll::GetPerformanceInfo`).
- **`AWCC.RawInputManager.dll` (`x86_64`):** 21 P/Invokes em `user32.dll` (`RegisterClassEx`, `CreateWindowEx`, `RegisterRawInputDevices`, `GetRawInputData`, `GetRawInputDeviceList`, `GetRawInputDeviceInfoW`, `GetMessage`/`TranslateMessage`/`DispatchMessage`, `PostMessage`, `DefWindowProc`, `DestroyWindow`, `UnregisterClass`), `kernel32.dll` (`GetModuleHandle`, `CreateFile`, `CloseHandle`) e `hid.dll` (`HidD_GetPreparsedData`, `HidD_FreePreparsedData`, `HidP_GetCaps`, `HidD_GetAttributes`).
- **`GameModeServicePlugin.dll` (`x86_64`) & `Dell.TechHub.dll` (`x86_64`):** 0 P/Invokes (orquestração puramente gerenciada sobre o barramento DCF/RPC).
- **PEs nativos/C++-CLI (`NvAPI.dll`, `Device.dll`, `Platform.dll`, `x86_64`):** `NvAPI.dll` importa `mscoree.dll` + CRT; `Device.dll` importa `SETUPAPI.dll`, `ADVAPI32.dll`, `ole32.dll`, `OLEAUT32.dll`; `Platform.dll` importa `NETAPI32.dll` e `Device.dll`.

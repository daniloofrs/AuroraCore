# Inventário Completo do AWCC Original vs AuroraCore (`AC16250`)

Auditoria exaustiva de **todos os 7 subsistemas** + `AWCC Overlay` instalados em `C:\Program Files\Alienware\Alienware Command Center` e `C:\Program Files\Alienware\AWCCPlugins`, executada via **REA (`rea-agents@7.2.0`)** (`inventory-managed-features`, `inspect-managed-native-boundaries`, `inspect-pe-imports`) e `ilspycmd 9.1.0`.

---

## 1. Matriz Completa de Paridade (`AC16250` — Core 5 210H + RTX 4050)

| Subsistema AWCC | Função / Recurso Original | Protocolo / API Real Descoberta (REA) | Suportado no `AC16250`? | Status no `AuroraCore` |
| :--- | :--- | :--- | :--- | :--- |
| **Performance (Thermal)** | Modos térmicos USTT (`Balanced`, `Performance`, `Cool`, `Quiet`, `FullSpeed`, `Custom`) | `root\WMI` `AWCCWmiMethodFunction::Thermal_Control((mode << 8) \| 1)` | Sim (`160..=164`, `0`) | **Implementado v1** |
| **Performance (Thermal)** | G-Mode (`GameShift` / Boost máximo) | `Thermal_Control((171 << 8) \| 1)` | Sim (`171 / 0xAB`) | **Implementado v1** |
| **Performance (Thermal)** | Curvas de fan customizadas + Offset fixo | `Thermal_Control((pct << 16) \| (fanId << 8) \| 2)` | Sim (Fans `50`, `51`) | **Implementado v1** (piecewise + failsafe `95 °C`) |
| **Performance (Thermal)** | Telemetria de RPM, % e temperaturas | `Thermal_Information` (`4`=temp, `5`=RPM, `6`=%, `8`=min, `9`=max) + `GetFanSensors` | Sim (Sensores `1`, `6`) | **Implementado v1** |
| **Performance (AppState)** | TCC Offset (`TjMax - offset`) | `AWCCWmiMethodFunction::TccControl` (`1`=maxTemp, `2`=maxOffset, `3`=get, `(off << 8) \| 4`=set) | Sim (`0..=25 °C`) | **Implementado v1** |
| **Performance (AppState)** | MUX Switch (dGPU direta) | `AWCCWmiMethodFunction::MUXSwitch` (`1`=read, `((enable?2:1) << 8) \| 2`=write) | Sim | **Implementado v1** |
| **Performance (AppState)** | Intel Boost Switch | `Set_OCUIBIOSControl(1)` -> `BiosOCKnobs(1)` -> `IntelBoostSwitch(...)` | Sim | **Implementado v1** |
| **Performance (Power/DDV)** | Status AC + Saúde/Carga da Bateria | `PowerInformation` + `DDVWmiMethodFunction` (`Battery*`) | Sim | **Implementado v1** |
| **GameMode Plugin** | Atalho físico **F9 / G-Key** e Stealth | Win32 `RawInput` (`RIDEV_INPUTSINK`) `VK_F17=128`, `VK_F20=131`, filtro `VK_LWIN (91) < 200 ms` | Sim | **Implementado v1** |
| **Performance Presets** | Perfis automáticos por jogo (AC vs DC) | Monitor de processos + troca automática de perfil térmico | Sim | **Implementado v1** (ToolHelp32) |
| **Performance (OC)** | **GPU Clock / Memory Offset** (RTX 4050) | `nvapi64.dll`: `NvAPI_GPU_SetPstates20` (`PState P0`, `Graphics`/`Memory` `freqDelta_kHz = offset * 1000`) | **Sim** (`overclockable: true`, `GpuPowerDisabled: true`) | **Implementado v2** (sob demanda em CLI/UI) |
| **Performance (OC)** | GPU Power / Thermal Limit | `NvAPI_GPU_ClientPowerPoliciesSetStatus` / `ClientThermalPoliciesSetStatus` | Não (`GpuPowerDisabled: true`) | **Não suportado no AC16250** |
| **Performance (OC)** | CPU Overclocking / XMP Memória | `IntelOverclockingSDK` / `BIOSOCControl` / `MemoryOCControl` | Não (`Core 5 210H` bloqueado, `memory_overclockable: false`) | **Não suportado no AC16250** |
| **BIOS Extras (WMI)** | Failsafe flag / OC Report | `Return_OverclockingReport`, `Clear_OCFailSafeFlag` | Apenas se OC ativo | **Não necessário (sem CPU OC)** |
| **BIOS Extras (WMI)** | Touchpad Backlight / Boot Sound / Chassis Color | `TouchpadBacklightStatus`, `SystemSoundBootupAnimationStatus`, `ReadChassisColor`, `ReadPlatformProperties` | Parcial (depende da BIOS) | **Implementado v2** |
| **Performance (GPU)** | Telemetria GPU (temp, uso, clock, watts) | `nvml.dll` (`nvmlDeviceGetTemperature`, `UtilizationRates`, `ClockInfo`, `PowerUsage`) | Sim | **Implementado v1** (sob demanda em CLI/UI) |
| **FX (`0x0E0C`)** | Iluminação do teclado do `AC16250` | Plugin `FX.DCF.Plugin.Dell.0x0E0C.2025.Device.dll` (`US_US_0E0C_StdKB_Plugin` — teclado padrão sem ELC RGB interno; controlado por BIOS `Fn+F7`) | **Sem RGB interno** (sem MCU `VID_187C`) | **Não aplicável ao hardware** |
| **FX (`PID0x531` / `0x561`)** | AlienFX ELC RGB (`Normal`, `Pulse`, `Morph`, `RainbowWave`, `SetDimLevel`) | `AWCC.FX.API.Core.dll` (28 P/Invokes `hid.dll`/`setupapi.dll`) + `AFX_CMD` (`0x20..=0x28`, `0xFF`, pacotes HID `34` bytes) | Apenas em periféricos externos Dell/Alienware (`Dell.Gaming.Peripherals`) | **Implementado v2** (detecção + cor/brilho `VID_187C`) |
| **FX (`LampArray`)** | Windows Dynamic Lighting (`LampArray`) | `AWCC.FX.LampArray.Win32.dll` (0 P/Invokes, estado JSON para integração Win11) | N/A sem dispositivo LampArray | **Não aplicável** |
| **GameLibrary** | Scanner automático de jogos instalados | 10 provedores: `Steam`, `Epic`, `GOG`, `EA`, `Origin`, `BattleNet`, `Uplay`, `Windows/Xbox`, `Predefined` | Sim (para sugerir `.exe` na UI) | **Implementado v2** (scanner CLI/UI na aba Perfis) |
| **PerformanceOverlay** | HUD flutuante in-game (FPS/Temp/RPM) | `AWCCOverlay.dll` (4 P/Invokes `user32.dll`: `GetWindowLong`/`SetWindowLong`/`SetWindowPos` + WinUI) | Sim | **Implementado v2** (`auroracore-overlay.exe` Win32 click-through) |
| **Dolby** | Perfis de áudio Dolby Atmos | `Dolby.FrontEndPlugin.dll` (0 P/Invokes; wrapper UI para o app/serviço Dolby Atmos OEM) | Gerenciado pelo driver/app Dolby do Windows | **Descartado (redundante)** |
| **AlienwareArena** | Notícias/promoções Alienware Arena | `Arena.Api.dll` / `Arena.FrontEndPlugin.dll` | Bloat web | **Bloat descartado** |

---

## 2. Detalhes Técnicos Extraídos via REA para Futuras Expansões (v2)

### 2.1 GPU Clock / Memory Offset (`OCControl.Service.Overclocking`)
- **Biblioteca:** `nvapi64.dll` (driver NVIDIA).
- **Fluxo oficial (`ProfileManager_NvidiaGpuTuner.cs`):**
  1. Chamar `NvAPI_GPU_ClientPowerTopologyGetStatus` (ativa estado do controlador na GPU).
  2. Consultar faixa permitida via `NvAPI_GPU_GetPstates20` no `PStateId::P0` (`Graphics` e `Memory`, `freqDelta_kHz.valueRange.{min, max}`).
  3. Aplicar offset via `NvAPI_GPU_SetPstates20` enviando `freqDelta_kHz.value = offset_mhz * 1000`.
  4. Como `GpuPowerDisabled = true` no `AC16250`, **não** alterar power limit nem thermal limit.

### 2.2 AlienFX ELC (`AWCC.FX.API.Core.dll` + `PID0x531` / `PID0x561`)
- **Descoberta REA (`inspect-managed-native-boundaries`):** `AWCC.FX.API.Core.dll` declara 28 P/Invokes em `hid.dll` (`HidD_GetHidGuid`, `HidD_SetOutputReport`, `HidD_GetInputReport`, `HidD_SetFeature`, `HidD_GetFeature`, `HidP_GetCaps`), `setupapi.dll` e `kernel32.dll`.
- **Opcodes `AFX_CMD`:** `Get_Report=0x20`, `USER_Animation=0x21`, `POWER_Animation=0x22`, `START_Series=0x23`, `ADD_Action=0x24`, `SET_EVENT=0x25`, `SET_DIM=0x26`, `SET_COLOR=0x27`, `RESET=0x28`, `ERASE_SPI_FLASH=0xFF` (pacotes de `34` bytes).
- **Observação no `AC16250`:** O chassi `0x0E0C` usa `US_US_0E0C_StdKB_Plugin` (sem controlador ELC RGB interno no barramento HID), portanto esse protocolo só é necessário caso conecte mouse/teclado externo Dell/Alienware.

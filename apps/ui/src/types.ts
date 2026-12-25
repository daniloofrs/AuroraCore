import type { CurvePoint } from "./curveMath";

export type ThermalMode =
  | "custom"
  | "quiet"
  | "balanced"
  | "performance"
  | "full_speed"
  | "ustt_balanced"
  | "ustt_performance"
  | "ustt_cool"
  | "ustt_quiet"
  | "ustt_full_speed"
  | "ustt_battery_saver"
  | "g_mode";

export type FanControlMode =
  | "auto"
  | { fixed: { percent: number } }
  | { curve: { points: CurvePoint[] } };

export interface FanConfigEntry {
  fan_id: number;
  sensor_id: number | null;
  mode: FanControlMode;
  hysteresis_percent: number;
}

export interface GameProfileRule {
  exe_name: string;
  thermal_mode: ThermalMode;
  dc_mode?: ThermalMode | null;
  g_mode: boolean;
  enabled: boolean;
}

export interface AuroraConfig {
  ac_default_mode: ThermalMode;
  dc_default_mode: ThermalMode;
  tcc_offset: number;
  intel_boost_enabled: boolean | null;
  mux_enabled: boolean | null;
  gpu_core_offset_mhz?: number;
  gpu_mem_offset_mhz?: number;
  touchpad_backlight_enabled?: boolean | null;
  boot_sound_enabled?: boolean | null;
  fans: FanConfigEntry[];
  game_rules: GameProfileRule[];
}

export interface FanReading {
  id: number;
  rpm: number;
  percent: number;
  effective_temp_c: number | null;
}

export interface SensorReading {
  id: number;
  temp_c: number;
}

export interface TccState {
  max_temp_c: number;
  max_offset_c: number;
  current_offset_c: number;
}

export interface PowerAdapterState {
  adapter_count: number;
  watts: number[];
  status: number;
}

export interface BatteryReport {
  design_capacity: number;
  full_charge_capacity: number;
  relative_state_of_charge: number;
  cycle_count: number;
  temperature_c: number | null;
  voltage_mv: number;
  design_voltage_mv: number;
  current_ma: number | null;
}

export interface GpuReport {
  name: string;
  temp_c: number;
  utilization_percent: number;
  graphics_clock_mhz: number;
  power_mw: number;
}

export interface GpuOcRange {
  min_mhz: number;
  max_mhz: number;
}

export interface GpuOcState {
  supported: boolean;
  core_offset_mhz: number;
  mem_offset_mhz: number;
  core_range: GpuOcRange;
  mem_range: GpuOcRange;
}

export interface BiosExtras {
  touchpad_backlight_enabled: boolean | null;
  boot_sound_enabled: boolean | null;
  chassis_color: number | null;
  platform_properties: number | null;
}

export type GameLauncher =
  | "steam"
  | "epic"
  | "gog"
  | "xbox"
  | "ea"
  | "battle_net"
  | "ubisoft";

export interface DiscoveredGame {
  name: string;
  exe_name: string;
  install_dir: string;
  launcher: GameLauncher;
}

export interface AlienFxDevice {
  vid: number;
  pid: number;
  path: string;
  product_name: string;
}

export interface HardwareSnapshot {
  cooling_type: "air" | "liquid" | "unknown";
  active_mode: ThermalMode | null;
  default_mode: ThermalMode | null;
  fans: FanReading[];
  sensors: SensorReading[];
  tcc: TccState | null;
  power: PowerAdapterState | null;
  battery: BatteryReport | null;
  gpu: GpuReport | null;
  mux_enabled: boolean | null;
  intel_boost_enabled: boolean | null;
  bios_extras?: BiosExtras | null;
}

export interface ServiceStatus {
  service_version: string;
  on_ac_power: boolean;
  active_mode: ThermalMode;
  g_mode_active: boolean;
  active_game: string | null;
  snapshot: HardwareSnapshot;
  config: AuroraConfig;
}

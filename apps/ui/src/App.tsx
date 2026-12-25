import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useState } from "react";
import { MetricRingGauge, SpeedGauge, TempGauge } from "./AwccGauges";
import { Card, Row, Select, Slider, Toggle } from "./controls";
import { FanCurveEditor } from "./FanCurveEditor";
import type {
  AlienFxDevice,
  DiscoveredGame,
  FanConfigEntry,
  GameProfileRule,
  GpuOcState,
  ServiceStatus,
  ThermalMode,
} from "./types";

type SectionId = "performance" | "games" | "alienfx" | "settings";
type PerfView = "thermal" | "performance";

const THERMAL_MODE_OPTIONS: readonly { value: ThermalMode; label: string }[] = [
  { value: "ustt_quiet", label: "Quiet" },
  { value: "ustt_balanced", label: "Balanced" },
  { value: "ustt_cool", label: "Cool" },
  { value: "ustt_performance", label: "Performance" },
  { value: "ustt_full_speed", label: "Full Speed" },
  { value: "custom", label: "Custom" },
];

const PRESET_BUTTONS: readonly { mode: ThermalMode; label: string }[] = [
  { mode: "ustt_quiet", label: "QUIET" },
  { mode: "ustt_balanced", label: "BALANCED" },
  { mode: "ustt_cool", label: "COOL" },
  { mode: "ustt_performance", label: "PERFORMANCE" },
  { mode: "ustt_full_speed", label: "FULL SPEED" },
  { mode: "custom", label: "CUSTOM" },
];

interface TempSample {
  cpu: number | null;
  gpu: number | null;
}

function buildSparklinePath(
  values: (number | null)[],
  width: number,
  height: number,
): string {
  const min = 30;
  const max = 100;
  let path = "";
  let penDown = false;
  for (let idx = 0; idx < values.length; idx++) {
    const val = values[idx];
    if (val === null) {
      penDown = false;
      continue;
    }
    const x =
      values.length === 1
        ? width
        : (idx / Math.max(1, values.length - 1)) * width;
    const clamped = Math.min(max, Math.max(min, val));
    const y = height - ((clamped - min) / (max - min)) * (height - 8) - 4;
    path += `${penDown ? " L" : path ? " M" : "M"} ${x.toFixed(1)} ${y.toFixed(1)}`;
    penDown = true;
  }
  return path.trim();
}

function AlienHeadIcon() {
  return (
    <svg width="20" height="22" viewBox="0 0 24 26" fill="none" stroke="currentColor" strokeWidth="1.5">
      <path d="M12 2C6.8 2 3.5 5.8 3.5 11.2c0 5.4 4.2 11.4 8.5 12.8 4.3-1.4 8.5-7.4 8.5-12.8C20.5 5.8 17.2 2 12 2Z" />
      <path d="M6.8 11.8c1.7.2 3.3 1.4 3.7 3.1-1.8.2-3.4-1-3.7-3.1ZM17.2 11.8c-1.7.2-3.3 1.4-3.7 3.1 1.8.2 3.4-1 3.7-3.1Z" fill="currentColor" />
    </svg>
  );
}

function FanMiniIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4">
      <circle cx="8" cy="8" r="1.8" />
      <path d="M8 2.2c1.6 0 2.2 1.6 1.3 2.9M13.8 8c0 1.6-1.6 2.2-2.9 1.3M8 13.8c-1.6 0-2.2-1.6-1.3-2.9M2.2 8c0-1.6 1.6-2.2 2.9-1.3" strokeLinecap="round" />
    </svg>
  );
}

function SlidersMiniIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4">
      <path d="M2 4h12M2 8h12M2 12h12" strokeLinecap="round" />
      <circle cx="5.5" cy="4" r="1.3" fill="#1b1b1f" />
      <circle cx="10.5" cy="8" r="1.3" fill="#1b1b1f" />
      <circle cx="6.5" cy="12" r="1.3" fill="#1b1b1f" />
    </svg>
  );
}

function RailIcon({ id }: { id: SectionId }) {
  switch (id) {
    case "performance":
      return (
        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5">
          <path d="M3.8 14.8A7.5 7.5 0 1 1 16.2 14.8" strokeLinecap="round" />
          <path d="M10 10.5l3.6-3.6" strokeLinecap="round" />
          <circle cx="10" cy="11" r="1.3" fill="currentColor" />
        </svg>
      );
    case "games":
      return (
        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5">
          <rect x="2.5" y="5.5" width="15" height="9" rx="4" />
          <path d="M6.8 8v4M4.8 10h4M13.2 8.7h.01M14.8 11.2h.01" strokeLinecap="round" />
        </svg>
      );
    case "alienfx":
      return (
        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5">
          <circle cx="10" cy="10" r="6.2" />
          <path d="M10 3.8v2.2M10 14v2.2M3.8 10H6M14 10h2.2" strokeLinecap="round" />
        </svg>
      );
    case "settings":
      return (
        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5">
          <circle cx="10" cy="10" r="2.5" />
          <path d="M10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M15.3 4.7l-1.4 1.4M6.1 13.9l-1.4 1.4" strokeLinecap="round" />
        </svg>
      );
  }
}

export function App() {
  const [section, setSection] = useState<SectionId>("performance");
  const [perfView, setPerfView] = useState<PerfView>("thermal");
  const [cpuAdvanced, setCpuAdvanced] = useState(false);
  const [gpuAdvanced, setGpuAdvanced] = useState(false);

  const [status, setStatus] = useState<ServiceStatus | null>(null);
  const [ipcError, setIpcError] = useState<string | null>(null);
  const [history, setHistory] = useState<TempSample[]>([]);

  const [newExe, setNewExe] = useState("");
  const [newMode, setNewMode] = useState<ThermalMode>("ustt_performance");
  const [newDcMode, setNewDcMode] = useState<ThermalMode>("ustt_cool");
  const [newGMode, setNewGMode] = useState(true);

  const [gpuOc, setGpuOc] = useState<GpuOcState | null>(null);
  const [gpuCoreDraft, setGpuCoreDraft] = useState(0);
  const [gpuMemDraft, setGpuMemDraft] = useState(0);

  const [discoveredGames, setDiscoveredGames] = useState<DiscoveredGame[]>([]);
  const [gamesScanned, setGamesScanned] = useState(false);

  const [fxDevices, setFxDevices] = useState<AlienFxDevice[]>([]);
  const [fxScanned, setFxScanned] = useState(false);
  const [fxColor, setFxColor] = useState("#d0142c");
  const [fxDim, setFxDim] = useState(100);

  const appWindow = getCurrentWindow();

  const refresh = useCallback(async () => {
    try {
      const next = await invoke<ServiceStatus>("get_status");
      setStatus(next);
      setIpcError(null);
      const cpuTemp =
        next.snapshot.sensors[0]?.temp_c ??
        next.snapshot.fans[0]?.effective_temp_c ??
        null;
      const gpuTemp =
        next.snapshot.gpu?.temp_c ??
        next.snapshot.sensors[1]?.temp_c ??
        null;
      setHistory((prev) => [...prev.slice(-59), { cpu: cpuTemp, gpu: gpuTemp }]);
    } catch (err) {
      setIpcError(String(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      void refresh();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  useEffect(() => {
    void (async () => {
      try {
        const state = await invoke<GpuOcState | null>("get_gpu_oc");
        setGpuOc(state);
        if (state) {
          setGpuCoreDraft(state.core_offset_mhz);
          setGpuMemDraft(state.mem_offset_mhz);
        }
      } catch {
        // Optional on-demand NvAPI probe
      }
    })();
  }, []);

  const runCommand = async (cmd: string, args?: Record<string, unknown>) => {
    try {
      await invoke(cmd, args);
      await refresh();
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const handleApplyGpuOc = async (core: number, mem: number) => {
    try {
      const updated = await invoke<GpuOcState>("set_gpu_oc", {
        coreOffsetMhz: core,
        memOffsetMhz: mem,
      });
      setGpuOc(updated);
      setGpuCoreDraft(updated.core_offset_mhz);
      setGpuMemDraft(updated.mem_offset_mhz);
      setIpcError(null);
      await refresh();
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const handleScanGames = async () => {
    try {
      const games = await invoke<DiscoveredGame[]>("scan_installed_games");
      setDiscoveredGames(games);
      setGamesScanned(true);
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const handleScanFx = async () => {
    try {
      const devs = await invoke<AlienFxDevice[]>("list_alienfx_devices");
      setFxDevices(devs);
      setFxScanned(true);
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const handleApplyFxColor = async (hex: string) => {
    setFxColor(hex);
    const clean = hex.replace("#", "");
    if (clean.length !== 6) return;
    const r = Number.parseInt(clean.slice(0, 2), 16);
    const g = Number.parseInt(clean.slice(2, 4), 16);
    const b = Number.parseInt(clean.slice(4, 6), 16);
    try {
      await invoke("set_alienfx_color", { r, g, b });
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const handleAddGameRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newExe.trim();
    if (!trimmed) return;
    const rule: GameProfileRule = {
      exe_name: trimmed,
      thermal_mode: newMode,
      dc_mode: newDcMode,
      g_mode: newGMode,
      enabled: true,
    };
    setNewExe("");
    await runCommand("upsert_game_rule", { rule });
  };

  const fan50 =
    status?.snapshot.fans.find((f) => f.id === 50) ?? status?.snapshot.fans[0];
  const fan51 =
    status?.snapshot.fans.find((f) => f.id === 51) ?? status?.snapshot.fans[1];
  const fan50Cfg = status?.config.fans.find((f) => f.fan_id === 50);
  const fan51Cfg = status?.config.fans.find((f) => f.fan_id === 51);

  const cpuTemp =
    status?.snapshot.sensors[0]?.temp_c ?? fan50?.effective_temp_c ?? null;
  const gpuTemp =
    status?.snapshot.gpu?.temp_c ?? status?.snapshot.sensors[1]?.temp_c ?? null;
  const gpuReport = status?.snapshot.gpu ?? null;
  const tccLimit = status?.snapshot.tcc
    ? status.snapshot.tcc.max_temp_c - status.snapshot.tcc.current_offset_c
    : null;

  const breadcrumb =
    section === "performance"
      ? ["PERFORMANCE", perfView === "thermal" ? "SYSTEM" : "TUNING"]
      : section === "games"
        ? ["GAME LIBRARY", "PROFILES"]
        : section === "alienfx"
          ? ["ALIENFX", "PERIPHERALS"]
          : ["SYSTEM", "SETTINGS"];

  return (
    <div className="awcc-shell">
      <div className="awcc-corner-brand" data-tauri-drag-region>
        <AlienHeadIcon />
      </div>

      <header className="awcc-topbar" data-tauri-drag-region>
        <div className="awcc-breadcrumb" data-tauri-drag-region>
          <span>{breadcrumb[0]}</span>
          <span className="awcc-breadcrumb-sep">|</span>
          <span className="awcc-breadcrumb-sub">{breadcrumb[1]}</span>
        </div>

        <div className="awcc-win-controls">
          <button
            type="button"
            className="awcc-win-btn"
            aria-label="Minimizar"
            onClick={() => void appWindow.minimize()}
          >
            <svg width="10" height="10" viewBox="0 0 10 10">
              <path d="M1 5h8" stroke="currentColor" strokeWidth="1.1" />
            </svg>
          </button>
          <button
            type="button"
            className="awcc-win-btn"
            aria-label="Maximizar"
            onClick={() => void appWindow.toggleMaximize()}
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
              <rect x="1.5" y="1.5" width="7" height="7" stroke="currentColor" strokeWidth="1.1" />
            </svg>
          </button>
          <button
            type="button"
            className="awcc-win-btn awcc-win-btn-close"
            aria-label="Fechar"
            onClick={() => void appWindow.close()}
          >
            <svg width="10" height="10" viewBox="0 0 10 10">
              <path d="M1.5 1.5l7 7M8.5 1.5l-7 7" stroke="currentColor" strokeWidth="1.15" />
            </svg>
          </button>
        </div>
      </header>

      <aside className="awcc-rail">
        <div className="awcc-rail-group">
          <button
            type="button"
            className="awcc-rail-btn"
            title="Performance & Thermal"
            aria-label="Performance & Thermal"
            aria-current={section === "performance" ? "page" : undefined}
            onClick={() => setSection("performance")}
          >
            <RailIcon id="performance" />
          </button>
          <button
            type="button"
            className="awcc-rail-btn"
            title="Perfis por Jogo"
            aria-label="Perfis por Jogo"
            aria-current={section === "games" ? "page" : undefined}
            onClick={() => setSection("games")}
          >
            <RailIcon id="games" />
          </button>
          <button
            type="button"
            className="awcc-rail-btn"
            title="AlienFX"
            aria-label="AlienFX"
            aria-current={section === "alienfx" ? "page" : undefined}
            onClick={() => setSection("alienfx")}
          >
            <RailIcon id="alienfx" />
          </button>
        </div>

        <div className="awcc-rail-group">
          <div
            className="awcc-rail-status"
            title={status ? `AuroraCore v${status.service_version} ativo` : "Serviço offline"}
          >
            <span className="status-dot" data-online={status !== null} />
          </div>
          <button
            type="button"
            className="awcc-rail-btn"
            title="Configurações & Sistema"
            aria-label="Configurações & Sistema"
            aria-current={section === "settings" ? "page" : undefined}
            onClick={() => setSection("settings")}
          >
            <RailIcon id="settings" />
          </button>
        </div>
      </aside>

      <main className="awcc-stage">
        {ipcError ? (
          <div className="notice-banner" role="alert">
            <span>Sem conexão com o serviço AuroraCore: {ipcError}</span>
            <button type="button" className="push" onClick={() => void refresh()}>
              Tentar novamente
            </button>
          </div>
        ) : null}

        {section === "performance" ? (
          <>
            <div className="awcc-preset-bar">
              <div className="awcc-presets">
                {PRESET_BUTTONS.map((btn) => {
                  const active =
                    !status?.g_mode_active && status?.active_mode === btn.mode;
                  return (
                    <button
                      key={btn.mode}
                      type="button"
                      className="awcc-preset-btn"
                      data-active={active}
                      disabled={!status}
                      onClick={() =>
                        void runCommand("set_thermal_mode", { mode: btn.mode })
                      }
                    >
                      {btn.label}
                    </button>
                  );
                })}
                <button
                  type="button"
                  className="awcc-preset-btn"
                  data-active={Boolean(status?.g_mode_active)}
                  disabled={!status}
                  onClick={() => void runCommand("toggle_gmode")}
                >
                  G-MODE (F9)
                </button>
              </div>

              <div className="awcc-spec-pill">
                <span>
                  {status ? (status.on_ac_power ? "AC" : "BATERIA") : "—"}
                </span>
                <span>·</span>
                <span>
                  {status?.active_game ? status.active_game : "IDLE"}
                </span>
              </div>
            </div>

            {perfView === "thermal" ? (
              <section className="awcc-zones-grid" aria-label="Zonas Térmicas">
                <div className="awcc-zone-col">
                  <div className="awcc-zone-header">
                    <span className="awcc-zone-title">
                      <FanMiniIcon />
                      <span>CPU ZONE (FAN 50)</span>
                    </span>
                    <button
                      type="button"
                      className="awcc-adv-btn"
                      onClick={() => setCpuAdvanced((v) => !v)}
                    >
                      <SlidersMiniIcon />
                      <span>{cpuAdvanced ? "GAUGES" : "ADVANCED VIEW"}</span>
                    </button>
                  </div>

                  {cpuAdvanced ? (
                    <div className="awcc-zone-advanced">
                      <FanCurveEditor
                        fanId={50}
                        label="CPU"
                        reading={fan50}
                        entry={fan50Cfg}
                        disabled={!status}
                        onSave={(entry: FanConfigEntry) =>
                          void runCommand("set_fan_config", { entry })
                        }
                      />
                    </div>
                  ) : (
                    <div className="awcc-zone-body">
                      <TempGauge value={cpuTemp} zoneLabel="CPU" />
                      <SpeedGauge
                        percent={fan50?.percent ?? null}
                        rpm={fan50?.rpm ?? null}
                        zoneLabel="CPU"
                      />
                    </div>
                  )}
                </div>

                <div className="awcc-zone-col">
                  <div className="awcc-zone-header">
                    <span className="awcc-zone-title">
                      <FanMiniIcon />
                      <span>GPU ZONE (FAN 51)</span>
                    </span>
                    <button
                      type="button"
                      className="awcc-adv-btn"
                      onClick={() => setGpuAdvanced((v) => !v)}
                    >
                      <SlidersMiniIcon />
                      <span>{gpuAdvanced ? "GAUGES" : "ADVANCED VIEW"}</span>
                    </button>
                  </div>

                  {gpuAdvanced ? (
                    <div className="awcc-zone-advanced">
                      <FanCurveEditor
                        fanId={51}
                        label="GPU"
                        reading={fan51}
                        entry={fan51Cfg}
                        disabled={!status}
                        onSave={(entry: FanConfigEntry) =>
                          void runCommand("set_fan_config", { entry })
                        }
                      />
                    </div>
                  ) : (
                    <div className="awcc-zone-body">
                      <TempGauge value={gpuTemp} zoneLabel="GPU" />
                      <SpeedGauge
                        percent={fan51?.percent ?? null}
                        rpm={fan51?.rpm ?? null}
                        zoneLabel="GPU"
                      />
                    </div>
                  )}
                </div>

                <div className="awcc-zone-col">
                  <div className="awcc-zone-header">
                    <span className="awcc-zone-title">
                      <FanMiniIcon />
                      <span>RTX 4050 · TCC</span>
                    </span>
                    <button
                      type="button"
                      className="awcc-adv-btn"
                      onClick={() => setPerfView("performance")}
                    >
                      <SlidersMiniIcon />
                      <span>TUNING</span>
                    </button>
                  </div>

                  <div className="awcc-zone-body">
                    <MetricRingGauge
                      value={gpuReport ? gpuReport.utilization_percent : null}
                      max={100}
                      unit="%"
                      accent="#38bdf8"
                      zoneLabel="GPU LOAD"
                      subLabel="RTX 4050"
                      footerText={
                        gpuReport
                          ? `${gpuReport.graphics_clock_mhz} MHz · ${(gpuReport.power_mw / 1000).toFixed(1)} W`
                          : "NVML INDISPONÍVEL"
                      }
                    />
                    <MetricRingGauge
                      value={tccLimit}
                      max={status?.snapshot.tcc?.max_temp_c ?? 100}
                      unit="°C"
                      accent="#f97316"
                      zoneLabel="TJMAX CAP"
                      subLabel="TCC OFFSET"
                      footerText={
                        status?.snapshot.tcc
                          ? `OFFSET -${status.snapshot.tcc.current_offset_c} °C`
                          : "TCC"
                      }
                    />
                  </div>
                </div>
              </section>
            ) : (
              <div className="awcc-stack">
                <Card title="Histórico Térmico (60 s)">
                  <div className="sparkline-wrap">
                    <div className="sparkline-header">
                      <span>Monitoramento em tempo real</span>
                      <span>Vermelho: CPU · Verde: GPU</span>
                    </div>
                    <svg className="sparkline-svg" viewBox="0 0 520 76" preserveAspectRatio="none">
                      <line x1="0" y1="38" x2="520" y2="38" stroke="var(--line)" strokeDasharray="3 3" />
                      <path
                        d={buildSparklinePath(history.map((h) => h.cpu), 520, 76)}
                        fill="none"
                        stroke="var(--accent)"
                        strokeWidth="2"
                        strokeLinecap="round"
                      />
                      <path
                        d={buildSparklinePath(history.map((h) => h.gpu), 520, 76)}
                        fill="none"
                        stroke="#22c55e"
                        strokeWidth="2"
                        strokeLinecap="round"
                      />
                    </svg>
                  </div>
                </Card>

                <Card title="Controle Térmico e Silício">
                  <Row
                    label="TCC Offset (Limite de Temperatura)"
                    hint={`Reduz o limite TjMax em 0 a ${status?.snapshot.tcc?.max_offset_c ?? 25} °C`}
                  >
                    <Slider
                      label="TCC Offset"
                      min={0}
                      max={status?.snapshot.tcc?.max_offset_c ?? 25}
                      unit="°C"
                      value={status?.config.tcc_offset ?? 0}
                      disabled={!status}
                      onChange={(offset) => void runCommand("set_tcc_offset", { offset })}
                    />
                  </Row>
                  <Row
                    label="Intel Turbo Boost"
                    hint="Permite clocks acima da frequência base sob demanda"
                  >
                    <Toggle
                      label="Intel Turbo Boost"
                      checked={
                        status?.snapshot.intel_boost_enabled ??
                        status?.config.intel_boost_enabled ??
                        undefined
                      }
                      disabled={!status}
                      onChange={(enabled) => void runCommand("set_intel_boost", { enabled })}
                    />
                  </Row>
                  <Row
                    label="MUX Switch (GPU Dedicada)"
                    hint="Direciona saída de vídeo para a GPU dedicada (pode exigir reinício)"
                  >
                    <Toggle
                      label="MUX Switch"
                      checked={
                        status?.snapshot.mux_enabled ??
                        status?.config.mux_enabled ??
                        undefined
                      }
                      disabled={!status}
                      onChange={(enabled) => void runCommand("set_mux_switch", { enabled })}
                    />
                  </Row>
                </Card>

                <Card title="Overclock de GPU (RTX / NvAPI)">
                  {gpuOc && gpuOc.supported ? (
                    <>
                      <Row
                        label="Core Clock Offset"
                        hint={`PState P0 Graphics (${gpuOc.core_range.min_mhz} a +${gpuOc.core_range.max_mhz} MHz)`}
                      >
                        <Slider
                          label="Core Clock Offset"
                          min={gpuOc.core_range.min_mhz}
                          max={gpuOc.core_range.max_mhz}
                          unit="MHz"
                          value={gpuCoreDraft}
                          disabled={!status}
                          onChange={setGpuCoreDraft}
                        />
                      </Row>
                      <Row
                        label="Memory Clock Offset"
                        hint={`PState P0 Memory (${gpuOc.mem_range.min_mhz} a +${gpuOc.mem_range.max_mhz} MHz)`}
                      >
                        <Slider
                          label="Memory Clock Offset"
                          min={gpuOc.mem_range.min_mhz}
                          max={gpuOc.mem_range.max_mhz}
                          unit="MHz"
                          value={gpuMemDraft}
                          disabled={!status}
                          onChange={setGpuMemDraft}
                        />
                      </Row>
                      <Row
                        label="Aplicar Offsets"
                        hint="Power/Thermal Limit travados pelo VBIOS (GpuPowerDisabled)"
                      >
                        <div className="push-group">
                          <button
                            type="button"
                            className="push push-primary"
                            disabled={!status}
                            onClick={() => void handleApplyGpuOc(gpuCoreDraft, gpuMemDraft)}
                          >
                            Aplicar
                          </button>
                          <button
                            type="button"
                            className="push"
                            disabled={!status}
                            onClick={() => void handleApplyGpuOc(0, 0)}
                          >
                            Resetar (0 MHz)
                          </button>
                        </div>
                      </Row>
                    </>
                  ) : (
                    <Row
                      label="NvAPI indisponível"
                      hint="nvapi64.dll não reportou faixas editáveis de PState P0."
                    >
                      <span className="mono">—</span>
                    </Row>
                  )}
                </Card>

                <Card title="Fonte AC & Bateria">
                  <Row label="Adaptador AC" hint="Telemetria de potência via WMI">
                    <span className="mono">
                      {status?.snapshot.power && status.snapshot.power.watts.length > 0
                        ? `${status.snapshot.power.watts.join(" + ")} W`
                        : status?.on_ac_power
                          ? "Conectado"
                          : "Desconectado"}
                    </span>
                  </Row>
                  <Row
                    label="Estado da Bateria"
                    hint={
                      status?.snapshot.battery
                        ? `Ciclos: ${status.snapshot.battery.cycle_count} · Tensão: ${status.snapshot.battery.voltage_mv} mV`
                        : "Sem leitura DDVWmiMethodFunction"
                    }
                  >
                    <span className="mono">
                      {status?.snapshot.battery
                        ? `${status.snapshot.battery.relative_state_of_charge}%`
                        : "—"}
                    </span>
                  </Row>
                </Card>
              </div>
            )}

            <div className="awcc-bottom-bar">
              <button
                type="button"
                className="awcc-mode-switch"
                aria-label="Alternar entre Performance e Thermal"
                onClick={() =>
                  setPerfView((v) => (v === "thermal" ? "performance" : "thermal"))
                }
              >
                <span
                  className="awcc-mode-label"
                  data-active={perfView === "performance"}
                >
                  PERFORMANCE
                </span>
                <span
                  className="awcc-switch-pill"
                  data-side={perfView === "thermal" ? "right" : "left"}
                >
                  <span className="awcc-switch-thumb" />
                </span>
                <span
                  className="awcc-mode-label"
                  data-active={perfView === "thermal"}
                >
                  THERMAL
                </span>
              </button>
            </div>
          </>
        ) : null}

        {section === "games" ? (
          <div className="awcc-stack">
            <Card title="Adicionar Regra por Executável">
              <form
                className="row"
                style={{ flexWrap: "wrap" }}
                onSubmit={(e) => void handleAddGameRule(e)}
              >
                <input
                  className="text-input"
                  type="text"
                  placeholder="ex.: Cyberpunk2077.exe"
                  aria-label="Nome do executável"
                  value={newExe}
                  onChange={(e) => setNewExe(e.target.value)}
                />
                <Select
                  label="Perfil AC do jogo"
                  value={newMode}
                  options={THERMAL_MODE_OPTIONS}
                  onChange={setNewMode}
                />
                <Select
                  label="Perfil DC do jogo"
                  value={newDcMode}
                  options={THERMAL_MODE_OPTIONS}
                  onChange={setNewDcMode}
                />
                <label className="push-group" style={{ fontSize: "12px" }}>
                  <input
                    type="checkbox"
                    checked={newGMode}
                    onChange={(e) => setNewGMode(e.target.checked)}
                  />
                  <span>G-Mode</span>
                </label>
                <button
                  type="submit"
                  className="push push-primary"
                  disabled={!status || !newExe.trim()}
                >
                  Adicionar
                </button>
              </form>
            </Card>

            <Card title="Jogos Instalados (Scanner Automático)">
              <Row
                label="Detectar jogos Steam / Epic / GOG / Xbox"
                hint="Preenche o campo .exe acima com um clique"
              >
                <button
                  type="button"
                  className="push"
                  onClick={() => void handleScanGames()}
                >
                  Escanear jogos
                </button>
              </Row>
              {gamesScanned && discoveredGames.length === 0 ? (
                <Row
                  label="Nenhum jogo encontrado"
                  hint="Verifique suas bibliotecas ou adicione o .exe manualmente."
                >
                  <span />
                </Row>
              ) : null}
              {discoveredGames.map((game) => (
                <Row
                  key={`${game.launcher}-${game.exe_name}`}
                  label={game.name}
                  hint={`${game.launcher.toUpperCase()} · ${game.exe_name}`}
                >
                  <button
                    type="button"
                    className="push"
                    onClick={() => setNewExe(game.exe_name)}
                  >
                    Usar
                  </button>
                </Row>
              ))}
            </Card>

            <Card title="Regras Ativas">
              {status && status.config.game_rules.length > 0 ? (
                status.config.game_rules.map((rule) => (
                  <Row
                    key={rule.exe_name}
                    label={rule.exe_name}
                    hint={`AC: ${rule.thermal_mode} · DC: ${rule.dc_mode ?? "auto"} · G-Mode: ${rule.g_mode ? "Sim" : "Não"}`}
                  >
                    <div className="push-group">
                      <Toggle
                        label={`Ativar regra ${rule.exe_name}`}
                        checked={rule.enabled}
                        onChange={(enabled) =>
                          void runCommand("upsert_game_rule", {
                            rule: { ...rule, enabled },
                          })
                        }
                      />
                      <button
                        type="button"
                        className="push push-danger"
                        onClick={() =>
                          void runCommand("remove_game_rule", {
                            exeName: rule.exe_name,
                          })
                        }
                      >
                        Remover
                      </button>
                    </div>
                  </Row>
                ))
              ) : (
                <Row
                  label="Nenhuma regra configurada"
                  hint="Adicione um .exe acima para alternar o perfil térmico automaticamente."
                >
                  <span />
                </Row>
              )}
            </Card>
          </div>
        ) : null}

        {section === "alienfx" ? (
          <div className="awcc-stack">
            <Card title="AlienFX (Periféricos Externos VID_187C)">
              <Row
                label="Detectar dispositivos AlienFX"
                hint="O AC16250 não possui MCU RGB interno (teclado branco via Fn+F7); útil para mouse/teclado Dell/Alienware"
              >
                <button
                  type="button"
                  className="push push-primary"
                  onClick={() => void handleScanFx()}
                >
                  Detectar AlienFX
                </button>
              </Row>
              {fxScanned && fxDevices.length === 0 ? (
                <Row
                  label="Nenhum periférico externo AlienFX (VID_187C) detectado"
                  hint="Conecte um periférico compatível ou use Fn+F7 para o teclado do notebook."
                >
                  <span />
                </Row>
              ) : null}
              {fxDevices.map((d) => (
                <Row
                  key={d.path}
                  label={d.product_name}
                  hint={`VID_${d.vid.toString(16).toUpperCase()} · PID_${d.pid.toString(16).toUpperCase()}`}
                >
                  <span className="mono">HID</span>
                </Row>
              ))}
              {fxDevices.length > 0 ? (
                <>
                  <Row label="Cor Estática" hint="AFX_CMD::SET_COLOR (0x27)">
                    <input
                      type="color"
                      aria-label="Cor AlienFX"
                      value={fxColor}
                      onChange={(e) => void handleApplyFxColor(e.target.value)}
                    />
                  </Row>
                  <Row label="Brilho AlienFX" hint="AFX_CMD::SET_DIM (0x26)">
                    <Slider
                      label="Brilho AlienFX"
                      min={0}
                      max={100}
                      unit="%"
                      value={fxDim}
                      onChange={(pct) => {
                        setFxDim(pct);
                        void invoke("set_alienfx_dim", { percent: pct });
                      }}
                    />
                  </Row>
                </>
              ) : null}
            </Card>
          </div>
        ) : null}

        {section === "settings" ? (
          <div className="awcc-stack">
            <Card title="Atalhos & Perfis Padrão">
              <Row
                label="Overlay HUD (In-Game)"
                hint="Janela Win32 click-through leve com CPU/GPU/RPM (0 MB quando fechada)"
              >
                <button
                  type="button"
                  className="push push-primary"
                  onClick={() => void invoke("toggle_overlay")}
                >
                  Alternar Overlay
                </button>
              </Row>
              <Row
                label="Tecla G-Mode (F9)"
                hint="Capturada pelo auroracore-tray via RawInput com filtro anti-autorepeat"
              >
                <span className="mono">F9</span>
              </Row>
              <Row
                label="Modo padrão na tomada (AC)"
                hint="Aplicado automaticamente ao conectar energia AC"
              >
                <Select
                  label="Modo padrão AC"
                  value={status?.config.ac_default_mode ?? "ustt_balanced"}
                  options={THERMAL_MODE_OPTIONS}
                  disabled={!status}
                  onChange={(mode) =>
                    void runCommand("set_default_mode", { ac: true, mode })
                  }
                />
              </Row>
              <Row
                label="Modo padrão na bateria (DC)"
                hint="Aplicado automaticamente ao operar na bateria"
              >
                <Select
                  label="Modo padrão DC"
                  value={status?.config.dc_default_mode ?? "ustt_quiet"}
                  options={THERMAL_MODE_OPTIONS}
                  disabled={!status}
                  onChange={(mode) =>
                    void runCommand("set_default_mode", { ac: false, mode })
                  }
                />
              </Row>
            </Card>

            <Card title="Extras da BIOS (WMI)">
              <Row
                label="Iluminação do Touchpad"
                hint="TouchpadBacklightStatus via AWCCWmiMethodFunction"
              >
                <Toggle
                  label="Iluminação do Touchpad"
                  checked={
                    status?.snapshot.bios_extras?.touchpad_backlight_enabled ??
                    status?.config.touchpad_backlight_enabled ??
                    undefined
                  }
                  disabled={
                    !status ||
                    status.snapshot.bios_extras?.touchpad_backlight_enabled === null
                  }
                  onChange={(enabled) =>
                    void runCommand("set_touchpad_backlight", { enabled })
                  }
                />
              </Row>
              <Row
                label="Som de Boot da BIOS"
                hint="SystemSoundBootupAnimationStatus via AWCCWmiMethodFunction"
              >
                <Toggle
                  label="Som de Boot"
                  checked={
                    status?.snapshot.bios_extras?.boot_sound_enabled ??
                    status?.config.boot_sound_enabled ??
                    undefined
                  }
                  disabled={
                    !status ||
                    status.snapshot.bios_extras?.boot_sound_enabled === null
                  }
                  onChange={(enabled) =>
                    void runCommand("set_boot_sound", { enabled })
                  }
                />
              </Row>
              {status?.snapshot.bios_extras?.chassis_color !== null &&
              status?.snapshot.bios_extras?.chassis_color !== undefined ? (
                <Row
                  label="Cor do Chassi / Plataforma"
                  hint="ReadChassisColor & ReadPlatformProperties"
                >
                  <span className="mono">
                    #{status.snapshot.bios_extras.chassis_color} · 0x
                    {(status.snapshot.bios_extras.platform_properties ?? 0).toString(
                      16,
                    )}
                  </span>
                </Row>
              ) : null}
            </Card>

            <Card title="Arquitetura & Comunicação">
              <Row
                label="Named Pipe IPC"
                hint="Acesso zero-UAC via SDDL (AU read/write)"
              >
                <span className="mono">\\.\pipe\auroracore-ipc</span>
              </Row>
              <Row
                label="Serviço & Versão"
                hint="Fechar esta janela encerra o processo WebView2 completamente (0 MB)"
              >
                <span className="mono">
                  {status ? `v${status.service_version} · 0 MB idle` : "Offline"}
                </span>
              </Row>
            </Card>
          </div>
        ) : null}
      </main>
    </div>
  );
}

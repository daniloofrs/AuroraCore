import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useState } from "react";
import { Card, Row, Segmented, Select, Slider, Toggle } from "./controls";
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

type SectionId = "overview" | "fans" | "power" | "games" | "system";

const SECTIONS: readonly { id: SectionId; title: string }[] = [
  { id: "overview", title: "Visão Geral" },
  { id: "fans", title: "Curvas de Fan" },
  { id: "power", title: "Energia & TCC" },
  { id: "games", title: "Perfis por Jogo" },
  { id: "system", title: "Atalhos & Sistema" },
];

const THERMAL_MODE_OPTIONS: readonly { value: ThermalMode; label: string }[] = [
  { value: "ustt_quiet", label: "Silencioso" },
  { value: "ustt_balanced", label: "Equilibrado" },
  { value: "ustt_cool", label: "Frio" },
  { value: "ustt_performance", label: "Desempenho" },
  { value: "ustt_full_speed", label: "Máximo" },
  { value: "custom", label: "Manual" },
];

const DEFAULT_MODE_SELECT_OPTIONS: readonly { value: ThermalMode; label: string }[] = [
  { value: "ustt_quiet", label: "Silencioso" },
  { value: "ustt_balanced", label: "Equilibrado" },
  { value: "ustt_cool", label: "Frio" },
  { value: "ustt_performance", label: "Desempenho" },
  { value: "ustt_full_speed", label: "Máximo" },
  { value: "custom", label: "Manual" },
];

interface TempSample {
  cpu: number | null;
  gpu: number | null;
}

function SectionIcon({ id }: { id: SectionId }) {
  switch (id) {
    case "overview":
      return (
        <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
          <rect x="2" y="2.5" width="5" height="5" rx="1.2" />
          <rect x="9" y="2.5" width="5" height="5" rx="1.2" />
          <rect x="2" y="9" width="5" height="5" rx="1.2" />
          <rect x="9" y="9" width="5" height="5" rx="1.2" />
        </svg>
      );
    case "fans":
      return (
        <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
          <circle cx="8" cy="8" r="2" />
          <path d="M8 2c1.8 0 2.5 1.8 1.5 3.3M14 8c0 1.8-1.8 2.5-3.3 1.5M8 14c-1.8 0-2.5-1.8-1.5-3.3M2 8c0-1.8 1.8-2.5 3.3-1.5" strokeLinecap="round" />
        </svg>
      );
    case "power":
      return (
        <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
          <path d="M9 1.8 4.2 8.5H8l-1 5.7 4.8-6.7H8L9 1.8Z" strokeLinejoin="round" />
        </svg>
      );
    case "games":
      return (
        <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
          <rect x="2" y="4.5" width="12" height="7" rx="3" />
          <path d="M5.5 6.5v3M4 8h3M10.5 7.2h.01M12 8.8h.01" strokeLinecap="round" />
        </svg>
      );
    case "system":
      return (
        <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
          <circle cx="8" cy="8" r="2.2" />
          <path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1" strokeLinecap="round" />
        </svg>
      );
  }
}

function buildSparklinePath(values: (number | null)[], width: number, height: number): string {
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
    const x = values.length === 1 ? width : (idx / Math.max(1, values.length - 1)) * width;
    const clamped = Math.min(max, Math.max(min, val));
    const y = height - ((clamped - min) / (max - min)) * (height - 8) - 4;
    path += `${penDown ? " L" : (path ? " M" : "M")} ${x.toFixed(1)} ${y.toFixed(1)}`;
    penDown = true;
  }
  return path.trim();
}

export function App() {
  const [section, setSection] = useState<SectionId>("overview");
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
  const [fxColor, setFxColor] = useState("#38bdf8");
  const [fxDim, setFxDim] = useState(100);

  const appWindow = getCurrentWindow();

  const refresh = useCallback(async () => {
    try {
      const next = await invoke<ServiceStatus>("get_status");
      setStatus(next);
      setIpcError(null);
      const cpuTemp = next.snapshot.sensors[0]?.temp_c ?? next.snapshot.fans[0]?.effective_temp_c ?? null;
      const gpuTemp = next.snapshot.gpu?.temp_c ?? next.snapshot.sensors[1]?.temp_c ?? null;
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

  const runCommand = async (cmd: string, args?: Record<string, unknown>) => {
    try {
      await invoke(cmd, args);
      await refresh();
    } catch (err) {
      setIpcError(String(err));
    }
  };

  const fan50 = status?.snapshot.fans.find((f) => f.id === 50) ?? status?.snapshot.fans[0];
  const fan51 = status?.snapshot.fans.find((f) => f.id === 51) ?? status?.snapshot.fans[1];
  const fan50Cfg = status?.config.fans.find((f) => f.fan_id === 50);
  const fan51Cfg = status?.config.fans.find((f) => f.fan_id === 51);

  const cpuTemp = status?.snapshot.sensors[0]?.temp_c ?? fan50?.effective_temp_c ?? null;
  const gpuTemp = status?.snapshot.gpu?.temp_c ?? status?.snapshot.sensors[1]?.temp_c ?? null;

  const activeTitle = SECTIONS.find((s) => s.id === section)?.title ?? "AuroraCore";
  const segmentedMode: ThermalMode =
    status && THERMAL_MODE_OPTIONS.some((o) => o.value === status.active_mode)
      ? status.active_mode
      : "ustt_balanced";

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

  return (
    <div className="window">
      <div className="traffic">
        <button
          type="button"
          className="light light-close"
          aria-label="Fechar"
          onClick={() => void appWindow.close()}
        >
          <svg viewBox="0 0 12 12" className="light-icon" aria-hidden="true">
            <path d="M 3.5 3.5 L 8.5 8.5 M 8.5 3.5 L 3.5 8.5" stroke="#4c0002" strokeWidth="1.2" strokeLinecap="round" />
          </svg>
        </button>
        <button
          type="button"
          className="light light-minimize"
          aria-label="Minimizar"
          onClick={() => void appWindow.minimize()}
        >
          <svg viewBox="0 0 12 12" className="light-icon" aria-hidden="true">
            <path d="M 2.5 6 L 9.5 6" stroke="#995700" strokeWidth="1.3" strokeLinecap="round" />
          </svg>
        </button>
        <button
          type="button"
          className="light light-zoom"
          aria-label="Maximizar"
          onClick={() => void appWindow.toggleMaximize()}
        >
          <svg viewBox="0 0 12 12" className="light-icon" aria-hidden="true">
            <path d="M 9.5 2.5 L 9.5 6.5 L 5.5 2.5 Z M 2.5 9.5 L 2.5 5.5 L 6.5 9.5 Z" fill="#006500" />
          </svg>
        </button>
      </div>

      <aside className="sidebar" data-tauri-drag-region>
        <nav>
          {SECTIONS.map((item) => (
            <button
              key={item.id}
              type="button"
              className="nav-item"
              aria-current={section === item.id ? "page" : undefined}
              onClick={() => setSection(item.id)}
            >
              <SectionIcon id={item.id} />
              <span>{item.title}</span>
            </button>
          ))}
        </nav>

        <footer className="sidebar-footer">
          <div className="status-pill">
            <span className="status-dot" data-online={status !== null} />
            <span>{status ? "Serviço ativo" : "Serviço offline"}</span>
          </div>
          <div className="sidebar-version">
            <span>AuroraCore</span>
            <span>{status ? `v${status.service_version}` : "—"}</span>
          </div>
          <div className="sidebar-signature">0 MB em idle ao fechar</div>
        </footer>
      </aside>

      <main className="content">
        <header className="content-title" data-tauri-drag-region>
          {activeTitle}
        </header>

        <div className="content-body">
          {ipcError ? (
            <div className="notice-banner" role="alert">
              <span>Sem conexão com o serviço AuroraCore: {ipcError}</span>
              <button type="button" className="push" onClick={() => void refresh()}>
                Tentar novamente
              </button>
            </div>
          ) : null}

          {section === "overview" ? (
            <>
              <Card title="Telemetria em Tempo Real">
                <div className="metrics-grid">
                  <div className="metric-box">
                    <div className="metric-label">CPU</div>
                    <div className="metric-value">{cpuTemp !== null ? `${cpuTemp} °C` : "—"}</div>
                    <div className="metric-sub">
                      Fan 50: {fan50 ? `${fan50.rpm} RPM (${fan50.percent}%)` : "—"}
                    </div>
                  </div>
                  <div className="metric-box">
                    <div className="metric-label">GPU</div>
                    <div className="metric-value">{gpuTemp !== null ? `${gpuTemp} °C` : "—"}</div>
                    <div className="metric-sub">
                      Fan 51: {fan51 ? `${fan51.rpm} RPM (${fan51.percent}%)` : "—"}
                    </div>
                  </div>
                  <div className="metric-box">
                    <div className="metric-label">Alimentação & Perfil</div>
                    <div className="metric-value">
                      {status ? (status.on_ac_power ? "AC" : "Bateria") : "—"}
                    </div>
                    <div className="metric-sub">
                      {status?.active_game ? `Jogo: ${status.active_game}` : "Sem jogo detectado"}
                    </div>
                  </div>
                </div>
                <div className="sparkline-wrap">
                  <div className="sparkline-header">
                    <span>Histórico térmico (60 s)</span>
                    <span>Azul: CPU · Verde: GPU</span>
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
                      stroke="#34c759"
                      strokeWidth="2"
                      strokeLinecap="round"
                    />
                  </svg>
                </div>
              </Card>

              <Card title="Perfil Térmico">
                <Row label="Modo ativo" hint="Aplicado via AWCCWmiMethodFunction" stacked>
                  <Segmented
                    label="Modo térmico ativo"
                    value={segmentedMode}
                    options={THERMAL_MODE_OPTIONS}
                    onChange={(mode) => void runCommand("set_thermal_mode", { mode })}
                  />
                </Row>
                <Row
                  label="G-Mode (Máximo Imediato)"
                  hint="Atalho global F9 · eleva ventilação ao máximo"
                >
                  <Toggle
                    label="G-Mode"
                    checked={status?.g_mode_active}
                    disabled={!status}
                    onChange={() => void runCommand("toggle_gmode")}
                  />
                </Row>
              </Card>
            </>
          ) : null}

          {section === "fans" ? (
            <>
              <FanCurveEditor
                fanId={50}
                label="CPU"
                reading={fan50}
                entry={fan50Cfg}
                disabled={!status}
                onSave={(entry: FanConfigEntry) => void runCommand("set_fan_config", { entry })}
              />
              <FanCurveEditor
                fanId={51}
                label="GPU"
                reading={fan51}
                entry={fan51Cfg}
                disabled={!status}
                onSave={(entry: FanConfigEntry) => void runCommand("set_fan_config", { entry })}
              />
            </>
          ) : null}

          {section === "power" ? (
            <>
              <Card title="Controle Térmico e Silício">
                <Row
                  label="TCC Offset (Limite de Temperatura)"
                  hint={`Reduz o limite TjMax em 0 a ${status?.snapshot.tcc?.max_offset_c ?? 25} °C para conter picos térmicos`}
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
                    checked={status?.snapshot.intel_boost_enabled ?? status?.config.intel_boost_enabled ?? undefined}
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
                    checked={status?.snapshot.mux_enabled ?? status?.config.mux_enabled ?? undefined}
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
            </>
          ) : null}

          {section === "games" ? (
            <>
              <Card title="Adicionar Regra por Executável">
                <form className="row" style={{ flexWrap: "wrap" }} onSubmit={(e) => void handleAddGameRule(e)}>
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
                  <button type="submit" className="push push-primary" disabled={!status || !newExe.trim()}>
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
                  <Row label="Nenhum jogo encontrado" hint="Verifique suas bibliotecas ou adicione o .exe manualmente.">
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
                            void runCommand("remove_game_rule", { exeName: rule.exe_name })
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
            </>
          ) : null}

          {section === "system" ? (
            <>
              <Card title="Atalhos & Perfis Padrão">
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
                    options={DEFAULT_MODE_SELECT_OPTIONS}
                    disabled={!status}
                    onChange={(mode) => void runCommand("set_default_mode", { ac: true, mode })}
                  />
                </Row>
                <Row
                  label="Modo padrão na bateria (DC)"
                  hint="Aplicado automaticamente ao operar na bateria"
                >
                  <Select
                    label="Modo padrão DC"
                    value={status?.config.dc_default_mode ?? "ustt_quiet"}
                    options={DEFAULT_MODE_SELECT_OPTIONS}
                    disabled={!status}
                    onChange={(mode) => void runCommand("set_default_mode", { ac: false, mode })}
                  />
                </Row>
                <Row
                  label="Overlay HUD (In-Game)"
                  hint="Janela Win32 click-through leve com CPU/GPU/RPM (0 MB quando fechada)"
                >
                  <button
                    type="button"
                    className="push"
                    onClick={() => void invoke("toggle_overlay")}
                  >
                    Alternar Overlay
                  </button>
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
                    disabled={!status || status.snapshot.bios_extras?.touchpad_backlight_enabled === null}
                    onChange={(enabled) => void runCommand("set_touchpad_backlight", { enabled })}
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
                    disabled={!status || status.snapshot.bios_extras?.boot_sound_enabled === null}
                    onChange={(enabled) => void runCommand("set_boot_sound", { enabled })}
                  />
                </Row>
                {status?.snapshot.bios_extras?.chassis_color !== null &&
                status?.snapshot.bios_extras?.chassis_color !== undefined ? (
                  <Row label="Cor do Chassi / Plataforma" hint="ReadChassisColor & ReadPlatformProperties">
                    <span className="mono">
                      #{status.snapshot.bios_extras.chassis_color} · 0x
                      {(status.snapshot.bios_extras.platform_properties ?? 0).toString(16)}
                    </span>
                  </Row>
                ) : null}
              </Card>

              <Card title="AlienFX (Periféricos Externos)">
                <Row
                  label="Dispositivos VID_187C"
                  hint="O AC16250 não possui MCU RGB interno; útil para mouse/teclado Dell/Alienware"
                >
                  <button type="button" className="push" onClick={() => void handleScanFx()}>
                    Detectar AlienFX
                  </button>
                </Row>
                {fxScanned && fxDevices.length === 0 ? (
                  <Row
                    label="Nenhum periférico externo AlienFX (VID_187C) detectado"
                    hint="Teclado padrão do AC16250 controlado via BIOS (Fn+F7)."
                  >
                    <span />
                  </Row>
                ) : null}
                {fxDevices.length > 0 ? (
                  <>
                    <Row label="Cor Estática" hint={`${fxDevices.length} dispositivo(s) conectado(s)`}>
                      <input
                        type="color"
                        aria-label="Cor AlienFX"
                        value={fxColor}
                        onChange={(e) => void handleApplyFxColor(e.target.value)}
                      />
                    </Row>
                    <Row label="Brilho AlienFX" hint="0 a 100%">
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

              <Card title="Arquitetura & Comunicação">
                <Row label="Named Pipe IPC" hint="Acesso zero-UAC via SDDL (AU read/write)">
                  <span className="mono">\\.\pipe\auroracore-ipc</span>
                </Row>
                <Row
                  label="Consumo em idle"
                  hint="Fechar esta janela encerra o processo WebView2 completamente (0 MB)"
                >
                  <span className="mono">0 MB</span>
                </Row>
              </Card>
            </>
          ) : null}
        </div>
      </main>
    </div>
  );
}

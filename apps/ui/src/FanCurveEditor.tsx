import { useEffect, useRef, useState } from "react";
import { clampDragPoint, interpolateCurve, type CurvePoint } from "./curveMath";
import { Card, Row, Segmented, Slider, SubRow } from "./controls";
import type { FanConfigEntry, FanControlMode, FanReading } from "./types";

const DEFAULT_CURVE: CurvePoint[] = [
  { temp_c: 40, percent: 20 },
  { temp_c: 60, percent: 45 },
  { temp_c: 75, percent: 75 },
  { temp_c: 88, percent: 100 },
];

const SVG_W = 540;
const SVG_H = 190;
const PAD_L = 36;
const PAD_R = 14;
const PAD_T = 14;
const PAD_B = 26;
const MIN_T = 20;
const MAX_T = 100;

function toSvgX(tempC: number): number {
  return PAD_L + ((tempC - MIN_T) / (MAX_T - MIN_T)) * (SVG_W - PAD_L - PAD_R);
}

function toSvgY(percent: number): number {
  return PAD_T + ((100 - percent) / 100) * (SVG_H - PAD_T - PAD_B);
}

function fromSvgCoords(clientX: number, clientY: number, rect: DOMRect): CurvePoint {
  const x = ((clientX - rect.left) / rect.width) * SVG_W;
  const y = ((clientY - rect.top) / rect.height) * SVG_H;
  const temp_c = MIN_T + ((x - PAD_L) / (SVG_W - PAD_L - PAD_R)) * (MAX_T - MIN_T);
  const percent = 100 - ((y - PAD_T) / (SVG_H - PAD_T - PAD_B)) * 100;
  return { temp_c, percent };
}

type ModeKind = "auto" | "fixed" | "curve";

function modeKindOf(mode: FanControlMode): ModeKind {
  if (mode === "auto") return "auto";
  if ("fixed" in mode) return "fixed";
  return "curve";
}

interface FanCurveEditorProps {
  fanId: number;
  label: string;
  reading?: FanReading;
  entry?: FanConfigEntry;
  disabled?: boolean;
  onSave: (entry: FanConfigEntry) => void;
}

export function FanCurveEditor({
  fanId,
  label,
  reading,
  entry,
  disabled,
  onSave,
}: FanCurveEditorProps) {
  const [kind, setKind] = useState<ModeKind>(() => (entry ? modeKindOf(entry.mode) : "auto"));
  const [fixedPercent, setFixedPercent] = useState<number>(() =>
    entry && typeof entry.mode === "object" && "fixed" in entry.mode ? entry.mode.fixed.percent : 60,
  );
  const [points, setPoints] = useState<CurvePoint[]>(() =>
    entry && typeof entry.mode === "object" && "curve" in entry.mode && entry.mode.curve.points.length > 0
      ? entry.mode.curve.points
      : DEFAULT_CURVE,
  );
  const [hysteresis, setHysteresis] = useState<number>(() => entry?.hysteresis_percent ?? 3);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const pointsRef = useRef<CurvePoint[]>(points);
  pointsRef.current = points;

  useEffect(() => {
    if (!entry || dragIdx !== null) return;
    setKind(modeKindOf(entry.mode));
    setHysteresis(entry.hysteresis_percent);
    if (typeof entry.mode === "object" && "fixed" in entry.mode) {
      setFixedPercent(entry.mode.fixed.percent);
    } else if (typeof entry.mode === "object" && "curve" in entry.mode && entry.mode.curve.points.length > 0) {
      setPoints(entry.mode.curve.points);
    }
  }, [entry, dragIdx]);

  const commit = (nextKind: ModeKind, nextFixed: number, nextPoints: CurvePoint[], nextHyst: number) => {
    const mode: FanControlMode =
      nextKind === "auto"
        ? "auto"
        : nextKind === "fixed"
          ? { fixed: { percent: nextFixed } }
          : { curve: { points: nextPoints } };
    onSave({
      fan_id: fanId,
      sensor_id: entry?.sensor_id ?? null,
      mode,
      hysteresis_percent: nextHyst,
    });
  };

  const handlePointerMove = (event: React.PointerEvent<SVGSVGElement>) => {
    if (dragIdx === null || !svgRef.current) return;
    const rect = svgRef.current.getBoundingClientRect();
    const candidate = fromSvgCoords(event.clientX, event.clientY, rect);
    const current = pointsRef.current;
    const prev = dragIdx > 0 ? current[dragIdx - 1] : null;
    const next = dragIdx < current.length - 1 ? current[dragIdx + 1] : null;
    const clamped = clampDragPoint(prev, next, candidate);
    const updated = current.map((pt, idx) => (idx === dragIdx ? clamped : pt));
    setPoints(updated);
  };

  const finishDrag = () => {
    if (dragIdx === null) return;
    setDragIdx(null);
    commit("curve", fixedPercent, pointsRef.current, hysteresis);
  };

  const addPoint = () => {
    if (points.length >= 8) return;
    let bestIdx = 0;
    let bestGap = 0;
    for (let i = 0; i < points.length - 1; i += 1) {
      const gap = points[i + 1].temp_c - points[i].temp_c;
      if (gap > bestGap) {
        bestGap = gap;
        bestIdx = i;
      }
    }
    if (bestGap < 2) return;
    const a = points[bestIdx];
    const b = points[bestIdx + 1];
    const mid: CurvePoint = {
      temp_c: Math.round((a.temp_c + b.temp_c) / 2),
      percent: Math.round((a.percent + b.percent) / 2),
    };
    const updated = [...points.slice(0, bestIdx + 1), mid, ...points.slice(bestIdx + 1)];
    setPoints(updated);
    commit("curve", fixedPercent, updated, hysteresis);
  };

  const removeLastInteriorPoint = () => {
    if (points.length <= 2) return;
    const updated = [...points.slice(0, points.length - 2), points[points.length - 1]];
    setPoints(updated);
    commit("curve", fixedPercent, updated, hysteresis);
  };

  const liveTemp = reading?.effective_temp_c ?? null;
  const linePath = points
    .map((pt, i) => `${i === 0 ? "M" : "L"} ${toSvgX(pt.temp_c).toFixed(1)} ${toSvgY(pt.percent).toFixed(1)}`)
    .join(" ");
  const areaPath =
    points.length > 0
      ? `${linePath} L ${toSvgX(points[points.length - 1].temp_c).toFixed(1)} ${toSvgY(0).toFixed(1)} L ${toSvgX(points[0].temp_c).toFixed(1)} ${toSvgY(0).toFixed(1)} Z`
      : "";

  const rpmText = reading ? `${reading.rpm} RPM · ${reading.percent}%` : "Sem leitura";
  const tempText = liveTemp !== null ? ` · ${liveTemp} °C` : "";

  return (
    <Card title={`${label} (Fan ${fanId})`}>
      <Row label="Modo de controle" hint={`${rpmText}${tempText}`}>
        <Segmented
          label={`Modo do ${label}`}
          value={kind}
          options={[
            { value: "auto", label: "Auto" },
            { value: "fixed", label: "Fixo" },
            { value: "curve", label: "Curva" },
          ]}
          onChange={(nextKind) => {
            setKind(nextKind);
            commit(nextKind, fixedPercent, points, hysteresis);
          }}
        />
      </Row>

      <SubRow
        open={kind === "fixed"}
        label="Rotação fixa"
        hint="Percentual constante enviado via AWCC"
      >
        <Slider
          label={`Rotação fixa ${label}`}
          min={0}
          max={100}
          unit="%"
          value={fixedPercent}
          disabled={disabled}
          onChange={(val) => {
            setFixedPercent(val);
            commit("fixed", val, points, hysteresis);
          }}
        />
      </SubRow>

      <SubRow
        open={kind === "curve"}
        label="Histerese da curva"
        hint="Evita oscilação rápida de RPM em torno de um ponto"
      >
        <Slider
          label={`Histerese ${label}`}
          min={0}
          max={15}
          unit="%"
          value={hysteresis}
          disabled={disabled}
          onChange={(val) => {
            setHysteresis(val);
            commit("curve", fixedPercent, points, val);
          }}
        />
      </SubRow>

      {kind === "curve" ? (
        <div className="curve-editor">
          <svg
            ref={svgRef}
            className="curve-svg"
            viewBox={`0 0 ${SVG_W} ${SVG_H}`}
            onPointerMove={handlePointerMove}
            onPointerUp={finishDrag}
            onPointerLeave={finishDrag}
          >
            {[0, 25, 50, 75, 100].map((pct) => (
              <g key={pct}>
                <line
                  x1={PAD_L}
                  y1={toSvgY(pct)}
                  x2={SVG_W - PAD_R}
                  y2={toSvgY(pct)}
                  stroke="var(--line)"
                  strokeWidth="1"
                />
                <text
                  x={PAD_L - 6}
                  y={toSvgY(pct) + 3.5}
                  textAnchor="end"
                  fontSize="10"
                  fill="var(--text-dim)"
                >
                  {pct}%
                </text>
              </g>
            ))}

            {[20, 40, 60, 80, 100].map((t) => (
              <g key={t}>
                <line
                  x1={toSvgX(t)}
                  y1={PAD_T}
                  x2={toSvgX(t)}
                  y2={SVG_H - PAD_B}
                  stroke="var(--line)"
                  strokeWidth="1"
                />
                <text
                  x={toSvgX(t)}
                  y={SVG_H - 8}
                  textAnchor="middle"
                  fontSize="10"
                  fill="var(--text-dim)"
                >
                  {t}°C
                </text>
              </g>
            ))}

            {/* 95 °C emergency failsafe marker */}
            <line
              x1={toSvgX(95)}
              y1={PAD_T}
              x2={toSvgX(95)}
              y2={SVG_H - PAD_B}
              stroke="#ff453a"
              strokeWidth="1"
              strokeDasharray="3 3"
              opacity="0.7"
            />

            {areaPath ? <path d={areaPath} fill="var(--accent)" opacity="0.14" /> : null}
            {linePath ? (
              <path
                d={linePath}
                fill="none"
                stroke="var(--accent)"
                strokeWidth="2.2"
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            ) : null}

            {liveTemp !== null ? (
              <circle
                cx={toSvgX(Math.min(MAX_T, Math.max(MIN_T, liveTemp)))}
                cy={toSvgY(interpolateCurve(points, liveTemp))}
                r="4.5"
                fill="#34c759"
                stroke="#fff"
                strokeWidth="1.5"
              />
            ) : null}

            {points.map((pt, idx) => (
              <g
                key={`${idx}-${pt.temp_c}`}
                style={{ cursor: "grab" }}
                onPointerDown={(e) => {
                  e.currentTarget.ownerSVGElement?.setPointerCapture(e.pointerId);
                  setDragIdx(idx);
                }}
              >
                <circle
                  cx={toSvgX(pt.temp_c)}
                  cy={toSvgY(pt.percent)}
                  r="9"
                  fill="transparent"
                />
                <circle
                  cx={toSvgX(pt.temp_c)}
                  cy={toSvgY(pt.percent)}
                  r={dragIdx === idx ? 6 : 5}
                  fill="var(--segment)"
                  stroke="var(--accent)"
                  strokeWidth="2.2"
                />
              </g>
            ))}
          </svg>

          <div className="curve-toolbar">
            <span>
              Arraste os pontos · Failsafe 100% em 95 °C ({points.length} pontos)
            </span>
            <div className="push-group">
              <button
                type="button"
                className="push"
                disabled={disabled || points.length >= 8}
                onClick={addPoint}
              >
                + Ponto
              </button>
              <button
                type="button"
                className="push"
                disabled={disabled || points.length <= 2}
                onClick={removeLastInteriorPoint}
              >
                − Ponto
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </Card>
  );
}

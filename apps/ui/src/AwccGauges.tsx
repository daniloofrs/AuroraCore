const CX = 100;
const CY = 100;
const START_DEG = 135;
const SWEEP_DEG = 270;

function polar(cx: number, cy: number, r: number, deg: number): [number, number] {
  const rad = (deg * Math.PI) / 180;
  return [cx + r * Math.cos(rad), cy + r * Math.sin(rad)];
}

function describeArc(cx: number, cy: number, r: number, startDeg: number, endDeg: number): string {
  const clampedEnd = Math.max(startDeg + 0.01, Math.min(startDeg + SWEEP_DEG, endDeg));
  const [sx, sy] = polar(cx, cy, r, startDeg);
  const [ex, ey] = polar(cx, cy, r, clampedEnd);
  const largeArc = clampedEnd - startDeg > 180 ? 1 : 0;
  return `M ${sx.toFixed(2)} ${sy.toFixed(2)} A ${r} ${r} 0 ${largeArc} 1 ${ex.toFixed(2)} ${ey.toFixed(2)}`;
}

const TEMP_TICKS = Array.from({ length: 49 }, (_, idx) => {
  const deg = START_DEG + (idx / 48) * SWEEP_DEG;
  const isMajor = idx % 8 === 0;
  const [x1, y1] = polar(CX, CY, isMajor ? 77 : 79, deg);
  const [x2, y2] = polar(CX, CY, 85, deg);
  return { idx, x1, y1, x2, y2, isMajor };
});

const TURBINE_BLADES = Array.from({ length: 32 }, (_, idx) => {
  const frac = idx / 31;
  const deg = START_DEG + frac * SWEEP_DEG;
  const [ix, iy] = polar(CX, CY, 58, deg - 2.4);
  const [ox, oy] = polar(CX, CY, 74, deg + 2.4);
  return { idx, frac, ix, iy, ox, oy };
});

interface TempGaugeProps {
  value: number | null;
  zoneLabel: string;
  subLabel?: string;
}

export function TempGauge({ value, zoneLabel, subLabel = "ZONE TEMP" }: TempGaugeProps) {
  const ratio = value !== null ? Math.min(1, Math.max(0, value / 100)) : 0;
  const activeColor =
    value !== null && value >= 92
      ? "#e11d48"
      : value !== null && value >= 82
        ? "#f97316"
        : "#f5d000";

  const endDeg = START_DEG + ratio * SWEEP_DEG;
  const [p0x, p0y] = polar(CX, CY, 87, START_DEG + 4);
  const [p100x, p100y] = polar(CX, CY, 87, START_DEG + SWEEP_DEG - 4);

  return (
    <svg className="awcc-gauge-svg" viewBox="0 0 200 185" role="img" aria-label={`${zoneLabel} ${value ?? "—"} °C`}>
      {TEMP_TICKS.map((t) => (
        <line
          key={t.idx}
          x1={t.x1.toFixed(2)}
          y1={t.y1.toFixed(2)}
          x2={t.x2.toFixed(2)}
          y2={t.y2.toFixed(2)}
          stroke={t.isMajor ? "#6e6e77" : "#44444c"}
          strokeWidth={t.isMajor ? "1.4" : "1"}
        />
      ))}

      <path
        d={describeArc(CX, CY, 66, START_DEG, START_DEG + SWEEP_DEG)}
        fill="none"
        stroke="#3b3b40"
        strokeWidth="9"
        strokeLinecap="butt"
      />

      {value !== null && ratio > 0 ? (
        <path
          d={describeArc(CX, CY, 66, START_DEG, endDeg)}
          fill="none"
          stroke={activeColor}
          strokeWidth="9"
          strokeLinecap="butt"
        />
      ) : null}

      <text x={CX} y="97" textAnchor="middle" className="gauge-value">
        {value !== null ? `${value}°` : "—"}
      </text>
      <text x={CX} y="116" textAnchor="middle" className="gauge-unit">
        °C
      </text>
      <text x={CX} y="140" textAnchor="middle" className="gauge-zone" fill={activeColor}>
        {zoneLabel}
      </text>
      <text x={CX} y="155" textAnchor="middle" className="gauge-sub">
        {subLabel}
      </text>
      <text x={p0x - 6} y={p0y + 10} textAnchor="middle" className="gauge-bound">
        0
      </text>
      <text x={p100x + 8} y={p100y + 10} textAnchor="middle" className="gauge-bound">
        100
      </text>
    </svg>
  );
}

interface SpeedGaugeProps {
  percent: number | null;
  rpm: number | null;
  zoneLabel: string;
}

export function SpeedGauge({ percent, rpm, zoneLabel }: SpeedGaugeProps) {
  const ratio = percent !== null ? Math.min(1, Math.max(0, percent / 100)) : 0;
  const activeCount = Math.round(ratio * TURBINE_BLADES.length);
  const [p0x, p0y] = polar(CX, CY, 87, START_DEG + 4);
  const [p100x, p100y] = polar(CX, CY, 87, START_DEG + SWEEP_DEG - 4);

  return (
    <svg
      className="awcc-gauge-svg"
      viewBox="0 0 200 185"
      role="img"
      aria-label={`${zoneLabel} fan ${percent ?? "—"}%`}
    >
      {TEMP_TICKS.map((t) => (
        <line
          key={t.idx}
          x1={t.x1.toFixed(2)}
          y1={t.y1.toFixed(2)}
          x2={t.x2.toFixed(2)}
          y2={t.y2.toFixed(2)}
          stroke={t.isMajor ? "#5c5c64" : "#3a3a41"}
          strokeWidth="1"
        />
      ))}

      {TURBINE_BLADES.map((blade, idx) => {
        const active = percent !== null && idx < activeCount;
        return (
          <line
            key={blade.idx}
            x1={blade.ix.toFixed(2)}
            y1={blade.iy.toFixed(2)}
            x2={blade.ox.toFixed(2)}
            y2={blade.oy.toFixed(2)}
            stroke={active ? "#22c55e" : "#2c322f"}
            strokeWidth="4.2"
            strokeLinecap="butt"
          />
        );
      })}

      <text x={CX} y="97" textAnchor="middle" className="gauge-value">
        {percent !== null ? percent : "—"}
      </text>
      <text x={CX} y="116" textAnchor="middle" className="gauge-unit">
        %
      </text>
      <text x={CX} y="140" textAnchor="middle" className="gauge-zone" fill="#22c55e">
        {zoneLabel}
      </text>
      <text x={CX} y="155" textAnchor="middle" className="gauge-sub">
        {rpm !== null ? `${rpm} RPM` : "ZONE SPEED"}
      </text>
      <text x={p0x - 6} y={p0y + 10} textAnchor="middle" className="gauge-bound">
        0
      </text>
      <text x={p100x + 8} y={p100y + 10} textAnchor="middle" className="gauge-bound">
        100
      </text>
    </svg>
  );
}

interface MetricRingGaugeProps {
  value: number | null;
  max?: number;
  unit: string;
  accent: string;
  zoneLabel: string;
  subLabel: string;
  footerText?: string;
}

export function MetricRingGauge({
  value,
  max = 100,
  unit,
  accent,
  zoneLabel,
  subLabel,
  footerText,
}: MetricRingGaugeProps) {
  const ratio = value !== null && max > 0 ? Math.min(1, Math.max(0, value / max)) : 0;
  const endDeg = START_DEG + ratio * SWEEP_DEG;
  const [p0x, p0y] = polar(CX, CY, 87, START_DEG + 4);
  const [p100x, p100y] = polar(CX, CY, 87, START_DEG + SWEEP_DEG - 4);

  return (
    <svg className="awcc-gauge-svg" viewBox="0 0 200 185" role="img" aria-label={`${zoneLabel} ${value ?? "—"} ${unit}`}>
      {TEMP_TICKS.map((t) => (
        <line
          key={t.idx}
          x1={t.x1.toFixed(2)}
          y1={t.y1.toFixed(2)}
          x2={t.x2.toFixed(2)}
          y2={t.y2.toFixed(2)}
          stroke={t.isMajor ? "#6e6e77" : "#44444c"}
          strokeWidth={t.isMajor ? "1.4" : "1"}
        />
      ))}

      <path
        d={describeArc(CX, CY, 66, START_DEG, START_DEG + SWEEP_DEG)}
        fill="none"
        stroke="#3b3b40"
        strokeWidth="9"
        strokeLinecap="butt"
      />

      {value !== null && ratio > 0 ? (
        <path
          d={describeArc(CX, CY, 66, START_DEG, endDeg)}
          fill="none"
          stroke={accent}
          strokeWidth="9"
          strokeLinecap="butt"
        />
      ) : null}

      <text x={CX} y="97" textAnchor="middle" className="gauge-value">
        {value !== null ? value : "—"}
      </text>
      <text x={CX} y="116" textAnchor="middle" className="gauge-unit">
        {unit}
      </text>
      <text x={CX} y="140" textAnchor="middle" className="gauge-zone" fill={accent}>
        {zoneLabel}
      </text>
      <text x={CX} y="155" textAnchor="middle" className="gauge-sub">
        {footerText ?? subLabel}
      </text>
      <text x={p0x - 6} y={p0y + 10} textAnchor="middle" className="gauge-bound">
        0
      </text>
      <text x={p100x + 8} y={p100y + 10} textAnchor="middle" className="gauge-bound">
        {max}
      </text>
    </svg>
  );
}

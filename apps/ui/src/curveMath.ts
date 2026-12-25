export interface CurvePoint {
  temp_c: number;
  percent: number;
}

const MIN_TEMP_C = 20;
const MAX_TEMP_C = 100;

/**
 * Clamps a dragged curve control point so `temp_c` stays strictly monotonic
 * between neighboring points (within 20..=100 °C) and `percent` stays in 0..=100.
 */
export function clampDragPoint(
  prev: CurvePoint | null,
  next: CurvePoint | null,
  candidate: CurvePoint,
): CurvePoint {
  const minTemp = prev ? prev.temp_c + 1 : MIN_TEMP_C;
  const maxTemp = next ? next.temp_c - 1 : MAX_TEMP_C;
  const safeMax = Math.max(minTemp, maxTemp);

  const rawTemp = Math.round(candidate.temp_c);
  const temp_c = Math.min(safeMax, Math.max(minTemp, rawTemp));
  const percent = Math.min(100, Math.max(0, Math.round(candidate.percent)));

  return { temp_c, percent };
}

/**
 * Piecewise-linear interpolation matching `auroracore_hw::curve::FanCurveEvaluator`.
 */
export function interpolateCurve(points: readonly CurvePoint[], tempC: number): number {
  if (points.length === 0) return 0;
  if (tempC <= points[0].temp_c) return points[0].percent;
  const last = points[points.length - 1];
  if (tempC >= last.temp_c) return last.percent;

  for (let i = 0; i < points.length - 1; i += 1) {
    const p0 = points[i];
    const p1 = points[i + 1];
    if (tempC <= p1.temp_c) {
      const span = p1.temp_c - p0.temp_c;
      if (span <= 0) return p1.percent;
      const frac = (tempC - p0.temp_c) / span;
      return Math.round(Math.min(100, Math.max(0, p0.percent + frac * (p1.percent - p0.percent))));
    }
  }
  return last.percent;
}

import assert from "node:assert/strict";
import test from "node:test";
import { clampDragPoint } from "../src/curveMath.ts";

test("clampDragPoint preserves monotonic temp_c and 0..=100 percent bounds", () => {
  const prev = { temp_c: 40, percent: 20 };
  const next = { temp_c: 70, percent: 80 };
  const clamped = clampDragPoint(prev, next, { temp_c: 35, percent: 110 });
  assert.deepEqual(clamped, { temp_c: 41, percent: 100 });
});

test("clampDragPoint clamps upper temp_c bound and lower percent bound", () => {
  const prev = { temp_c: 40, percent: 20 };
  const next = { temp_c: 70, percent: 80 };
  const clamped = clampDragPoint(prev, next, { temp_c: 85, percent: -12 });
  assert.deepEqual(clamped, { temp_c: 69, percent: 0 });
});

test("clampDragPoint handles boundary endpoints without prev or next", () => {
  assert.deepEqual(
    clampDragPoint(null, { temp_c: 50, percent: 40 }, { temp_c: 10, percent: 25 }),
    { temp_c: 20, percent: 25 },
  );
  assert.deepEqual(
    clampDragPoint({ temp_c: 70, percent: 60 }, null, { temp_c: 120, percent: 95 }),
    { temp_c: 100, percent: 95 },
  );
});

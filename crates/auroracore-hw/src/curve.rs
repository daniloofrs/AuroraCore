use crate::model::HwError;
use serde::{Deserialize, Serialize};

/// Default critical temperature threshold (°C) triggering emergency full-speed fan override.
pub const DEFAULT_EMERGENCY_TEMP_C: u32 = 95;

/// Single control point on a piecewise-linear fan curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub temp_c: u32,
    pub percent: u8,
}

/// Fan speed control strategy configured for an individual fan.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanControlMode {
    #[default]
    Auto,
    Fixed {
        percent: u8,
    },
    Curve {
        points: Vec<CurvePoint>,
    },
}

/// Action returned by [`FanCurveEvaluator::evaluate`] for a temperature sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveDecision {
    Hold,
    SetOffset(u8),
    EmergencyFullSpeed,
}

/// Stateful piecewise-linear fan curve evaluator with hysteresis and critical temperature failsafe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanCurveEvaluator {
    fan_id: u8,
    points: Vec<CurvePoint>,
    hysteresis_percent: u8,
    emergency_temp_c: u32,
    last_applied: Option<u8>,
}

impl FanCurveEvaluator {
    /// Constructs a validated curve evaluator with [`DEFAULT_EMERGENCY_TEMP_C`] failsafe.
    pub fn new(
        fan_id: u8,
        points: Vec<CurvePoint>,
        hysteresis_percent: u8,
    ) -> Result<Self, HwError> {
        if points.is_empty() {
            return Err(HwError::InvalidArgument(
                "fan curve must contain at least one point".to_string(),
            ));
        }
        if hysteresis_percent > 100 {
            return Err(HwError::InvalidArgument(format!(
                "hysteresis_percent {hysteresis_percent} out of range 0..=100"
            )));
        }

        for point in &points {
            if point.percent > 100 {
                return Err(HwError::InvalidArgument(format!(
                    "curve point percent {} out of range 0..=100",
                    point.percent
                )));
            }
        }

        for pair in points.windows(2) {
            if pair[1].temp_c <= pair[0].temp_c {
                return Err(HwError::InvalidArgument(format!(
                    "curve points must be strictly increasing in temp_c ({} followed by {})",
                    pair[0].temp_c, pair[1].temp_c
                )));
            }
        }

        Ok(Self {
            fan_id,
            points,
            hysteresis_percent,
            emergency_temp_c: DEFAULT_EMERGENCY_TEMP_C,
            last_applied: None,
        })
    }

    /// Overrides the emergency failsafe temperature threshold (°C).
    pub fn with_emergency_temp(mut self, emergency_temp_c: u32) -> Self {
        self.emergency_temp_c = emergency_temp_c;
        self
    }

    /// Returns the AWCC fan ID associated with this evaluator.
    pub fn fan_id(&self) -> u8 {
        self.fan_id
    }

    /// Returns the validated curve control points.
    pub fn points(&self) -> &[CurvePoint] {
        &self.points
    }

    /// Returns the configured hysteresis band in percentage points.
    pub fn hysteresis_percent(&self) -> u8 {
        self.hysteresis_percent
    }

    /// Returns the active emergency failsafe temperature threshold (°C).
    pub fn emergency_temp_c(&self) -> u32 {
        self.emergency_temp_c
    }

    /// Clears the last applied fan percentage so the next evaluation emits an update.
    pub fn reset(&mut self) {
        self.last_applied = None;
    }

    /// Computes the raw piecewise-linear target percentage (`0..=100`), clamping outside curve bounds.
    pub fn interpolate(&self, temp_c: u32) -> u8 {
        let first = self.points[0];
        if temp_c <= first.temp_c {
            return first.percent;
        }

        let last = self.points[self.points.len() - 1];
        if temp_c >= last.temp_c {
            return last.percent;
        }

        for pair in self.points.windows(2) {
            let p0 = pair[0];
            let p1 = pair[1];
            if temp_c <= p1.temp_c {
                let frac = f64::from(temp_c - p0.temp_c) / f64::from(p1.temp_c - p0.temp_c);
                let interpolated =
                    f64::from(p0.percent) + frac * (f64::from(p1.percent) - f64::from(p0.percent));
                return interpolated.round().clamp(0.0, 100.0) as u8;
            }
        }

        last.percent
    }

    /// Evaluates `temp_c` against the failsafe threshold, curve, and hysteresis band.
    pub fn evaluate(&mut self, temp_c: u32) -> CurveDecision {
        if temp_c >= self.emergency_temp_c {
            // Clear last_applied so recovery below emergency_temp_c always re-applies the curve offset.
            self.last_applied = None;
            return CurveDecision::EmergencyFullSpeed;
        }

        let target = self.interpolate(temp_c);
        if let Some(prev) = self.last_applied {
            if target == prev || target.abs_diff(prev) < self.hysteresis_percent {
                return CurveDecision::Hold;
            }
        }

        self.last_applied = Some(target);
        CurveDecision::SetOffset(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_piecewise_linear_interpolation_and_hysteresis() {
        let points = vec![
            CurvePoint {
                temp_c: 40,
                percent: 20,
            },
            CurvePoint {
                temp_c: 70,
                percent: 60,
            },
            CurvePoint {
                temp_c: 85,
                percent: 100,
            },
        ];
        let mut eval = FanCurveEvaluator::new(50, points, 3).unwrap();
        assert_eq!(eval.evaluate(55), CurveDecision::SetOffset(40));
        // Within 3% hysteresis band -> Hold
        assert_eq!(eval.evaluate(56), CurveDecision::Hold);
        // Outside hysteresis band -> SetOffset(60)
        assert_eq!(eval.evaluate(70), CurveDecision::SetOffset(60));
    }

    #[test]
    fn test_curve_engine_emergency_full_speed_at_95c() {
        let points = vec![
            CurvePoint {
                temp_c: 40,
                percent: 20,
            },
            CurvePoint {
                temp_c: 90,
                percent: 80,
            },
        ];
        let mut eval = FanCurveEvaluator::new(50, points, 3).unwrap();
        assert_eq!(eval.evaluate(95), CurveDecision::EmergencyFullSpeed);
        assert_eq!(eval.evaluate(99), CurveDecision::EmergencyFullSpeed);
    }

    #[test]
    fn test_curve_validation_errors() {
        assert!(matches!(
            FanCurveEvaluator::new(50, vec![], 3),
            Err(HwError::InvalidArgument(_))
        ));

        assert!(matches!(
            FanCurveEvaluator::new(
                50,
                vec![
                    CurvePoint {
                        temp_c: 60,
                        percent: 30
                    },
                    CurvePoint {
                        temp_c: 60,
                        percent: 50
                    },
                ],
                3
            ),
            Err(HwError::InvalidArgument(_))
        ));

        assert!(matches!(
            FanCurveEvaluator::new(
                50,
                vec![
                    CurvePoint {
                        temp_c: 70,
                        percent: 30
                    },
                    CurvePoint {
                        temp_c: 60,
                        percent: 50
                    },
                ],
                3
            ),
            Err(HwError::InvalidArgument(_))
        ));

        assert!(matches!(
            FanCurveEvaluator::new(
                50,
                vec![CurvePoint {
                    temp_c: 50,
                    percent: 101
                }],
                3
            ),
            Err(HwError::InvalidArgument(_))
        ));

        assert!(matches!(
            FanCurveEvaluator::new(
                50,
                vec![CurvePoint {
                    temp_c: 50,
                    percent: 50
                }],
                101
            ),
            Err(HwError::InvalidArgument(_))
        ));
    }

    #[test]
    fn test_clamping_recovery_and_hysteresis_boundaries() {
        let points = vec![
            CurvePoint {
                temp_c: 40,
                percent: 20,
            },
            CurvePoint {
                temp_c: 90,
                percent: 80,
            },
        ];
        let mut eval = FanCurveEvaluator::new(51, points, 3).unwrap();
        assert_eq!(eval.fan_id(), 51);

        // Clamp below first point
        assert_eq!(eval.evaluate(25), CurveDecision::SetOffset(20));
        assert_eq!(eval.evaluate(39), CurveDecision::Hold);

        // Clamp above last point (still below 95 C)
        assert_eq!(eval.evaluate(92), CurveDecision::SetOffset(80));
        assert_eq!(eval.evaluate(94), CurveDecision::Hold);

        // Emergency triggers at 95 C and forces re-apply upon recovery
        assert_eq!(eval.evaluate(95), CurveDecision::EmergencyFullSpeed);
        assert_eq!(eval.evaluate(90), CurveDecision::SetOffset(80));

        // Downward hysteresis outside 3% band
        assert_eq!(eval.evaluate(85), CurveDecision::SetOffset(74));
        // Within 3% band downward (74 -> 72)
        assert_eq!(eval.evaluate(83), CurveDecision::Hold);
    }

    #[test]
    fn test_single_point_and_zero_hysteresis() {
        let mut eval = FanCurveEvaluator::new(
            50,
            vec![CurvePoint {
                temp_c: 50,
                percent: 45,
            }],
            0,
        )
        .unwrap();
        assert_eq!(eval.evaluate(30), CurveDecision::SetOffset(45));
        // Same target still holds instead of emitting redundant writes
        assert_eq!(eval.evaluate(80), CurveDecision::Hold);
    }
}

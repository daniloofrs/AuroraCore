use auroracore_hw::model::{GpuReport, ThermalMode};
use auroracore_ipc::messages::ServiceStatus;

pub const OVERLAY_WIDTH: i32 = 340;
pub const OVERLAY_HEIGHT: i32 = 82;
pub const OVERLAY_MARGIN: i32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayLines {
    pub header: String,
    pub cpu_line: String,
    pub gpu_line: String,
}

pub fn parse_corner_arg(args: &[String]) -> (Corner, bool) {
    let mut corner = Corner::TopLeft;
    let mut close_only = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--close" => close_only = true,
            "--corner" => {
                if let Some(val) = args.get(i + 1) {
                    corner = match val.to_ascii_lowercase().as_str() {
                        "top-right" => Corner::TopRight,
                        "bottom-left" => Corner::BottomLeft,
                        "bottom-right" => Corner::BottomRight,
                        _ => Corner::TopLeft,
                    };
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (corner, close_only)
}

pub fn compute_window_pos(screen_w: i32, screen_h: i32, corner: Corner) -> (i32, i32) {
    match corner {
        Corner::TopLeft => (OVERLAY_MARGIN, OVERLAY_MARGIN),
        Corner::TopRight => (
            (screen_w - OVERLAY_WIDTH - OVERLAY_MARGIN).max(0),
            OVERLAY_MARGIN,
        ),
        Corner::BottomLeft => (
            OVERLAY_MARGIN,
            (screen_h - OVERLAY_HEIGHT - OVERLAY_MARGIN - 40).max(0),
        ),
        Corner::BottomRight => (
            (screen_w - OVERLAY_WIDTH - OVERLAY_MARGIN).max(0),
            (screen_h - OVERLAY_HEIGHT - OVERLAY_MARGIN - 40).max(0),
        ),
    }
}

pub fn format_overlay_lines(
    status: Option<&ServiceStatus>,
    gpu_override: Option<&GpuReport>,
) -> OverlayLines {
    let Some(s) = status else {
        return OverlayLines {
            header: "AuroraCore HUD  ·  Serviço offline".to_string(),
            cpu_line: "CPU: —".to_string(),
            gpu_line: "GPU: —".to_string(),
        };
    };

    let mode_label = if s.g_mode_active || s.active_mode == ThermalMode::GMode {
        "G-Mode"
    } else {
        match s.active_mode {
            ThermalMode::Quiet | ThermalMode::UsttQuiet => "Quiet",
            ThermalMode::Balanced | ThermalMode::UsttBalanced => "Balanced",
            ThermalMode::UsttCool => "Cool",
            ThermalMode::Performance | ThermalMode::UsttPerformance => "Performance",
            ThermalMode::FullSpeed | ThermalMode::UsttFullSpeed => "Full Speed",
            ThermalMode::Custom => "Custom",
            ThermalMode::UsttBatterySaver => "Battery Saver",
            ThermalMode::GMode => "G-Mode",
        }
    };

    let power_label = if s.on_ac_power { "AC" } else { "Bat" };
    let header = format!("AuroraCore  ·  {mode_label}  ·  {power_label}");

    let fan50 = s.snapshot.fans.iter().find(|f| f.id == 50).or_else(|| s.snapshot.fans.first());
    let fan51 = s.snapshot.fans.iter().find(|f| f.id == 51).or_else(|| s.snapshot.fans.get(1));

    let cpu_temp = s
        .snapshot
        .sensors
        .first()
        .map(|r| r.temp_c)
        .or_else(|| fan50.and_then(|f| f.effective_temp_c));
    let cpu_line = match (cpu_temp, fan50) {
        (Some(t), Some(f)) => format!("CPU  {t} °C   ·   Fan {} RPM ({}%)", f.rpm, f.percent),
        (Some(t), None) => format!("CPU  {t} °C"),
        (None, Some(f)) => format!("CPU  —   ·   Fan {} RPM ({}%)", f.rpm, f.percent),
        (None, None) => "CPU  —".to_string(),
    };

    let gpu = gpu_override.or(s.snapshot.gpu.as_ref());
    let gpu_line = match (gpu, fan51) {
        (Some(g), Some(f)) => {
            let watts = if g.power_mw > 0 {
                format!(" {:.0}W", g.power_mw as f64 / 1000.0)
            } else {
                String::new()
            };
            format!(
                "GPU  {} °C  {}%  {} MHz{watts}  ·  {} RPM",
                g.temp_c, g.utilization_percent, g.graphics_clock_mhz, f.rpm
            )
        }
        (Some(g), None) => format!(
            "GPU  {} °C  {}%  {} MHz",
            g.temp_c, g.utilization_percent, g.graphics_clock_mhz
        ),
        (None, Some(f)) => {
            let t = f.effective_temp_c.map(|v| format!("{v} °C")).unwrap_or_else(|| "—".to_string());
            format!("GPU  {t}   ·   Fan {} RPM ({}%)", f.rpm, f.percent)
        }
        (None, None) => "GPU  —".to_string(),
    };

    OverlayLines {
        header,
        cpu_line,
        gpu_line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_corner_and_position() {
        let args = vec![
            "--corner".to_string(),
            "bottom-right".to_string(),
            "--close".to_string(),
        ];
        let (corner, close) = parse_corner_arg(&args);
        assert_eq!(corner, Corner::BottomRight);
        assert!(close);

        assert_eq!(
            compute_window_pos(1920, 1080, Corner::TopLeft),
            (OVERLAY_MARGIN, OVERLAY_MARGIN)
        );
        assert_eq!(
            compute_window_pos(1920, 1080, Corner::TopRight),
            (1920 - OVERLAY_WIDTH - OVERLAY_MARGIN, OVERLAY_MARGIN)
        );
    }

    #[test]
    fn test_format_overlay_lines_offline() {
        let lines = format_overlay_lines(None, None);
        assert!(lines.header.contains("offline"));
    }
}

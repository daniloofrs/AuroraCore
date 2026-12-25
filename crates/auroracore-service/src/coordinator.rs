use auroracore_hw::backend::HardwareBackend;
use auroracore_hw::curve::{
    CurveDecision, FanControlMode, FanCurveEvaluator, DEFAULT_EMERGENCY_TEMP_C,
};
use auroracore_hw::model::{HardwareSnapshot, ThermalMode};
use auroracore_ipc::config::{
    AuroraConfig, FanConfigEntry, DEFAULT_CONFIG_PATH, GPU_CORE_OFFSET_MAX_MHZ,
    GPU_CORE_OFFSET_MIN_MHZ, GPU_MEM_OFFSET_MAX_MHZ, GPU_MEM_OFFSET_MIN_MHZ, MAX_CURVE_POINTS,
    MAX_FANS,
};
use auroracore_ipc::messages::{IpcRequest, IpcResponse, ServiceStatus};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const MAX_CONSECUTIVE_POLL_FAILURES: u32 = 3;

/// Resolves the runtime configuration path (`%ProgramData%\AuroraCore\config.toml`),
/// falling back to [`DEFAULT_CONFIG_PATH`].
pub fn resolve_config_path() -> PathBuf {
    std::env::var_os("ProgramData")
        .filter(|v| !v.is_empty())
        .map(|pd| PathBuf::from(pd).join("AuroraCore").join("config.toml"))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG_PATH))
}

struct CoordinatorState {
    config: AuroraConfig,
    config_path: PathBuf,
    is_on_ac: bool,
    active_mode: ThermalMode,
    g_mode_active: bool,
    g_mode_prev_mode: Option<ThermalMode>,
    active_game: Option<String>,
    evaluators: HashMap<u8, FanCurveEvaluator>,
    fixed_applied: HashMap<u8, u8>,
    poll_failures: u32,
}

/// Coordinates hardware thermal modes, custom fan curves, game profiles, AC/DC transitions,
/// and IPC requests for the AuroraCore service.
///
/// Lock ordering invariant: ALWAYS acquire `write_lock` before `state`.
pub struct ServiceCoordinator<H: HardwareBackend> {
    backend: H,
    write_lock: Mutex<()>,
    state: Mutex<CoordinatorState>,
    shutting_down: AtomicBool,
}

impl<H: HardwareBackend> ServiceCoordinator<H> {
    /// Creates a new [`ServiceCoordinator`] and builds initial fan curve evaluators from `config`.
    pub fn new(backend: H, config: AuroraConfig, config_path: PathBuf, is_on_ac: bool) -> Self {
        let raw_mode = if is_on_ac {
            config.ac_default_mode
        } else {
            config.dc_default_mode
        };
        let active_mode = resolve_mode_for_hardware(backend.supported_modes(), raw_mode);
        let evaluators = build_evaluators(&config.fans);

        Self {
            backend,
            write_lock: Mutex::new(()),
            state: Mutex::new(CoordinatorState {
                config,
                config_path,
                is_on_ac,
                active_mode,
                g_mode_active: active_mode == ThermalMode::GMode,
                g_mode_prev_mode: None,
                active_game: None,
                evaluators,
                fixed_applied: HashMap::new(),
                poll_failures: 0,
            }),
            shutting_down: AtomicBool::new(false),
        }
    }

    fn resolve_mode(&self, mode: ThermalMode) -> ThermalMode {
        resolve_mode_for_hardware(self.backend.supported_modes(), mode)
    }

    /// Returns a reference to the underlying hardware backend.
    pub fn backend(&self) -> &H {
        &self.backend
    }

    /// Returns the currently active thermal mode.
    pub fn active_mode(&self) -> ThermalMode {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_mode
    }

    /// Applies startup hardware settings from persisted configuration (TCC, Intel Boost, MUX, default mode).
    pub fn apply_initial_config(&self) {
        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.load(Ordering::Acquire) {
            return;
        }
        let (mode, tcc, intel_boost, mux, touchpad, boot_sound, gpu_core, gpu_mem) = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                guard.active_mode,
                guard.config.tcc_offset,
                guard.config.intel_boost_enabled,
                guard.config.mux_enabled,
                guard.config.touchpad_backlight_enabled,
                guard.config.boot_sound_enabled,
                guard.config.gpu_core_offset_mhz,
                guard.config.gpu_mem_offset_mhz,
            )
        };

        let _ = self.backend.apply_thermal_mode(self.resolve_mode(mode));
        if tcc > 0 {
            let _ = self.backend.set_tcc_offset(tcc);
        }
        if let Some(enable) = intel_boost {
            let _ = self.backend.set_intel_boost(enable);
        }
        if let Some(enable) = mux {
            let _ = self.backend.set_mux_switch(enable);
        }
        if let Some(enable) = touchpad {
            let _ = self.backend.set_touchpad_backlight(enable);
        }
        if let Some(enable) = boot_sound {
            let _ = self.backend.set_boot_sound(enable);
        }
        if gpu_core != 0 || gpu_mem != 0 {
            spawn_sibling_gpu_oc_apply();
        }
    }

    /// Handles a single IPC request from a client and returns an [`IpcResponse`].
    pub fn handle_request(&self, req: IpcRequest) -> IpcResponse {
        match req {
            IpcRequest::Ping => return IpcResponse::Pong,
            IpcRequest::GetStatus => return self.handle_get_status(),
            _ => {}
        }

        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.load(Ordering::Acquire) {
            return IpcResponse::Error("service is shutting down".to_string());
        }

        match req {
            IpcRequest::SetThermalMode(mode) => self.handle_set_thermal_mode_locked(mode),
            IpcRequest::SetDefaultMode { ac, mode } => {
                self.handle_set_default_mode_locked(ac, mode)
            }
            IpcRequest::ToggleGMode => {
                let target = {
                    let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    !guard.g_mode_active
                };
                self.handle_set_g_mode_locked(target)
            }
            IpcRequest::SetGMode(enable) => self.handle_set_g_mode_locked(enable),
            IpcRequest::SetFanConfig(entry) => self.handle_set_fan_config_locked(entry),
            IpcRequest::SetTccOffset(offset) => self.handle_set_tcc_offset_locked(offset),
            IpcRequest::SetIntelBoost(enable) => self.handle_set_intel_boost_locked(enable),
            IpcRequest::SetMuxSwitch(enable) => self.handle_set_mux_switch_locked(enable),
            IpcRequest::SetTouchpadBacklight(enable) => {
                self.handle_set_touchpad_backlight_locked(enable)
            }
            IpcRequest::SetBootSound(enable) => self.handle_set_boot_sound_locked(enable),
            IpcRequest::SetGpuOcConfig {
                core_offset_mhz,
                mem_offset_mhz,
            } => self.handle_set_gpu_oc_config_locked(core_offset_mhz, mem_offset_mhz),
            IpcRequest::UpsertGameRule(rule) => {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(err) = guard.config.upsert_game_rule(rule) {
                    return IpcResponse::Error(err.to_string());
                }
                save_config_response(&guard.config, &guard.config_path)
            }
            IpcRequest::RemoveGameRule(exe_name) => {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.config.remove_game_rule(&exe_name);
                save_config_response(&guard.config, &guard.config_path)
            }
            IpcRequest::Ping | IpcRequest::GetStatus => unreachable!(),
        }
    }

    /// Evaluates running processes for game profile overrides and, when in [`ThermalMode::Custom`],
    /// polls temperatures, checks the 95 °C emergency failsafe, and updates fan offsets.
    pub fn tick(&self, running_exes: &[String]) {
        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.load(Ordering::Acquire) {
            return;
        }

        let mode_to_apply: Option<ThermalMode>;
        let run_custom_loop: bool;
        let supported = self.backend.supported_modes();
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let matched_rule = guard
                .config
                .game_rules
                .iter()
                .find(|r| {
                    r.enabled
                        && running_exes
                            .iter()
                            .any(|exe| exe.eq_ignore_ascii_case(&r.exe_name))
                })
                .cloned();

            match matched_rule {
                Some(rule) => {
                    let game_changed = guard
                        .active_game
                        .as_deref()
                        .is_none_or(|prev| !prev.eq_ignore_ascii_case(&rule.exe_name));
                    if game_changed {
                        let raw_target = effective_game_mode(
                            rule.thermal_mode,
                            rule.dc_mode,
                            rule.g_mode,
                            guard.is_on_ac,
                        );
                        let target = resolve_mode_for_hardware(supported, raw_target);
                        guard.active_game = Some(rule.exe_name);
                        mode_to_apply = apply_state_mode(&mut guard, target);
                    } else {
                        mode_to_apply = None;
                    }
                }
                None => {
                    if guard.active_game.take().is_some() {
                        let raw_target = default_mode_for_power(&guard.config, guard.is_on_ac);
                        let target = resolve_mode_for_hardware(supported, raw_target);
                        mode_to_apply = apply_state_mode(&mut guard, target);
                    } else {
                        mode_to_apply = None;
                    }
                }
            }

            run_custom_loop = mode_to_apply.unwrap_or(guard.active_mode) == ThermalMode::Custom;
        }

        if let Some(mode) = mode_to_apply {
            let _ = self.backend.apply_thermal_mode(mode);
        }

        if run_custom_loop {
            self.evaluate_custom_fans_locked();
        }
    }

    /// Updates AC/DC power state and immediately switches to the appropriate game or default mode.
    pub fn on_power_ac_dc(&self, on_ac: bool) {
        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.load(Ordering::Acquire) {
            return;
        }

        let supported = self.backend.supported_modes();
        let mode_to_apply = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.is_on_ac = on_ac;

            let raw_target = if let Some(ref active_exe) = guard.active_game {
                if let Some(rule) = guard
                    .config
                    .game_rules
                    .iter()
                    .find(|r| r.enabled && r.exe_name.eq_ignore_ascii_case(active_exe))
                {
                    effective_game_mode(rule.thermal_mode, rule.dc_mode, rule.g_mode, on_ac)
                } else {
                    default_mode_for_power(&guard.config, on_ac)
                }
            } else {
                default_mode_for_power(&guard.config, on_ac)
            };

            let target = resolve_mode_for_hardware(supported, raw_target);
            apply_state_mode(&mut guard, target)
        };

        if let Some(mode) = mode_to_apply {
            let _ = self.backend.apply_thermal_mode(mode);
        }
    }

    /// Re-applies the active thermal mode and resets curve state after system suspend/resume.
    pub fn on_system_resume(&self) {
        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.load(Ordering::Acquire) {
            return;
        }

        let active_mode = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            for eval in guard.evaluators.values_mut() {
                eval.reset();
            }
            guard.fixed_applied.clear();
            guard.poll_failures = 0;
            guard.active_mode
        };

        let _ = self
            .backend
            .apply_thermal_mode(self.resolve_mode(active_mode));
    }

    /// Restores [`ThermalMode::UsttBalanced`] on service stop or drop.
    pub fn shutdown(&self) {
        let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutting_down.swap(true, Ordering::AcqRel) {
            return;
        }

        let target = self.resolve_mode(ThermalMode::UsttBalanced);
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.active_mode = target;
            guard.g_mode_active = false;
            guard.g_mode_prev_mode = None;
            guard.poll_failures = 0;
        }

        let _ = self.backend.apply_thermal_mode(target);
    }

    fn handle_get_status(&self) -> IpcResponse {
        let snapshot = match self.backend.poll_snapshot() {
            Ok(snap) => snap,
            Err(err) => return IpcResponse::Error(err.to_string()),
        };

        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        IpcResponse::Status(ServiceStatus {
            service_version: env!("CARGO_PKG_VERSION").to_string(),
            on_ac_power: guard.is_on_ac,
            active_mode: guard.active_mode,
            g_mode_active: guard.g_mode_active,
            active_game: guard.active_game.clone(),
            snapshot,
            config: guard.config.clone(),
        })
    }

    fn handle_set_thermal_mode_locked(&self, mode: ThermalMode) -> IpcResponse {
        let resolved = self.resolve_mode(mode);
        if let Err(err) = self.backend.apply_thermal_mode(resolved) {
            return IpcResponse::Error(err.to_string());
        }

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if resolved == ThermalMode::GMode {
            if !guard.g_mode_active && guard.active_mode != ThermalMode::GMode {
                guard.g_mode_prev_mode = Some(guard.active_mode);
            }
            guard.g_mode_active = true;
        } else {
            guard.g_mode_active = false;
            guard.g_mode_prev_mode = None;
        }
        guard.active_mode = resolved;
        guard.poll_failures = 0;

        if resolved == ThermalMode::Custom {
            for eval in guard.evaluators.values_mut() {
                eval.reset();
            }
            guard.fixed_applied.clear();
        }

        IpcResponse::Ok
    }

    fn handle_set_default_mode_locked(&self, ac: bool, mode: ThermalMode) -> IpcResponse {
        let resolved = self.resolve_mode(mode);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if ac {
            guard.config.ac_default_mode = resolved;
        } else {
            guard.config.dc_default_mode = resolved;
        }
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_g_mode_locked(&self, enable: bool) -> IpcResponse {
        let target_mode = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if enable == guard.g_mode_active {
                return IpcResponse::Ok;
            }
            if enable {
                ThermalMode::GMode
            } else {
                let raw = guard
                    .g_mode_prev_mode
                    .unwrap_or_else(|| default_mode_for_power(&guard.config, guard.is_on_ac));
                self.resolve_mode(raw)
            }
        };

        if let Err(err) = self.backend.apply_thermal_mode(target_mode) {
            return IpcResponse::Error(err.to_string());
        }

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.poll_failures = 0;
        if enable {
            if guard.active_mode != ThermalMode::GMode {
                guard.g_mode_prev_mode = Some(guard.active_mode);
            }
            guard.g_mode_active = true;
            guard.active_mode = ThermalMode::GMode;
        } else {
            guard.g_mode_prev_mode = None;
            guard.g_mode_active = false;
            guard.active_mode = target_mode;
            if target_mode == ThermalMode::Custom {
                for eval in guard.evaluators.values_mut() {
                    eval.reset();
                }
                guard.fixed_applied.clear();
            }
        }

        IpcResponse::Ok
    }

    fn handle_set_fan_config_locked(&self, entry: FanConfigEntry) -> IpcResponse {
        let new_eval = match &entry.mode {
            FanControlMode::Curve { points } => {
                if points.len() > MAX_CURVE_POINTS {
                    return IpcResponse::Error(format!(
                        "fan {} curve points count {} exceeds maximum of {MAX_CURVE_POINTS}",
                        entry.fan_id,
                        points.len()
                    ));
                }
                match FanCurveEvaluator::new(entry.fan_id, points.clone(), entry.hysteresis_percent)
                {
                    Ok(eval) => Some(eval),
                    Err(err) => return IpcResponse::Error(err.to_string()),
                }
            }
            FanControlMode::Auto | FanControlMode::Fixed { .. } => None,
        };

        let needs_custom_switch = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let already_exists = guard.config.fans.iter().any(|f| f.fan_id == entry.fan_id);
            if !already_exists && guard.config.fans.len() >= MAX_FANS {
                return IpcResponse::Error(format!(
                    "cannot add fan {}: maximum of {MAX_FANS} fans reached",
                    entry.fan_id
                ));
            }
            !matches!(entry.mode, FanControlMode::Auto) && guard.active_mode != ThermalMode::Custom
        };

        if needs_custom_switch {
            if let Err(err) = self.backend.apply_thermal_mode(ThermalMode::Custom) {
                return IpcResponse::Error(err.to_string());
            }
        }

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if needs_custom_switch {
            guard.active_mode = ThermalMode::Custom;
            guard.g_mode_active = false;
            guard.g_mode_prev_mode = None;
            guard.poll_failures = 0;
            for eval in guard.evaluators.values_mut() {
                eval.reset();
            }
            guard.fixed_applied.clear();
        }

        match new_eval {
            Some(eval) => {
                guard.evaluators.insert(entry.fan_id, eval);
            }
            None => {
                guard.evaluators.remove(&entry.fan_id);
            }
        }
        guard.fixed_applied.remove(&entry.fan_id);

        if let Err(err) = guard.config.upsert_fan_config(entry) {
            return IpcResponse::Error(err.to_string());
        }

        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_tcc_offset_locked(&self, offset: u8) -> IpcResponse {
        if let Err(err) = self.backend.set_tcc_offset(offset) {
            return IpcResponse::Error(err.to_string());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.tcc_offset = offset;
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_intel_boost_locked(&self, enable: bool) -> IpcResponse {
        if let Err(err) = self.backend.set_intel_boost(enable) {
            return IpcResponse::Error(err.to_string());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.intel_boost_enabled = Some(enable);
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_mux_switch_locked(&self, enable: bool) -> IpcResponse {
        if let Err(err) = self.backend.set_mux_switch(enable) {
            return IpcResponse::Error(err.to_string());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.mux_enabled = Some(enable);
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_touchpad_backlight_locked(&self, enable: bool) -> IpcResponse {
        if let Err(err) = self.backend.set_touchpad_backlight(enable) {
            return IpcResponse::Error(err.to_string());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.touchpad_backlight_enabled = Some(enable);
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_boot_sound_locked(&self, enable: bool) -> IpcResponse {
        if let Err(err) = self.backend.set_boot_sound(enable) {
            return IpcResponse::Error(err.to_string());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.boot_sound_enabled = Some(enable);
        save_config_response(&guard.config, &guard.config_path)
    }

    fn handle_set_gpu_oc_config_locked(
        &self,
        core_offset_mhz: i32,
        mem_offset_mhz: i32,
    ) -> IpcResponse {
        if !(GPU_CORE_OFFSET_MIN_MHZ..=GPU_CORE_OFFSET_MAX_MHZ).contains(&core_offset_mhz) {
            return IpcResponse::Error(format!(
                "gpu core offset {core_offset_mhz} MHz out of range {GPU_CORE_OFFSET_MIN_MHZ}..={GPU_CORE_OFFSET_MAX_MHZ}"
            ));
        }
        if !(GPU_MEM_OFFSET_MIN_MHZ..=GPU_MEM_OFFSET_MAX_MHZ).contains(&mem_offset_mhz) {
            return IpcResponse::Error(format!(
                "gpu memory offset {mem_offset_mhz} MHz out of range {GPU_MEM_OFFSET_MIN_MHZ}..={GPU_MEM_OFFSET_MAX_MHZ}"
            ));
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.config.gpu_core_offset_mhz = core_offset_mhz;
        guard.config.gpu_mem_offset_mhz = mem_offset_mhz;
        save_config_response(&guard.config, &guard.config_path)
    }

    fn evaluate_custom_fans_locked(&self) {
        let snapshot = match self.backend.poll_snapshot() {
            Ok(snap) => {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.poll_failures = 0;
                snap
            }
            Err(_) => {
                let should_restore = {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.poll_failures = guard.poll_failures.saturating_add(1);
                    guard.poll_failures >= MAX_CONSECUTIVE_POLL_FAILURES
                };
                if should_restore {
                    let target = self.resolve_mode(ThermalMode::UsttBalanced);
                    if self.backend.apply_thermal_mode(target).is_ok() {
                        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.active_mode = target;
                        guard.g_mode_active = false;
                        guard.g_mode_prev_mode = None;
                        guard.poll_failures = 0;
                        for eval in guard.evaluators.values_mut() {
                            eval.reset();
                        }
                        guard.fixed_applied.clear();
                    }
                }
                return;
            }
        };

        if snapshot
            .sensors
            .iter()
            .any(|s| s.temp_c >= DEFAULT_EMERGENCY_TEMP_C)
        {
            self.trigger_emergency_full_speed_locked();
            return;
        }

        // (fan_id, percent, is_fixed)
        let mut pending_offsets: Vec<(u8, u8, bool)> = Vec::new();
        let mut emergency = false;

        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.active_mode != ThermalMode::Custom {
                return;
            }

            let fans = guard.config.fans.clone();
            for entry in fans {
                let Some(temp_c) = resolve_fan_temp(&snapshot, &entry) else {
                    continue;
                };

                match entry.mode {
                    FanControlMode::Auto => {}
                    FanControlMode::Fixed { percent } => {
                        let clamped = percent.min(100);
                        if guard.fixed_applied.get(&entry.fan_id).copied() != Some(clamped) {
                            pending_offsets.push((entry.fan_id, clamped, true));
                        }
                    }
                    FanControlMode::Curve { .. } => {
                        if let Some(eval) = guard.evaluators.get_mut(&entry.fan_id) {
                            match eval.evaluate(temp_c) {
                                CurveDecision::Hold => {}
                                CurveDecision::SetOffset(pct) => {
                                    pending_offsets.push((entry.fan_id, pct, false));
                                }
                                CurveDecision::EmergencyFullSpeed => {
                                    emergency = true;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        if emergency {
            self.trigger_emergency_full_speed_locked();
            return;
        }

        for (fan_id, pct, is_fixed) in pending_offsets {
            let applied = self.backend.set_fan_offset(fan_id, pct).is_ok();
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if applied {
                if is_fixed {
                    guard.fixed_applied.insert(fan_id, pct);
                }
            } else if is_fixed {
                guard.fixed_applied.remove(&fan_id);
            } else if let Some(eval) = guard.evaluators.get_mut(&fan_id) {
                eval.reset();
            }
        }
    }

    fn trigger_emergency_full_speed_locked(&self) {
        let target = self.resolve_mode(ThermalMode::UsttFullSpeed);
        match self.backend.apply_thermal_mode(target) {
            Ok(()) => {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.active_mode = target;
                guard.g_mode_active = false;
                guard.g_mode_prev_mode = None;
                guard.poll_failures = 0;
                for eval in guard.evaluators.values_mut() {
                    eval.reset();
                }
                guard.fixed_applied.clear();
            }
            Err(_) => {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.active_mode = ThermalMode::Custom;
                for eval in guard.evaluators.values_mut() {
                    eval.reset();
                }
                guard.fixed_applied.clear();
            }
        }
    }
}

impl<H: HardwareBackend> Drop for ServiceCoordinator<H> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn resolve_mode_for_hardware(supported_modes: &[ThermalMode], mode: ThermalMode) -> ThermalMode {
    if supported_modes.contains(&mode) {
        return mode;
    }
    let mapped = match mode {
        ThermalMode::Quiet => ThermalMode::UsttQuiet,
        ThermalMode::Balanced => ThermalMode::UsttBalanced,
        ThermalMode::Performance => ThermalMode::UsttPerformance,
        ThermalMode::FullSpeed => ThermalMode::UsttFullSpeed,
        other => return other,
    };
    if supported_modes.contains(&mapped) {
        mapped
    } else {
        mode
    }
}

fn default_mode_for_power(config: &AuroraConfig, is_on_ac: bool) -> ThermalMode {
    if is_on_ac {
        config.ac_default_mode
    } else {
        config.dc_default_mode
    }
}

fn effective_game_mode(
    thermal_mode: ThermalMode,
    dc_mode: Option<ThermalMode>,
    g_mode: bool,
    is_on_ac: bool,
) -> ThermalMode {
    let ac_target = if g_mode {
        ThermalMode::GMode
    } else {
        thermal_mode
    };
    if is_on_ac {
        return ac_target;
    }
    if let Some(dc) = dc_mode {
        return dc;
    }

    match ac_target {
        ThermalMode::Performance
        | ThermalMode::UsttPerformance
        | ThermalMode::FullSpeed
        | ThermalMode::UsttFullSpeed
        | ThermalMode::GMode => ThermalMode::UsttCool,
        other => other,
    }
}

fn apply_state_mode(guard: &mut CoordinatorState, target: ThermalMode) -> Option<ThermalMode> {
    if guard.active_mode == target {
        return None;
    }
    guard.active_mode = target;
    guard.g_mode_active = target == ThermalMode::GMode;
    if !guard.g_mode_active {
        guard.g_mode_prev_mode = None;
    }
    guard.poll_failures = 0;
    if target == ThermalMode::Custom {
        for eval in guard.evaluators.values_mut() {
            eval.reset();
        }
        guard.fixed_applied.clear();
    }
    Some(target)
}

fn build_evaluators(fans: &[FanConfigEntry]) -> HashMap<u8, FanCurveEvaluator> {
    let mut map = HashMap::new();
    for entry in fans {
        if let FanControlMode::Curve { points } = &entry.mode {
            if let Ok(eval) =
                FanCurveEvaluator::new(entry.fan_id, points.clone(), entry.hysteresis_percent)
            {
                map.insert(entry.fan_id, eval);
            }
        }
    }
    map
}

fn resolve_fan_temp(snapshot: &HardwareSnapshot, entry: &FanConfigEntry) -> Option<u32> {
    if let Some(sid) = entry.sensor_id {
        if let Some(sensor) = snapshot.sensors.iter().find(|s| s.id == sid) {
            return Some(sensor.temp_c);
        }
    }
    if let Some(fan) = snapshot.fans.iter().find(|f| f.id == entry.fan_id) {
        if let Some(temp) = fan.effective_temp_c {
            return Some(temp);
        }
    }
    snapshot.sensors.iter().map(|s| s.temp_c).max()
}

fn save_config_response(config: &AuroraConfig, path: &PathBuf) -> IpcResponse {
    match config.save(path) {
        Ok(()) => IpcResponse::Ok,
        Err(err) => IpcResponse::Error(err.to_string()),
    }
}

fn spawn_sibling_gpu_oc_apply() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cli = dir.join("auroracore-cli.exe");
            if cli.is_file() {
                let _ = std::process::Command::new(cli)
                    .args(["gpu-oc", "apply-saved"])
                    .spawn();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auroracore_hw::curve::{CurvePoint, FanControlMode};
    use auroracore_hw::model::{
        CoolingType, FanReading, FanSpec, HardwareSnapshot, HwError, SensorReading,
    };
    use auroracore_ipc::config::{FanConfigEntry, GameProfileRule};
    use std::sync::Mutex;

    struct MockBackend {
        fans: Vec<FanSpec>,
        modes: Vec<ThermalMode>,
        sensors: Mutex<Vec<SensorReading>>,
        applied_modes: Mutex<Vec<ThermalMode>>,
        fan_offsets: Mutex<Vec<(u8, u8)>>,
        touchpad_writes: Mutex<Vec<bool>>,
        boot_sound_writes: Mutex<Vec<bool>>,
        fail_apply_mode: Mutex<bool>,
        fail_fan_offset: Mutex<bool>,
        fail_poll: Mutex<bool>,
    }

    impl MockBackend {
        fn new() -> Self {
            Self {
                fans: vec![FanSpec {
                    id: 50,
                    is_gpu_cooler: false,
                    read_only: false,
                    min_rpm: 0,
                    max_rpm: 6000,
                    sensor_ids: vec![1],
                }],
                modes: vec![
                    ThermalMode::Custom,
                    ThermalMode::UsttBalanced,
                    ThermalMode::UsttPerformance,
                    ThermalMode::UsttCool,
                    ThermalMode::UsttQuiet,
                    ThermalMode::UsttFullSpeed,
                    ThermalMode::GMode,
                ],
                sensors: Mutex::new(vec![SensorReading { id: 1, temp_c: 55 }]),
                applied_modes: Mutex::new(Vec::new()),
                fan_offsets: Mutex::new(Vec::new()),
                touchpad_writes: Mutex::new(Vec::new()),
                boot_sound_writes: Mutex::new(Vec::new()),
                fail_apply_mode: Mutex::new(false),
                fail_fan_offset: Mutex::new(false),
                fail_poll: Mutex::new(false),
            }
        }

        fn set_sensor_temp(&self, temp_c: u32) {
            let mut s = self.sensors.lock().unwrap();
            s[0].temp_c = temp_c;
        }

        fn last_applied_mode(&self) -> Option<ThermalMode> {
            self.applied_modes.lock().unwrap().last().copied()
        }

        fn apply_count(&self) -> usize {
            self.applied_modes.lock().unwrap().len()
        }
    }

    impl HardwareBackend for MockBackend {
        fn fans(&self) -> &[FanSpec] {
            &self.fans
        }

        fn supported_modes(&self) -> &[ThermalMode] {
            &self.modes
        }

        fn poll_snapshot(&self) -> Result<HardwareSnapshot, HwError> {
            if *self.fail_poll.lock().unwrap() {
                return Err(HwError::Wmi("simulated poll error".into()));
            }
            let sensors = self.sensors.lock().unwrap().clone();
            let temp = sensors.first().map(|s| s.temp_c);
            Ok(HardwareSnapshot {
                cooling_type: CoolingType::Air,
                active_mode: self.last_applied_mode(),
                default_mode: Some(ThermalMode::UsttBalanced),
                fans: vec![FanReading {
                    id: 50,
                    rpm: 2400,
                    percent: 40,
                    effective_temp_c: temp,
                }],
                sensors,
                tcc: None,
                power: None,
                battery: None,
                gpu: None,
                mux_enabled: None,
                intel_boost_enabled: None,
                bios_extras: None,
            })
        }

        fn apply_thermal_mode(&self, mode: ThermalMode) -> Result<(), HwError> {
            if *self.fail_apply_mode.lock().unwrap() {
                return Err(HwError::Wmi("simulated apply error".into()));
            }
            self.applied_modes.lock().unwrap().push(mode);
            Ok(())
        }

        fn set_fan_offset(&self, fan_id: u8, addon_percent: u8) -> Result<(), HwError> {
            if *self.fail_fan_offset.lock().unwrap() {
                return Err(HwError::Wmi("simulated offset error".into()));
            }
            self.fan_offsets.lock().unwrap().push((fan_id, addon_percent));
            Ok(())
        }

        fn set_tcc_offset(&self, _offset: u8) -> Result<(), HwError> {
            Ok(())
        }

        fn set_mux_switch(&self, _enable: bool) -> Result<(), HwError> {
            Ok(())
        }

        fn set_intel_boost(&self, _enable: bool) -> Result<(), HwError> {
            Ok(())
        }

        fn set_touchpad_backlight(&self, enable: bool) -> Result<(), HwError> {
            self.touchpad_writes.lock().unwrap().push(enable);
            Ok(())
        }

        fn set_boot_sound(&self, enable: bool) -> Result<(), HwError> {
            self.boot_sound_writes.lock().unwrap().push(enable);
            Ok(())
        }
    }

    fn temp_config_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "auroracore-svc-test-{name}-{}.toml",
            std::process::id()
        ))
    }

    fn new_test_coordinator_in_custom_mode() -> ServiceCoordinator<MockBackend> {
        let mut cfg = AuroraConfig::default();
        cfg.ac_default_mode = ThermalMode::Custom;
        cfg.fans.push(FanConfigEntry {
            fan_id: 50,
            sensor_id: Some(1),
            mode: FanControlMode::Curve {
                points: vec![
                    CurvePoint {
                        temp_c: 40,
                        percent: 20,
                    },
                    CurvePoint {
                        temp_c: 80,
                        percent: 80,
                    },
                ],
            },
            hysteresis_percent: 3,
        });
        ServiceCoordinator::new(MockBackend::new(), cfg, temp_config_path("custom"), true)
    }

    fn new_test_coordinator_with_game_rule(
        exe_name: &str,
        ac_mode: ThermalMode,
        dc_mode: ThermalMode,
    ) -> ServiceCoordinator<MockBackend> {
        let mut cfg = AuroraConfig::default();
        cfg.ac_default_mode = ThermalMode::UsttBalanced;
        cfg.dc_default_mode = ThermalMode::UsttQuiet;
        cfg.upsert_game_rule(GameProfileRule {
            exe_name: exe_name.to_string(),
            thermal_mode: ac_mode,
            dc_mode: Some(dc_mode),
            g_mode: false,
            enabled: true,
        })
        .unwrap();
        ServiceCoordinator::new(MockBackend::new(), cfg, temp_config_path("game"), true)
    }

    #[test]
    fn test_coordinator_shutdown_restores_balanced() {
        let coord = new_test_coordinator_in_custom_mode();
        coord.shutdown();
        assert_eq!(
            coord.backend().last_applied_mode(),
            Some(ThermalMode::UsttBalanced)
        );
    }

    #[test]
    fn test_coordinator_ac_dc_multi_instance_game_and_resume() {
        let coord = new_test_coordinator_with_game_rule(
            "cyberpunk2077.exe",
            ThermalMode::UsttPerformance,
            ThermalMode::UsttCool,
        );
        // Two instances running on AC -> UsttPerformance
        coord.tick(&["cyberpunk2077.exe".into(), "cyberpunk2077.exe".into()]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        // One instance closes, one remains -> stays UsttPerformance
        coord.tick(&["cyberpunk2077.exe".into()]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        // Unplug AC while game still running -> switches to DC game mode (UsttCool)
        coord.on_power_ac_dc(false);
        assert_eq!(coord.active_mode(), ThermalMode::UsttCool);
        // Last instance closes -> returns to DC default
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttQuiet);
        // S3/S4 resume reapplies active mode
        coord.on_system_resume();
        assert!(coord.backend().apply_count() >= 4);
    }

    #[test]
    fn test_coordinator_custom_curve_emergency_95c_applies_full_speed() {
        let coord = new_test_coordinator_in_custom_mode();
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::Custom);

        coord.backend().set_sensor_temp(95);
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttFullSpeed);
        assert_eq!(
            coord.backend().last_applied_mode(),
            Some(ThermalMode::UsttFullSpeed)
        );
    }

    #[test]
    fn test_coordinator_g_mode_exit_to_custom_resets_evaluators() {
        let coord = new_test_coordinator_in_custom_mode();
        coord.tick(&[]);
        assert_eq!(coord.backend().fan_offsets.lock().unwrap().len(), 1);

        assert_eq!(
            coord.handle_request(IpcRequest::ToggleGMode),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::GMode);

        assert_eq!(
            coord.handle_request(IpcRequest::ToggleGMode),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::Custom);

        // Same temperature must re-apply offset because evaluators were reset on Custom restore.
        coord.tick(&[]);
        assert_eq!(coord.backend().fan_offsets.lock().unwrap().len(), 2);
    }

    #[test]
    fn test_legacy_modes_map_to_ustt_on_ac16250() {
        let coord = new_test_coordinator_in_custom_mode();
        assert_eq!(
            coord.handle_request(IpcRequest::SetThermalMode(ThermalMode::Quiet)),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::UsttQuiet);
        assert_eq!(
            coord.handle_request(IpcRequest::SetThermalMode(ThermalMode::Balanced)),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::UsttBalanced);
        assert_eq!(
            coord.handle_request(IpcRequest::SetThermalMode(ThermalMode::Performance)),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        assert_eq!(
            coord.handle_request(IpcRequest::SetThermalMode(ThermalMode::FullSpeed)),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::UsttFullSpeed);
    }

    #[test]
    fn test_emergency_95c_retries_if_apply_fails() {
        let coord = new_test_coordinator_in_custom_mode();
        coord.backend().set_sensor_temp(95);
        *coord.backend().fail_apply_mode.lock().unwrap() = true;
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::Custom);

        *coord.backend().fail_apply_mode.lock().unwrap() = false;
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttFullSpeed);
    }

    #[test]
    fn test_set_fan_config_switches_to_custom_and_retries_offset_error() {
        let mut cfg = AuroraConfig::default();
        cfg.ac_default_mode = ThermalMode::UsttBalanced;
        let path = temp_config_path("fan-custom");
        let coord = ServiceCoordinator::new(MockBackend::new(), cfg, path.clone(), true);

        let entry = FanConfigEntry {
            fan_id: 50,
            sensor_id: Some(1),
            mode: FanControlMode::Fixed { percent: 70 },
            hysteresis_percent: 3,
        };
        assert_eq!(
            coord.handle_request(IpcRequest::SetFanConfig(entry)),
            IpcResponse::Ok
        );
        assert_eq!(coord.active_mode(), ThermalMode::Custom);

        *coord.backend().fail_fan_offset.lock().unwrap() = true;
        coord.tick(&[]);
        assert!(coord.backend().fan_offsets.lock().unwrap().is_empty());

        *coord.backend().fail_fan_offset.lock().unwrap() = false;
        coord.tick(&[]);
        assert_eq!(coord.backend().fan_offsets.lock().unwrap().as_slice(), &[(50, 70)]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn test_poll_failure_failsafe_restores_ustt_balanced_after_3_errors() {
        let coord = new_test_coordinator_in_custom_mode();
        *coord.backend().fail_poll.lock().unwrap() = true;
        coord.tick(&[]);
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::Custom);
        coord.tick(&[]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttBalanced);
    }

    #[test]
    fn test_shutdown_blocks_subsequent_mutating_requests_and_default_mode_persists() {
        let path = temp_config_path("default-mode");
        let coord = ServiceCoordinator::new(
            MockBackend::new(),
            AuroraConfig::default(),
            path.clone(),
            true,
        );
        assert_eq!(
            coord.handle_request(IpcRequest::SetDefaultMode {
                ac: true,
                mode: ThermalMode::UsttPerformance,
            }),
            IpcResponse::Ok
        );
        let reloaded = AuroraConfig::load_or_default(&path).unwrap();
        assert_eq!(reloaded.ac_default_mode, ThermalMode::UsttPerformance);

        coord.shutdown();
        let resp = coord.handle_request(IpcRequest::SetThermalMode(ThermalMode::Custom));
        assert!(matches!(resp, IpcResponse::Error(_)));
        assert_eq!(coord.active_mode(), ThermalMode::UsttBalanced);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn test_game_rule_uses_explicit_dc_mode() {
        let coord = new_test_coordinator_with_game_rule(
            "indie.exe",
            ThermalMode::UsttPerformance,
            ThermalMode::UsttQuiet,
        );
        coord.tick(&["indie.exe".into()]);
        assert_eq!(coord.active_mode(), ThermalMode::UsttPerformance);
        coord.on_power_ac_dc(false);
        assert_eq!(coord.active_mode(), ThermalMode::UsttQuiet);
    }

    #[test]
    fn test_v2_ipc_requests_touchpad_bootsound_and_gpu_oc() {
        let path = temp_config_path("v2-reqs");
        let coord = ServiceCoordinator::new(
            MockBackend::new(),
            AuroraConfig::default(),
            path.clone(),
            true,
        );

        assert_eq!(
            coord.handle_request(IpcRequest::SetTouchpadBacklight(false)),
            IpcResponse::Ok
        );
        assert_eq!(
            coord.handle_request(IpcRequest::SetBootSound(true)),
            IpcResponse::Ok
        );
        assert_eq!(
            coord.handle_request(IpcRequest::SetGpuOcConfig {
                core_offset_mhz: 120,
                mem_offset_mhz: 250,
            }),
            IpcResponse::Ok
        );
        assert!(matches!(
            coord.handle_request(IpcRequest::SetGpuOcConfig {
                core_offset_mhz: 900,
                mem_offset_mhz: 0,
            }),
            IpcResponse::Error(_)
        ));

        assert_eq!(coord.backend().touchpad_writes.lock().unwrap().as_slice(), &[false]);
        assert_eq!(coord.backend().boot_sound_writes.lock().unwrap().as_slice(), &[true]);

        let reloaded = AuroraConfig::load_or_default(&path).unwrap();
        assert_eq!(reloaded.touchpad_backlight_enabled, Some(false));
        assert_eq!(reloaded.boot_sound_enabled, Some(true));
        assert_eq!(reloaded.gpu_core_offset_mhz, 120);
        assert_eq!(reloaded.gpu_mem_offset_mhz, 250);
        let _ = std::fs::remove_file(path);
    }
}

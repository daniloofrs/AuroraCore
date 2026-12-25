pub const VK_F17: u16 = 128;
pub const VK_F20: u16 = 131;
pub const VK_LWIN: u16 = 91;
pub const LWIN_SUPPRESS_MS: u64 = 200;
pub const DEBOUNCE_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleGMode,
    ToggleStealthQuiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKeyEvent {
    pub vkey: u16,
    pub make_code: u16,
    pub flags: u16,
    pub now_ms: u64,
}

#[derive(Debug, Default)]
pub struct HotkeyFilter {
    last_lwin_ms: Option<u64>,
    last_trigger_ms: Option<u64>,
    f17_down: bool,
    f20_down: bool,
}

impl HotkeyFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn process(&mut self, ev: RawKeyEvent) -> Option<HotkeyAction> {
        // Track key-up (RI_KEY_BREAK = 1, including extended RI_KEY_E0 | RI_KEY_BREAK).
        if (ev.flags & 1) != 0 {
            match (ev.vkey, ev.make_code) {
                (VK_F17, _) => self.f17_down = false,
                (VK_F20, _) | (255, 18) => self.f20_down = false,
                _ => {}
            }
            return None;
        }

        // Accept keydown only: RI_KEY_MAKE (0) or RI_KEY_E0 (2).
        if ev.flags != 0 && ev.flags != 2 {
            return None;
        }

        if ev.vkey == VK_LWIN {
            self.last_lwin_ms = Some(ev.now_ms);
            return None;
        }

        if self
            .last_lwin_ms
            .is_some_and(|t| ev.now_ms.saturating_sub(t) < LWIN_SUPPRESS_MS)
        {
            return None;
        }

        let action = match (ev.vkey, ev.make_code) {
            (VK_F17, _) => {
                if self.f17_down {
                    return None;
                }
                self.f17_down = true;
                HotkeyAction::ToggleGMode
            }
            (VK_F20, _) | (255, 18) => {
                if self.f20_down {
                    return None;
                }
                self.f20_down = true;
                HotkeyAction::ToggleStealthQuiet
            }
            _ => return None,
        };

        if self
            .last_trigger_ms
            .is_some_and(|t| ev.now_ms.saturating_sub(t) < DEBOUNCE_MS)
        {
            return None;
        }

        self.last_trigger_ms = Some(ev.now_ms);
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hotkey_filter_ignores_keyup_repeat_and_lwin_chord() {
        let mut filter = HotkeyFilter::new();
        // Key-up (RI_KEY_BREAK = 1) must be ignored
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 128,
                make_code: 0,
                flags: 1,
                now_ms: 1000
            }),
            None
        );
        // LWIN pressed at 2000ms -> F17 at 2150ms (<200ms) must be ignored
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 91,
                make_code: 0,
                flags: 0,
                now_ms: 2000
            }),
            None
        );
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 128,
                make_code: 0,
                flags: 0,
                now_ms: 2150
            }),
            None
        );
        // F17 at 2500ms -> ToggleGMode
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 128,
                make_code: 0,
                flags: 0,
                now_ms: 2500
            }),
            Some(HotkeyAction::ToggleGMode)
        );
        // Repeat burst within 250ms -> ignored
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 128,
                make_code: 0,
                flags: 2,
                now_ms: 2600
            }),
            None
        );
        // Stealth F20 (vkey 131) after debounce
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 131,
                make_code: 0,
                flags: 0,
                now_ms: 3000
            }),
            Some(HotkeyAction::ToggleStealthQuiet)
        );
    }

    #[test]
    fn test_hotkey_filter_supports_stealth_fallback_make_code() {
        let mut filter = HotkeyFilter::new();
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: 255,
                make_code: 18,
                flags: 0,
                now_ms: 1000
            }),
            Some(HotkeyAction::ToggleStealthQuiet)
        );
    }

    #[test]
    fn test_hotkey_filter_suppresses_held_key_autorepeat_until_break() {
        let mut filter = HotkeyFilter::new();
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: VK_F17,
                make_code: 0,
                flags: 0,
                now_ms: 2500
            }),
            Some(HotkeyAction::ToggleGMode)
        );
        // Held key auto-repeat past debounce window with no RI_KEY_BREAK must be suppressed.
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: VK_F17,
                make_code: 0,
                flags: 0,
                now_ms: 3000
            }),
            None
        );
        // Break clears held state; next make fires again.
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: VK_F17,
                make_code: 0,
                flags: 1,
                now_ms: 3100
            }),
            None
        );
        assert_eq!(
            filter.process(RawKeyEvent {
                vkey: VK_F17,
                make_code: 0,
                flags: 0,
                now_ms: 3500
            }),
            Some(HotkeyAction::ToggleGMode)
        );
    }
}

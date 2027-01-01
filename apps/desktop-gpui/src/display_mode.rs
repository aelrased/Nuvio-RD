//! Opt-in OS display refresh-rate switching (upstream `FrameRateUtils` counterpart, phase 3B).
//!
//! Windows changes the primary display's mode with `ChangeDisplaySettingsExW` without writing
//! the registry (temporary mode), remembers the original mode and restores it on stop, error,
//! leaving fullscreen, minimising or when the player thread ends. Other platforms keep libmpv's
//! display pacing and report the switch setting as unsupported until they get platform code.

/// One display mode, as both the pure chooser and the OS backend see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModeCandidate {
    pub width: u32,
    pub height: u32,
    pub bits: u32,
    pub hz: f64,
}

/// Picks a mode with the same resolution at the refresh rate closest to `target_hz`.
/// 59.94 matches a 60 Hz mode within half a hertz; absent modes yield `None` so playback
/// simply keeps the current display mode.
pub(crate) fn pick_mode(
    current: ModeCandidate,
    modes: &[ModeCandidate],
    target_hz: f64,
) -> Option<usize> {
    if !target_hz.is_finite() || target_hz <= 0.0 || !current.hz.is_finite() {
        return None;
    }
    modes
        .iter()
        .enumerate()
        .filter(|(_, mode)| {
            mode.width == current.width
                && mode.height == current.height
                && mode.bits >= current.bits
                && mode.hz.is_finite()
                && mode.hz > 0.0
                && (mode.hz - target_hz).abs() <= 0.5
        })
        .min_by(|(_, a), (_, b)| {
            (a.hz - target_hz)
                .abs()
                .partial_cmp(&(b.hz - target_hz).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.bits.cmp(&a.bits))
                .then_with(|| b.hz.total_cmp(&a.hz))
        })
        .map(|(index, _)| index)
}

/// A display mode switch that can be undone. Linux/macOS return `Unsupported` for now.
pub(crate) struct DisplayRefreshSwitcher {
    #[cfg(windows)]
    original: Option<windows::Win32::Graphics::Gdi::DEVMODEW>,
    #[cfg(windows)]
    applied: Option<f64>,
}

impl DisplayRefreshSwitcher {
    pub(crate) fn new() -> Self {
        Self {
            #[cfg(windows)]
            original: None,
            #[cfg(windows)]
            applied: None,
        }
    }

    /// Whether this build can call the OS mode switch.
    pub(crate) const fn supported() -> bool {
        cfg!(windows)
    }

    /// Switches to the closest mode for `target_hz` (when fullscreen). Returns whether the
    /// display mode changed. Never stores the mode in the registry.
    pub(crate) fn apply(&mut self, target_hz: f64) -> Result<bool, String> {
        if !target_hz.is_finite() || target_hz <= 0.0 {
            return Ok(false);
        }
        #[cfg(windows)]
        {
            self.apply_windows(target_hz)
        }
        #[cfg(not(windows))]
        {
            let _ = target_hz;
            Err("Switching the display refresh rate is not supported on this platform yet.".into())
        }
    }

    /// Restores the mode that was active before the first switch. Safe to call repeatedly.
    pub(crate) fn restore(&mut self) -> bool {
        #[cfg(windows)]
        {
            self.restore_windows()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[cfg(windows)]
    fn apply_windows(&mut self, target_hz: f64) -> Result<bool, String> {
        use windows::Win32::Graphics::Gdi::{
            CDS_FULLSCREEN, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
            DM_BITSPERPEL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, EnumDisplaySettingsW,
        };
        use windows::core::PCWSTR;

        let current = current_mode().ok_or("The current display mode could not be read.")?;
        // Already close enough to the wanted rate: no switch needed. If we had switched to
        // another rate earlier, undo that first.
        if (f64::from(current.dmDisplayFrequency) - target_hz).abs() <= 0.5 {
            if self.applied.is_some() {
                self.restore_windows();
            }
            return Ok(false);
        }
        let current_candidate = candidate_of(&current);
        let mut candidates = Vec::new();
        let mut raw_modes = Vec::new();
        for index in 0..4096u32 {
            // SAFETY: `mode` is a valid zero-initialised DEVMODEW with dmSize set below.
            let mut mode = DEVMODEW::default();
            mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            let ok = unsafe {
                EnumDisplaySettingsW(
                    PCWSTR::null(),
                    windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(index),
                    &mut mode,
                )
            };
            if !ok.as_bool() {
                break;
            }
            candidates.push(candidate_of(&mode));
            raw_modes.push(mode);
        }
        let Some(index) = pick_mode(current_candidate, &candidates, target_hz) else {
            return Err(format!(
                "No {}x{} display mode is close to {} Hz.",
                current_candidate.width, current_candidate.height, target_hz
            ));
        };
        let mut target = raw_modes[index];
        target.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
        let result = unsafe {
            ChangeDisplaySettingsExW(PCWSTR::null(), Some(&target), None, CDS_FULLSCREEN, None)
        };
        if result != DISP_CHANGE_SUCCESSFUL {
            log::warn!(
                "display refresh switch to {} Hz failed (code {})",
                target_hz,
                result.0
            );
            return Err(format!(
                "The display refused the {} Hz mode (code {}).",
                target_hz, result.0
            ));
        }
        if self.original.is_none() {
            self.original = Some(current);
        }
        self.applied = Some(target_hz);
        log::info!(
            "display refresh switched to {} Hz (was {} Hz)",
            target_hz,
            current_candidate.hz
        );
        Ok(true)
    }

    #[cfg(windows)]
    fn restore_windows(&mut self) -> bool {
        use windows::Win32::Graphics::Gdi::{
            CDS_FULLSCREEN, ChangeDisplaySettingsExW, DISP_CHANGE_SUCCESSFUL,
        };
        use windows::core::PCWSTR;

        let Some(original) = self.original.take() else {
            self.applied = None;
            return false;
        };
        let result = unsafe {
            ChangeDisplaySettingsExW(PCWSTR::null(), Some(&original), None, CDS_FULLSCREEN, None)
        };
        self.applied = None;
        let restored = result == DISP_CHANGE_SUCCESSFUL;
        if !restored {
            log::warn!("display refresh restore failed (code {})", result.0);
        }
        restored
    }
}

impl Drop for DisplayRefreshSwitcher {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(windows)]
fn current_mode() -> Option<windows::Win32::Graphics::Gdi::DEVMODEW> {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
    };
    use windows::core::PCWSTR;

    let mut mode = DEVMODEW::default();
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    // SAFETY: `mode` is a valid sized DEVMODEW pointer.
    if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
        Some(mode)
    } else {
        None
    }
}

#[cfg(windows)]
fn candidate_of(mode: &windows::Win32::Graphics::Gdi::DEVMODEW) -> ModeCandidate {
    ModeCandidate {
        width: mode.dmPelsWidth,
        height: mode.dmPelsHeight,
        bits: mode.dmBitsPerPel,
        hz: f64::from(mode.dmDisplayFrequency),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, bits: u32, hz: f64) -> ModeCandidate {
        ModeCandidate {
            width,
            height,
            bits,
            hz,
        }
    }

    #[test]
    fn picks_the_closest_refresh_rate_for_the_same_resolution() {
        let current = mode(1920, 1080, 32, 60.0);
        let modes = [
            mode(1920, 1080, 32, 50.0),
            mode(1920, 1080, 32, 59.94),
            mode(1920, 1080, 32, 60.0),
            mode(1920, 1080, 32, 24.0),
            mode(1280, 720, 32, 24.0),
        ];
        assert_eq!(pick_mode(current, &modes, 23.976), Some(3));
        assert_eq!(pick_mode(current, &modes, 59.94), Some(1));
        assert_eq!(pick_mode(current, &modes, 24.0), Some(3));
        assert_eq!(pick_mode(current, &modes, 25.0), None);
    }

    #[test]
    fn prefers_32_bit_modes_and_ignores_invalid_targets() {
        let current = mode(2560, 1440, 32, 120.0);
        let modes = [
            mode(2560, 1440, 16, 60.0),
            mode(2560, 1440, 32, 60.0),
            mode(2560, 1440, 32, 59.0),
        ];
        assert_eq!(pick_mode(current, &modes, 60.0), Some(1));
        assert_eq!(pick_mode(current, &modes, f64::NAN), None);
        assert_eq!(pick_mode(current, &modes, 0.0), None);
    }

    #[test]
    fn unsupported_platforms_keep_playback_untouched() {
        assert_eq!(DisplayRefreshSwitcher::supported(), cfg!(windows));
        let mut switcher = DisplayRefreshSwitcher::new();
        if !cfg!(windows) {
            assert!(switcher.apply(24.0).is_err());
            assert!(!switcher.restore());
        }
    }
}

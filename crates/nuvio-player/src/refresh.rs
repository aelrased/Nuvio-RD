//! Display refresh-rate matching policy (desktop counterpart of NuvioTV's `FrameRateUtils`).
//!
//! libmpv can pace video to the monitor with `video-sync=display-resample`. This module only
//! decides whether that makes sense for the current source and which display rate would fit;
//! switching the monitor mode itself is a later, opt-in platform feature.

const MIN_FPS: f64 = 1.0;
const MAX_FPS: f64 = 240.0;
const MIN_HZ: f64 = 10.0;
const MAX_HZ: f64 = 500.0;
/// 0.5% covers 23.976 vs 24.000 and 59.94 vs 60.00 without accepting 24 on 25 or 50 on 60.
const TOLERANCE: f64 = 0.005;
/// `video-sync-max-video-change`: allow a few percent of drift before correcting/speeding.
pub const MAX_VIDEO_CHANGE: &str = "10.000";
const STANDARD_HZ: [f64; 15] = [
    23.976, 24.0, 25.0, 29.97, 30.0, 47.952, 48.0, 50.0, 59.94, 60.0, 100.0, 119.88, 120.0,
    144.0, 240.0,
];

/// What libmpv reports about the source and what GPUI reports for the active display.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RefreshInputs {
    pub container_fps: Option<f64>,
    pub estimated_fps: Option<f64>,
    pub interlaced: bool,
    /// Variable frame rate hint from the runtime; VFR is never paced to a fixed rate.
    pub vfr: bool,
    pub display_hz: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RefreshMatch {
    #[default]
    Unknown,
    NoDisplay,
    Exact,
    Double,
    Half,
    Multiple(u32),
    SwitchCandidate,
}

impl RefreshMatch {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NoDisplay => "no-display",
            Self::Exact => "exact",
            Self::Double => "double",
            Self::Half => "half",
            Self::Multiple(_) => "multiple",
            Self::SwitchCandidate => "switch-candidate",
        }
    }
}

/// Chosen pacing options and, when the monitor does not fit, the display rate to switch to later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefreshDecision {
    pub source_fps: f64,
    /// Frame rate after doubling for interlaced sources (29.97 interlaced -> 59.94).
    pub field_rate: f64,
    pub display_hz: Option<f64>,
    /// Nearest standard display rate for the field rate (the switch target in phase 3B).
    pub target_hz: Option<f64>,
    pub matched: RefreshMatch,
    pub pace: bool,
    /// `display-fps` override for libmpv when the actual display rate is known.
    pub display_fps_override: Option<f64>,
}

impl Default for RefreshDecision {
    fn default() -> Self {
        Self {
            source_fps: 0.0,
            field_rate: 0.0,
            display_hz: None,
            target_hz: None,
            matched: RefreshMatch::Unknown,
            pace: false,
            display_fps_override: None,
        }
    }
}

impl RefreshDecision {
    /// The mpv options for pace-only matching (when Motion Smoothing is off).
    pub fn options(&self) -> Vec<(&'static str, String)> {
        if !self.pace {
            return Vec::new();
        }
        let mut options = vec![
            ("video-sync", "display-resample".to_owned()),
            ("video-sync-max-video-change", MAX_VIDEO_CHANGE.to_owned()),
        ];
        if let Some(hz) = self.display_fps_override {
            options.push(("display-fps", format!("{hz:.3}")));
        }
        options
    }

    pub fn target_c_hz(&self) -> Option<u32> {
        self.target_hz
            .map(|hz| (hz * 100.0).round().clamp(0.0, f64::from(u32::MAX)) as u32)
    }
}

fn valid_fps(fps: Option<f64>) -> Option<f64> {
    fps.filter(|fps| fps.is_finite() && (MIN_FPS..=MAX_FPS).contains(fps))
}

fn valid_hz(hz: Option<f64>) -> Option<f64> {
    hz.filter(|hz| hz.is_finite() && (MIN_HZ..=MAX_HZ).contains(hz))
}

fn nearest_standard(field_rate: f64) -> f64 {
    STANDARD_HZ
        .into_iter()
        .min_by(|a, b| {
            (a - field_rate)
                .abs()
                .partial_cmp(&(b - field_rate).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(field_rate)
}

/// Decides whether pacing is usable and how the display rate compares with the source.
pub fn decide(inputs: RefreshInputs) -> RefreshDecision {
    let display_hz = valid_hz(inputs.display_hz);
    let source = valid_fps(inputs.container_fps).or_else(|| valid_fps(inputs.estimated_fps));
    let Some(source_fps) = source.filter(|_| !inputs.vfr) else {
        return RefreshDecision {
            display_hz,
            ..Default::default()
        };
    };
    let field_rate = if inputs.interlaced {
        source_fps * 2.0
    } else {
        source_fps
    };
    let target_hz = nearest_standard(field_rate);
    let Some(display_hz) = display_hz else {
        return RefreshDecision {
            source_fps,
            field_rate,
            display_hz: None,
            target_hz: Some(target_hz),
            matched: RefreshMatch::NoDisplay,
            pace: true,
            display_fps_override: None,
        };
    };
    let ratio = display_hz / field_rate;
    let close = |multiple: f64| (ratio - multiple).abs() <= multiple * TOLERANCE;
    let matched = if close(1.0) {
        RefreshMatch::Exact
    } else if close(2.0) {
        RefreshMatch::Double
    } else if close(0.5) {
        RefreshMatch::Half
    } else if let Some(multiple) = (3..=8).find(|multiple| close(f64::from(*multiple))) {
        RefreshMatch::Multiple(multiple as u32)
    } else {
        RefreshMatch::SwitchCandidate
    };
    RefreshDecision {
        source_fps,
        field_rate,
        display_hz: Some(display_hz),
        target_hz: Some(target_hz),
        matched,
        pace: true,
        display_fps_override: Some(display_hz),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(fps: Option<f64>, hz: Option<f64>) -> RefreshInputs {
        RefreshInputs {
            container_fps: fps,
            display_hz: hz,
            ..Default::default()
        }
    }

    #[test]
    fn standard_rates_match_their_common_displays() {
        for (fps, hz, expected) in [
            (23.976, 23.976, RefreshMatch::Exact),
            (24.0, 24.0, RefreshMatch::Exact),
            (23.976, 24.0, RefreshMatch::Exact),
            (25.0, 25.0, RefreshMatch::Exact),
            (25.0, 50.0, RefreshMatch::Double),
            (30.0, 60.0, RefreshMatch::Double),
            (30.0, 30.0, RefreshMatch::Exact),
            (50.0, 50.0, RefreshMatch::Exact),
            (50.0, 100.0, RefreshMatch::Double),
            (59.94, 60.0, RefreshMatch::Exact),
            (60.0, 120.0, RefreshMatch::Double),
            (23.976, 47.952, RefreshMatch::Double),
            (25.0, 50.0, RefreshMatch::Double),
            (24.0, 72.0, RefreshMatch::Multiple(3)),
        ] {
            let decision = decide(inputs(Some(fps), Some(hz)));
            assert_eq!(decision.matched, expected, "{fps} on {hz}");
            assert!(decision.pace, "{fps} on {hz}");
            assert_eq!(decision.display_fps_override, Some(hz));
            assert_eq!(decision.field_rate, fps);
        }
    }

    #[test]
    fn interlaced_297_becomes_the_5994_field_rate() {
        let decision = decide(RefreshInputs {
            container_fps: Some(29.97),
            interlaced: true,
            display_hz: Some(60.0),
            ..Default::default()
        });
        assert_eq!(decision.field_rate, 59.94);
        assert_eq!(decision.matched, RefreshMatch::Exact);
        assert_eq!(decision.target_hz, Some(59.94));

        let pal = decide(RefreshInputs {
            container_fps: Some(25.0),
            interlaced: true,
            display_hz: Some(50.0),
            ..Default::default()
        });
        assert_eq!(pal.field_rate, 50.0);
        assert_eq!(pal.matched, RefreshMatch::Exact);
    }

    #[test]
    fn mismatched_display_is_a_switch_candidate_with_the_nearest_target() {
        let decision = decide(inputs(Some(23.976), Some(60.0)));
        assert_eq!(decision.matched, RefreshMatch::SwitchCandidate);
        assert_eq!(decision.target_hz, Some(23.976));
        assert_eq!(decision.display_fps_override, Some(60.0));
        assert!(decision.pace);

        let pal = decide(inputs(Some(25.0), Some(60.0)));
        assert_eq!(pal.matched, RefreshMatch::SwitchCandidate);
        assert_eq!(pal.target_hz, Some(25.0));

        let high = decide(inputs(Some(60.0), Some(30.0)));
        assert_eq!(high.matched, RefreshMatch::Half);
        assert_eq!(high.target_hz, Some(60.0));
    }

    #[test]
    fn vfr_and_unknown_rates_do_not_enable_display_sync() {
        let vfr = decide(RefreshInputs {
            container_fps: Some(23.976),
            vfr: true,
            display_hz: Some(60.0),
            ..Default::default()
        });
        assert_eq!(vfr.matched, RefreshMatch::Unknown);
        assert!(!vfr.pace);
        assert!(vfr.options().is_empty());

        // HLS without declared or measured frame rate.
        let unknown = decide(inputs(None, Some(60.0)));
        assert_eq!(unknown.matched, RefreshMatch::Unknown);
        assert!(!unknown.pace);

        let invalid = decide(inputs(Some(0.0), Some(60.0)));
        assert!(!invalid.pace);
    }

    #[test]
    fn measured_rate_is_a_fallback_and_unknown_display_still_paces() {
        let estimated = decide(RefreshInputs {
            container_fps: None,
            estimated_fps: Some(24.0),
            display_hz: Some(60.0),
            ..Default::default()
        });
        assert_eq!(estimated.source_fps, 24.0);
        assert_eq!(estimated.matched, RefreshMatch::SwitchCandidate);

        let no_display = decide(inputs(Some(24.0), None));
        assert_eq!(no_display.matched, RefreshMatch::NoDisplay);
        assert!(no_display.pace);
        assert_eq!(no_display.display_fps_override, None);
        assert_eq!(no_display.target_hz, Some(24.0));
        assert_eq!(
            no_display.options(),
            [
                ("video-sync", "display-resample".to_string()),
                ("video-sync-max-video-change", "10.000".to_string()),
            ]
        );
    }

    #[test]
    fn options_override_display_fps_only_when_known() {
        let decision = decide(inputs(Some(24.0), Some(60.0)));
        assert_eq!(
            decision.options(),
            [
                ("video-sync", "display-resample".to_string()),
                ("video-sync-max-video-change", "10.000".to_string()),
                ("display-fps", "60.000".to_string()),
            ]
        );
        assert_eq!(decision.target_c_hz(), Some(2400));
        let off = decide(inputs(Some(24.0), Some(60.0)));
        assert!(off.options().iter().any(|(name, _)| *name == "video-sync"));
    }
}

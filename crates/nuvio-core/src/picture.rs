//! Player image enhancement, colour and motion preferences (ported from NuvioAstra's
//! `levels.rs` + `picture.rs` types). The mpv shader chain and properties live in
//! `nuvio-player::picture`.
use serde::{Deserialize, Serialize};

/// Motion interpolation (`display-resample` + `interpolation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Motion {
    #[default]
    Off,
    /// Even cadence, the original look.
    Steady,
    /// Neighbouring frames blended up to the monitor's refresh rate.
    Fluid,
}

impl Motion {
    pub fn name(self) -> &'static str {
        match self {
            Motion::Off => "off",
            Motion::Steady => "steady",
            Motion::Fluid => "fluid",
        }
    }

    pub fn from_name(name: &str) -> Self {
        [Motion::Steady, Motion::Fluid]
            .into_iter()
            .find(|m| m.name() == name.trim())
            .unwrap_or_default()
    }

    /// Every level sets every property, so switching never leaves values of the previous one.
    pub fn properties(self) -> [(&'static str, &'static str); 4] {
        let (sync, interpolation, tscale, threshold) = match self {
            Motion::Off => ("audio", "no", "oversample", "0.01"),
            Motion::Steady => ("display-resample", "yes", "oversample", "0.01"),
            // -1: blend also when the monitor rate is a multiple of the video's.
            Motion::Fluid => ("display-resample", "yes", "mitchell", "-1"),
        };
        [
            ("video-sync", sync),
            ("interpolation", interpolation),
            ("tscale", tscale),
            ("interpolation-threshold", threshold),
        ]
    }
}

/// Which Anime4K shader set a level uses: the templates' lower-end (fast) or higher-end (quality).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Fast,
    Quality,
}

/// Image enhancement level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Enhancement {
    #[default]
    Off,
    Movies,
    AnimeFast,
    AnimeQuality,
}

impl Enhancement {
    pub fn name(self) -> &'static str {
        match self {
            Enhancement::Off => "off",
            Enhancement::Movies => "movies",
            Enhancement::AnimeFast => "animeFast",
            Enhancement::AnimeQuality => "animeQuality",
        }
    }

    pub fn from_name(name: &str) -> Self {
        [
            Enhancement::Movies,
            Enhancement::AnimeFast,
            Enhancement::AnimeQuality,
        ]
        .into_iter()
        .find(|e| e.name() == name.trim())
        .unwrap_or_default()
    }

    /// The level the watchdog falls back to.
    pub fn step_down(self) -> Self {
        match self {
            Enhancement::AnimeQuality => Enhancement::AnimeFast,
            _ => Enhancement::Off,
        }
    }

    pub fn weight(self) -> Option<Weight> {
        match self {
            Enhancement::AnimeFast => Some(Weight::Fast),
            Enhancement::AnimeQuality => Some(Weight::Quality),
            Enhancement::Off | Enhancement::Movies => None,
        }
    }
}

/// Anime4K mode (Auto picks by the video's resolution: 1080p = A, 720p = B, SD = A+A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AnimeMode {
    #[default]
    Auto,
    A,
    B,
    C,
    Aa,
    Bb,
    Ca,
}

/// What the user fine-tunes on top of the level. Effects 0–3; colours −50–50.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Picture {
    pub mode: AnimeMode,
    pub denoise: i64,
    pub deblur: i64,
    pub thin: i64,
    pub darken: i64,
    pub deband: i64,
    pub brightness: i64,
    pub contrast: i64,
    pub saturation: i64,
    pub gamma: i64,
    pub hue: i64,
}

pub const MAX_EFFECT: i64 = 3;
pub const COLOR_RANGE: i64 = 50;

impl Picture {
    pub fn sanitized(mut self) -> Self {
        for value in [
            &mut self.denoise,
            &mut self.deblur,
            &mut self.thin,
            &mut self.darken,
            &mut self.deband,
        ] {
            *value = (*value).clamp(0, MAX_EFFECT);
        }
        for value in [
            &mut self.brightness,
            &mut self.contrast,
            &mut self.saturation,
            &mut self.gamma,
            &mut self.hue,
        ] {
            *value = (*value).clamp(-COLOR_RANGE, COLOR_RANGE);
        }
        self
    }

    pub fn has_effects(&self) -> bool {
        self.denoise > 0 || self.deblur > 0 || self.thin > 0 || self.darken > 0
    }

    pub fn without_effects(self) -> Self {
        Self {
            denoise: 0,
            deblur: 0,
            thin: 0,
            darken: 0,
            ..self
        }
    }

    pub fn colors(&self) -> [(&'static str, i64); 5] {
        [
            ("brightness", self.brightness),
            ("contrast", self.contrast),
            ("saturation", self.saturation),
            ("gamma", self.gamma),
            ("hue", self.hue),
        ]
    }

    /// mpv `deband-*` of the banding level (iterations, threshold, range, grain).
    pub fn debanding(&self) -> Option<[(&'static str, &'static str); 5]> {
        let (iterations, threshold, range, grain) = match self.deband {
            1 => ("2", "40", "16", "12"),
            2 => ("3", "56", "18", "16"),
            3 => ("4", "80", "22", "24"),
            _ => return None,
        };
        Some([
            ("deband", "yes"),
            ("deband-iterations", iterations),
            ("deband-threshold", threshold),
            ("deband-range", range),
            ("deband-grain", grain),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_fall_back_to_off() {
        for value in [
            Enhancement::Off,
            Enhancement::Movies,
            Enhancement::AnimeFast,
            Enhancement::AnimeQuality,
        ] {
            assert_eq!(Enhancement::from_name(value.name()), value);
        }
        for value in [Motion::Off, Motion::Steady, Motion::Fluid] {
            assert_eq!(Motion::from_name(value.name()), value);
        }
        assert_eq!(Enhancement::from_name("bogus"), Enhancement::Off);
        assert_eq!(Motion::from_name("bogus"), Motion::Off);
        assert_eq!(Enhancement::AnimeQuality.step_down(), Enhancement::AnimeFast);
        assert_eq!(Enhancement::Movies.step_down(), Enhancement::Off);
    }

    #[test]
    fn picture_values_are_sanitized_to_their_ranges() {
        let picture = Picture {
            mode: AnimeMode::Bb,
            denoise: 9,
            deblur: -4,
            thin: 2,
            darken: 3,
            deband: 7,
            brightness: 90,
            contrast: -80,
            saturation: 25,
            gamma: 0,
            hue: -51,
        }
        .sanitized();
        assert_eq!(
            (picture.denoise, picture.deblur, picture.thin, picture.darken, picture.deband),
            (3, 0, 2, 3, 3)
        );
        assert_eq!(
            (picture.brightness, picture.contrast, picture.saturation, picture.gamma, picture.hue),
            (50, -50, 25, 0, -50)
        );
        assert!(picture.has_effects());
        assert!(!picture.without_effects().has_effects());
        assert!(picture.debanding().is_some());
        assert!(Picture::default().debanding().is_none());
    }

    #[test]
    fn json_uses_camel_case_and_fills_missing_fields() {
        let parsed: Picture =
            serde_json::from_str(r#"{"mode":"aa","denoise":2,"brightness":-10}"#).unwrap();
        assert_eq!(parsed.mode, AnimeMode::Aa);
        assert_eq!(parsed.denoise, 2);
        assert_eq!(parsed.brightness, -10);
        assert_eq!(parsed.hue, 0);
    }
}

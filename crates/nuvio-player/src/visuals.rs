//! Image improvement shared by every platform's libmpv path: Anime4K shaders, effects, colour
//! controls and motion interpolation. Ported from NuvioAstra's `visuals.rs` (the render-API path
//! without a per-frame window watchdog); the base options it may change are restored on Off.
use crate::mpv_session::MpvSession;
use crate::picture::{self, MAX_ANIME_WIDTH, MOVIES, TUNED};
use crate::refresh::{MAX_VIDEO_CHANGE, RefreshDecision};
use nuvio_core::picture::{Enhancement, Motion, Picture};
use std::path::{Path, PathBuf};

/// The picture options the player applies: enhancement level, motion mode and fine-tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PictureSettings {
    pub enhancement: Enhancement,
    pub motion: Motion,
    pub picture: Picture,
}

impl PictureSettings {
    pub fn sanitized(self) -> Self {
        Self {
            picture: self.picture.sanitized(),
            ..self
        }
    }
}

/// What the player has already loaded, and the base mpv values to return to when a level is off.
pub struct Visuals {
    base: Option<Vec<(&'static str, String)>>,
    loaded: Vec<String>,
    compare: bool,
    shader_dir: Option<PathBuf>,
    refresh: RefreshDecision,
}

impl Visuals {
    pub fn new(shader_dir: Option<PathBuf>) -> Self {
        Self {
            base: None,
            loaded: Vec::new(),
            compare: false,
            shader_dir,
            refresh: RefreshDecision::default(),
        }
    }

    /// Display refresh matching for the current source/viewport. Re-apply afterwards.
    pub fn set_refresh(&mut self, refresh: RefreshDecision) {
        self.refresh = refresh;
    }

    /// "Hold to compare": the untouched picture while held.
    pub fn set_compare(&mut self, compare: bool) {
        self.compare = compare;
    }

    pub fn is_comparing(&self) -> bool {
        self.compare
    }

    /// Applies the settings to `session` (properties and `glsl-shaders`). Call after a file
    /// loads and whenever the user changes the settings.
    pub fn apply(&mut self, session: &MpvSession, settings: PictureSettings) -> Result<(), String> {
        let settings = settings.sanitized();
        for (name, value) in motion_options(settings.motion, &self.refresh) {
            session.set_string(name, &value);
        }
        if self.base.is_none() {
            let mut base: Vec<(&'static str, String)> = TUNED
                .iter()
                .filter_map(|&name| session.property_string(name).map(|value| (name, value)))
                .collect();
            for (name, fallback) in [
                ("video-sync-max-video-change", "1.000"),
                ("display-fps", "auto"),
            ] {
                if !base.iter().any(|(known, _)| *known == name) {
                    let value = session
                        .property_string(name)
                        .unwrap_or_else(|| fallback.to_string());
                    base.push((name, value));
                }
            }
            self.base = Some(base);
        }
        let (width, height) = session.video_size();
        let (width, height) = (width as i64, height as i64);
        let size = (width > 0 && height > 0).then_some((width, height));
        let plain = self.compare || size.is_some_and(|(width, _)| width > MAX_ANIME_WIDTH);
        let weight = settings.enhancement.weight().filter(|_| !plain);
        let lines = size.map(|(width, height)| height.max(width * 9 / 16));
        let list = if plain {
            Vec::new()
        } else {
            picture::chain(&settings.picture, weight, lines)
        };
        let names: Vec<String> = list.iter().map(|(name, _)| name.clone()).collect();
        if names != self.loaded {
            if !list.is_empty() {
                let dir = self
                    .shader_dir
                    .as_deref()
                    .ok_or_else(|| "no shader cache folder for picture enhancement".to_string())?;
                let files = write_or_collect(dir, &list)?;
                session.command(&["change-list", "glsl-shaders", "clr", ""]);
                for file in &files {
                    session.command(&["change-list", "glsl-shaders", "append", file]);
                }
            } else if !self.loaded.is_empty() {
                session.command(&["change-list", "glsl-shaders", "clr", ""]);
            }
            self.loaded = names;
        }
        let mut values: Vec<(&'static str, String)> = self.base.clone().unwrap_or_default();
        let mut put = |name: &'static str, value: String| match values.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => values.push((name, value)),
        };
        if !self.compare {
            if settings.enhancement == Enhancement::Movies {
                for (name, value) in MOVIES {
                    put(name, (*value).to_string());
                }
            }
            for (name, value) in settings.picture.debanding().into_iter().flatten() {
                put(name, value.to_string());
            }
            for (name, value) in settings.picture.colors() {
                put(name, value.to_string());
            }
        }
        if self.refresh.pace {
            put("video-sync-max-video-change", MAX_VIDEO_CHANGE.to_string());
            if let Some(hz) = self.refresh.display_fps_override {
                put("display-fps", format!("{hz:.3}"));
            }
        }
        for (name, value) in &values {
            session.set_string(name, value);
        }
        Ok(())
    }
}

/// Motion Smoothing owns interpolation; refresh matching only sets display-resample when motion
/// is off, so it never turns on interpolation by itself.
fn motion_options(motion: Motion, refresh: &RefreshDecision) -> Vec<(&'static str, String)> {
    let mut options: Vec<(&'static str, String)> = motion
        .properties()
        .into_iter()
        .map(|(name, value)| (name, value.to_string()))
        .collect();
    if refresh.pace && motion == Motion::Off
        && let Some((_, sync)) = options.iter_mut().find(|(name, _)| *name == "video-sync")
    {
        *sync = "display-resample".to_owned();
    }
    options
}

fn write_or_collect(dir: &Path, list: &[(String, String)]) -> Result<Vec<String>, String> {
    picture::write_shaders(dir, list).map_err(|error| format!("shader file: {error}"))
}

/// What the watchdog changed on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lowered {
    Motion,
    Enhancement(Enhancement),
    Picture(Picture),
}

const POLL: std::time::Duration = std::time::Duration::from_millis(500);
const MOTION_GRACE: std::time::Duration = std::time::Duration::from_secs(2);
const DROPS_GRACE: std::time::Duration = std::time::Duration::from_secs(6);
const DROPS_WINDOW: std::time::Duration = std::time::Duration::from_secs(5);
const MAX_DROP_SHARE: f64 = 0.12;
const MAX_AV_OFFSET: f64 = 0.25;
const MAX_RATE_EXCESS: f64 = 1.2;
const BAD_POLLS: u32 = 3;

/// Display sync not working here: the video runs far ahead of the sound or too fast.
pub(crate) fn motion_is_broken(rate: f64, speed: f64, av_offset: f64) -> bool {
    av_offset.abs() > MAX_AV_OFFSET || rate > speed * MAX_RATE_EXCESS
}

/// Too many frames dropped in the window, as a share of what the video should show.
pub(crate) fn drops_too_many(dropped: i64, fps: f64, seconds: f64) -> bool {
    dropped as f64 > fps.max(1.0) * seconds * MAX_DROP_SHARE
}

/// Watches playback after the image enhancement/motion settings were applied: when display
/// sync cannot pace the video it turns motion off (and seeks back to where the sound is), and
/// when frames keep dropping it lowers the effects first and then the enhancement level (ported
/// from NuvioAstra's `enhance.rs` rules, without the per-window visibility query).
pub struct Watchdog {
    next_poll: std::time::Instant,
    motion_after: std::time::Instant,
    drops_after: std::time::Instant,
    last_position: Option<(std::time::Instant, f64)>,
    bad_polls: u32,
    drops: Option<(std::time::Instant, i64)>,
}

impl Default for Watchdog {
    fn default() -> Self {
        Self::new()
    }
}

impl Watchdog {
    pub fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            next_poll: now,
            motion_after: now,
            drops_after: now,
            last_position: None,
            bad_polls: 0,
            drops: None,
        }
    }

    /// Playback started or restarted (load, seek, video output recreated): measurements start again.
    pub fn restart(&mut self) {
        let now = std::time::Instant::now();
        self.motion_after = now + MOTION_GRACE;
        self.drops_after = now + DROPS_GRACE;
        self.last_position = None;
        self.bad_polls = 0;
        self.drops = None;
    }

    /// Checks the playback every `POLL`; lowers `settings` and re-applies `visuals` when needed.
    pub fn poll(
        &mut self,
        session: &MpvSession,
        settings: &mut PictureSettings,
        visuals: &mut Visuals,
        now: std::time::Instant,
    ) -> Option<Lowered> {
        if now < self.next_poll {
            return None;
        }
        if settings.motion == Motion::Off
            && settings.enhancement == Enhancement::Off
            && !settings.picture.has_effects()
        {
            return None;
        }
        self.next_poll = now + POLL;
        // `core-idle`: paused, buffering, seeking or ended.
        if session.flag_or("core-idle", true) {
            self.last_position = None;
            self.bad_polls = 0;
            return None;
        }
        if let Some(lowered) = self.check_motion(session, settings, visuals, now) {
            return Some(lowered);
        }
        self.check_drops(session, settings, visuals, now)
    }

    fn check_motion(
        &mut self,
        session: &MpvSession,
        settings: &mut PictureSettings,
        visuals: &mut Visuals,
        now: std::time::Instant,
    ) -> Option<Lowered> {
        if settings.motion == Motion::Off || now < self.motion_after {
            return None;
        }
        let position = session.f64_or("time-pos", f64::NAN);
        if !position.is_finite() {
            return None;
        }
        let (then, before) = self.last_position.replace((now, position))?;
        let rate = (position - before) / now.duration_since(then).as_secs_f64().max(0.001);
        let speed = session.f64_or("speed", 1.0);
        let offset = session.f64_or("avsync", 0.0);
        self.bad_polls = if motion_is_broken(rate, speed, offset) {
            self.bad_polls + 1
        } else {
            0
        };
        if self.bad_polls < BAD_POLLS {
            return None;
        }
        log::info!(
            "display sync is not working here (rate {rate:.2}, A/V {offset:.2} s): motion off"
        );
        // The video ran ahead: return to where the sound is, otherwise it freezes until audio catches up.
        let heard = session.f64_or("audio-pts", f64::NAN);
        settings.motion = Motion::Off;
        if let Err(error) = visuals.apply(session, *settings) {
            log::warn!("motion off: {error}");
        }
        if heard.is_finite() {
            session.command(&["seek", &format!("{heard:.3}"), "absolute+exact"]);
        }
        self.restart();
        Some(Lowered::Motion)
    }

    fn check_drops(
        &mut self,
        session: &MpvSession,
        settings: &mut PictureSettings,
        visuals: &mut Visuals,
        now: std::time::Instant,
    ) -> Option<Lowered> {
        if visuals.is_comparing()
            || (settings.enhancement == Enhancement::Off && !settings.picture.has_effects())
            || now < self.drops_after
        {
            return None;
        }
        let total = session.i64_or("frame-drop-count", -1);
        if total < 0 {
            return None;
        }
        let (since, start) = *self.drops.get_or_insert((now, total));
        let seconds = now.duration_since(since).as_secs_f64();
        if seconds < DROPS_WINDOW.as_secs_f64() {
            return None;
        }
        self.drops = Some((now, total));
        let fps = session.f64_or("container-fps", 24.0);
        let dropped = total - start;
        if !drops_too_many(dropped, fps, seconds) {
            return None;
        }
        // The effects go first: the level is what matters most.
        if settings.picture.has_effects() {
            let lighter = settings.picture.without_effects();
            settings.picture = lighter;
            log::info!("{dropped} frames dropped in {seconds:.0} s: effects off");
            if let Err(error) = visuals.apply(session, *settings) {
                log::warn!("effects not lowered: {error}");
                return None;
            }
            self.restart();
            return Some(Lowered::Picture(lighter));
        }
        let lower = settings.enhancement.step_down();
        if lower == settings.enhancement {
            return None;
        }
        settings.enhancement = lower;
        log::info!(
            "{dropped} frames dropped in {seconds:.0} s: image improvement lowered to {}",
            lower.name()
        );
        if let Err(error) = visuals.apply(session, *settings) {
            log::warn!("image improvement not lowered: {error}");
            return None;
        }
        self.restart();
        Some(Lowered::Enhancement(lower))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_sanitized_before_use() {
        let settings = PictureSettings {
            enhancement: Enhancement::AnimeQuality,
            motion: Motion::Fluid,
            picture: Picture {
                denoise: 10,
                brightness: -90,
                ..Default::default()
            },
        }
        .sanitized();
        assert_eq!(settings.enhancement, Enhancement::AnimeQuality);
        assert_eq!(settings.motion, Motion::Fluid);
        assert_eq!(settings.picture.denoise, 3);
        assert_eq!(settings.picture.brightness, -50);
    }

    #[test]
    fn default_settings_change_nothing() {
        let settings = PictureSettings::default().sanitized();
        assert_eq!(settings.enhancement, Enhancement::Off);
        assert_eq!(settings.motion, Motion::Off);
        assert!(!settings.picture.has_effects());
        assert!(settings.picture.debanding().is_none());
        assert_eq!(Motion::Off.properties()[0], ("video-sync", "audio"));
    }

    #[test]
    fn refresh_matching_paces_without_enabling_interpolation_and_motion_wins() {
        let pace = RefreshDecision {
            pace: true,
            display_fps_override: Some(59.94),
            ..Default::default()
        };
        let off = motion_options(Motion::Off, &pace);
        assert_eq!(off[0], ("video-sync", "display-resample".to_string()));
        assert_eq!(off[1], ("interpolation", "no".to_string()));
        let idle = motion_options(Motion::Off, &RefreshDecision::default());
        assert_eq!(idle[0], ("video-sync", "audio".to_string()));

        let steady = motion_options(Motion::Steady, &pace);
        assert_eq!(steady[0], ("video-sync", "display-resample".to_string()));
        assert_eq!(steady[1], ("interpolation", "yes".to_string()));
        let fluid = motion_options(Motion::Fluid, &pace);
        assert_eq!(fluid[2], ("tscale", "mitchell".to_string()));
        assert_eq!(fluid[3], ("interpolation-threshold", "-1".to_string()));
    }

    #[test]
    fn watchdog_rules() {
        assert!(motion_is_broken(3.008, 1.0, -12.67), "the reported bug");
        assert!(
            motion_is_broken(22.33, 1.0, 0.0),
            "too fast with A/V looking fine"
        );
        assert!(!motion_is_broken(1.001, 1.0, 0.004));
        assert!(!motion_is_broken(2.01, 2.0, 0.01), "2x chosen by the user");
        assert!(drops_too_many(30, 23.976, 5.0));
        assert!(!drops_too_many(3, 23.976, 5.0));
        assert_eq!(Enhancement::AnimeQuality.step_down(), Enhancement::AnimeFast);
        assert_eq!(Enhancement::AnimeFast.step_down(), Enhancement::Off);
        assert_eq!(Enhancement::Movies.step_down(), Enhancement::Off);
    }
}

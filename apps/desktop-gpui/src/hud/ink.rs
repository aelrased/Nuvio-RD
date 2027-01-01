//! The profile's colours on the player, as the release hands them to its overlay
//! (`playerControlsTheme.ts`), and whether the window has room for the larger panels.
use gpui::{App, Global};
use nuvio_core::theme::{self, ThemePalette};

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Ink {
    pub(crate) accent: u32,
    pub(crate) strong: u32,
    pub(crate) on_accent: u32,
    pub(crate) focus: u32,
    pub(crate) elevated: u32,
    pub(crate) card: u32,
    pub(crate) text: u32,
    pub(crate) secondary: u32,
    pub(crate) muted: u32,
    pub(crate) border: u32,
    /// The accent's own colours, when it has more than one.
    pub(crate) gradient: Vec<u32>,
    /// `@media (min-width: 1200px)`.
    pub(crate) wide: bool,
    /// `@media (max-width: 760px)`.
    pub(crate) narrow: bool,
    /// Logical HUD/caption scale: 1.0 above the desktop baseline, smaller at 720p and below.
    pub(crate) scale: f32,
}
impl Global for Ink {}

impl Ink {
    pub(super) fn new(palette: &ThemePalette, width: f32, height: f32) -> Self {
        Self {
            accent: palette.secondary.to_rgb_u32(),
            strong: palette.secondary_variant.to_rgb_u32(),
            on_accent: palette.on_secondary.to_rgb_u32(),
            focus: palette.focus_ring.to_rgb_u32(),
            elevated: palette.background_elevated.to_rgb_u32(),
            card: palette.background_card.to_rgb_u32(),
            text: theme::TEXT_PRIMARY.to_rgb_u32(),
            secondary: theme::TEXT_SECONDARY.to_rgb_u32(),
            muted: theme::TEXT_MUTED.to_rgb_u32(),
            border: theme::BORDER_DEFAULT.to_rgb_u32(),
            gradient: match palette.accent_gradient.as_slice() {
                [_] | [] => Vec::new(),
                stops => stops.iter().map(|stop| stop.to_rgb_u32()).collect(),
            },
            wide: width >= 1_200.,
            narrow: width <= 760.,
            scale: crate::presentation::player_scale(width, height),
        }
    }

    /// What is on screen now. The player sets it with each frame that changes it.
    pub(crate) fn of(cx: &App) -> &Self {
        static PLAIN: std::sync::OnceLock<Ink> = std::sync::OnceLock::new();
        cx.try_global()
            .unwrap_or_else(|| PLAIN.get_or_init(|| Self::new(plain(), 1_000., 820.)))
    }

    /// One of two sizes: in a usual window, and with room; shrunk with the player scale.
    pub(crate) fn size(&self, usual: f32, wide: f32) -> f32 {
        let base = if self.wide { wide } else { usual };
        base * self.scale
    }

    /// A raw player size adjusted for the current viewport.
    pub(crate) fn px(&self, value: f32) -> f32 {
        value * self.scale
    }
}

/// The colours of a player without a profile.
pub(super) fn plain() -> &'static ThemePalette {
    static PLAIN: std::sync::OnceLock<ThemePalette> = std::sync::OnceLock::new();
    PLAIN.get_or_init(|| theme::palette_for(Default::default(), &Default::default()))
}

/// A colour over another one that shows through.
pub(crate) fn alpha(color: u32, share: f32) -> gpui::Rgba {
    gpui::rgba(color << 8 | (share * 255.).round() as u32)
}

//! Launch intro: the animated Nuvio logo played once over the window while the app starts,
//! matching the original app's `LaunchAnimation` (72 frames at 60 fps, then a short fade-out).
//! The frames come from the same animated WebP the GTK4 port shows.
use super::art::moving;
use crate::Player;
use gpui::{App, Context, Div, ObjectFit, RenderImage, div, prelude::*, px, rgb};
use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

const FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// The finished "nuvio" wordmark stays this long before fading, like the original app.
const HOLD_LENGTH: Duration = Duration::from_millis(420);
const FADE_LENGTH: Duration = Duration::from_millis(360);
/// The original shows the artwork in a 220 dp square; the asset is 440 px (2x) for HiDPI.
const LOGO_SIZE: f32 = 220.;
const LOGO_EDGE: u32 = 440;
/// Matches the flattened background of the animated GIF so hidden frames have no edge.
const BACKDROP: u32 = 0x0c0a0c;

static LAUNCH_GIF: LazyLock<Arc<[u8]>> =
    LazyLock::new(|| Arc::from(&include_bytes!("../../assets/launch.gif")[..]));

pub(crate) struct LaunchIntro {
    playback: moving::Player,
    /// When the last frame was reached; the hold and fade start from here.
    ended: Option<Instant>,
    opacity: f32,
    finished: bool,
}

impl LaunchIntro {
    /// Advances the frames and the fade-out; returns whether the intro still has to be drawn.
    fn advance(&mut self, now: Instant, cx: &mut App) -> bool {
        if self.finished {
            return false;
        }
        self.playback.advance(now, cx);
        // Wait for the whole animation (all frames up to the "nuvio" wordmark), then hold it
        // long enough to be read before fading out, as the original LaunchAnimation does.
        if !self.playback.over() {
            self.opacity = 1.0;
            return true;
        }
        let ended = *self.ended.get_or_insert(now);
        let held = now.saturating_duration_since(ended);
        if held < HOLD_LENGTH {
            self.opacity = 1.0;
            return true;
        }
        let progress = (held - HOLD_LENGTH).as_secs_f32() / FADE_LENGTH.as_secs_f32();
        if progress >= 1.0 {
            self.finished = true;
            self.opacity = 0.0;
            return false;
        }
        // Smooth ease-out, matching the original's fade-out motion.
        let eased = 1.0 - (1.0 - progress) * (1.0 - progress);
        self.opacity = (1.0 - eased).max(0.0);
        true
    }
}

impl Player {
    /// Starts the launch intro overlay once the window is about to be shown.
    pub(crate) fn start_launch_intro(&mut self, cx: &mut Context<Player>) {
        if self.launch_intro.is_some() {
            return;
        }
        // UI tests, smoke runs and users who asked for reduced motion get no intro.
        if cfg!(test)
            || std::env::var_os("NUVIO_APP_SMOKE_DIR").is_some()
            || std::env::var_os("NUVIO_GPUI_NO_INTRO").is_some()
            || cx.reduce_motion()
        {
            return;
        }
        let now = Instant::now();
        let Some(playback) = moving::Player::start_buffered(LAUNCH_GIF.clone(), LOGO_EDGE, now, 12) else {
            return;
        };
        self.launch_intro = Some(LaunchIntro {
            playback,
            ended: None,
            opacity: 1.0,
            finished: false,
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME_INTERVAL).await;
                let keep = this.update(cx, |player, cx| {
                    let running = player
                        .launch_intro
                        .as_mut()
                        .is_some_and(|intro| intro.advance(Instant::now(), cx));
                    if !running
                        && let Some(done) = player.launch_intro.take()
                    {
                        done.playback.drop_frame(cx);
                    }
                    cx.notify();
                    running
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The full-window intro layer while it plays; `None` once it has faded out.
    pub(crate) fn launch_intro_overlay(&mut self, cx: &mut Context<Player>) -> Option<Div> {
        let intro = self.launch_intro.as_mut()?;
        let running = intro.advance(Instant::now(), cx);
        if !running {
            if let Some(done) = self.launch_intro.take() {
                done.playback.drop_frame(cx);
            }
            return None;
        }
        let opacity = intro.opacity;
        let frame: Option<Arc<RenderImage>> = intro.playback.shown();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(BACKDROP))
                .opacity(opacity)
                .child(
                    div()
                        .size(px(LOGO_SIZE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(frame, |slot, frame| {
                            slot.child(
                                gpui::img(frame)
                                    .size(px(LOGO_SIZE))
                                    .object_fit(ObjectFit::Contain),
                            )
                        }),
                ),
        )
    }
}

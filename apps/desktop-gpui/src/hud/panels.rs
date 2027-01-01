//! `stream-info-modal` and the chapters; the other panels are in `rails.rs`.
use super::*;

use super::ink::Ink;
use crate::locale_format::Arg;

/// A `−`/`+` round button of a picture stepper row.
fn step_button(
    side: &'static str,
    index: usize,
    glyph: &'static str,
    cx: &Context<Player>,
    run: impl Fn(&mut Player, &mut Context<Player>) + 'static,
) -> Stateful<Div> {
    let ink = Ink::of(cx);
    let (strong, focus) = (ink.strong, ink.focus);
    div()
        .id(gpui::ElementId::Name(format!("picture-{side}-{index}").into()))
        .role(Role::Button)
        .aria_label(glyph.to_owned())
        .flex_none()
        .size(px(ink.px(30.)))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgba(0xffffff14))
        .cursor_pointer()
        .focus_visible(move |s| s.border_2().border_color(rgb(focus)))
        .hover(move |s| s.bg(rgb(strong)))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            run(v, cx);
            v.interact(cx);
        }))
        .child(rails::label(glyph))
}

fn stepper_row(
    index: usize,
    name: &'static str,
    value: i64,
    cx: &Context<Player>,
    change: impl Fn(&mut Player, i64, &mut Context<Player>) + 'static,
) -> Stateful<Div> {
    let ink = Ink::of(cx);
    let change = std::rc::Rc::new(change);
    let decrease = {
        let change = change.clone();
        step_button("minus", index, "−", cx, move |v, cx| change(v, -1, cx))
    };
    let increase = step_button("plus", index, "+", cx, move |v, cx| change(v, 1, cx));
    div()
        .id(("picture-step", index))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .min_h(px(ink.size(42., 50.)))
        .px(px(ink.size(12., 16.)))
        .py(px(ink.size(8., 11.)))
        .child(rails::label(name))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(decrease)
                .child(
                    div()
                        .min_w(px(ink.px(28.)))
                        .text_center()
                        .text_size(px(ink.px(15.)))
                        .text_color(rgba(0xffffffeb))
                        .child(value.to_string()),
                )
                .child(increase),
        )
}

impl Player {
    /// The Picture quality panel: Anime4K level and motion, effects, colours and compare.
    pub(super) fn picture_rows(&self, list: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        use nuvio_core::picture::{Enhancement, Motion, Picture};
        type Field = (fn(&Picture) -> i64, fn(&mut Picture, i64));
        let ink = Ink::of(cx);
        let settings = self.picture;
        let text = |key, fallback: &'static str| crate::locale::tr(cx, key, fallback);
        let mut rows: Vec<Stateful<Div>> = Vec::new();
        let mut index = 0usize;
        let heading = |title: &'static str| {
            div()
                .id(gpui::ElementId::Name(format!("picture-heading-{title}").into()))
                .px(px(12.))
                .pt(px(10.))
                .pb(px(2.))
                .text_size(px(12.))
                .line_height(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(0xffffffa3))
                .child(title)
        };
        rows.push(heading(text("compose_player_picture_enhancement", "ENHANCEMENT")));
        let levels = [
            (
                Enhancement::Off,
                text("compose_player_picture_off", "Off"),
            ),
            (
                Enhancement::Movies,
                text("compose_player_picture_movies", "Movies"),
            ),
            (
                Enhancement::AnimeFast,
                text("compose_player_picture_anime_fast", "Anime4K fast"),
            ),
            (
                Enhancement::AnimeQuality,
                text("compose_player_picture_anime_quality", "Anime4K quality"),
            ),
        ];
        for (value, name) in levels {
            let selected = settings.enhancement == value;
            rows.push(
                rails::audio_row(
                    rails::track_row("tracks", index, name, selected, cx, move |v, cx| {
                        let mut next = v.picture;
                        next.enhancement = value;
                        v.apply_picture(next, cx);
                    }),
                    &ink,
                )
                .child(rails::label(name))
                .child(rails::check(selected, cx)),
            );
            index += 1;
        }
        rows.push(heading(text("compose_player_picture_motion", "MOTION")));
        let motions = [
            (
                Motion::Off,
                text("compose_player_picture_off", "Off"),
            ),
            (
                Motion::Steady,
                text("compose_player_picture_motion_steady", "Steady"),
            ),
            (
                Motion::Fluid,
                text("compose_player_picture_motion_fluid", "Fluid"),
            ),
        ];
        for (value, name) in motions {
            let selected = settings.motion == value;
            rows.push(
                rails::audio_row(
                    rails::track_row("tracks", index, name, selected, cx, move |v, cx| {
                        let mut next = v.picture;
                        next.motion = value;
                        v.apply_picture(next, cx);
                    }),
                    &ink,
                )
                .child(rails::label(name))
                .child(rails::check(selected, cx)),
            );
            index += 1;
        }
        rows.push(heading(text("compose_player_picture_effects", "EFFECTS")));
        let effects: [(&'static str, &'static str, i64, Field); 5] = [
            ("compose_player_picture_denoise", "Denoise", settings.picture.denoise, (|p| p.denoise, |p, v| p.denoise = v)),
            ("compose_player_picture_deblur", "Deblur", settings.picture.deblur, (|p| p.deblur, |p, v| p.deblur = v)),
            ("compose_player_picture_thin", "Line thinning", settings.picture.thin, (|p| p.thin, |p, v| p.thin = v)),
            ("compose_player_picture_darken", "Darken lines", settings.picture.darken, (|p| p.darken, |p, v| p.darken = v)),
            ("compose_player_picture_deband", "Debanding", settings.picture.deband, (|p| p.deband, |p, v| p.deband = v)),
        ];
        for (key, fallback, value, (get, set)) in effects {
            let name = text(key, fallback);
            rows.push(stepper_row(index, name, value, cx, move |v, delta, cx| {
                v.adjust_picture(|p| set(p, (get(p) + delta).clamp(0, 3)), cx);
            }));
            index += 1;
        }
        rows.push(heading(text("compose_player_picture_colour", "COLOUR")));
        let colours: [(&'static str, &'static str, i64, Field); 5] = [
            ("compose_player_picture_brightness", "Brightness", settings.picture.brightness, (|p| p.brightness, |p, v| p.brightness = v)),
            ("compose_player_picture_contrast", "Contrast", settings.picture.contrast, (|p| p.contrast, |p, v| p.contrast = v)),
            ("compose_player_picture_saturation", "Saturation", settings.picture.saturation, (|p| p.saturation, |p, v| p.saturation = v)),
            ("compose_player_picture_gamma", "Gamma", settings.picture.gamma, (|p| p.gamma, |p, v| p.gamma = v)),
            ("compose_player_picture_hue", "Hue", settings.picture.hue, (|p| p.hue, |p, v| p.hue = v)),
        ];
        for (key, fallback, value, (get, set)) in colours {
            let name = text(key, fallback);
            rows.push(stepper_row(index, name, value, cx, move |v, delta, cx| {
                v.adjust_picture(|p| set(p, (get(p) + delta * 5).clamp(-50, 50)), cx);
            }));
            index += 1;
        }
        let compare = self.picture_compare;
        let compare_name = text("compose_player_picture_compare", "Compare with original");
        rows.push(
            rails::audio_row(
                rails::track_row("tracks", index, compare_name, compare, cx, move |v, cx| {
                    let on = !v.picture_compare;
                    v.set_picture_compare(on, cx);
                }),
                &ink,
            )
            .child(rails::label(compare_name))
            .child(rails::check(compare, cx)),
        );
        index += 1;
        let reset_name = text("compose_player_picture_reset", "Reset picture");
        rows.push(
            rails::audio_row(
                rails::track_row("tracks", index, reset_name, false, cx, move |v, cx| {
                    v.set_picture_compare(false, cx);
                    v.apply_picture(nuvio_player::visuals::PictureSettings::default(), cx);
                }),
                &ink,
            )
            .child(rails::label(reset_name)),
        );
        list.children(rows)
    }

    /// Aligning a subtitle file of this computer to the video's own subtitles.
    pub(super) fn local_sync_button(&self, cx: &Context<Self>) -> Option<Div> {
        self.local_sync.media.as_ref()?;
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(caption_style::panel_button(
                    "caption-align-local",
                    "Align local SRT to embedded subtitle timing",
                    "Align local SRT…",
                    false,
                    cx,
                    |v, cx| v.pick_local_sync(cx),
                ))
                .when_some(self.local_sync.message, |column, label| {
                    column.child(div().text_size(px(13.)).text_color(rgba(0xffffff99)).child(label))
                }),
        )
    }

    pub(super) fn choices(&self, panel: Panel, width: f32, height: f32, cx: &Context<Self>) -> Stateful<Div> {
        let info = panel == Panel::Info;
        let overlay = div()
            .id("overlay")
            .absolute()
            .size_full()
            .occlude()
            .bg(rgba(0x00000057))
            .child(div().absolute().size_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgba(0x000000e0), 0.),
                linear_color_stop(rgba(0), if info { 1. } else { 0.82 }),
            )))
            .child(div().absolute().size_full().bg(linear_gradient(
                if info { 0. } else { 180. },
                linear_color_stop(rgba(0x00000099), 0.),
                linear_color_stop(rgba(0), 1.),
            )))
            .on_click(cx.listener(|view, _, _, cx| {
                view.panel = None;
                view.interact(cx);
                cx.stop_propagation();
            }));
        if info {
            return overlay.child(
                div()
                    .id("stream-details")
                    .absolute()
                    .left(px(44.))
                    .bottom(px(20.))
                    .max_w(px((width - 88.).max(0.)))
                    .max_h(px((height - 40.).max(0.)))
                    .overflow_y_scroll()
                    .child(self.stream_details(cx)),
            );
        }
        if panel == Panel::Chapters {
            return overlay.child(self.chapters(width, cx));
        }
        if panel == Panel::DiscTitles {
            return overlay.child(self.disc_titles(width, cx));
        }
        if panel == Panel::Party {
            return overlay.child(self.party_panel(width, cx));
        }
        self.rails(overlay, panel, width, height, cx)
    }

    /// The titles of a local Blu-ray disc, longest first, with the feature marked.
    fn disc_titles(&self, width: f32, cx: &Context<Self>) -> Div {
        let ink = Ink::of(cx);
        let Some(disc) = self.disc_playback.as_ref() else {
            return div();
        };
        let sheet = if width < DESKTOP {
            width
        } else if ink.wide {
            (width * 0.36).clamp(560., 680.)
        } else {
            (width - 24.).min(520.)
        };
        let text = |key, fallback: &'static str| crate::locale::tr(cx, key, fallback);
        let close = text("compose_player_panel_close", "Close");
        let feature = text("player_disc_feature", "Feature");
        let extra = text("player_disc_extra", "Extra");
        let rows = disc.titles.iter().enumerate().map(|(index, title)| {
            let playing = title.name == disc.current;
            let name = format!("Blu-ray · {}", title.name);
            let kind = if title.is_feature { feature } else { extra };
            let details = format!("{} · {}", time(title.duration_ms as i64), kind);
            let focus = ink.focus;
            let click_name = title.name.clone();
            let lead = div()
                .w(px(28.))
                .flex_none()
                .flex()
                .justify_center()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(ink.muted))
                .map(|lead| {
                    if playing {
                        lead.child(icon("icon-play", 20.).text_color(rgb(ink.accent)))
                    } else {
                        lead.child((index + 1).to_string())
                    }
                });
            div()
                .id(("disc-title-choices", index))
                .role(Role::Button)
                .aria_label(name.clone())
                .aria_selected(playing)
                .tab_stop(true)
                .cursor_pointer()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .px(px(14.))
                .py(px(12.))
                .rounded(px(12.))
                .border_2()
                .border_color(if playing { rgb(ink.focus) } else { rgba(0) })
                .focus_visible(move |row| row.border_color(rgb(focus)))
                .bg(rgb(ink.card))
                .text_color(rgb(ink.text))
                .child(
                    row()
                        .gap(px(12.))
                        .child(lead)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(16.))
                                        .line_height(px(20.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .when(playing, |name| name.text_color(rgb(ink.accent)))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(rgb(ink.secondary))
                                        .child(details),
                                ),
                        ),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    view.select_disc_title(&click_name, cx);
                    view.interact(cx);
                }))
        });
        let title = text("player_disc_titles", "Disc titles");
        div()
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(sheet))
            .occlude()
            .flex()
            .flex_col()
            .p(px(ink.size(24., 32.)))
            .when(width >= DESKTOP, |sheet| sheet.rounded_l(px(16.)))
            .bg(rgb(ink.elevated))
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(ink.size(24., 28.)))
                            .line_height(px(ink.size(32., 36.)))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(caption_style::panel_button(
                        "disc-titles-close",
                        close,
                        close,
                        false,
                        cx,
                        |v, _| v.panel = None,
                    )),
            )
            .child(
                div()
                    .id("disc-title-list")
                    .mt(px(ink.size(16., 20.)))
                    .px(px(ink.size(8., 10.)))
                    .pt(px(14.))
                    .pb(px(8.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(rows),
            )
    }

    /// `chaptersModal`, a panel at the right.
    fn chapters(&self, width: f32, cx: &Context<Self>) -> Div {
        use nuvio_player::chapters::index_at;
        let ink = Ink::of(cx);
        let state = &self.output.playback;
        let text = |key, fallback: &'static str| crate::locale::tr(cx, key, fallback);
        let chapters = &self.output.chapters;
        let current = usize::try_from(index_at(chapters, state.position_ms)).ok();
        let sheet = if width < DESKTOP {
            width
        } else if ink.wide {
            (width * 0.36).clamp(560., 680.)
        } else {
            (width - 24.).min(520.)
        };
        let clock = |ms: i64| time(ms);
        let rows = chapters.iter().enumerate().map(|(index, chapter)| {
            let playing = Some(index) == current;
            let start = chapter.start_ms;
            let end = chapters
                .get(index + 1)
                .map_or(state.duration_ms, |next| next.start_ms);
            let name = chapter
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| {
                    let number = [Arg::Number(index as i32 + 1)];
                    crate::locale_format::text(cx, "compose_player_chapter_number", "Chapter %1$d", &number)
                });
            let lead = row()
                .w(px(28.))
                .flex_none()
                .justify_center()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(ink.muted))
                .map(|lead| {
                    if playing {
                        lead.child(icon("icon-play", 20.).text_color(rgb(ink.accent)))
                    } else {
                        lead.child((index + 1).to_string())
                    }
                });
            let focus = ink.focus;
            div()
                .id(("chapter-choices", index))
                .role(Role::Button)
                .aria_label(name.clone())
                .aria_selected(playing)
                .tab_stop(true)
                .cursor_pointer()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .px(px(14.))
                .py(px(12.))
                .rounded(px(12.))
                .border_2()
                .border_color(if playing { rgb(ink.focus) } else { rgba(0) })
                .focus_visible(move |row| row.border_color(rgb(focus)))
                .bg(rgb(ink.card))
                .text_color(rgb(ink.text))
                .child(
                    row()
                        .gap(px(12.))
                        .child(lead)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(16.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .when(playing, |name| name.text_color(rgb(ink.accent)))
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(14.))
                                .text_color(rgb(ink.secondary))
                                .child(clock(start)),
                        ),
                )
                .when(playing && end > start, |card| {
                    let part = ((state.position_ms - start) as f32 / (end - start) as f32).clamp(0., 1.);
                    let left = clock((end - state.position_ms).max(0));
                    card.child(
                        row()
                            .mt(px(8.))
                            .pl(px(40.))
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(4.))
                                    .rounded(px(2.))
                                    .overflow_hidden()
                                    .bg(rgba(0xffffff33))
                                    .child(div().h_full().w(relative(part)).bg(rgb(ink.accent))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(rgb(ink.muted))
                                    .child(crate::locale_format::text(
                                        cx,
                                        "compose_player_chapter_remaining",
                                        "%1$s left",
                                        &[Arg::Text(&left)],
                                    )),
                            ),
                    )
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    if view.has_playback_chapters() {
                        view.send(Command::SeekTo(start));
                        view.panel = None;
                        view.focus.focus(window, cx);
                    }
                    view.interact(cx);
                }))
        });
        let count = i32::try_from(self.output.chapters.len()).unwrap_or(i32::MAX);
        let title = crate::locale_format::text(
            cx,
            "compose_player_panel_chapters",
            "Chapters (%1$d)",
            &[Arg::Number(count)],
        );
        let close = text("compose_player_panel_close", "Close");
        div()
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(sheet))
            .occlude()
            .flex()
            .flex_col()
            .p(px(ink.size(24., 32.)))
            .when(width >= DESKTOP, |sheet| sheet.rounded_l(px(16.)))
            .bg(rgb(ink.elevated))
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(ink.size(24., 28.)))
                            .line_height(px(ink.size(32., 36.)))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(caption_style::panel_button(
                        "chapters-close",
                        close,
                        close,
                        false,
                        cx,
                        |v, _| v.panel = None,
                    )),
            )
            .map(|sheet| {
                sheet.child(
                    div()
                        .id("chapter-list")
                        .mt(px(ink.size(16., 20.)))
                        .px(px(ink.size(8., 10.)))
                        .pt(px(14.))
                        .pb(px(8.))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(rows),
                )
            })
    }
}

//! `StreamCardBadgeRow`: labels, then the images of the profile's badge packs, then the file size.
use super::*;
use nuvio_core::badges::StreamBadge;

/// `STREAM` chip size: 20 dp high, 6 dp corners.
const HEIGHT: f32 = 20.;
/// Badge images are drawn 16 dp high; decoding twice that keeps them sharp.
const EDGE: u32 = 192;

pub(in crate::desktop) enum BadgeSize {
    Preview,
    Stream,
    Player,
}

/// Keep the badge visible if the image is unavailable. Checking the outcome also keeps a failed
/// image eligible for the artwork cache's normal retry while its name is on screen.
pub(in crate::desktop) fn image_or_name(url: &str, name: &str, size: BadgeSize, a: &Desktop) -> Div {
    use super::super::art::Plays;
    let (height, least, most, plays) = match size {
        BadgeSize::Preview => (18., 30., 104., Plays::Always),
        BadgeSize::Stream => (16., 34., 92., Plays::Never),
        BadgeSize::Player => (22., 46., 128., Plays::Always),
    };
    let url = url.trim();
    let images = a.data.as_ref().and_then(|data| data.images.as_ref());
    let Some(images) = images.filter(|_| a.artwork.variant_outcome(url, EDGE) != Some(false)) else {
        // Image packs often set the text color to transparent.
        return words(name.to_owned())
            .max_w(px(most))
            .truncate()
            .px(px(4.))
            .rounded(px(4.))
            .bg(rgb(0x303338));
    };
    // Its width is known once it is decoded; until then it takes the least it may have.
    let aspect = a.artwork.aspect(url, EDGE);
    let width = aspect.map_or(least, |aspect| (height * aspect).clamp(least, most));
    let picture =
        a.artwork
            .playing(plays)
            .fitted(images.clone(), url.to_owned(), EDGE, 6., ObjectFit::Contain);
    div().flex_none().child(picture.w(px(width)).h(px(height)))
}

/// `player-badges`: under the title of what plays.
pub(in crate::desktop) fn playing(a: &Desktop) -> Option<Div> {
    let chip = |badge: &StreamBadge| {
        let fill = color(&badge.tag_color).filter(|_| badge.tag_style.eq_ignore_ascii_case("filled"));
        let chip = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .px(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(&badge.border_color).unwrap_or(rgba(0)))
            .when_some(fill, |chip, fill| chip.bg(fill));
        chip.child(image_or_name(&badge.image_url, &badge.name, BadgeSize::Player, a))
    };
    let chips: Vec<_> = a.stream_page.badges.shown.iter().map(chip).collect();
    (!chips.is_empty()).then(|| {
        div()
            .max_w(px(760.))
            .flex()
            .flex_wrap()
            .items_center()
            .content_start()
            .gap_x(px(6.))
            .gap_y(px(8.))
            .max_h(px(28.))
            .my(px(6.))
            .overflow_hidden()
            .children(chips)
    })
}

/// `RRGGBB` or `AARRGGBB`, with or without `#` (`toBadgeColorArgbOrNull`).
pub(in crate::desktop) fn color(value: &str) -> Option<gpui::Rgba> {
    let hex = value.trim().trim_start_matches('#');
    let number = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(rgb(number)),
        8 => Some(rgba(number.rotate_left(8))),
        _ => None,
    }
}

/// `usenetBadgeText`: the built-in Usenet labels are kept in English and shown translated.
fn label(name: &str, cx: &gpui::App) -> String {
    use crate::locale_format::{Arg, text};
    let tr = |key, fallback| crate::locale::tr(cx, key, fallback).to_owned();
    match name {
        "UNAVAILABLE" => tr("usenet_badge_unavailable", "UNAVAILABLE"),
        "AVAILABLE" => tr("usenet_badge_available", "AVAILABLE"),
        "SEASON PACK" => tr("usenet_badge_season_pack", "SEASON PACK"),
        _ => {
            let sibling = name
                .strip_prefix('E')
                .and_then(|rest| rest.split_once(' '))
                .filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
            match sibling {
                Some((number, "FAILED")) => text(
                    cx,
                    "usenet_badge_episode_failed",
                    "E%1$s FAILED",
                    &[Arg::Text(number)],
                ),
                Some((number, "PLAYED")) => text(
                    cx,
                    "usenet_badge_episode_played",
                    "E%1$s PLAYED",
                    &[Arg::Text(number)],
                ),
                _ => name.to_owned(),
            }
        }
    }
}

/// `StreamFileSizeBadge`: GiB to one decimal from 1 GiB, whole MiB below.
fn size_label(bytes: i64, cx: &gpui::App) -> String {
    let tr = |key, fallback| crate::locale::tr(cx, key, fallback);
    let size = amount(bytes, tr("unit_bytes_gb", "GB"), tr("unit_bytes_mb", "MB"));
    crate::locale_format::text(
        cx,
        "streams_size",
        "SIZE %1$s",
        &[crate::locale_format::Arg::Text(&size)],
    )
}
fn amount(bytes: i64, gb: &str, mb: &str) -> String {
    let gib = bytes as f64 / 1_073_741_824.;
    if gib >= 1. {
        format!("{:.1} {gb}", (gib * 10.).round() / 10.)
    } else {
        format!("{} {mb}", (bytes as f64 / 1_048_576.).round())
    }
}

/// The badges the card draws: labels first, images after them.
fn shown(badges: &[StreamBadge]) -> impl Iterator<Item = &StreamBadge> {
    let image = |badge: &&StreamBadge| !badge.image_url.trim().is_empty();
    badges
        .iter()
        .filter(move |badge| !image(badge) && badge.tag_style == "label")
        .chain(badges.iter().filter(image))
}

fn chip() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(HEIGHT))
        .px(px(6.))
        .rounded(px(6.))
}
fn words(label: String) -> Div {
    super::text::text(12., 18.)
        .font_weight(FontWeight::BOLD)
        .child(label)
}

pub(in crate::desktop) fn row(
    stream: &StreamItem,
    prefs: StreamAppearance,
    a: &Desktop,
    cx: &gpui::App,
) -> Option<Div> {
    let card = rgb(super::super::shell::colors(a).background_card.to_rgb_u32());
    let mut chips: Vec<Div> = Vec::new();
    for badge in shown(&stream.badges) {
        let url = badge.image_url.trim();
        if url.is_empty() {
            chips.push(chip().bg(color(&badge.tag_color).unwrap_or(card)).child(
                words(label(&badge.name, cx)).text_color(color(&badge.text_color).unwrap_or(rgb(0xf5f7f8))),
            ));
        } else {
            let fill = color(&badge.tag_color).filter(|_| badge.tag_style.eq_ignore_ascii_case("filled"));
            chips.push(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(HEIGHT))
                    .px(px(3.))
                    .rounded(px(6.))
                    .when_some(fill, |chip, fill| chip.bg(fill))
                    .when_some(color(&badge.border_color), |chip, line| {
                        chip.border_1().border_color(line)
                    })
                    .child(image_or_name(url, &badge.name, BadgeSize::Stream, a)),
            );
        }
    }
    if let Some(bytes) = stream
        .behavior_hints
        .video_size
        .filter(|size| prefs.sizes && *size > 0)
    {
        chips.push(
            chip()
                .bg(card)
                // The border takes its place from the padding.
                .px(px(5.))
                .border_1()
                .border_color(rgba(0xffffff12))
                .child(words(size_label(bytes, cx))),
        );
    }
    (!chips.is_empty()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_hidden()
            .children(chips)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_badges_still_have_content_without_artwork() {
        let mut desktop = Desktop::new();
        assert!(playing(&desktop).is_none());
        desktop.stream_page.badges.shown.push(StreamBadge {
            name: "4K".into(),
            image_url: "https://badges.invalid/4k.png".into(),
            text_color: "#00000000".into(),
            ..Default::default()
        });
        assert!(playing(&desktop).is_some());
    }

    #[test]
    fn sizes_and_colors_read_like_the_reference() {
        assert_eq!(amount(1_610_612_736, "GB", "MB"), "1.5 GB");
        assert_eq!(amount(700_000_000, "GB", "MB"), "668 MB");
        assert_eq!(color("#FF8800"), Some(rgb(0xff8800)));
        assert_eq!(color("80FF8800"), Some(rgba(0xff880080)));
        assert_eq!(color("orange"), None);
        assert_eq!(color(""), None);
    }

    #[test]
    fn labels_come_before_images_and_other_badges_are_not_drawn() {
        let badge = |name: &str, image: &str, style: &str| StreamBadge {
            name: name.into(),
            image_url: image.into(),
            tag_style: style.into(),
            ..Default::default()
        };
        let badges = [
            badge("image", "https://badges.example.invalid/a.png", "filled"),
            badge("plain", "", "filled"),
            badge("label", " ", "label"),
        ];
        let names: Vec<_> = shown(&badges).map(|badge| badge.name.as_str()).collect();
        assert_eq!(names, ["label", "image"]);
    }
}

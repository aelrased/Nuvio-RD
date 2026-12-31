//! What a source's own text says about it (picture, release, size, sound language, seeders), and
//! the chips that narrow the sources screen by it. Ported from VyseTV's Sources page.
use nuvio_core::streams::StreamItem;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Sort {
    #[default]
    AddonOrder,
    Seeders,
    Largest,
    Smallest,
    Quality,
}
impl Sort {
    pub(super) const ALL: [Sort; 5] = [
        Sort::AddonOrder,
        Sort::Seeders,
        Sort::Largest,
        Sort::Smallest,
        Sort::Quality,
    ];
    fn key(self) -> &'static str {
        match self {
            Self::AddonOrder => "streams_sort_addon_order",
            Self::Seeders => "streams_sort_seeders",
            Self::Largest => "streams_sort_largest",
            Self::Smallest => "streams_sort_smallest",
            Self::Quality => "streams_sort_quality",
        }
    }
    pub(super) fn label(self, cx: &gpui::App) -> String {
        let fallback = match self {
            Self::AddonOrder => "Addon order",
            Self::Seeders => "Most seeded",
            Self::Largest => "Largest first",
            Self::Smallest => "Smallest first",
            Self::Quality => "Highest quality",
        };
        crate::locale::tr(cx, self.key(), fallback).to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QualityBucket {
    Uhd,
    Hd,
    HdReady,
    Sd,
}
impl QualityBucket {
    pub(super) const ALL: [QualityBucket; 4] = [
        QualityBucket::Uhd,
        QualityBucket::Hd,
        QualityBucket::HdReady,
        QualityBucket::Sd,
    ];
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Uhd => "4K",
            Self::Hd => "1080p",
            Self::HdReady => "720p",
            Self::Sd => "SD",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SourceKind {
    Remux,
    BluRay,
    WebDl,
    WebRip,
    Hdtv,
    Dvd,
    Cam,
}
impl SourceKind {
    pub(super) const ALL: [SourceKind; 7] = [
        SourceKind::Remux,
        SourceKind::BluRay,
        SourceKind::WebDl,
        SourceKind::WebRip,
        SourceKind::Hdtv,
        SourceKind::Dvd,
        SourceKind::Cam,
    ];
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Remux => "Remux",
            Self::BluRay => "BluRay",
            Self::WebDl => "WEB-DL",
            Self::WebRip => "WEBRip",
            Self::Hdtv => "HDTV",
            Self::Dvd => "DVD",
            Self::Cam => "Cam",
        }
    }
    fn rank(self) -> i8 {
        match self {
            Self::Remux => 6,
            Self::BluRay => 5,
            Self::WebDl => 4,
            Self::WebRip => 3,
            Self::Hdtv => 2,
            Self::Dvd => 1,
            Self::Cam => -5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SizeBucket {
    Small,
    Medium,
    Large,
    Huge,
}
impl SizeBucket {
    pub(super) const ALL: [SizeBucket; 4] = [
        SizeBucket::Small,
        SizeBucket::Medium,
        SizeBucket::Large,
        SizeBucket::Huge,
    ];
    fn key(self) -> &'static str {
        match self {
            Self::Small => "streams_size_small",
            Self::Medium => "streams_size_medium",
            Self::Large => "streams_size_large",
            Self::Huge => "streams_size_huge",
        }
    }
    fn fallback(self) -> &'static str {
        match self {
            Self::Small => "Under 2 GB",
            Self::Medium => "2–10 GB",
            Self::Large => "10–30 GB",
            Self::Huge => "Over 30 GB",
        }
    }
    pub(super) fn label(self, cx: &gpui::App) -> String {
        crate::locale::tr(cx, self.key(), self.fallback()).to_owned()
    }
    pub(super) fn has(self, size: i64) -> bool {
        let (min, max) = match self {
            Self::Small => (0, 2_000_000_000),
            Self::Medium => (2_000_000_000, 10_000_000_000),
            Self::Large => (10_000_000_000, 30_000_000_000),
            Self::Huge => (30_000_000_000, i64::MAX),
        };
        size >= min && size < max
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct StreamView {
    pub sort: Sort,
    pub quality: Option<QualityBucket>,
    pub source: Option<SourceKind>,
    pub size: Option<SizeBucket>,
    pub language: Option<String>,
}
impl StreamView {
    pub(super) fn is_filtered(&self) -> bool {
        self.quality.is_some() || self.source.is_some() || self.size.is_some() || self.language.is_some()
    }
    pub(super) fn clear_filters(&mut self) {
        self.quality = None;
        self.source = None;
        self.size = None;
        self.language = None;
    }
    pub(super) fn passes(&self, meta: &RowMeta) -> bool {
        (self.quality.is_none_or(|quality| meta.quality == quality))
            && (self.source.is_none_or(|source| meta.source == Some(source)))
            && (self
                .size
                .is_none_or(|size| meta.size.is_some_and(|bytes| size.has(bytes))))
            && (self
                .language
                .as_ref()
                .is_none_or(|language| meta.languages.contains(language)))
    }
    /// Matches VyseTV's `_sorted`: addon order is kept as it came, the rest sort by what they say.
    pub(super) fn sort_indices(&self, indices: &mut [usize], metas: &[RowMeta]) {
        match self.sort {
            Sort::AddonOrder => {}
            Sort::Seeders => indices.sort_by(|&a, &b| {
                metas[b]
                    .seeders
                    .unwrap_or(-1)
                    .cmp(&metas[a].seeders.unwrap_or(-1))
            }),
            Sort::Largest => {
                indices.sort_by(|&a, &b| metas[b].size.unwrap_or(0).cmp(&metas[a].size.unwrap_or(0)))
            }
            Sort::Smallest => indices.sort_by(|&a, &b| {
                metas[a]
                    .size
                    .unwrap_or(i64::MAX)
                    .cmp(&metas[b].size.unwrap_or(i64::MAX))
            }),
            Sort::Quality => indices.sort_by(|&a, &b| {
                let (a, b) = (&metas[a], &metas[b]);
                b.quality_rank
                    .cmp(&a.quality_rank)
                    .then_with(|| {
                        b.source
                            .map(SourceKind::rank)
                            .unwrap_or(0)
                            .cmp(&a.source.map(SourceKind::rank).unwrap_or(0))
                    })
                    .then_with(|| b.seeders.unwrap_or(-1).cmp(&a.seeders.unwrap_or(-1)))
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct RowMeta {
    pub(super) quality: QualityBucket,
    pub(super) quality_rank: u8,
    pub(super) source: Option<SourceKind>,
    pub(super) size: Option<i64>,
    pub(super) languages: Vec<String>,
    pub(super) seeders: Option<i64>,
}

static SIZE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s*(TB|GB|GiB|MB|MiB)\b").expect("size regex"));
static SEEDERS_EMOJI_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"👤\s*(\d+)").expect("seeders regex"));
static SEEDERS_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:seeders?|seeds)\b\s*[:=-]?\s*(\d+)").expect("seeders word regex"));
static RESOLUTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^0-9a-z])(2160|1440|1080|720|576|480)p(?:[^0-9a-z]|$)").expect("resolution regex")
});
static QUALITY_WORDS: LazyLock<Vec<(QualityBucket, u8, Regex)>> = LazyLock::new(|| {
    [
        (QualityBucket::Uhd, 5, r"(?i)\b4k\b|\buhd\b"),
        (QualityBucket::Hd, 4, r"(?i)1440p|\b2k\b"),
        (QualityBucket::Hd, 3, r"(?i)1080p|\bfhd\b|full ?hd"),
        (QualityBucket::HdReady, 2, r"(?i)720p|\bhd\b"),
        (QualityBucket::Sd, 1, r"(?i)480p|576p"),
    ]
    .into_iter()
    .map(|(bucket, rank, pattern)| (bucket, rank, Regex::new(pattern).expect("quality word regex")))
    .collect()
});
static SOURCE_RES: LazyLock<Vec<(SourceKind, Regex)>> = LazyLock::new(|| {
    [
        (SourceKind::Remux, r"(?i)\bremux\b"),
        (
            SourceKind::BluRay,
            r"(?i)blu-?ray|\bbd ?rip\b|\bbr ?rip\b|\bbdremux\b|\bbd\b|\bbd(?:2160|1440|1080|720|576|480)p",
        ),
        (SourceKind::WebDl, r"(?i)web-?dl|\bwebdl\b"),
        (SourceKind::WebRip, r"(?i)web-?rip"),
        (SourceKind::Hdtv, r"(?i)\bhdtv\b"),
        (SourceKind::Dvd, r"(?i)dvd-?rip|\bdvd\b"),
        (
            SourceKind::Cam,
            r"(?i)\bcam(?:rip)?\b|\bhd-?cam\b|\btelesync\b|\bhd-?ts\b|\bts\b|\btelecine\b|\bhd-?tc\b",
        ),
    ]
    .into_iter()
    .map(|(kind, pattern)| (kind, Regex::new(pattern).expect("source regex")))
    .collect()
});

/// The five source names' patterns, from VyseTV's `AddonStream.source`, in their priority order.
fn source_of(text: &str) -> Option<SourceKind> {
    SOURCE_RES
        .iter()
        .find_map(|(kind, pattern)| pattern.is_match(text).then_some(*kind))
}

fn quality_of(filename: &str, text: &str) -> (QualityBucket, u8) {
    for said in [filename, text] {
        let spaced = said.replace(['.', '_'], " ");
        if let Some(captures) = RESOLUTION_RE.captures(&spaced) {
            return match captures.get(1).map(|m| m.as_str()) {
                Some("2160") => (QualityBucket::Uhd, 5),
                Some("1440") => (QualityBucket::Hd, 4),
                Some("1080") => (QualityBucket::Hd, 3),
                Some("720") => (QualityBucket::HdReady, 2),
                _ => (QualityBucket::Sd, 1),
            };
        }
    }
    let spaced = text.replace(['.', '_'], " ");
    for (bucket, rank, pattern) in QUALITY_WORDS.iter() {
        if pattern.is_match(&spaced) {
            return (*bucket, *rank);
        }
    }
    (QualityBucket::Sd, 0)
}

fn size_of(stream: &StreamItem, raw: &str) -> Option<i64> {
    if let Some(size) = stream.behavior_hints.video_size.filter(|size| *size > 0) {
        return Some(size);
    }
    if let Some(size) = stream
        .easynews
        .as_ref()
        .map(|easynews| easynews.size_bytes)
        .filter(|size| *size > 0)
    {
        return Some(size);
    }
    if let Some(size) = stream
        .debrid_cache_status
        .as_ref()
        .and_then(|status| status.cached_size)
        .filter(|size| *size > 0)
    {
        return Some(size);
    }
    let captures = SIZE_RE.captures(raw)?;
    let number = captures.get(1)?.as_str().replace(',', ".").parse::<f64>().ok()?;
    let unit = captures.get(2)?.as_str().to_ascii_uppercase();
    let multiplier = if unit.starts_with('T') {
        1e12
    } else if unit.starts_with('G') {
        1e9
    } else {
        1e6
    };
    Some((number * multiplier).round() as i64)
}

fn seeders_of(raw: &str) -> Option<i64> {
    SEEDERS_EMOJI_RE
        .captures(raw)
        .or_else(|| SEEDERS_WORD_RE.captures(raw))
        .and_then(|captures| captures.get(1))
        .and_then(|number| number.as_str().parse().ok())
}

static LANGUAGE_RES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("English", r"(?i)english|\beng\b"),
        ("Arabic", r"(?i)arabic|\barab\b|عرب"),
        ("Hindi", r"(?i)hindi"),
        ("Tamil", r"(?i)tamil"),
        ("Telugu", r"(?i)telugu"),
        ("Malayalam", r"(?i)malayalam"),
        ("Kannada", r"(?i)kannada"),
        ("Bengali", r"(?i)bengali|bangla"),
        ("Marathi", r"(?i)marathi"),
        ("Punjabi", r"(?i)punjabi"),
        ("Gujarati", r"(?i)gujarati"),
        ("Urdu", r"(?i)urdu"),
        ("Korean", r"(?i)korean"),
        ("Japanese", r"(?i)japanese"),
        ("Chinese", r"(?i)chinese|mandarin|cantonese"),
        ("Turkish", r"(?i)turkish|türkçe|turkce"),
        ("French", r"(?i)french|français|francais|\bvf\b"),
        ("Latino", r"(?i)latino|latin american|mexican"),
        ("Spanish", r"(?i)spanish|español|espanol|castellano|castilian"),
        ("German", r"(?i)german|deutsch"),
        ("Italian", r"(?i)italian|italiano"),
        ("Portuguese", r"(?i)brazil|portuguese|português|portugues"),
        ("Russian", r"(?i)russian"),
        ("Ukrainian", r"(?i)ukrainian"),
        ("Polish", r"(?i)polish"),
        ("Dutch", r"(?i)dutch"),
        ("Indonesian", r"(?i)indonesian"),
        ("Malay", r"(?i)malay"),
        ("Filipino", r"(?i)filipino|tagalog"),
        ("Thai", r"(?i)thai"),
        ("Vietnamese", r"(?i)vietnamese"),
        ("Persian", r"(?i)persian|farsi"),
        ("Hebrew", r"(?i)hebrew"),
        ("Greek", r"(?i)greek"),
        ("Swedish", r"(?i)swedish"),
        ("Danish", r"(?i)danish"),
        ("Norwegian", r"(?i)norwegian"),
        ("Finnish", r"(?i)finnish"),
        ("Czech", r"(?i)czech"),
        ("Hungarian", r"(?i)hungarian"),
        ("Romanian", r"(?i)romanian"),
        ("Bulgarian", r"(?i)bulgarian"),
        ("Multi", r"(?i)\bmulti\b|dual ?audio|multi[- ]?audio"),
    ]
    .into_iter()
    .map(|(name, pattern)| (name, Regex::new(pattern).expect("language regex")))
    .collect()
});

fn flag_language(flag: [char; 2]) -> Option<&'static str> {
    let a = char::from_u32(flag[0] as u32 - 0x1F1E6 + 65)?;
    let b = char::from_u32(flag[1] as u32 - 0x1F1E6 + 65)?;
    let code: String = [a, b].into_iter().collect();
    match code.as_str() {
        "GB" | "US" | "AU" | "CA" => Some("English"),
        "JP" => Some("Japanese"),
        "FR" => Some("French"),
        "ES" => Some("Spanish"),
        "MX" | "AR" => Some("Latino"),
        "DE" => Some("German"),
        "IT" => Some("Italian"),
        "RU" => Some("Russian"),
        "UA" => Some("Ukrainian"),
        "KR" => Some("Korean"),
        "CN" | "TW" | "HK" => Some("Chinese"),
        "IN" => Some("Hindi"),
        "BR" | "PT" => Some("Portuguese"),
        "NL" => Some("Dutch"),
        "PL" => Some("Polish"),
        "TR" => Some("Turkish"),
        "SA" | "AE" | "EG" => Some("Arabic"),
        "SE" => Some("Swedish"),
        "DK" => Some("Danish"),
        "NO" => Some("Norwegian"),
        "FI" => Some("Finnish"),
        "GR" => Some("Greek"),
        "IL" => Some("Hebrew"),
        "TH" => Some("Thai"),
        "VN" => Some("Vietnamese"),
        "ID" => Some("Indonesian"),
        "CZ" => Some("Czech"),
        "HU" => Some("Hungarian"),
        "RO" => Some("Romanian"),
        "BG" => Some("Bulgarian"),
        "IR" => Some("Persian"),
        _ => None,
    }
}

fn languages_of(text: &str, badge_text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !out.iter().any(|known| known == name) {
            out.push(name.to_owned());
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        let regional = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
        if regional(chars[i]) && regional(chars[i + 1]) {
            if let Some(name) = flag_language([chars[i], chars[i + 1]]) {
                add(name);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    let raw = if badge_text.is_empty() {
        text.to_owned()
    } else {
        format!("{text}\n{badge_text}")
    };
    for (name, pattern) in LANGUAGE_RES.iter() {
        if pattern.is_match(&raw) {
            add(name);
        }
    }
    out
}

impl RowMeta {
    pub(super) fn parse(stream: &StreamItem) -> Self {
        let name = stream.name.as_deref().unwrap_or("");
        let description = stream
            .description
            .as_deref()
            .or(stream.title.as_deref())
            .unwrap_or("");
        let filename = stream.behavior_hints.filename.as_deref().unwrap_or("");
        let text = format!("{name}\n{description}");
        let raw = format!("{text}\n{filename}");
        let spaced = raw.replace(['.', '_'], " ");
        let (quality, quality_rank) = quality_of(filename, &text);
        let badges = stream
            .badges
            .iter()
            .map(|badge| badge.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            quality,
            quality_rank,
            source: source_of(&spaced),
            size: size_of(stream, &raw),
            languages: languages_of(&text, &badges),
            seeders: seeders_of(&raw),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuvio_core::streams::StreamItem;

    fn stream(name: &str, description: &str) -> StreamItem {
        StreamItem {
            name: Some(name.into()),
            description: Some(description.into()),
            ..Default::default()
        }
    }

    #[test]
    fn quality_comes_from_the_number_before_the_words() {
        let meta = RowMeta::parse(&stream("1080p", "4K UHD WEB-DL"));
        assert_eq!(meta.quality, QualityBucket::Hd);
        assert_eq!(meta.quality_rank, 3);
        let meta = RowMeta::parse(&stream("Movie.2160p.WEB-DL", "HDR"));
        assert_eq!(meta.quality, QualityBucket::Uhd);
        let meta = RowMeta::parse(&stream("Movie.720p", ""));
        assert_eq!(meta.quality, QualityBucket::HdReady);
        let meta = RowMeta::parse(&stream("Movie", "480p DVD"));
        assert_eq!(meta.quality, QualityBucket::Sd);
        let meta = RowMeta::parse(&stream("Movie", "Full HD"));
        assert_eq!(meta.quality, QualityBucket::Hd);
    }

    #[test]
    fn source_size_seeders_and_languages_are_read() {
        let meta = RowMeta::parse(&stream(
            "1080p",
            "💾 1.14 GB / 19.06 GB  👤 5  🇸🇦 العربية  WEB-DL",
        ));
        assert_eq!(meta.source, Some(SourceKind::WebDl));
        assert_eq!(meta.size, Some(1_140_000_000));
        assert_eq!(meta.seeders, Some(5));
        assert!(meta.languages.contains(&"Arabic".to_string()));
        assert!(meta.languages.contains(&"English".to_string()) == false);
        let meta = RowMeta::parse(&stream("Movie.2024.REMUX.BluRay", "👤 23  English  Multi"));
        assert_eq!(meta.source, Some(SourceKind::Remux));
        assert_eq!(meta.seeders, Some(23));
        assert!(meta.languages.contains(&"English".to_string()));
        assert!(meta.languages.contains(&"Multi".to_string()));
    }

    #[test]
    fn size_buckets_match_their_bounds() {
        assert!(SizeBucket::Small.has(1_999_999_999));
        assert!(!SizeBucket::Small.has(2_000_000_000));
        assert!(SizeBucket::Medium.has(2_000_000_000));
        assert!(!SizeBucket::Medium.has(10_000_000_000));
        assert!(SizeBucket::Large.has(29_999_999_999));
        assert!(SizeBucket::Huge.has(30_000_000_000));
    }

    #[test]
    fn view_filters_and_sorts() {
        let metas = vec![
            RowMeta::parse(&stream("1080p WEB-DL", "💾 8 GB 👤 2")),
            RowMeta::parse(&stream("4K REMUX", "💾 60 GB 👤 9")),
            RowMeta::parse(&stream("720p", "💾 600 MB 👤 4")),
        ];
        let mut view = StreamView {
            quality: Some(QualityBucket::Hd),
            ..Default::default()
        };
        let kept: Vec<_> = (0..metas.len()).filter(|i| view.passes(&metas[*i])).collect();
        assert_eq!(kept, [0]);

        let mut indices = vec![0, 1, 2];
        view = StreamView {
            sort: Sort::Largest,
            ..Default::default()
        };
        view.sort_indices(&mut indices, &metas);
        assert_eq!(indices, [1, 0, 2]);
        let mut indices = vec![0, 1, 2];
        view.sort = Sort::Smallest;
        view.sort_indices(&mut indices, &metas);
        assert_eq!(indices, [2, 0, 1]);
        let mut indices = vec![0, 1, 2];
        view.sort = Sort::Seeders;
        view.sort_indices(&mut indices, &metas);
        assert_eq!(indices, [1, 2, 0]);
        let mut indices = vec![0, 1, 2];
        view.sort = Sort::Quality;
        view.sort_indices(&mut indices, &metas);
        assert_eq!(indices[0], 1);
    }
}

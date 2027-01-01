//! Pure Blu-ray BDMV/BDAV parsing: `.mpls` playlists, `.clpi` clip info (stream languages and
//! key-frame entry points), directory/HTML helpers and local folder resolution.
//!
//! Ported from NuvioTV 1.2.0 `BlurayPlaylistResolver.kt` and `BlurayClipInfo.kt`. Playback and
//! decoding of the clips is left to FFmpeg/libmpv, which already reads BDAV 192-byte transport
//! streams, PGS and TrueHD/DTS-HD; the custom Android readers are not ported.

use std::path::{Path, PathBuf};

const BDAV_PACKET_SIZE: usize = 192;
const TS_SYNC_BYTE: u8 = 0x47;
const TS_PACKET_SIZE: u64 = 188;
const MAX_CLIP_REPEATS: usize = 2;
const MIN_TITLE_MS: u64 = 60_000;
const MAX_TITLES: usize = 30;
const CPI_TYPE_EP_MAP: u8 = 1;
const EP_STREAM_TYPE_VIDEO: u64 = 1;
const MAX_CLPI_BYTES: usize = 1 << 20;

/// A parsed `.mpls` playlist. Play items run on a 45 kHz clock; the header duration is 90 kHz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMpls {
    pub name: String,
    pub clip_ids: Vec<String>,
    pub duration_90khz: u64,
    /// Each clip's play item duration, in the playlist's 45 kHz ticks.
    pub item_ticks: Vec<u64>,
}

impl ParsedMpls {
    pub fn item_duration_ms(&self, index: usize) -> u64 {
        self.item_ticks.get(index).copied().unwrap_or(0) / 45
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_90khz / 45
    }

    fn is_loop(&self) -> bool {
        let mut counts = std::collections::HashMap::new();
        for clip in &self.clip_ids {
            let count = counts.entry(clip).or_insert(0usize);
            *count += 1;
            if *count > MAX_CLIP_REPEATS {
                return true;
            }
        }
        false
    }
}

/// One disc title as a playlist and its clip files/URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscTitle {
    pub name: String,
    pub segments: Vec<String>,
    pub durations_ms: Vec<u64>,
}

impl DiscTitle {
    pub fn duration_ms(&self) -> u64 {
        self.durations_ms.iter().sum()
    }
}

/// What the playlists beside an HTTP clip say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscProbe {
    /// The feature when it names more clips than the probed one.
    pub feature: Option<DiscTitle>,
    /// The playlist the clip plays as (itself or the feature).
    pub current_title: Option<String>,
    /// All titles, longest first.
    pub titles: Vec<DiscTitle>,
}

/// A local BDMV folder resolved to one playlist and its playable clips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBluray {
    pub playlist_file: PathBuf,
    pub segments: Vec<PathBuf>,
    pub durations_ms: Vec<u64>,
}

/// One title of a local disc, with the clips that are actually present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDiscTitle {
    pub name: String,
    pub segments: Vec<PathBuf>,
    pub durations_ms: Vec<u64>,
}

impl LocalDiscTitle {
    pub fn duration_ms(&self) -> u64 {
        self.durations_ms.iter().sum()
    }
}

/// All titles of a local BDMV folder, longest first, and the feature playlist's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDisc {
    pub feature: String,
    pub titles: Vec<LocalDiscTitle>,
}

/// Builds the internal `edl://` timeline for local BDAV spill files (segments play as one
/// seekable feature). Paths are percent-encoded except URL-safe path characters.
pub fn edl_url(segments: &[(&str, u64)]) -> String {
    let mut out = String::from("edl://");
    for (path, duration_ms) in segments {
        let seconds = (*duration_ms as f64 / 1000.0).max(0.0);
        out.push('%');
        out.push_str(&format!("{seconds:.3}"));
        out.push('%');
        for byte in path.replace('\\', "/").bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/'
                | b':' => out.push(byte as char),
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out.push(';');
    }
    out
}

/// `.m2ts` and AVCHD `.mts` clips are BDAV; HDV `.m2t` files use plain 188-byte packets.
pub fn is_likely_bdav_m2ts_url(url: &str) -> bool {
    let path = extract_path(url).to_ascii_lowercase();
    path.ends_with(".m2ts") || path.ends_with(".mts")
}

fn extract_path(url: &str) -> &str {
    let without_fragment = url.split('#').next().unwrap_or("");
    let without_query = without_fragment.split('?').next().unwrap_or("");
    match without_query.split_once("://") {
        Some((_, rest)) => match rest.find('/') {
            Some(index) => &rest[index..],
            None => rest,
        },
        None => without_query,
    }
}

/// A sync byte after each 4-byte BDAV header, at a 192-byte stride, three packets running.
pub fn is_bdav_packet_pattern(bytes: &[u8]) -> bool {
    if bytes.len() < 2 * BDAV_PACKET_SIZE + 5 {
        return false;
    }
    (0..3).all(|packet| bytes[packet * BDAV_PACKET_SIZE + 4] == TS_SYNC_BYTE)
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u48(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = data.get(offset..offset + 6)?;
    Some(bytes.iter().fold(0u64, |value, byte| (value << 8) | u64::from(*byte)))
}

fn read_ascii(data: &[u8], offset: usize, length: usize) -> String {
    let Some(bytes) = data.get(offset..offset.saturating_add(length)) else {
        return String::new();
    };
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// Parses a Blu-ray Movie Playlist (`.mpls`), returning the valid M2TS clip ids and durations.
pub fn parse_mpls(name: &str, data: &[u8]) -> Option<ParsedMpls> {
    if data.len() < 32 || read_ascii(data, 0, 4) != "MPLS" {
        return None;
    }
    let playlist_start = read_u32(data, 8)? as usize;
    if playlist_start == 0 || playlist_start.checked_add(10)? > data.len() {
        return None;
    }
    let section_start = playlist_start + 4;
    let play_item_count = read_u16(data, section_start + 2)? as usize;
    let mut cursor = section_start + 6;
    let mut clip_ids = Vec::with_capacity(play_item_count);
    let mut item_ticks = Vec::with_capacity(play_item_count);
    let mut duration_90khz = 0u64;
    for _ in 0..play_item_count {
        let item_length = read_u16(data, cursor).unwrap_or(0) as usize;
        let item_start = cursor + 2;
        let Some(item_end) = item_start.checked_add(item_length) else {
            break;
        };
        if item_length == 0
            || item_end > data.len()
            || item_start + 20 > data.len()
        {
            break;
        }
        let clip_id = read_ascii(data, item_start, 5);
        let codec_id = read_ascii(data, item_start + 5, 4);
        let in_time = u64::from(read_u32(data, item_start + 12).unwrap_or(0));
        let out_time = u64::from(read_u32(data, item_start + 16).unwrap_or(0));
        if clip_id.len() == 5
            && clip_id.bytes().all(|byte| byte.is_ascii_digit())
            && codec_id.eq_ignore_ascii_case("M2TS")
        {
            clip_ids.push(clip_id);
            item_ticks.push(out_time.saturating_sub(in_time));
        }
        duration_90khz += out_time.saturating_sub(in_time);
        cursor = item_end;
    }
    if clip_ids.is_empty() {
        return None;
    }
    Some(ParsedMpls {
        name: name.to_owned(),
        clip_ids,
        duration_90khz,
        item_ticks,
    })
}

/// The feature: the longest playlist that is not a loop. Discs carry menu and anti-copy
/// playlists that repeat one short clip for hours; a feature names each clip once or twice.
pub fn select_main_playlist(playlists: &[ParsedMpls]) -> Option<ParsedMpls> {
    playlists
        .iter()
        .filter(|playlist| !playlist.is_loop())
        .max_by(|a, b| {
            a.duration_90khz
                .cmp(&b.duration_90khz)
                .then_with(|| a.clip_ids.len().cmp(&b.clip_ids.len()))
                .then_with(|| a.name.cmp(&b.name))
        })
        .cloned()
}

/// The titles a disc menu would offer: playlists that are not loops, a minute or longer, one
/// per run of clips, longest first.
pub fn select_titles(playlists: &[ParsedMpls]) -> Vec<ParsedMpls> {
    let mut titles: Vec<ParsedMpls> = playlists
        .iter()
        .filter(|playlist| !playlist.is_loop() && playlist.duration_ms() >= MIN_TITLE_MS)
        .cloned()
        .collect();
    titles.sort_by(|a, b| {
        b.duration_90khz
            .cmp(&a.duration_90khz)
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut seen = std::collections::HashSet::new();
    titles.retain(|playlist| {
        seen.insert((playlist.clip_ids.clone(), playlist.duration_ms() / 1000))
    });
    titles.truncate(MAX_TITLES);
    titles
}

/// Recognises a web server's directory listing of a Blu-ray folder.
pub fn looks_like_bluray_directory_html(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    (lower.contains("<html") || lower.contains("<a "))
        && lower.contains("bdmv")
        && (lower.contains("certificate") || lower.contains("playlist"))
}

/// Extracts `NNNNN.mpls` names from an HTML listing, preserving their case and order.
pub fn extract_playlist_names(content: &str) -> Vec<String> {
    let mut names = Vec::new();
    let bytes = content.as_bytes();
    let mut index = 0usize;
    while index + 10 <= bytes.len() {
        let candidate = &bytes[index..index + 10];
        let is_name = candidate[..5].iter().all(u8::is_ascii_digit)
            && candidate[5] == b'.'
            && candidate[6..10].eq_ignore_ascii_case(b"mpls");
        if is_name {
            let name = String::from_utf8_lossy(candidate).into_owned();
            if !names.contains(&name) {
                names.push(name);
            }
            index += 10;
        } else {
            index += 1;
        }
    }
    names
}

/// The CLPI path beside a clip path, in the clip path's case, or `None` for any other path.
pub fn clip_info_path(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let marker = "/bdmv/stream/";
    let start = lower.find(marker)?;
    let rest_start = start + marker.len();
    let rest = &path[rest_start..];
    if rest.contains('/') {
        return None;
    }
    let lower_rest = rest.to_ascii_lowercase();
    let (clip, ext) = lower_rest.strip_suffix(".m2ts").map(|clip| {
        let ext_start = clip.len();
        (&rest[..ext_start], &rest[ext_start + 1..])
    })?;
    if clip.is_empty() {
        return None;
    }
    let bdmv = &path[start + 1..start + 5];
    let stream = &path[start + 6..rest_start - 1];
    let dir = if stream == stream.to_ascii_lowercase() {
        "clipinf"
    } else {
        "CLIPINF"
    };
    let ext = if ext == ext.to_ascii_lowercase() {
        "clpi"
    } else {
        "CLPI"
    };
    Some(format!(
        "{}/{bdmv}/{dir}/{clip}.{ext}",
        &path[..start]
    ))
}

/// Stream languages by PID from a clip's CLPI `ProgramInfo` (audio 0x1100.., graphics/subtitles).
pub fn parse_clpi_languages(data: &[u8]) -> std::collections::BTreeMap<u16, String> {
    let mut out = std::collections::BTreeMap::new();
    if data.len() < 40 || read_ascii(data, 0, 4) != "HDMV" {
        return out;
    }
    let Some(program_info) = read_u32(data, 12).map(|value| value as usize + 5) else {
        return out;
    };
    if program_info < 40 || program_info >= data.len() {
        return out;
    }
    let mut cursor = program_info;
    let sequences = data[cursor];
    cursor += 1;
    for _ in 0..sequences {
        if cursor + 8 > data.len() {
            return out;
        }
        let streams = data[cursor + 6];
        cursor += 8;
        for _ in 0..streams {
            if cursor + 3 > data.len() {
                return out;
            }
            let pid = u16::from_be_bytes([data[cursor], data[cursor + 1]]);
            let length = usize::from(data[cursor + 2]);
            let info = cursor + 3;
            cursor = info + length;
            if length < 1 || cursor > data.len() {
                return out;
            }
            let coding_type = data[info];
            let at = match coding_type {
                0x80..=0x86 | 0xA1 | 0xA2 | 0x92 => 2usize,
                0x90 | 0x91 => 1usize,
                _ => continue,
            };
            if at + 3 > length {
                continue;
            }
            let language = String::from_utf8_lossy(&data[info + at..info + at + 3])
                .to_ascii_lowercase();
            if language != "und"
                && language.len() == 3
                && language.bytes().all(|byte| byte.is_ascii_lowercase())
            {
                out.entry(pid).or_insert(language);
            }
        }
    }
    out
}

/// A clip's video key frames: time from the clip's first (µs) and offset in the clip as a
/// 188-byte TS packet stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryPoints {
    pub times_us: Vec<u64>,
    pub positions: Vec<u64>,
}

impl EntryPoints {
    /// The key frame at or before `time_us`, plus the next one when it exists.
    pub fn seek_points(&self, time_us: u64) -> Option<(u64, u64, Option<(u64, u64)>)> {
        let index = self.times_us.partition_point(|time| *time <= time_us);
        if index == 0 {
            return None;
        }
        let index = index - 1;
        let first = (self.times_us[index], self.positions[index]);
        let second = (index + 1 < self.times_us.len()
            && self.times_us[index] < time_us)
        .then(|| (self.times_us[index + 1], self.positions[index + 1]));
        Some((first.0, first.1, second))
    }
}

/// Reads the CLPI EP map for the video stream (as libbluray's `clpi_parse`). `None` when there
/// is no map or its points do not run forward.
pub fn parse_entry_points(data: &[u8]) -> Option<EntryPoints> {
    if data.len() < 40 || read_ascii(data, 0, 4) != "HDMV" {
        return None;
    }
    let cpi = read_u32(data, 16)? as usize;
    if cpi < 40
        || cpi + 8 > data.len()
        || read_u32(data, cpi)? < 2
        || (data[cpi + 5] & 0x0F) != CPI_TYPE_EP_MAP
    {
        return None;
    }
    let map = cpi + 6;
    let streams = data[map + 1] as usize;
    if streams == 0 || map.checked_add(2 + streams * 12)? > data.len() {
        return None;
    }
    let entries: Vec<usize> = (0..streams).map(|index| map + 2 + index * 12).collect();
    let entry = entries
        .iter()
        .copied()
        .find(|entry| ((read_u48(data, entry + 2).unwrap_or(0) >> 34) & 0xF) == EP_STREAM_TYPE_VIDEO)
        .unwrap_or(map + 2);
    let fields = read_u48(data, entry + 2)?;
    let coarse_count = ((fields >> 18) & 0xFFFF) as usize;
    let fine_count = (fields & 0x3FFFF) as usize;
    let stream = map.checked_add(read_u32(data, entry + 8)? as usize)?;
    if coarse_count == 0 || fine_count == 0 || stream < map || stream + 4 > data.len() {
        return None;
    }
    let fine = stream.checked_add(read_u32(data, stream)? as usize)?;
    if stream + 4 + coarse_count * 8 > data.len()
        || fine < stream
        || fine + fine_count * 4 > data.len()
    {
        return None;
    }
    let mut times = Vec::with_capacity(fine_count);
    let mut positions = Vec::with_capacity(fine_count);
    for coarse in 0..coarse_count {
        let at = stream + 4 + coarse * 8;
        let head = u64::from(read_u32(data, at)?);
        let first_fine = (head >> 14) as usize;
        let coarse_pts = head & 0x3FFE;
        let coarse_spn = u64::from(read_u32(data, at + 4)?) & !0x1FFFFu64;
        let last_fine = if coarse + 1 < coarse_count {
            (u64::from(read_u32(data, at + 8)?) >> 14) as usize
        } else {
            fine_count
        };
        if first_fine != times.len()
            || last_fine < first_fine
            || last_fine > fine_count
        {
            return None;
        }
        for f in first_fine..last_fine {
            let value = u64::from(read_u32(data, fine + f * 4)?);
            let pts = (coarse_pts << 19) + (((value >> 17) & 0x7FF) << 9);
            let position = (coarse_spn + (value & 0x1FFFF)) * TS_PACKET_SIZE;
            if let Some((&last_time, &last_position)) = times.last().zip(positions.last())
                && (pts < last_time || position <= last_position)
            {
                return None;
            }
            times.push(pts);
            positions.push(position);
        }
    }
    if times.len() < 2 {
        return None;
    }
    let first = times[0];
    for time in &mut times {
        // 90 kHz ticks to microseconds (Kotlin: `* 100 / 9`).
        *time = time.saturating_sub(first) * 100 / 9;
    }
    Some(EntryPoints { times_us: times, positions })
}

fn find_child_dir(parent: &Path, expected: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(expected)
        {
            return Some(path);
        }
    }
    None
}

fn local_file(url_or_path: &str) -> Option<PathBuf> {
    let trimmed = url_or_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix("file://") {
        let decoded = percent_decode(rest.trim_start_matches("localhost"));
        // `file:///C:/...` keeps a leading slash in the URI; Windows paths cannot use it.
        let decoded = if cfg!(windows)
            && decoded.starts_with('/')
            && decoded.as_bytes().get(2) == Some(&b':')
        {
            decoded[1..].to_owned()
        } else {
            decoded
        };
        PathBuf::from(decoded)
    } else if trimmed.contains("://") {
        return None;
    } else {
        PathBuf::from(trimmed)
    };
    if candidate.exists() {
        Some(candidate)
    } else {
        None
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16)
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn locate_bdmv(input: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    if input.is_dir() {
        if input
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("BDMV"))
        {
            return Some((input.to_path_buf(), None));
        }
        let bdmv = find_child_dir(input, "BDMV")?;
        return Some((bdmv, None));
    }
    let parent = input.parent()?;
    let name = input.file_name()?.to_string_lossy().to_ascii_lowercase();
    if (name == "index.bdmv" || name == "movieobject.bdmv")
        && parent
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("BDMV"))
    {
        return Some((parent.to_path_buf(), None));
    }
    if input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mpls"))
        && parent
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("PLAYLIST"))
        && parent
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.eq_ignore_ascii_case("BDMV"))
    {
        return Some((parent.parent()?.to_path_buf(), Some(input.to_path_buf())));
    }
    None
}

/// Inspects a local BDMV folder (or its `index.bdmv`/playlist) for the disc title picker:
/// the feature playlist's name and every title that has at least one clip on disk, longest first.
pub fn inspect_local(url_or_path: &str) -> Option<LocalDisc> {
    let input = local_file(url_or_path)?;
    let (bdmv_dir, explicit_playlist) = locate_bdmv(&input)?;
    let playlists: Vec<PathBuf> = match explicit_playlist {
        Some(playlist) => vec![playlist],
        None => {
            let dir = find_child_dir(&bdmv_dir, "PLAYLIST")?;
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_file()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("mpls"))
                })
                .collect();
            files.sort();
            files
        }
    };
    let parsed: Vec<ParsedMpls> = playlists
        .into_iter()
        .filter_map(|file| {
            let name = file.file_name()?.to_string_lossy().into_owned();
            let bytes = std::fs::read(&file).ok()?;
            parse_mpls(&name, &bytes)
        })
        .collect();
    let feature = select_main_playlist(&parsed)?.name;
    let selected_titles = select_titles(&parsed);
    let titles_source = if selected_titles.is_empty() {
        parsed
            .iter()
            .filter(|playlist| playlist.name == feature)
            .cloned()
            .collect()
    } else {
        selected_titles
    };
    let stream_dir = find_child_dir(&bdmv_dir, "STREAM")?;
    let mut stream_lookup = std::collections::HashMap::new();
    for entry in std::fs::read_dir(&stream_dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name()
        {
            stream_lookup.insert(name.to_string_lossy().to_ascii_lowercase(), path);
        }
    }
    let titles: Vec<LocalDiscTitle> = titles_source
        .into_iter()
        .filter_map(|playlist| {
            let mut segments = Vec::new();
            let mut durations_ms = Vec::new();
            for (index, clip_id) in playlist.clip_ids.iter().enumerate() {
                let key = format!("{clip_id}.m2ts").to_ascii_lowercase();
                if let Some(path) = stream_lookup.get(&key) {
                    segments.push(path.clone());
                    durations_ms.push(playlist.item_duration_ms(index));
                }
            }
            (!segments.is_empty()).then_some(LocalDiscTitle {
                name: playlist.name,
                segments,
                durations_ms,
            })
        })
        .collect();
    if titles.is_empty() {
        return None;
    }
    Some(LocalDisc { feature, titles })
}

/// Resolves a local BDMV folder (or its `index.bdmv`/playlist) to the feature playlist's clips,
/// in order. Mirrors `BlurayPlaylistResolver.resolve`; returns `None` when there is no usable
/// playlist or no clip.
pub fn resolve_local(url_or_path: &str) -> Option<ResolvedBluray> {
    let input = local_file(url_or_path)?;
    let (bdmv_dir, explicit_playlist) = locate_bdmv(&input)?;
    let playlists: Vec<PathBuf> = match explicit_playlist {
        Some(playlist) => vec![playlist],
        None => {
            let dir = find_child_dir(&bdmv_dir, "PLAYLIST")?;
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_file()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("mpls"))
                })
                .collect();
            files.sort();
            files
        }
    };
    if playlists.is_empty() {
        return None;
    }
    let parsed: Vec<(PathBuf, ParsedMpls)> = playlists
        .into_iter()
        .filter_map(|file| {
            let name = file.file_name()?.to_string_lossy().into_owned();
            let bytes = std::fs::read(&file).ok()?;
            let parsed = parse_mpls(&name, &bytes)?;
            Some((file, parsed))
        })
        .collect();
    let selected = select_main_playlist(
        &parsed
            .iter()
            .map(|(_, playlist)| playlist.clone())
            .collect::<Vec<_>>(),
    )?;
    let playlist_file = parsed
        .iter()
        .find(|(_, playlist)| playlist == &selected)?
        .0
        .clone();
    let stream_dir = find_child_dir(&bdmv_dir, "STREAM")?;
    let mut stream_lookup = std::collections::HashMap::new();
    for entry in std::fs::read_dir(&stream_dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name()
        {
            stream_lookup.insert(name.to_string_lossy().to_ascii_lowercase(), path);
        }
    }
    let mut segments = Vec::new();
    let mut durations_ms = Vec::new();
    for (index, clip_id) in selected.clip_ids.iter().enumerate() {
        let key = format!("{clip_id}.m2ts").to_ascii_lowercase();
        if let Some(path) = stream_lookup.get(&key) {
            segments.push(path.clone());
            durations_ms.push(selected.item_duration_ms(index));
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(ResolvedBluray {
        playlist_file,
        segments,
        durations_ms,
    })
}

/// Reads the local CLPI beside a clip (max 1 MiB) for its stream languages.
pub fn local_clip_languages(clip: &Path) -> Option<std::collections::BTreeMap<u16, String>> {
    // `clip_info_path` works on URL-style forward slashes, so normalise Windows separators.
    let path = clip.to_string_lossy().replace('\\', "/");
    let info_path = clip_info_path(&path)?;
    let info_path = PathBuf::from(info_path);
    let metadata = std::fs::metadata(&info_path).ok()?;
    if metadata.len() > MAX_CLPI_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(&info_path).ok()?;
    Some(parse_clpi_languages(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An MPLS with one play item per clip, each lasting its 45 kHz ticks.
    fn mpls(items: &[(&str, u64)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut at = 0u64;
        for (clip, ticks) in items {
            let mut body = [0u8; 20];
            let id = format!("{clip}M2TS");
            body[..id.len().min(9)].copy_from_slice(&id.as_bytes()[..id.len().min(9)]);
            let out = at + ticks;
            for i in 0..4 {
                body[12 + i] = (at >> (24 - 8 * i)) as u8;
                body[16 + i] = (out >> (24 - 8 * i)) as u8;
            }
            at = out;
            bytes.push(0);
            bytes.push(20);
            bytes.extend_from_slice(&body);
        }
        let playlist_start = 16usize;
        let mut data = vec![0u8; playlist_start + 10 + bytes.len()];
        data[..8].copy_from_slice(b"MPLS0200");
        data[11] = playlist_start as u8;
        let count = items.len() as u16;
        data[playlist_start + 4 + 2] = (count >> 8) as u8;
        data[playlist_start + 4 + 3] = count as u8;
        data[playlist_start + 10..].copy_from_slice(&bytes);
        data
    }

    const HOUR: u64 = 45_000 * 3600;

    fn disc_playlists() -> Vec<(&'static str, Vec<u8>)> {
        let mut loop_items = Vec::new();
        for _ in 0..40 {
            loop_items.push(("00009", HOUR / 5));
        }
        vec![
            ("00000.mpls", mpls(&[("00001", HOUR), ("00002", HOUR / 2)])),
            ("00001.mpls", mpls(&loop_items)),
            ("00002.mpls", mpls(&[("00003", HOUR / 40)])),
            ("00003.mpls", mpls(&[("00001", HOUR)])),
        ]
    }

    fn clip_info(streams: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"HDMV0300");
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 40]);
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(&[0, 0, 0, 0, 0, 1]);
        out.extend_from_slice(&[0, 0, 0, 0, 0x01, 0x00, streams.len() as u8, 0]);
        for (pid, info) in streams {
            out.extend_from_slice(&pid.to_be_bytes());
            out.push(info.len() as u8);
            out.extend_from_slice(info);
        }
        out
    }

    #[test]
    fn bdav_packets_are_recognised_and_plain_transport_streams_are_not() {
        let mut bdav = vec![0u8; 3 * 192];
        for packet in 0..3 {
            bdav[packet * 192] = 0x12;
            bdav[packet * 192 + 4] = 0x47;
        }
        assert!(is_bdav_packet_pattern(&bdav));
        let mut plain = vec![0u8; 4 * 188];
        for packet in 0..4 {
            plain[packet * 188] = 0x47;
        }
        assert!(!is_bdav_packet_pattern(&plain));
        assert!(!is_bdav_packet_pattern(&bdav[..192]));
        assert!(!is_bdav_packet_pattern(b"<html><a href=\"BDMV/\">"));
    }

    #[test]
    fn only_bluray_and_avchd_extensions_take_the_bdav_path() {
        assert!(is_likely_bdav_m2ts_url("http://127.0.0.1:1/stream/a/00065.m2ts"));
        assert!(is_likely_bdav_m2ts_url("https://host/clips/00001.MTS?token=1"));
        assert!(!is_likely_bdav_m2ts_url("https://host/hdv/tape.m2t"));
        assert!(!is_likely_bdav_m2ts_url("https://host/movie.mkv?f=a.m2ts"));
        assert!(!is_likely_bdav_m2ts_url("https://host/live/channel.ts"));
    }

    #[test]
    fn mpls_play_items_give_clip_ids_and_duration() {
        let data = mpls(&[("00800", 90_000), ("00801", 180_000)]);
        let parsed = parse_mpls("00001.mpls", &data).unwrap();
        assert_eq!(parsed.clip_ids, ["00800", "00801"]);
        assert_eq!(parsed.duration_90khz, 270_000);
        assert_eq!(parsed.item_duration_ms(0), 2_000);
        assert_eq!(parsed.item_duration_ms(1), 4_000);
        assert_eq!(parsed.duration_ms(), 6_000);
        assert!(parse_mpls("x.mpls", &[0u8; 40]).is_none());
        for size in 0..data.len() {
            let _ = parse_mpls("cut.mpls", &data[..size]);
        }
    }

    #[test]
    fn directory_listings_and_playlist_names_are_recognised() {
        let listing = r#"<html><a href="BDMV/">BDMV/</a><a href="CERTIFICATE/">CERTIFICATE/</a></html>"#;
        assert!(looks_like_bluray_directory_html(listing));
        assert!(!looks_like_bluray_directory_html(r#"<html><a href="movie.mkv">"#));
        assert_eq!(
            extract_playlist_names(r#"<a href="00001.mpls">00001.mpls</a> 00800.MPLS 00001.mpls"#),
            ["00001.mpls", "00800.MPLS"]
        );
    }

    #[test]
    fn the_feature_is_the_longest_non_loop_and_titles_are_longest_first() {
        let parsed: Vec<ParsedMpls> = disc_playlists()
            .iter()
            .map(|(name, data)| parse_mpls(name, data).unwrap())
            .collect();
        assert_eq!(select_main_playlist(&parsed).unwrap().name, "00000.mpls");
        let titles = select_titles(&parsed);
        assert_eq!(
            titles.iter().map(|title| title.name.as_str()).collect::<Vec<_>>(),
            ["00000.mpls", "00003.mpls", "00002.mpls"]
        );
        let durations: Vec<u64> = titles.iter().map(|title| title.duration_ms()).collect();
        assert_eq!(durations, [5_400_000, 3_600_000, 90_000]);
    }

    #[test]
    fn titles_shorter_than_a_minute_or_repeating_another_are_left_out() {
        let hour = mpls(&[("00001", HOUR)]);
        let short = mpls(&[("00004", 45_000 * 30)]);
        let titles = select_titles(&[
            parse_mpls("00010.mpls", &hour).unwrap(),
            parse_mpls("00011.mpls", &hour).unwrap(),
            parse_mpls("00012.mpls", &short).unwrap(),
        ]);
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].name, "00010.mpls");
    }

    #[test]
    fn clip_info_sits_beside_the_clip_in_its_case() {
        assert_eq!(
            clip_info_path("/stream/abc/BDMV/STREAM/00065.m2ts").as_deref(),
            Some("/stream/abc/BDMV/CLIPINF/00065.clpi")
        );
        assert_eq!(
            clip_info_path("/disc/bdmv/stream/00001.m2ts").as_deref(),
            Some("/disc/bdmv/clipinf/00001.clpi")
        );
        assert_eq!(
            clip_info_path("/Disc/BDMV/STREAM/00800.M2TS").as_deref(),
            Some("/Disc/BDMV/CLIPINF/00800.CLPI")
        );
        assert_eq!(clip_info_path("/movie.m2ts"), None);
        assert_eq!(clip_info_path("/Disc/BDMV/STREAM/SSIF/00065.ssif"), None);
    }

    #[test]
    fn clpi_stream_languages_by_pid_and_truncation_never_panics() {
        let disc = clip_info(&[
            (0x1011, &[0x24, 0x61, 0, 0, 0]),
            (0x1100, b"\x83\x61eng\0"),
            (0x1101, b"\x81\x61SPA\0"),
            (0x1102, b"\x81\x61und\0"),
            (0x12A0, b"\x90fra\0"),
            (0x1A00, b"\x92\x01deu"),
        ]);
        let languages = parse_clpi_languages(&disc);
        assert_eq!(languages.get(&0x1100).map(String::as_str), Some("eng"));
        assert_eq!(languages.get(&0x1101).map(String::as_str), Some("spa"));
        assert_eq!(languages.get(&0x12A0).map(String::as_str), Some("fra"));
        assert_eq!(languages.get(&0x1A00).map(String::as_str), Some("deu"));
        assert_eq!(languages.len(), 4);
        for size in 0..disc.len() {
            let _ = parse_clpi_languages(&disc[..size]);
            let _ = parse_entry_points(&disc[..size]);
        }
        let cut = parse_clpi_languages(&disc[..disc.len() - 26]);
        assert_eq!(cut.len(), 1);
        assert!(parse_clpi_languages(&vec![0x47; 4096]).is_empty());
    }

    fn ep_map_clip(points: &[(u64, u64)]) -> Vec<u8> {
        let mut coarse = Vec::new();
        for (index, (pts, spn)) in points.iter().enumerate() {
            if index == 0 {
                coarse.push(index);
            } else {
                let (last_pts, last_spn) = points[*coarse.last().unwrap()];
                if pts >> 20 != last_pts >> 20 || spn >> 17 != last_spn >> 17 {
                    coarse.push(index);
                }
            }
        }
        let mut out = Vec::new();
        let put_u32 = |out: &mut Vec<u8>, value: u64| {
            out.extend_from_slice(&(value as u32).to_be_bytes());
        };
        out.extend_from_slice(b"HDMV0300");
        put_u32(&mut out, 0);
        put_u32(&mut out, 0);
        put_u32(&mut out, 40);
        out.extend_from_slice(&[0u8; 20]);
        let stream_map = 4 + coarse.len() * 8 + points.len() * 4;
        put_u32(&mut out, (2 + 2 + 12 + stream_map) as u64);
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
        let fields = (1u64 << 34) | ((coarse.len() as u64) << 18) | points.len() as u64;
        out.extend_from_slice(&[0x10, 0x11]);
        for index in 0..6 {
            out.push((fields >> (40 - 8 * index)) as u8);
        }
        put_u32(&mut out, 14);
        put_u32(&mut out, (4 + coarse.len() * 8) as u64);
        for &index in &coarse {
            let (pts, spn) = points[index];
            put_u32(&mut out, ((index as u64) << 14) | ((pts >> 19) & 0x3FFF));
            put_u32(&mut out, spn);
        }
        for (pts, spn) in points {
            put_u32(&mut out, (((pts >> 9) & 0x7FF) << 17) | (spn & 0x1FFFF));
        }
        out
    }

    #[test]
    fn the_ep_map_gives_each_key_frames_time_and_position() {
        const TICK: u64 = 90_112;
        let points = [
            (512 * 3000, 100),
            (512 * 3000 + TICK, 5_000),
            (512 * 3000 + 2 * TICK, 140_000),
            (512 * 3000 + 3 * TICK, 150_000),
        ];
        let clip = ep_map_clip(&points);
        let parsed = parse_entry_points(&clip).unwrap();
        assert_eq!(parsed.times_us, [0, 1_001_244, 2_002_488, 3_003_733]);
        assert_eq!(parsed.positions, [18_800, 940_000, 26_320_000, 28_200_000]);
        let seek = parsed.seek_points(1_500_000).unwrap();
        assert_eq!((seek.0, seek.1), (1_001_244, 940_000));
        assert_eq!(seek.2, Some((2_002_488, 26_320_000)));
        assert_eq!(parsed.seek_points(0).unwrap().0, 0);
        assert_eq!(parsed.seek_points(9_000_000).unwrap().1, 28_200_000);

        let reversed: Vec<_> = points.iter().rev().copied().collect();
        assert!(parse_entry_points(&ep_map_clip(&reversed)).is_none());
        for size in 0..clip.len() {
            let _ = parse_entry_points(&clip[..size]);
        }
        assert!(parse_entry_points(&clip[..clip.len() - 4]).is_none());
    }

    #[test]
    fn edl_timeline_encodes_lengths_and_safe_paths() {
        assert_eq!(
            edl_url(&[
                (r"C:\Disc My Movies\BDMV\STREAM\00001.m2ts", 3_600_000),
                ("/home/me/disc/00002.m2ts", 1_800_000),
                ("https://cdn.example/a.m2ts?x=1;2", 10_000),
            ]),
            "edl://%3600.000%C:/Disc%20My%20Movies/BDMV/STREAM/00001.m2ts;%1800.000%/home/me/disc/00002.m2ts;%10.000%https://cdn.example/a.m2ts%3Fx%3D1%3B2;"
        );
        assert!(crate::bluray::is_likely_bdav_m2ts_url("x.M2TS"));
    }

    #[test]
    fn local_inspect_lists_titles_longest_first_with_the_feature_named() {
        let root = std::env::temp_dir().join(format!(
            "nuvio-bluray-inspect-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let bdmv = root.join("BDMV");
        std::fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
        std::fs::create_dir_all(bdmv.join("STREAM")).unwrap();
        for (name, data) in disc_playlists() {
            std::fs::write(bdmv.join("PLAYLIST").join(name), data).unwrap();
        }
        for clip in ["00001", "00002", "00003"] {
            std::fs::write(bdmv.join("STREAM").join(format!("{clip}.m2ts")), b"clip").unwrap();
        }
        let disc = inspect_local(&root.to_string_lossy()).unwrap();
        assert_eq!(disc.feature, "00000.mpls");
        assert_eq!(
            disc.titles.iter().map(|title| title.name.as_str()).collect::<Vec<_>>(),
            ["00000.mpls", "00003.mpls", "00002.mpls"]
        );
        assert_eq!(disc.titles[0].segments.len(), 2);
        assert_eq!(disc.titles[0].duration_ms(), 5_400_000);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn local_bdmv_folder_resolves_the_feature_playlist_and_skips_missing_clips() {
        let root = std::env::temp_dir().join(format!(
            "nuvio-bluray-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let bdmv = root.join("BDMV");
        std::fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
        std::fs::create_dir_all(bdmv.join("STREAM")).unwrap();
        std::fs::create_dir_all(bdmv.join("CLIPINF")).unwrap();
        for (name, data) in disc_playlists() {
            std::fs::write(bdmv.join("PLAYLIST").join(name), data).unwrap();
        }
        std::fs::write(bdmv.join("STREAM").join("00001.m2ts"), b"first").unwrap();
        std::fs::write(bdmv.join("STREAM").join("00002.m2ts"), b"second").unwrap();
        std::fs::write(bdmv.join("index.bdmv"), b"index").unwrap();
        std::fs::write(
            bdmv.join("CLIPINF").join("00001.clpi"),
            clip_info(&[(0x1100, b"\x83\x61eng\0")]),
        )
        .unwrap();

        let resolved = resolve_local(&root.to_string_lossy()).unwrap();
        assert_eq!(resolved.playlist_file, bdmv.join("PLAYLIST").join("00000.mpls"));
        assert_eq!(
            resolved.segments,
            [
                bdmv.join("STREAM").join("00001.m2ts"),
                bdmv.join("STREAM").join("00002.m2ts")
            ]
        );
        assert_eq!(resolved.durations_ms, [3_600_000, 1_800_000]);
        let by_index = resolve_local(&bdmv.join("index.bdmv").to_string_lossy()).unwrap();
        assert_eq!(by_index.segments, resolved.segments);
        let by_playlist =
            resolve_local(&bdmv.join("PLAYLIST").join("00000.mpls").to_string_lossy()).unwrap();
        assert_eq!(by_playlist.segments, resolved.segments);
        let file_url = format!("file:///{}", root.to_string_lossy().replace('\\', "/"));
        assert_eq!(
            resolve_local(&file_url).unwrap().segments,
            resolved.segments
        );
        let languages = local_clip_languages(&resolved.segments[0]).unwrap();
        assert_eq!(languages.get(&0x1100).map(String::as_str), Some("eng"));
        assert!(local_clip_languages(&resolved.segments[1]).is_none());

        // Missing clips are skipped; no clips at all means no resolution.
        std::fs::remove_file(bdmv.join("STREAM").join("00001.m2ts")).unwrap();
        let partial = resolve_local(&root.to_string_lossy()).unwrap();
        assert_eq!(partial.segments.len(), 1);
        assert_eq!(partial.durations_ms, [1_800_000]);
        std::fs::remove_file(bdmv.join("STREAM").join("00002.m2ts")).unwrap();
        assert!(resolve_local(&root.to_string_lossy()).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}

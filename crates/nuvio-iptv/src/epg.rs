//! Program guide (EPG) of a live channel from its addon meta `description`, kept light on
//! purpose. Ported from NuvioAstra's `services/epg.rs`.
//!
//! Channel addons put a schedule in the channel's meta `description`, for example:
//!
//! ```text
//! 🔴 AGORA (15:16 – 16:09): Title
//! Description line…
//!
//! ⏭️ 16:09 – 17:02 · Next title
//! 📅 17:02 – 17:55 · Later title
//! ```
//!
//! - Asked only for the channel the user picked, only to the addon that listed it, never in bulk.
//! - Programs already seen stay in memory (6 h back, 24 h ahead, at most 64 channels).
//! - Times in the text are local wall-clock times; the caller passes its UTC offset in minutes
//!   (`Date.getTimezoneOffset()`).
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
pub const BACK: i64 = 6 * HOUR;
pub const AHEAD: i64 = 24 * HOUR;
const MAX_CHANNELS: usize = 64;
const MIN_REUSE: i64 = 2 * MINUTE;
const MAX_REUSE: i64 = 30 * MINUTE;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpgView {
    pub now_ms: i64,
    /// Programs inside the window (6 h back, 24 h ahead), oldest first.
    pub programs: Vec<Program>,
    /// The addon publishes a schedule for this channel.
    pub has_schedule: bool,
}

/// One schedule line of the text: minutes of the day, title, "now" mark.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    start: i64,
    end: i64,
    title: String,
    description: Vec<String>,
    now: bool,
}

/// `HH:MM – HH:MM` (en dash, em dash or hyphen) anywhere in the line: (start, end, rest of the line).
fn time_range(line: &str) -> Option<(i64, i64, &str)> {
    let b = line.as_bytes();
    let clock = |i: usize| -> Option<(i64, usize)> {
        let mut j = i;
        let mut h = 0i64;
        let mut digits = 0;
        while j < b.len() && b[j].is_ascii_digit() && digits < 2 {
            h = h * 10 + (b[j] - b'0') as i64;
            j += 1;
            digits += 1;
        }
        if digits == 0
            || j + 2 >= b.len()
            || b[j] != b':'
            || !b[j + 1].is_ascii_digit()
            || !b[j + 2].is_ascii_digit()
        {
            return None;
        }
        let m = ((b[j + 1] - b'0') * 10 + (b[j + 2] - b'0')) as i64;
        (h < 24 && m < 60).then_some((h * 60 + m, j + 3))
    };
    for i in 0..b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && b[i - 1].is_ascii_digit()) {
            continue;
        }
        let Some((start, after)) = clock(i) else {
            continue;
        };
        let rest = &line[after..];
        let trimmed = rest.trim_start();
        let sep = ["–", "—", "-"].iter().find(|s| trimmed.starts_with(**s))?;
        let tail = trimmed[sep.len()..].trim_start();
        let offset = line.len() - tail.len();
        let (end, after_end) = clock(offset)?;
        return Some((start, end, &line[after_end..]));
    }
    None
}

fn parse_lines(text: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut in_description = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            in_description = false;
            continue;
        }
        if let Some((start, end, rest)) = time_range(line) {
            let title = rest
                .trim_start_matches(|c: char| {
                    c == ')' || c == ':' || c == '·' || c == '-' || c == '–' || c.is_whitespace()
                })
                .trim()
                .to_string();
            let now = line.to_lowercase().contains("agora");
            if !title.is_empty() {
                out.push(Line {
                    start,
                    end,
                    title,
                    description: Vec::new(),
                    now,
                });
                in_description = true;
            }
            continue;
        }
        // Channel information lines ("📺 Canal ao vivo…") are not part of a program.
        if line.starts_with('📺') || line.to_lowercase().starts_with("canal ao vivo") {
            in_description = false;
            continue;
        }
        if in_description {
            if let Some(last) = out.last_mut() {
                last.description.push(line.to_string());
            }
        }
    }
    out
}

/// Turns the text into programs with absolute times (UTC ms). `offset_min` is
/// `Date.getTimezoneOffset()` (minutes to add to local time to get UTC).
pub fn parse_schedule(text: &str, now_ms: i64, offset_min: i64) -> Vec<Program> {
    let lines = parse_lines(text);
    if lines.is_empty() {
        return Vec::new();
    }
    let offset = offset_min * MINUTE;
    let local_now = now_ms - offset;
    let day_start = local_now.div_euclid(DAY) * DAY;
    // Anchor: the "now" line (else the first one) is the occurrence of its time closest to now.
    let anchor = lines.iter().position(|l| l.now).unwrap_or(0);
    let mut base = day_start;
    let first = day_start + lines[anchor].start * MINUTE;
    if first - local_now > 12 * HOUR {
        base -= DAY;
    } else if local_now - first > 12 * HOUR {
        base += DAY;
    }
    let mut starts = vec![0i64; lines.len()];
    starts[anchor] = base + lines[anchor].start * MINUTE;
    for i in anchor + 1..lines.len() {
        let mut s = starts[i - 1] - lines[i - 1].start * MINUTE + lines[i].start * MINUTE;
        if s < starts[i - 1] {
            s += DAY;
        }
        starts[i] = s;
    }
    for i in (0..anchor).rev() {
        let mut s = starts[i + 1] - lines[i + 1].start * MINUTE + lines[i].start * MINUTE;
        if s > starts[i + 1] {
            s -= DAY;
        }
        starts[i] = s;
    }
    lines
        .into_iter()
        .zip(starts)
        .map(|(l, start)| {
            let mut end = start - l.start * MINUTE + l.end * MINUTE;
            if end <= start {
                end += DAY;
            }
            Program {
                start_ms: start + offset,
                end_ms: end + offset,
                title: l.title,
                description: (!l.description.is_empty()).then(|| l.description.join(" ")),
            }
        })
        .collect()
}

#[derive(Default)]
struct ChannelGuide {
    programs: BTreeMap<i64, Program>,
    valid_until: i64,
    used_at: i64,
    has_schedule: bool,
}

/// In-memory guide of the channels the user opened.
#[derive(Default)]
pub struct EpgStore {
    channels: Mutex<HashMap<String, ChannelGuide>>,
}

fn view(g: &ChannelGuide, now_ms: i64) -> EpgView {
    let programs = g
        .programs
        .values()
        .filter(|p| p.end_ms >= now_ms - BACK && p.start_ms <= now_ms + AHEAD)
        .cloned()
        .collect();
    EpgView {
        now_ms,
        programs,
        has_schedule: g.has_schedule,
    }
}

impl EpgStore {
    /// The cached guide when it is still valid.
    pub fn cached(&self, key: &str, now_ms: i64) -> Option<EpgView> {
        let mut map = self.channels.lock().unwrap_or_else(|e| e.into_inner());
        let g = map.get_mut(key).filter(|g| g.valid_until > now_ms)?;
        g.used_at = now_ms;
        Some(view(g, now_ms))
    }

    /// Merges a fresh schedule: what the addon sends now replaces what it sent before from its first
    /// program on; earlier programs (already aired) are kept.
    pub fn update(&self, key: &str, fresh: Vec<Program>, now_ms: i64) -> EpgView {
        let mut map = self.channels.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(key) && map.len() >= MAX_CHANNELS {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, g)| g.used_at)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let g = map.entry(key.to_string()).or_default();
        if let Some(first) = fresh.first().map(|p| p.start_ms) {
            g.programs
                .retain(|start, p| *start < first && p.end_ms <= first);
        }
        for p in fresh {
            g.programs.insert(p.start_ms, p);
        }
        // Window: 6 h back, 24 h ahead, never unbounded in memory.
        g.programs
            .retain(|_, p| p.end_ms >= now_ms - BACK && p.start_ms <= now_ms + AHEAD);
        g.has_schedule = !g.programs.is_empty() || g.has_schedule;
        g.used_at = now_ms;
        let now_end = g
            .programs
            .values()
            .find(|p| p.start_ms <= now_ms && p.end_ms > now_ms)
            .map(|p| p.end_ms);
        let reuse = now_end.map_or(MAX_REUSE, |end| (end - now_ms).clamp(MIN_REUSE, MAX_REUSE));
        g.valid_until = now_ms + reuse;
        view(g, now_ms)
    }

    /// Forgets the guide of a channel (Refresh).
    pub fn forget(&self, key: &str) {
        self.channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    pub fn clear(&self) {
        self.channels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "🔴 AGORA (15:16 – 16:09): Caçadora de Relíquias\n\
        Durante uma turnê de palestras.\n\
        \n\
        ⏭️ 16:09 – 17:02 · Próximo\n\
        📅 17:02 – 17:55 · Depois\n";

    #[test]
    fn schedule_text_turns_into_programs() {
        // 15:30 local at UTC+0 → 2026-01-01 15:30 UTC.
        let now = 15 * HOUR + 30 * MINUTE;
        let programs = parse_schedule(SAMPLE, now, 0);
        assert_eq!(programs.len(), 3);
        assert_eq!(programs[0].title, "Caçadora de Relíquias");
        assert_eq!(programs[0].description.as_deref(), Some("Durante uma turnê de palestras."));
        assert_eq!((programs[0].start_ms, programs[0].end_ms), (15 * HOUR + 16 * MINUTE, 16 * HOUR + 9 * MINUTE));
        assert_eq!(programs[1].title, "Próximo");
        assert_eq!(programs[2].title, "Depois");
        assert!(parse_schedule("no schedule here", now, 0).is_empty());
    }

    #[test]
    fn store_merges_old_and_fresh_programs() {
        let now = 15 * HOUR + 30 * MINUTE;
        let store = EpgStore::default();
        let first = store.update("c1", parse_schedule(SAMPLE, now, 0), now);
        assert!(first.has_schedule);
        assert_eq!(first.programs.len(), 3);
        assert!(store.cached("c1", now + MINUTE).is_some());
        // Only the current program's end sets how long the answer is reused (2–30 minutes).
        assert!(store.cached("c1", now + 31 * MINUTE).is_none());
        // A fresh answer keeps what already aired and replaces from its first program on.
        let fresh = vec![Program {
            start_ms: 15 * HOUR + 16 * MINUTE,
            end_ms: 16 * HOUR + 9 * MINUTE,
            title: "Renamed".into(),
            description: None,
        }];
        let merged = store.update("c1", fresh, now);
        assert_eq!(merged.programs.len(), 1);
        assert_eq!(merged.programs[0].title, "Renamed");
        store.forget("c1");
        assert!(store.cached("c1", now).is_none());
    }
}

//! XMLTV guide parsing for Xtream portals (`xmltv.php`): channel display names and the
//! programmes of the sports channels around a requested window.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub channel_id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
}

fn attr<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    Some(&rest[..end])
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(end) = rest.find(';').filter(|end| *end <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            other => other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| {
                    other
                        .strip_prefix('#')
                        .and_then(|dec| dec.parse::<u32>().ok())
                })
                .and_then(char::from_u32),
        };
        if let Some(c) = decoded {
            out.push(c);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

fn text_between(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = block.find(&open)?;
    let gt = block[start..].find('>')? + start + 1;
    let close = format!("</{tag}>");
    let end = block[gt..].find(&close)? + gt;
    Some(unescape(&block[gt..end]))
}

/// `20261228091000 +0000` → epoch milliseconds.
pub fn parse_time(value: &str) -> Option<i64> {
    let value = value.trim();
    let digits = value.get(0..14)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num = |range: std::ops::Range<usize>| digits[range].parse::<i64>().ok();
    let (year, month, day) = (num(0..4)?, num(4..6)?, num(6..8)?);
    let (hour, minute, second) = (num(8..10)?, num(10..12)?, num(12..14)?);
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    let zone = value.get(14..).unwrap_or("").trim();
    if zone.len() >= 5 && (zone.starts_with('+') || zone.starts_with('-')) {
        let sign = if zone.starts_with('-') { 1 } else { -1 };
        let oh = zone.get(1..3)?.parse::<i64>().ok()?;
        let om = zone.get(3..5)?.parse::<i64>().ok()?;
        seconds += sign * (oh * 3600 + om * 60);
    }
    Some(seconds * 1000)
}

/// Every XMLTV channel id and display name.
pub fn channel_names(xml: &str) -> Vec<(String, String)> {
    let mut channels = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<channel ") {
        rest = &rest[pos + 9..];
        let Some(end) = rest.find("</channel>") else { break };
        let block = &rest[..end];
        if let Some(id) = attr(block, "id")
            && let Some(name) = text_between(block, "display-name")
            && !name.is_empty()
        {
            channels.push((id.to_string(), name));
        }
        rest = &rest[end + 10..];
    }
    channels
}

/// Parses channel display names and the programmes whose channel is in `keep` and that overlap
/// `[from_ms, to_ms]`. When `keep` is `None`, all channels are kept.
pub fn parse(
    xml: &str,
    keep: Option<&HashSet<String>>,
    from_ms: i64,
    to_ms: i64,
) -> (Vec<(String, String)>, Vec<Program>) {
    let mut channels = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<channel ") {
        rest = &rest[pos + 9..];
        let Some(end) = rest.find("</channel>") else { break };
        let block = &rest[..end];
        if let Some(id) = attr(block, "id")
            && let Some(name) = text_between(block, "display-name")
            && !name.is_empty()
            && keep.is_none_or(|set| set.contains(id))
        {
            channels.push((id.to_string(), name));
        }
        rest = &rest[end + 10..];
    }
    let mut programs = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<programme ") {
        rest = &rest[pos + 11..];
        let Some(end) = rest.find("</programme>") else { break };
        let block = &rest[..end];
        rest = &rest[end + 12..];
        let Some(gt) = block.find('>') else { continue };
        let (head, body) = (&block[..gt], &block[gt + 1..]);
        let Some(channel_id) = attr(head, "channel") else { continue };
        if keep.is_some_and(|set| !set.contains(channel_id)) {
            continue;
        }
        let (Some(start), Some(stop)) = (attr(head, "start"), attr(head, "stop")) else {
            continue;
        };
        let (Some(start_ms), Some(end_ms)) = (parse_time(start), parse_time(stop)) else {
            continue;
        };
        if end_ms <= from_ms || start_ms >= to_ms {
            continue;
        }
        let Some(title) = text_between(body, "title").filter(|t| !t.is_empty()) else {
            continue;
        };
        let description = text_between(body, "desc").filter(|d| !d.is_empty());
        programs.push(Program {
            channel_id: channel_id.to_string(),
            title,
            description,
            start_ms,
            end_ms,
        });
    }
    (channels, programs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_programmes_and_times() {
        let xml = r#"<tv>
            <channel id="c1"><display-name>AR| BEIN SPORTS 01 FHD</display-name></channel>
            <programme start="20261228180000 +0000" stop="20261228200000 +0000" channel="c1">
                <title>Hull City / Leeds United</title><desc>Premier League</desc>
            </programme>
            <programme start="20260101000000 +0000" stop="20260101010000 +0000" channel="c2">
                <title>Other</title>
            </programme>
        </tv>"#;
        let keep: HashSet<String> = ["c1".to_string()].into_iter().collect();
        let (channels, programs) = parse(
            xml,
            Some(&keep),
            parse_time("20261228000000 +0000").unwrap(),
            parse_time("20261229000000 +0000").unwrap(),
        );
        assert_eq!(channels, vec![("c1".into(), "AR| BEIN SPORTS 01 FHD".into())]);
        assert_eq!(programs.len(), 1);
        assert_eq!(programs[0].title, "Hull City / Leeds United");
        assert_eq!(programs[0].description.as_deref(), Some("Premier League"));
        assert_eq!(parse_time("19700101000000 +0000"), Some(0));
    }
}

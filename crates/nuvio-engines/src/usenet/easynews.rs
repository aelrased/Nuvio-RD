//! Easynews as a direct source: its own search API and POST-only NZB endpoint, used from this
//! device with the user's login. No server, no Newznab indexer and no bridge are needed.
//!
//! Search: `GET https://members.easynews.com/1.0/global5/search.html` with Basic auth and
//! `sS=5` (RSS 2.0). The engine only fetches NZB over HTTP, so this module runs a tiny local
//! relay that answers `GET /nzb/<token>` by POSTing to `2.0/api/dl-nzb` with the same login.
//! Ported from NuvioAstra (`services/easynews.rs`).
use base64::Engine;
use nuvio_core::streams::{StreamBehaviorHints, StreamEasynews, StreamItem};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const SEARCH_URL: &str = "https://members.easynews.com/1.0/global5/search.html";
const NZB_URL: &str = "https://members.easynews.com/2.0/api/dl-nzb";
pub const ADDON_ID: &str = "builtin:easynews";
pub const ADDON_NAME: &str = "Easynews";
/// The NNTP host that serves an Easynews account's own NZBs.
pub const NNTP_HOST: &str = "secure-us.news.easynews.com";
pub const NNTP_PORT: i32 = 563;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    pub username: String,
    pub password: String,
    /// Skip files smaller than this (Easynews' own minimum is 100 MB).
    pub min_size_mb: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            username: String::new(),
            password: String::new(),
            min_size_mb: 100,
        }
    }
}

impl Settings {
    pub fn usable(&self) -> bool {
        self.enabled && !self.username.trim().is_empty() && !self.password.is_empty()
    }
}

fn push_unique(out: &mut Vec<String>, value: String) {
    if !out.iter().any(|existing| existing == &value) {
        out.push(value);
    }
}

/// What to ask Easynews for. A show is searched as `s01e03` and `s01`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub title: String,
    /// Other spellings (TMDB Latin names, elCinema English, Franco, folded) asked with the title.
    pub alt_titles: Vec<String>,
    pub series: bool,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
}

impl Query {
    pub fn from_playback(
        title: &str,
        content_type: &str,
        year: Option<i32>,
        season: Option<i32>,
        episode: Option<i32>,
    ) -> Option<Self> {
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title: title.to_string(),
            alt_titles: nuvio_core::title_names::variants(title)
                .into_iter()
                .filter(|variant| variant != title)
                .collect(),
            series: !content_type.eq_ignore_ascii_case("movie")
                || season.is_some()
                || episode.is_some(),
            year,
            season,
            episode,
        })
    }

    pub fn bases(&self) -> Vec<String> {
        let mut bases = vec![self.title.trim().to_string()];
        for alt in &self.alt_titles {
            let alt = alt.trim();
            if !alt.is_empty() && !bases.iter().any(|base| base == alt) {
                bases.push(alt.to_string());
            }
        }
        bases
    }

    pub fn searches(&self) -> Vec<String> {
        let mut out = Vec::new();
        // Latin spellings first: releases are cataloged under them, and asking Easynews in
        // Arabic script first only wastes the (rate-limited) searches before the real one.
        let mut bases = self.bases();
        bases.sort_by_key(|base| nuvio_core::title_names::contains_arabic(base));
        if self.series {
            for title in bases.into_iter().take(4) {
                if let Some(season) = self.season {
                    if let Some(episode) = self.episode {
                        push_unique(&mut out, format!("{title} s{season:02}e{episode:02}"));
                    }
                    push_unique(&mut out, format!("{title} s{season:02}"));
                } else {
                    push_unique(&mut out, title);
                }
                if out.len() >= 8 {
                    break;
                }
            }
        } else {
            for title in self.bases().into_iter().take(6) {
                match self.year {
                    Some(year) => {
                        push_unique(&mut out, format!("{title} {year}"));
                        push_unique(&mut out, title);
                    }
                    None => push_unique(&mut out, title),
                }
            }
        }
        out
    }
}

/// One video Easynews found. `id` is the self-contained token its NZB POST expects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub filename: String,
    pub size_bytes: i64,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub year: Option<i32>,
}

fn http_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .dns_resolver(nuvio_net::doh::resolver())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| error.to_string())?;
    Ok(CLIENT.get_or_init(|| client))
}

/// Searches Easynews for the query, sequentially stopping at the first spelling that finds
/// releases: Easynews answers a burst of parallel searches with HTTP 429.
pub async fn search(settings: &Settings, query: &Query) -> Result<Vec<Hit>, String> {
    if !settings.usable() {
        return Ok(Vec::new());
    }
    let mut hits = Vec::new();
    let mut last_error = None;
    for text in query.searches() {
        if !hits.is_empty() {
            break;
        }
        match query_one(
            &settings.username,
            &settings.password,
            &text,
            settings.min_size_mb.max(0),
        )
        .await
        {
            Ok(found) => {
                // A spelling that only finds other seasons/episodes (or years) does not stop
                // the search: the next spelling may name this exact episode.
                hits.extend(found.into_iter().filter(|hit| {
                    nuvio_core::title_names::timing_matches(
                        &nuvio_core::title_names::ReleaseTiming {
                            season: hit.season,
                            episode: hit.episode,
                            year: hit.year,
                        },
                        query.season.map(i64::from),
                        query.episode.map(i64::from),
                        if query.series { None } else { query.year },
                    ) && nuvio_core::title_names::title_matches(&query.bases(), &hit.filename)
                }));
            }
            Err(error) => {
                if let Some(retry) = error.strip_prefix("RATE_LIMITED:") {
                    let secs: u64 = retry.parse().unwrap_or(3).min(8);
                    last_error = Some("Easynews rejected the request (HTTP 429).".to_string());
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                } else {
                    last_error = Some(error);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if hits.is_empty() {
        if let Some(error) = last_error {
            return Err(error);
        }
    }
    let mut seen = HashSet::new();
    hits.retain(|hit| seen.insert(hit.id.clone()));
    Ok(hits)
}

async fn query_one(user: &str, pass: &str, text: &str, min_mb: i64) -> Result<Vec<Hit>, String> {
    let client = http_client()?;
    let mut url = reqwest::Url::parse(SEARCH_URL).map_err(|error| error.to_string())?;
    url.query_pairs_mut()
        .append_pair("gps", text)
        .append_pair("pby", "60")
        .append_pair("sS", "5")
        .append_pair("fty[]", "VIDEO");
    let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    let response = client
        .get(url)
        .header("Authorization", format!("Basic {credentials}"))
        .header("Accept", "application/rss+xml, application/xml")
        .send()
        .await
        .map_err(|error| format!("Could not reach Easynews: {}", error.without_url()))?;
    let status = response.status();
    if status.as_u16() == 401 {
        return Err("The Easynews username or password is incorrect (HTTP 401).".into());
    }
    if status.as_u16() == 429 {
        let retry = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(3);
        return Err(format!("RATE_LIMITED:{retry}"));
    }
    if !status.is_success() {
        return Err(format!("Easynews refused the request (HTTP {}).", status.as_u16()));
    }
    let body = response.text().await.map_err(|error| error.to_string())?;
    Ok(parse_rss(&body, min_mb))
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let decoded = rest
            .find(';')
            .filter(|&end| end <= 12)
            .and_then(|end| {
                let entity = &rest[1..end];
                let ch = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => match entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                        Some(num) => u32::from_str_radix(num, 16).ok().and_then(char::from_u32),
                        None => entity
                            .strip_prefix('#')
                            .and_then(|num| num.parse::<u32>().ok())
                            .and_then(char::from_u32),
                    },
                }?;
                Some((end, ch))
            });
        if let Some((end, ch)) = decoded {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn element_text(block: &str, tag: &str) -> String {
    let re = Regex::new(&format!(r"(?is)<{tag}\b[^>]*>(.*?)</{tag}>")).ok();
    let Some(captures) = re.and_then(|re| re.captures(block)) else {
        return String::new();
    };
    let raw = captures.get(1).map(|m| m.as_str()).unwrap_or("").trim();
    let raw = raw
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .unwrap_or(raw);
    unescape(raw.trim())
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let re = Regex::new(r#"([A-Za-z0-9_:-]+)\s*=\s*"([^"]*)""#).ok();
    re.map(|re| {
        re.captures_iter(tag)
            .filter_map(|captures| {
                Some((
                    unescape(captures.get(1)?.as_str()),
                    unescape(captures.get(2)?.as_str()),
                ))
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Parses Easynews' RSS 2.0 answer (`sS=5`) into NZB tokens for `dl-nzb`.
pub fn parse_rss(body: &str, min_mb: i64) -> Vec<Hit> {
    let Ok(item_re) = Regex::new(r"(?is)<item\b[^>]*>(.*?)</item>") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in item_re.captures_iter(body) {
        let block = item.get(1).map(|m| m.as_str()).unwrap_or("");
        let title = element_text(block, "title");
        let description = element_text(block, "description");
        let mut enclosure_url = String::new();
        let mut size = 0i64;
        if let Ok(enc_re) = Regex::new(r"(?is)<enclosure\b[^>]*>") {
            if let Some(tag) = enc_re.find(block).map(|m| m.as_str()) {
                for (name, value) in attributes(tag) {
                    if name == "url" {
                        enclosure_url = value;
                    } else if name == "length" {
                        size = parse_size(&value);
                    }
                }
            }
        }
        if let Some(hit) = hit_of(&title, &description, &enclosure_url, size, min_mb) {
            out.push(hit);
        }
    }
    out
}

/// Easynews sends `length="4.2 GB"`, not a byte count.
pub fn parse_size(value: &str) -> i64 {
    if let Ok(bytes) = value.trim().parse::<i64>() {
        return bytes;
    }
    let Ok(re) = Regex::new(r"(?i)([\d.,]+)\s*([KMGT]?B|[KMGT])") else {
        return 0;
    };
    let Some(captures) = re.captures(value) else {
        return 0;
    };
    let Some(number) = captures.get(1).map(|value| {
        value
            .as_str()
            .replace(',', "")
            .parse::<f64>()
            .ok()
            .unwrap_or(0.0)
    }) else {
        return 0;
    };
    let unit = captures
        .get(2)
        .map(|value| value.as_str().to_ascii_uppercase())
        .unwrap_or_default();
    let multiplier = match unit.as_str() {
        "TB" | "T" => 1e12,
        "GB" | "G" => 1e9,
        "MB" | "M" => 1e6,
        "KB" | "K" => 1e3,
        _ => 1.0,
    };
    (number * multiplier) as i64
}

fn hit_of(title: &str, description: &str, enclosure: &str, size: i64, min_mb: i64) -> Option<Hit> {
    if title.trim().is_empty() || enclosure.is_empty() || size < min_mb.saturating_mul(1_000_000) {
        return None;
    }
    let url = reqwest::Url::parse(enclosure).ok()?;
    let segments: Vec<String> = url.path_segments()?.map(percent_decode).collect();
    let filename = segments.last()?.clone();
    let with_extension = segments.get(segments.len().saturating_sub(2))?.clone();
    let (hash_with_suffix, extension) = match with_extension.rfind('.') {
        Some(dot) => (
            with_extension[..dot].to_string(),
            with_extension[dot..].to_string(),
        ),
        None => (with_extension, String::new()),
    };
    let stem = if !extension.is_empty() && filename.ends_with(&extension) {
        filename[..filename.len() - extension.len()].to_string()
    } else {
        filename.clone()
    };
    let hash_re = Regex::new(r"archview\.html\?f=([0-9a-fA-F]{30,})").ok()?;
    let hash = hash_re
        .captures(description)
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str().to_string())
        .unwrap_or_else(|| {
            hash_with_suffix
                .chars()
                .take(hash_with_suffix.len().saturating_sub(4))
                .collect()
        });
    if hash.len() < 30 {
        return None;
    }
    let sig = url
        .query_pairs()
        .find(|(key, _)| key == "sig")
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default();
    let b64 = |value: &str| {
        base64::engine::general_purpose::STANDARD
            .encode(value)
            .trim_end_matches('=')
            .to_string()
    };
    let mut id = format!("{hash}|{}:{}", b64(&stem), b64(&extension));
    if !sig.is_empty() {
        id.push_str("&sig=");
        id.push_str(&sig);
    }
    let timing = nuvio_core::title_names::parse_release_timing(&filename);
    Some(Hit {
        id,
        title: title.trim().to_string(),
        filename,
        size_bytes: size,
        season: timing.season,
        episode: timing.episode,
        year: timing.year,
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The release name as posters write it (the enclosure file name without its extension).
pub fn display_name(filename: &str, subject: &str) -> String {
    let name = filename.trim();
    let name = match name.rfind('.') {
        Some(dot) if name.len() - dot <= 5 => &name[..dot],
        _ => name,
    };
    if name.is_empty() {
        subject.trim().to_string()
    } else {
        name.to_string()
    }
}

pub fn stream_of(hit: &Hit) -> StreamItem {
    let display = display_name(&hit.filename, &hit.title);
    StreamItem {
        name: Some(display.clone()),
        title: Some(display),
        description: Some(hit.title.clone()),
        addon_name: ADDON_NAME.to_string(),
        addon_id: ADDON_ID.to_string(),
        stream_type: Some("easynews".to_string()),
        behavior_hints: StreamBehaviorHints {
            video_size: Some(hit.size_bytes),
            ..Default::default()
        },
        easynews: Some(StreamEasynews {
            id: hit.id.clone(),
            title: hit.title.clone(),
            filename: hit.filename.clone(),
            size_bytes: hit.size_bytes,
            season: hit.season,
            episode: hit.episode,
            year: hit.year,
        }),
        ..Default::default()
    }
}

pub fn hit_from_stream(stream: &StreamItem) -> Result<Hit, String> {
    let data = stream
        .easynews
        .as_ref()
        .ok_or("The source is not an Easynews release.")?;
    Ok(Hit {
        id: data.id.clone(),
        title: data.title.clone(),
        filename: data.filename.clone(),
        size_bytes: data.size_bytes,
        season: data.season,
        episode: data.episode,
        year: data.year,
    })
}

/// Whether the row is a built-in Easynews hit.
pub fn is_easynews_row(row: &StreamItem) -> bool {
    row.addon_id == ADDON_ID && row.easynews.is_some()
}

/// The NNTP server URL of the Easynews account (same login serves NNTP and search).
pub fn nntp_server_url(settings: &Settings) -> String {
    crate::usenet::model::UsenetProvider {
        id: "easynews".into(),
        name: "Easynews".into(),
        host: NNTP_HOST.into(),
        port: NNTP_PORT,
        tls: true,
        username: settings.username.clone(),
        password: settings.password.clone(),
        connections: 20,
        enabled: true,
        priority: 1,
    }
    .server_url()
}

// ---------------------------------------------------------------- local NZB relay

struct Relay {
    port: u16,
    client: reqwest::Client,
    creds: Mutex<(String, String)>,
    ids: Mutex<HashMap<String, String>>,
}

static RELAY: OnceLock<Arc<Relay>> = OnceLock::new();

async fn relay(settings: &Settings) -> Result<Arc<Relay>, String> {
    if let Some(relay) = RELAY.get() {
        return Ok(relay.clone());
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|error| error.to_string())?;
    let port = listener.local_addr().map_err(|error| error.to_string())?.port();
    let relay = Arc::new(Relay {
        port,
        client: http_client()?.clone(),
        creds: Mutex::new((settings.username.clone(), settings.password.clone())),
        ids: Mutex::new(HashMap::new()),
    });
    let _ = RELAY.set(relay.clone());
    let running = relay.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                continue;
            };
            let state = running.clone();
            tokio::spawn(async move { serve(socket, state).await });
        }
    });
    Ok(relay)
}

async fn serve(mut socket: tokio::net::TcpStream, state: Arc<Relay>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while request.len() < 16 * 1024 {
        match socket.read(&mut byte).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        request.push(byte[0]);
        if request.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let line = String::from_utf8_lossy(&request);
    let path = line.split_whitespace().nth(1).unwrap_or("");
    let token = path.strip_prefix("/nzb/").unwrap_or("");
    let id = state
        .ids
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(token)
        .cloned();
    let Some(id) = id else {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    };
    let (body_token, sig) = match id.split_once("&sig=") {
        Some((token, sig)) => (token, sig),
        None => (id.as_str(), ""),
    };
    let form_key = if sig.is_empty() {
        "0".to_string()
    } else {
        format!("0&sig={sig}")
    };
    let (username, password) = state
        .creds
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("autoNZB", "1")
        .append_pair(&form_key, body_token)
        .finish();
    let sent = state
        .client
        .post(NZB_URL)
        .basic_auth(&username, Some(&password))
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await;
    let nzb = match sent {
        Ok(response) => response.bytes().await.ok(),
        Err(_) => None,
    }
    .filter(|bytes| bytes.windows(4).any(|window| window == b"<nzb"));
    let Some(nzb) = nzb else {
        let _ = socket
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/x-nzb\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        nzb.len()
    );
    let _ = socket.write_all(header.as_bytes()).await;
    let _ = socket.write_all(&nzb).await;
}

/// A localhost URL the Usenet engine can fetch the NZB from, plus a token used to find it later.
pub async fn open_stream(stream: &StreamItem, settings: &Settings) -> Result<String, String> {
    let hit = hit_from_stream(stream)?;
    let state = relay(settings).await?;
    *state
        .creds
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = (settings.username.clone(), settings.password.clone());
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    state
        .ids
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(token.clone(), hit.id);
    Ok(format!("http://127.0.0.1:{}/nzb/{token}", state.port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> &'static str {
        r#"<?xml version="1.0"?><rss version="2.0"><channel><item>
          <title>Steps.2026.1080p.WEBRip.x264</title>
          <description><![CDATA[<a href="archview.html?f=d7a46713eaee18c746b3254b7d1492a50fd9d6ce&t=1760000000">view</a>]]></description>
          <enclosure url="https://members.easynews.com/dl/1/2/d7a46713eaee18c746b3254b7d1492a50fd9d6ceabcd.mkv/Steps.2026.1080p.WEBRip.x264.mkv?sig=abc123" length="2000000000" type="video/x-matroska"/>
        </item></channel></rss>"#
    }

    #[test]
    fn rss_item_becomes_an_nzb_token_and_stream() {
        let hits = parse_rss(fixture(), 100);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].size_bytes, 2_000_000_000);
        assert!(hits[0].id.starts_with("d7a46713eaee18c746b3254b7d1492a50fd9d6ce|"));
        assert!(hits[0].id.ends_with("&sig=abc123"));
        let stream = stream_of(&hits[0]);
        assert!(is_easynews_row(&stream));
        assert_eq!(stream.addon_id, ADDON_ID);
        assert_eq!(hit_from_stream(&stream).unwrap(), hits[0]);
        assert_eq!(display_name(&hits[0].filename, ""), "Steps.2026.1080p.WEBRip.x264");
    }

    #[test]
    fn easynews_rss_uses_escaped_urls_and_human_sizes() {
        let xml = r#"<?xml version="1.0"?><rss><channel><item>
          <title>Steps 2026</title>
          <enclosure url="https&#058;&#047;&#047;members.easynews.com&#047;dl&#047;auto&#047;443&#047;20fd0dfb7c49bc96e9eb1acb517c938f0dab971aaafe9.mkv&#047;Steps.2026.mkv?sig&#061;abc" length="4.2 GB"/>
        </item></channel></rss>"#;
        let hits = parse_rss(xml, 100);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].size_bytes, 4_200_000_000);
        assert_eq!(hits[0].filename, "Steps.2026.mkv");
        assert_eq!(hits[0].season, None);
        assert!(parse_rss(xml, 5000).is_empty());
    }

    #[test]
    fn searches_put_latin_spellings_first_and_mark_episodes() {
        let query = Query {
            title: "الحب الأول".into(),
            alt_titles: vec!["El Hob El Awal".into(), "Al Hb alawl".into()],
            series: true,
            year: None,
            season: Some(1),
            episode: Some(2),
        };
        let searches = query.searches();
        assert_eq!(searches[0], "El Hob El Awal s01e02");
        assert!(searches.contains(&"El Hob El Awal s01".to_string()));
        let movie = Query::from_playback("Steps", "movie", Some(2026), None, None).unwrap();
        assert!(movie.searches().contains(&"Steps 2026".to_string()));
        assert!(Query::from_playback("  ", "movie", None, None, None).is_none());
    }

    #[test]
    fn nntp_server_carries_the_easynews_login() {
        let url = nntp_server_url(&Settings {
            enabled: true,
            username: "user name".into(),
            password: "p@ss".into(),
            min_size_mb: 100,
        });
        assert!(url.starts_with("nntps://user%20name:p%40ss@secure-us.news.easynews.com:563/20?priority=1"));
    }
}

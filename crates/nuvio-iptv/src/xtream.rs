//! Xtream Codes portal support for Live TV (live, movies and series), like NuvioAstra's
//! `gtk_ui/xtream.rs`. Pure JSON parsing helpers are kept separate from the HTTP calls so they
//! can be tested offline; requests go through `nuvio_net::HttpClient`.
use nuvio_core::title_names::CatalogMatcher;
use nuvio_net::HttpClient;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Xtream catalogs can be tens of megabytes (`get_vod_streams` / `get_series` around 50 MB).
const XTREAM_TEXT_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Portal {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// `http://host:port` (without a trailing slash).
    pub server: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Live,
    Movies,
    Series,
}

impl Section {
    pub fn as_str(self) -> &'static str {
        match self {
            Section::Live => "live",
            Section::Movies => "movies",
            Section::Series => "series",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VodItem {
    /// Stream id for live/movies, series id for series.
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    pub category_id: String,
    pub section: String,
    /// File extension for movie streams (`mkv`, `mp4`, …).
    pub container_extension: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    /// The episode's stream id.
    pub id: String,
    pub season: i32,
    pub episode: i32,
    pub title: String,
    pub image: Option<String>,
    pub container_extension: Option<String>,
}

/// Clean `server`: keep scheme, drop trailing slash; add `http://` when missing.
pub fn normalize_server(server: &str) -> String {
    let server = server.trim().trim_end_matches('/');
    if server.starts_with("http://") || server.starts_with("https://") {
        server.to_string()
    } else if server.is_empty() {
        String::new()
    } else {
        format!("http://{server}")
    }
}

/// Infers a portal from a playlist/portal URL such as
/// `http://host:8080/get.php?username=u&password=p&type=m3u_plus` or
/// `http://host:8080/player_api.php?username=u&password=p`.
pub fn infer_from_url(url: &str) -> Option<Portal> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let with_scheme = if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("http://{url}")
    };
    let parsed = url::Url::parse(&with_scheme).ok()?;
    let host = parsed.host_str()?.to_string();
    if host.is_empty() {
        return None;
    }
    let mut username = None;
    let mut password = None;
    for (key, value) in parsed.query_pairs() {
        match key.as_ref() {
            "username" => username = Some(value.into_owned()),
            "password" => password = Some(value.into_owned()),
            _ => {}
        }
    }
    let username = username.filter(|v| !v.trim().is_empty())?;
    let password = password.filter(|v| !v.is_empty())?;
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let server = format!("{}://{authority}", parsed.scheme());
    Some(Portal {
        id: String::new(),
        name: host,
        server,
        username,
        password,
    })
}

impl Portal {
    fn api_url(&self, params: &[(&str, &str)]) -> String {
        let mut url = format!(
            "{}/player_api.php?username={}&password={}",
            self.server.trim_end_matches('/'),
            encode(&self.username),
            encode(&self.password)
        );
        for (key, value) in params {
            if !value.is_empty() {
                url.push('&');
                url.push_str(key);
                url.push('=');
                url.push_str(&encode(value));
            }
        }
        url
    }

    pub fn stream_url(&self, section: Section, id: &str, extension: &str) -> String {
        let (kind, ext) = match section {
            Section::Live => ("live", "m3u8"),
            Section::Movies => ("movie", extension_or(extension)),
            Section::Series => ("series", extension_or(extension)),
        };
        format!(
            "{}/{}/{}/{}/{}.{}",
            self.server.trim_end_matches('/'),
            kind,
            encode(&self.username),
            encode(&self.password),
            id.trim(),
            ext
        )
    }
}

fn extension_or(extension: &str) -> &str {
    let ext = extension.trim().trim_start_matches('.');
    if ext.is_empty() { "mp4" } else { ext }
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortalAccount {
    pub active: Option<bool>,
    pub expires: Option<i64>,
    pub max_connections: Option<i64>,
}

/// `exp_date` unix seconds as `YYYY-MM-DD` (UTC), for the portal header.
pub fn format_unix_date(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn parse_json(body: &str) -> Option<serde_json::Value> {
    serde_json::from_str(body.trim().trim_start_matches('\u{feff}')).ok()
}

fn text_field(value: &serde_json::Value, key: &str) -> Option<String> {
    match value.get(key) {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

pub fn parse_account(body: &str) -> Option<PortalAccount> {
    let json = parse_json(body)?;
    let info = json.get("user_info")?;
    let status = text_field(info, "status");
    let active = status.map(|s| s.eq_ignore_ascii_case("active"));
    let expires = text_field(info, "exp_date").and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0);
    let max_connections = text_field(info, "max_connections").and_then(|v| v.parse::<i64>().ok());
    Some(PortalAccount {
        active,
        expires,
        max_connections,
    })
}

pub fn parse_categories(body: &str) -> Vec<Category> {
    let Some(serde_json::Value::Array(rows)) = parse_json(body) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let id = text_field(row, "category_id")?;
            let name = text_field(row, "category_name").unwrap_or_else(|| format!("Category {id}"));
            Some(Category { id, name })
        })
        .collect()
}

pub fn parse_items(body: &str, section: Section) -> Vec<VodItem> {
    let Some(serde_json::Value::Array(rows)) = parse_json(body) else {
        return Vec::new();
    };
    let (id_key, image_key, ext_key) = match section {
        Section::Live => ("stream_id", "stream_icon", ""),
        Section::Movies => ("stream_id", "stream_icon", "container_extension"),
        Section::Series => ("series_id", "cover", ""),
    };
    rows.iter()
        .filter_map(|row| {
            let id = text_field(row, id_key)?;
            let name = text_field(row, "name").filter(|n| !n.trim().is_empty())?;
            let category_id = text_field(row, "category_id").unwrap_or_default();
            let container_extension = if ext_key.is_empty() {
                None
            } else {
                text_field(row, ext_key)
            };
            Some(VodItem {
                id,
                name,
                image: text_field(row, image_key).filter(|url| url.starts_with("http")),
                category_id,
                section: section.as_str().to_string(),
                container_extension,
            })
        })
        .collect()
}

/// Episodes of a series from `get_series_info` (`episodes` is an object keyed by season number).
pub fn parse_episodes(body: &str) -> Vec<Episode> {
    let Some(json) = parse_json(body) else {
        return Vec::new();
    };
    let Some(episodes) = json.get("episodes").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut out: Vec<Episode> = Vec::new();
    for (season_key, rows) in episodes {
        let Some(rows) = rows.as_array() else { continue };
        for row in rows {
            let Some(id) = text_field(row, "id") else { continue };
            let season = text_field(row, "season")
                .and_then(|v| v.parse::<i32>().ok())
                .or_else(|| season_key.parse::<i32>().ok())
                .unwrap_or(0);
            let episode = text_field(row, "episode_num")
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(0);
            let title = text_field(row, "title")
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| format!("Episode {episode}"));
            let image = row
                .get("info")
                .and_then(|info| text_field(info, "movie_image"))
                .filter(|url| url.starts_with("http"));
            out.push(Episode {
                id,
                season,
                episode,
                title,
                image,
                container_extension: text_field(row, "container_extension"),
            });
        }
    }
    out.sort_by_key(|ep| (ep.season, ep.episode));
    out
}

/// Best matching catalog items for the searched work, best score first. Score 4 = exact tokens,
/// 3 = joined/transliterated, 2 = consonant skeleton (see `CatalogMatcher`).
pub fn search_vod(items: &[VodItem], aliases: &[String], year: Option<i32>) -> Vec<(u8, usize)> {
    let matcher = CatalogMatcher::new(aliases, year);
    let mut hits: Vec<(u8, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| matcher.score(&item.name).map(|score| (score, index)))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits
}

async fn get_text(http: &HttpClient, url: &str) -> Result<String, String> {
    match tokio::time::timeout(
        REQUEST_TIMEOUT,
        http.get_text_limited(url, &[], false, XTREAM_TEXT_LIMIT),
    )
    .await
    {
        Ok(Ok(body)) => Ok(body),
        Ok(Err(nuvio_net::NetError::Status { status, .. })) => Err(format!("Portal answered HTTP {status}.")),
        Ok(Err(nuvio_net::NetError::TooLarge(_))) => {
            Err("The portal's catalog is too large to load.".into())
        }
        Ok(Err(_)) => Err("Could not reach the portal.".into()),
        Err(_) => Err("The portal took too long to answer.".into()),
    }
}

pub async fn fetch_account(http: &HttpClient, portal: &Portal) -> Result<PortalAccount, String> {
    let body = get_text(http, &portal.api_url(&[])).await?;
    parse_account(&body).ok_or_else(|| "The portal did not answer as an Xtream server.".into())
}

pub async fn fetch_categories(http: &HttpClient, portal: &Portal, section: Section) -> Result<Vec<Category>, String> {
    let action = match section {
        Section::Live => "get_live_categories",
        Section::Movies => "get_vod_categories",
        Section::Series => "get_series_categories",
    };
    let body = get_text(http, &portal.api_url(&[("action", action)])).await?;
    Ok(parse_categories(&body))
}

pub async fn fetch_items(
    http: &HttpClient,
    portal: &Portal,
    section: Section,
    category_id: Option<&str>,
) -> Result<Vec<VodItem>, String> {
    let action = match section {
        Section::Live => "get_live_streams",
        Section::Movies => "get_vod_streams",
        Section::Series => "get_series",
    };
    let body = get_text(
        http,
        &portal.api_url(&[("action", action), ("category_id", category_id.unwrap_or(""))]),
    )
    .await?;
    Ok(parse_items(&body, section))
}

pub async fn fetch_episodes(http: &HttpClient, portal: &Portal, series_id: &str) -> Result<Vec<Episode>, String> {
    let body = get_text(
        http,
        &portal.api_url(&[("action", "get_series_info"), ("series_id", series_id)]),
    )
    .await?;
    Ok(parse_episodes(&body))
}

/// One programme from Xtream's `get_short_epg` listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortEpgProgram {
    pub title: String,
    pub description: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
}

fn base64_bytes(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Vec::new(),
        };
        buf = (buf << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    out
}

fn decode_epg_text(value: Option<&serde_json::Value>) -> String {
    let Some(text) = value.and_then(|v| v.as_str()) else {
        return String::new();
    };
    if text.is_empty() {
        return String::new();
    }
    let bytes = base64_bytes(text);
    let decoded = String::from_utf8_lossy(&bytes).trim().to_string();
    if decoded.is_empty() {
        text.trim().to_string()
    } else {
        decoded
    }
}

fn epg_time(value: Option<&serde_json::Value>) -> Option<i64> {
    let value = value?;
    match value {
        serde_json::Value::Number(number) => {
            let seconds = number.as_i64()?;
            (seconds > 1_000_000_000).then_some(seconds * 1000)
        }
        serde_json::Value::String(text) => {
            let text = text.trim();
            if let Ok(seconds) = text.parse::<i64>() {
                return (seconds > 1_000_000_000).then_some(seconds * 1000);
            }
            let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 14 {
                return crate::xmltv::parse_time(&digits[..14]);
            }
            None
        }
        _ => None,
    }
}

/// Parses Xtream's `get_short_epg` answer. Titles and descriptions are base64 in the API.
pub fn parse_short_epg(body: &str) -> Vec<ShortEpgProgram> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(list) = root.get("epg_listings").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in list {
        let Some(start_ms) = epg_time(item.get("start_timestamp")).or_else(|| epg_time(item.get("start"))) else {
            continue;
        };
        let Some(end_ms) = epg_time(item.get("stop_timestamp")).or_else(|| epg_time(item.get("end"))) else {
            continue;
        };
        if end_ms <= start_ms {
            continue;
        }
        let title = decode_epg_text(item.get("title"));
        if title.is_empty() {
            continue;
        }
        let description = decode_epg_text(item.get("description"));
        out.push(ShortEpgProgram {
            title,
            description: (!description.is_empty()).then_some(description),
            start_ms,
            end_ms,
        });
    }
    out.sort_by_key(|program| program.start_ms);
    out
}

/// Fetches the next `limit` programmes of one live stream via `get_short_epg`.
pub async fn fetch_short_epg(
    http: &HttpClient,
    portal: &Portal,
    stream_id: &str,
    limit: u32,
) -> Result<Vec<ShortEpgProgram>, String> {
    if stream_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    let body = get_text(
        http,
        &portal.api_url(&[
            ("action", "get_short_epg"),
            ("stream_id", stream_id),
            ("limit", &limit.to_string()),
        ]),
    )
    .await?;
    Ok(parse_short_epg(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_urls_and_inference() {
        let portal = infer_from_url("http://example.tv:8080/get.php?username=u&password=p&type=m3u_plus").unwrap();
        assert_eq!(portal.server, "http://example.tv:8080");
        assert_eq!(portal.username, "u");
        assert_eq!(portal.password, "p");
        assert_eq!(
            portal.stream_url(Section::Live, "123", ""),
            "http://example.tv:8080/live/u/p/123.m3u8"
        );
        assert_eq!(
            portal.stream_url(Section::Movies, "9", "mkv"),
            "http://example.tv:8080/movie/u/p/9.mkv"
        );
        assert!(infer_from_url("http://example.tv/get.php?username=u").is_none());
        assert_eq!(normalize_server("host:8080/"), "http://host:8080");
        let api = portal.api_url(&[("action", "get_live_categories")]);
        assert_eq!(
            api,
            "http://example.tv:8080/player_api.php?username=u&password=p&action=get_live_categories"
        );
    }

    #[test]
    fn account_categories_and_items_are_parsed() {
        let account = parse_account(
            r#"{"user_info":{"status":"Active","exp_date":"1893456000","max_connections":"2"}}"#,
        )
        .unwrap();
        assert_eq!(account.active, Some(true));
        assert_eq!(account.expires, Some(1_893_456_000));
        assert_eq!(format_unix_date(1_893_456_000), "2030-01-01");
        assert_eq!(account.max_connections, Some(2));
        assert!(parse_account("<html>").is_none());

        let categories = parse_categories(
            r#"[{"category_id":"1","category_name":"News"},{"category_id":"2","category_name":"Sport"}]"#,
        );
        assert_eq!(categories.len(), 2);
        assert_eq!(categories[0].name, "News");

        let live = parse_items(
            r#"[{"stream_id":12,"name":"Channel One","stream_icon":"http://img/1.png","category_id":"1"}]"#,
            Section::Live,
        );
        assert_eq!(live[0].id, "12");
        assert_eq!(live[0].section, "live");
        assert_eq!(live[0].image.as_deref(), Some("http://img/1.png"));

        let movies = parse_items(
            r#"[{"stream_id":9,"name":"Film","stream_icon":"https://i/9.jpg","category_id":"3","container_extension":"mkv"}]"#,
            Section::Movies,
        );
        assert_eq!(movies[0].container_extension.as_deref(), Some("mkv"));
        let series = parse_items(
            r#"[{"series_id":7,"name":"Show","cover":"https://i/7.jpg","category_id":"5"}]"#,
            Section::Series,
        );
        assert_eq!(series[0].id, "7");
        assert_eq!(series[0].section, "series");
    }

    #[test]
    fn episodes_and_vod_search_work() {
        let episodes = parse_episodes(
            r#"{"episodes":{"1":[
                {"id":"101","episode_num":2,"season":1,"title":"Two","container_extension":"mkv","info":{"movie_image":"https://i/2.jpg"}},
                {"id":"100","episode_num":1,"season":1,"title":"One","container_extension":"mp4"}
            ],"2":[{"id":"200","episode_num":1,"season":2}]}}"#,
        );
        assert_eq!(episodes.len(), 3);
        assert_eq!((episodes[0].season, episodes[0].episode), (1, 1));
        assert_eq!(episodes[0].id, "100");
        assert_eq!(episodes[1].title, "Two");
        assert_eq!(episodes[1].image.as_deref(), Some("https://i/2.jpg"));
        assert_eq!((episodes[2].season, episodes[2].episode), (2, 1));

        let items = vec![
            VodItem {
                id: "1".into(),
                name: "AR| الفيل الأزرق 2 مدبلج".into(),
                image: None,
                category_id: "3".into(),
                section: "movies".into(),
                container_extension: Some("mkv".into()),
            },
            VodItem {
                id: "2".into(),
                name: "Frozen".into(),
                image: None,
                category_id: "3".into(),
                section: "movies".into(),
                container_extension: None,
            },
        ];
        let aliases = nuvio_core::title_names::variants("الفيل الأزرق 2");
        let hits = search_vod(&items, &aliases, Some(2019));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, 0);
        assert!(search_vod(&items, &["Frozen".to_string()], None).iter().any(|(_, i)| *i == 1));
        assert!(search_vod(&items, &["Tangled".to_string()], None).is_empty());
    }
}

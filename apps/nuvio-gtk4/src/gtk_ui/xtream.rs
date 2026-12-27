//! Xtream Codes portal support for Live TV (live, movies and series), like VyseTV's portal browser.
//!
//! The portal credentials live in the app data directory (`gtk-portals`); requests go through the
//! existing addon HTTP client. Portals are read-only for the UI once added.

use nuvio_app::services::livetv::Channel;
use nuvio_app::services::m3u;
use nuvio_app::services::title_names;
use nuvio_app::AppCore;
use nuvio_core::client::AddonClient;
use nuvio_core::stream::{StreamBehaviorHints, StreamItem, StreamProxyHeaders};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize)]
pub struct Portal {
    pub name: String,
    pub server: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Live,
    Movies,
    Series,
}

#[derive(Clone)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Clone)]
pub struct VodItem {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    pub category_id: String,
    /// Direct stream URL for a movie; empty for a series (its episodes are fetched on open).
    pub url: String,
    pub series_id: Option<String>,
}

#[derive(Clone)]
pub struct Episode {
    pub id: String,
    pub title: String,
    pub season: i64,
    pub episode: i64,
    pub url: String,
}

/// Drops entries that cannot be real Xtream portals: older builds inferred a portal from every
/// HLS URL shaped `/live/<user>/<pass>.m3u8` (the built-in fallback channels included), which
/// left bogus entries that searched movie/series catalogs nobody configured.
fn plausible_portal(portal: &Portal) -> bool {
    let server = portal.server.trim();
    (server.starts_with("http://") || server.starts_with("https://"))
        && !portal.username.trim().is_empty()
        && !portal.password.trim().is_empty()
        && !portal
            .password
            .trim()
            .eq_ignore_ascii_case("playlist.m3u8")
}

pub fn load_portals(core: &AppCore) -> Vec<Portal> {
    let portals: Vec<Portal> = core
        .app_store
        .read("gtk-portals")
        .ok()
        .flatten()
        .unwrap_or_default();
    portals.into_iter().filter(plausible_portal).collect()
}

pub fn save_portals(core: &AppCore, portals: &[Portal]) {
    let valid: Vec<Portal> = portals
        .iter()
        .filter(|portal| plausible_portal(portal))
        .cloned()
        .collect();
    let _ = core.app_store.write("gtk-portals", &valid);
}

/// M3U links/files the user added in Live TV (`gtk-m3u-playlists`: name, URL or local path).
/// Free IPTV is usually one of these links, so the IPTV source searches them for VOD too.
pub fn load_m3u_playlists(core: &AppCore) -> Vec<(String, String)> {
    core.app_store
        .read::<Vec<(String, String)>>("gtk-m3u-playlists")
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, source)| !source.trim().is_empty())
        .map(|(name, source)| (name, source.trim().to_string()))
        .collect()
}

/// Derives the portal from an Xtream stream URL (`/live/user/pass/id`, `/movie/...` or
/// `/series/...`), so an imported M3U unlocks the portal's movie and series libraries too.
/// The stream id segment is required: a plain HLS URL like `/live/channel/playlist.m3u8`
/// has no id and must never be mistaken for a portal.
pub fn infer_from_url(url: &str) -> Option<Portal> {
    let (scheme, rest) = url.split_once("://")?;
    let mut parts = rest.split('/');
    let host = parts.next()?;
    let kind = parts.next()?;
    if !matches!(kind, "live" | "movie" | "series") {
        return None;
    }
    let username = parts.next()?.to_string();
    let password = parts.next()?.to_string();
    let stream_id = parts.next()?.trim();
    if username.is_empty()
        || password.is_empty()
        || stream_id.is_empty()
        || stream_id.eq_ignore_ascii_case("playlist.m3u8")
    {
        return None;
    }
    let portal = Portal {
        name: host.to_string(),
        server: format!("{scheme}://{host}"),
        username,
        password,
    };
    plausible_portal(&portal).then_some(portal)
}

fn server(portal: &Portal) -> String {
    portal.server.trim().trim_end_matches('/').to_string()
}

fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn api_root(portal: &Portal) -> String {
    format!(
        "{}/player_api.php?username={}&password={}",
        server(portal),
        enc(&portal.username),
        enc(&portal.password)
    )
}

fn api(portal: &Portal, action: &str) -> String {
    format!("{}&action={}", api_root(portal), action)
}

/// Subscription expiry from the portal's login response, as `07 Feb 2027`.
pub async fn fetch_expiry(client: &AddonClient, portal: &Portal) -> Option<String> {
    let raw = client.get_text(&api_root(portal), true).await.ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let stamp = text(value.get("user_info")?, "exp_date").parse::<i64>().ok()?;
    (stamp > 0).then(|| format_day(stamp))
}

fn format_day(timestamp: i64) -> String {
    // Howard Hinnant's civil_from_days, in UTC; the portal only sends a unix timestamp.
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{day:02} {} {year}", MONTHS[(month - 1) as usize])
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn categories(value: &Value) -> Vec<Category> {
    value
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let id = text(row, "category_id");
                    let name = text(row, "category_name");
                    (!id.is_empty() && !name.is_empty()).then_some(Category { id, name })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Checks the login and returns the live categories and channels of one portal.
pub async fn fetch_live(
    client: &AddonClient,
    portal: &Portal,
) -> Result<(Vec<Category>, Vec<Channel>), String> {
    let raw = client
        .get_text(&api(portal, "get_live_categories"), true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let cats = categories(&value);
    let names: std::collections::HashMap<String, String> = cats
        .iter()
        .map(|cat| (cat.id.clone(), cat.name.clone()))
        .collect();
    let raw = client
        .get_text(&api(portal, "get_live_streams"), true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let mut channels = Vec::new();
    for row in value.as_array().map(Vec::as_slice).unwrap_or_default() {
        let id = text(row, "stream_id");
        let name = text(row, "name");
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let category_id = text(row, "category_id");
        let genre = names.get(&category_id).cloned().unwrap_or_default();
        let icon = text(row, "stream_icon");
        let url = format!(
            "{}/live/{}/{}/{}.m3u8",
            server(portal),
            enc(&portal.username),
            enc(&portal.password),
            enc(&id)
        );
        channels.push(Channel {
            key: format!("xtream:{}:{}:{}", portal.server, portal.username, id),
            meta_id: url.clone(),
            content_type: "tv".into(),
            name,
            logo: (!icon.is_empty()).then_some(icon),
            genres: if genre.is_empty() { Vec::new() } else { vec![genre] },
            addon_name: portal.name.clone(),
            url: Some(url),
        });
    }
    Ok((cats, channels))
}

pub async fn fetch_categories(
    client: &AddonClient,
    portal: &Portal,
    section: Section,
) -> Result<Vec<Category>, String> {
    let action = match section {
        Section::Live => "get_live_categories",
        Section::Movies => "get_vod_categories",
        Section::Series => "get_series_categories",
    };
    let raw = client
        .get_text(&api(portal, action), true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    Ok(categories(&value))
}

/// Movies or series of one category.
pub async fn fetch_items(
    client: &AddonClient,
    portal: &Portal,
    section: Section,
    category_id: &str,
) -> Result<Vec<VodItem>, String> {
    let action = match section {
        Section::Movies => "get_vod_streams",
        Section::Series => "get_series",
        Section::Live => return Ok(Vec::new()),
    };
    let mut url = format!(
        "{}&category_id={}",
        api(portal, action),
        enc(category_id)
    );
    if category_id.is_empty() {
        url = api(portal, action);
    }
    let raw = client
        .get_text(&url, true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let mut items = Vec::new();
    for row in value.as_array().map(Vec::as_slice).unwrap_or_default() {
        let (id, name, image) = match section {
            Section::Movies => (
                text(row, "stream_id"),
                text(row, "name"),
                text(row, "stream_icon"),
            ),
            _ => (
                text(row, "series_id"),
                text(row, "name"),
                text(row, "cover"),
            ),
        };
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let (url, series_id) = match section {
            Section::Movies => {
                let ext = {
                    let raw = text(row, "container_extension");
                    if raw.is_empty() { "mp4".to_string() } else { raw }
                };
                (
                    format!(
                        "{}/movie/{}/{}/{}.{}",
                        server(portal),
                        enc(&portal.username),
                        enc(&portal.password),
                        enc(&id),
                        ext
                    ),
                    None,
                )
            }
            _ => (String::new(), Some(id.clone())),
        };
        items.push(VodItem {
            id,
            name,
            image: (!image.is_empty()).then_some(image),
            category_id: text(row, "category_id"),
            url,
            series_id,
        });
    }
    Ok(items)
}

/// Episodes of a series (`get_series_info`), flattened and sorted by season/episode.
pub async fn fetch_episodes(
    client: &AddonClient,
    portal: &Portal,
    series_id: &str,
) -> Result<Vec<Episode>, String> {
    let url = format!(
        "{}&series_id={}",
        api(portal, "get_series_info"),
        enc(series_id)
    );
    let raw = client
        .get_text(&url, true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    let mut seen_per_season: HashMap<i64, i64> = HashMap::new();
    if let Some(seasons) = value.get("episodes").and_then(Value::as_object) {
        for rows in seasons.values() {
            for row in rows.as_array().map(Vec::as_slice).unwrap_or_default() {
                let id = text(row, "id");
                if id.is_empty() {
                    continue;
                }
                let ext = {
                    let raw = text(row, "container_extension");
                    if raw.is_empty() { "mp4".to_string() } else { raw }
                };
                let raw_title = text(row, "title");
                // Many portals omit `season`/`episode` and put `S01E02` only in the title.
                let timing = title_names::parse_release_timing(&raw_title);
                let row_season = text(row, "season").parse::<i64>().ok();
                let row_episode = text(row, "episode").parse::<i64>().ok();
                let season = row_season
                    .filter(|value| *value > 0)
                    .or(timing.season)
                    .or(row_season)
                    .unwrap_or(0);
                let mut episode = row_episode
                    .filter(|value| *value > 0)
                    .or(timing.episode)
                    .unwrap_or(0);
                if episode <= 0 {
                    // Last resort for portals with neither the field nor `SxxEyy`: number the
                    // rows in their listed order within each season.
                    let next = seen_per_season.entry(season).or_insert(0);
                    *next += 1;
                    episode = *next;
                } else {
                    let last = seen_per_season.entry(season).or_insert(0);
                    *last = (*last).max(episode);
                }
                let title = if raw_title.is_empty() {
                    crate::gtk_ui::i18n::t_fmt("الحلقة {}", &[format!("{}", id)])
                } else {
                    raw_title
                };
                out.push(Episode {
                    id: id.clone(),
                    title,
                    season,
                    episode,
                    url: format!(
                        "{}/series/{}/{}/{}.{}",
                        server(portal),
                        enc(&portal.username),
                        enc(&portal.password),
                        enc(&id),
                        ext
                    ),
                });
            }
        }
    }
    out.sort_by_key(|episode| (episode.season, episode.episode));
    Ok(out)
}

// ---------------------------------------------------------------- VOD as a Sources provider

/// Group name shown in the Sources window (like `Usenet` / `Easynews`).
pub const VOD_ADDON_NAME: &str = "IPTV";
pub const VOD_ADDON_ID: &str = "builtin:iptv";

/// These portals can list 150k+ movies; keep the parsed catalogs for a while so switching
/// between titles does not re-download tens of megabytes every time.
const CATALOG_TTL: Duration = Duration::from_secs(30 * 60);

#[derive(Clone)]
struct CatalogEntry {
    id: String,
    name: String,
    /// Direct movie URL; empty for a series (its episodes are fetched on demand).
    url: String,
}

#[derive(Clone)]
struct CachedCatalog {
    fetched: Instant,
    entries: Vec<CatalogEntry>,
}

type CatalogCache = Mutex<HashMap<String, CachedCatalog>>;

fn catalog_cache() -> &'static CatalogCache {
    static CACHE: OnceLock<CatalogCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn catalog_key(portal: &Portal, section: Section) -> String {
    let kind = match section {
        Section::Live => "live",
        Section::Movies => "movies",
        Section::Series => "series",
    };
    format!(
        "{kind}|{}|{}|{}|{}",
        server(portal),
        portal.username,
        portal.password,
        portal.name
    )
}

async fn fetch_catalog(
    client: &AddonClient,
    portal: &Portal,
    section: Section,
) -> Result<Vec<CatalogEntry>, String> {
    let action = match section {
        Section::Movies => "get_vod_streams",
        Section::Series => "get_series",
        Section::Live => return Ok(Vec::new()),
    };
    let raw = client
        .get_text(&api(portal, action), true)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let mut entries = Vec::new();
    for row in value.as_array().map(Vec::as_slice).unwrap_or_default() {
        let name = text(row, "name");
        if name.trim().is_empty() {
            continue;
        }
        match section {
            Section::Movies => {
                let id = text(row, "stream_id");
                if id.is_empty() {
                    continue;
                }
                let ext = {
                    let raw = text(row, "container_extension");
                    if raw.is_empty() {
                        "mp4".to_string()
                    } else {
                        raw
                    }
                };
                let url = format!(
                    "{}/movie/{}/{}/{}.{}",
                    server(portal),
                    enc(&portal.username),
                    enc(&portal.password),
                    enc(&id),
                    ext
                );
                entries.push(CatalogEntry { id, name, url });
            }
            Section::Series => {
                let id = text(row, "series_id");
                if id.is_empty() {
                    continue;
                }
                entries.push(CatalogEntry {
                    id,
                    name,
                    url: String::new(),
                });
            }
            Section::Live => {}
        }
    }
    Ok(entries)
}

async fn cached_catalog(
    client: &AddonClient,
    portal: &Portal,
    section: Section,
) -> Result<Vec<CatalogEntry>, String> {
    let key = catalog_key(portal, section);
    if let Some(cached) = catalog_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        if cached.fetched.elapsed() < CATALOG_TTL {
            return Ok(cached.entries);
        }
    }
    let entries = fetch_catalog(client, portal, section).await?;
    if let Ok(mut cache) = catalog_cache().lock() {
        if cache.len() > 24 {
            cache.clear();
        }
        cache.insert(
            key,
            CachedCatalog {
                fetched: Instant::now(),
                entries: entries.clone(),
            },
        );
    }
    Ok(entries)
}

fn movie_stream(portal: &Portal, item: &CatalogEntry) -> Option<StreamItem> {
    let url = item.url.trim();
    if url.is_empty() {
        return None;
    }
    Some(StreamItem {
        name: Some(item.name.clone()),
        title: Some(item.name.clone()),
        description: Some(format!("{} · {}", VOD_ADDON_NAME, portal.name)),
        url: Some(url.to_string()),
        addon_name: VOD_ADDON_NAME.to_string(),
        addon_id: VOD_ADDON_ID.to_string(),
        stream_type: Some("iptv".to_string()),
        behavior_hints: StreamBehaviorHints::default(),
        ..Default::default()
    })
}

fn episode_stream(portal: &Portal, series: &CatalogEntry, episode: &Episode) -> Option<StreamItem> {
    let url = episode.url.trim();
    if url.is_empty() {
        return None;
    }
    let episode_title = episode.title.trim();
    let display = if episode_title.is_empty() {
        format!(
            "{} S{:02}E{:02}",
            series.name, episode.season, episode.episode
        )
    } else {
        format!(
            "{} S{:02}E{:02} — {}",
            series.name, episode.season, episode.episode, episode_title
        )
    };
    Some(StreamItem {
        name: Some(display.clone()),
        title: Some(display),
        description: Some(format!("{} · {}", VOD_ADDON_NAME, portal.name)),
        url: Some(url.to_string()),
        addon_name: VOD_ADDON_NAME.to_string(),
        addon_id: VOD_ADDON_ID.to_string(),
        stream_type: Some("iptv".to_string()),
        season: Some(episode.season),
        episode: Some(episode.episode),
        ..Default::default()
    })
}

async fn search_movies_in_portal(
    client: &AddonClient,
    portal: &Portal,
    matcher: &title_names::CatalogMatcher,
) -> Result<Vec<StreamItem>, String> {
    let items = cached_catalog(client, portal, Section::Movies).await?;
    let mut hits: Vec<(u8, CatalogEntry)> = items
        .into_iter()
        .filter_map(|item| matcher.score(&item.name).map(|score| (score, item)))
        .collect();
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    // Keep the closest spelling(s): a different sequel or an unrelated title that merely starts
    // the same way must not bury the actual match.
    let best = hits.iter().map(|(score, _)| *score).max().unwrap_or(0);
    hits.retain(|(score, _)| *score == best);
    hits.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, item) in hits {
        if !seen.insert(item.id.clone()) {
            continue;
        }
        if let Some(stream) = movie_stream(portal, &item) {
            out.push(stream);
            if out.len() >= 100 {
                break;
            }
        }
    }
    Ok(out)
}

async fn search_series_in_portal(
    client: &AddonClient,
    portal: &Portal,
    matcher: &title_names::CatalogMatcher,
    season: Option<i32>,
    episode: Option<i32>,
) -> Result<Vec<StreamItem>, String> {
    let items = cached_catalog(client, portal, Section::Series).await?;
    let mut hits: Vec<(u8, CatalogEntry)> = items
        .into_iter()
        .filter_map(|item| matcher.score(&item.name).map(|score| (score, item)))
        .collect();
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let best = hits.iter().map(|(score, _)| *score).max().unwrap_or(0);
    hits.retain(|(score, _)| *score == best);
    hits.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    let mut seen_series = HashSet::new();
    let matched: Vec<CatalogEntry> = hits
        .into_iter()
        .filter_map(|(_, item)| seen_series.insert(item.id.clone()).then_some(item))
        .take(8)
        .collect();
    let results = futures_util::future::join_all(matched.into_iter().map(|series| {
        let client = client.clone();
        let portal = portal.clone();
        async move {
            let episodes = fetch_episodes(&client, &portal, &series.id).await;
            (series, episodes)
        }
    }))
    .await;
    let mut seen_episodes = HashSet::new();
    let mut out = Vec::new();
    for (series, episodes) in results {
        let Ok(episodes) = episodes else { continue };
        for ep in episodes {
            if let Some(wanted) = season {
                if ep.season != i64::from(wanted) {
                    continue;
                }
            }
            if let Some(wanted) = episode {
                if ep.episode != i64::from(wanted) {
                    continue;
                }
            }
            if !seen_episodes.insert(ep.url.clone()) {
                continue;
            }
            if let Some(stream) = episode_stream(portal, &series, &ep) {
                out.push(stream);
                if out.len() >= 200 {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- M3U playlists as VOD

#[derive(Clone)]
struct M3uEntry {
    name: String,
    logo: Option<String>,
    url: String,
    headers: Vec<(String, String)>,
}

#[derive(Clone)]
struct CachedM3u {
    fetched: Instant,
    entries: Arc<Vec<M3uEntry>>,
}

type M3uCache = Mutex<HashMap<String, CachedM3u>>;

fn m3u_cache() -> &'static M3uCache {
    static CACHE: OnceLock<M3uCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Manual sources refresh: drop cached VOD catalogs/playlists so the next search fetches them
/// again (the original's `forceRefresh` on media-server sources).
pub fn invalidate_vod_cache() {
    if let Ok(mut cache) = catalog_cache().lock() {
        cache.clear();
    }
    if let Ok(mut cache) = m3u_cache().lock() {
        cache.clear();
    }
}

async fn fetch_m3u_text(client: &AddonClient, source: &str) -> Result<String, String> {
    let source = source.trim();
    if source.starts_with("http://") || source.starts_with("https://") {
        client
            .get_text(source, false)
            .await
            .map(|text| text.to_string())
            .map_err(|error| error.to_string())
    } else {
        let path = source.strip_prefix("file://").unwrap_or(source);
        std::fs::read_to_string(path).map_err(|error| error.to_string())
    }
}

/// Live channels share no direct movie/series link: skip HLS and `/live/` rows so channel
/// names (news/sports feeds) never appear as movie hits.
fn m3u_is_live_entry(entry: &m3u::Entry) -> bool {
    let lower = entry.url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return true;
    }
    let path = lower.split(['?', '#']).next().unwrap_or("");
    path.contains("/live/") || path.ends_with(".m3u8")
}

async fn cached_m3u_entries(
    client: &AddonClient,
    source: &str,
) -> Result<Arc<Vec<M3uEntry>>, String> {
    if let Some(cached) = m3u_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(source).cloned())
    {
        if cached.fetched.elapsed() < CATALOG_TTL {
            return Ok(cached.entries);
        }
    }
    let text = fetch_m3u_text(client, source).await?;
    let entries = Arc::new(
        m3u::parse_with_limit(&text, 100_000)
            .into_iter()
            .filter(|entry| !m3u_is_live_entry(entry))
            .map(|entry| M3uEntry {
                name: entry.name,
                logo: entry.logo,
                url: entry.url,
                headers: entry.headers,
            })
            .collect::<Vec<_>>(),
    );
    if let Ok(mut cache) = m3u_cache().lock() {
        if cache.len() > 24 {
            cache.clear();
        }
        cache.insert(
            source.to_string(),
            CachedM3u {
                fetched: Instant::now(),
                entries: entries.clone(),
            },
        );
    }
    Ok(entries)
}

fn m3u_stream(
    playlist: &str,
    entry: &M3uEntry,
    timing: title_names::ReleaseTiming,
) -> Option<StreamItem> {
    let url = entry.url.trim();
    if url.is_empty() {
        return None;
    }
    let mut behavior_hints = StreamBehaviorHints::default();
    if !entry.headers.is_empty() {
        let request: BTreeMap<String, String> = entry.headers.iter().cloned().collect();
        behavior_hints.not_web_ready = true;
        behavior_hints.proxy_headers = Some(StreamProxyHeaders {
            request: Some(request),
            response: None,
        });
    }
    Some(StreamItem {
        name: Some(entry.name.clone()),
        title: Some(entry.name.clone()),
        description: Some(format!("{} · {}", VOD_ADDON_NAME, playlist)),
        url: Some(url.to_string()),
        addon_name: VOD_ADDON_NAME.to_string(),
        addon_id: VOD_ADDON_ID.to_string(),
        addon_logo: entry.logo.clone(),
        stream_type: Some("iptv".to_string()),
        season: timing.season,
        episode: timing.episode,
        behavior_hints,
        ..Default::default()
    })
}

fn m3u_movie_hits(
    entries: &[M3uEntry],
    playlist: &str,
    matcher: &title_names::CatalogMatcher,
) -> Vec<StreamItem> {
    let mut hits: Vec<(u8, &M3uEntry)> = entries
        .iter()
        .filter_map(|entry| matcher.score(&entry.name).map(|score| (score, entry)))
        .collect();
    if hits.is_empty() {
        return Vec::new();
    }
    let best = hits.iter().map(|(score, _)| *score).max().unwrap_or(0);
    hits.retain(|(score, _)| *score == best);
    hits.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, entry) in hits {
        if !seen.insert(entry.url.clone()) {
            continue;
        }
        if let Some(stream) = m3u_stream(playlist, entry, title_names::ReleaseTiming::default()) {
            out.push(stream);
            if out.len() >= 100 {
                break;
            }
        }
    }
    out
}

fn m3u_series_hits(
    entries: &[M3uEntry],
    playlist: &str,
    matcher: &title_names::CatalogMatcher,
    season: Option<i32>,
    episode: Option<i32>,
) -> Vec<StreamItem> {
    let mut hits: Vec<(u8, title_names::ReleaseTiming, &M3uEntry)> = Vec::new();
    for entry in entries {
        let timing = title_names::parse_release_timing(&entry.name);
        if !title_names::timing_matches(
            &timing,
            season.map(i64::from),
            episode.map(i64::from),
            None,
        ) {
            continue;
        }
        let base = title_names::strip_release_timing(&entry.name);
        let candidate = if base.is_empty() {
            entry.name.as_str()
        } else {
            base.as_str()
        };
        if let Some(score) = matcher.score(candidate) {
            hits.push((score, timing, entry));
        }
    }
    if hits.is_empty() {
        return Vec::new();
    }
    let best = hits.iter().map(|(score, _, _)| *score).max().unwrap_or(0);
    hits.retain(|(score, _, _)| *score == best);
    hits.sort_by(|a, b| {
        (a.1.season, a.1.episode, a.2.name.to_lowercase()).cmp(&(
            b.1.season,
            b.1.episode,
            b.2.name.to_lowercase(),
        ))
    });
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, timing, entry) in hits {
        if !seen.insert(entry.url.clone()) {
            continue;
        }
        if let Some(stream) = m3u_stream(playlist, entry, timing) {
            out.push(stream);
            if out.len() >= 200 {
                break;
            }
        }
    }
    out
}

/// Searches every saved Xtream portal's catalog and every saved M3U playlist for one title and
/// returns the matching items as ordinary direct streams for the Sources window. `aliases`
/// carries every spelling of the work (localized, original, English/French translations, Franco)
/// so Arabic titles, dubbed copies and Latin catalog names all match.
pub async fn search_vod(
    client: &AddonClient,
    portals: &[Portal],
    m3u_playlists: &[(String, String)],
    content_type: &str,
    aliases: &[String],
    year: Option<i32>,
    season: Option<i32>,
    episode: Option<i32>,
) -> Result<Vec<StreamItem>, String> {
    if (portals.is_empty() && m3u_playlists.is_empty()) || aliases.is_empty() {
        return Ok(Vec::new());
    }
    let matcher = title_names::CatalogMatcher::new(aliases, year);
    let movies = content_type.eq_ignore_ascii_case("movie");
    let portal_futures = portals.iter().map(|portal| {
        let client = client.clone();
        let portal = portal.clone();
        let matcher = matcher.clone();
        async move {
            let result = if movies {
                search_movies_in_portal(&client, &portal, &matcher).await
            } else {
                search_series_in_portal(&client, &portal, &matcher, season, episode).await
            };
            (portal.name, result)
        }
    });
    let m3u_futures = m3u_playlists.iter().map(|(name, source)| {
        let client = client.clone();
        let name = name.clone();
        let source = source.clone();
        let matcher = matcher.clone();
        async move {
            let result = match cached_m3u_entries(&client, &source).await {
                Ok(entries) => {
                    if movies {
                        Ok(m3u_movie_hits(&entries, &name, &matcher))
                    } else {
                        Ok(m3u_series_hits(&entries, &name, &matcher, season, episode))
                    }
                }
                Err(error) => Err(error),
            };
            (name, result)
        }
    });
    let (portal_results, m3u_results) = tokio::join!(
        futures_util::future::join_all(portal_futures),
        futures_util::future::join_all(m3u_futures),
    );
    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut errors = Vec::new();
    let mut succeeded = false;
    for (name, result) in portal_results.into_iter().chain(m3u_results.into_iter()) {
        match result {
            Ok(items) => {
                succeeded = true;
                for item in items {
                    if let Some(url) = item.url.as_deref() {
                        if !seen_urls.insert(url.to_string()) {
                            continue;
                        }
                    }
                    out.push(item);
                }
            }
            Err(error) => errors.push(format!("{name}: {error}")),
        }
    }
    if !succeeded && !errors.is_empty() {
        return Err(errors.join(" · "));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infer_from_url_requires_a_real_xtream_stream_url() {
        let portal = infer_from_url("http://portal.test:8080/live/user/pass/12345.ts")
            .expect("real Xtream live URL");
        assert_eq!(portal.server, "http://portal.test:8080");
        assert_eq!(portal.username, "user");
        assert_eq!(portal.password, "pass");

        assert!(infer_from_url("http://portal.test:8080/movie/user/pass/42.mp4").is_some());
        assert!(infer_from_url("http://portal.test:8080/series/user/pass/7.mkv").is_some());

        // Built-in fallback feeds and ordinary HLS URLs are not portals.
        assert!(infer_from_url("https://win.holol.com/live/quran/playlist.m3u8").is_none());
        assert!(
            infer_from_url("https://5c7b683162943.streamlock.net/live/ngrp:sportsone_all/playlist.m3u8")
                .is_none()
        );
        assert!(infer_from_url("https://cdn.test/live/channel/playlist.m3u8").is_none());
        assert!(infer_from_url("https://cdn.test/live/a/b/playlist.m3u8").is_none());
        assert!(infer_from_url("https://cdn.test/live/user/pass").is_none());
        assert!(infer_from_url("https://cdn.test/watch/user/pass/1").is_none());
    }

    #[test]
    fn m3u_search_matches_movies_and_requested_episode() {
        let entries = vec![
            M3uEntry {
                name: "فيلم الفيل الأزرق 2 مدبلج".into(),
                logo: None,
                url: "http://srv/movie/1.mp4".into(),
                headers: Vec::new(),
            },
            M3uEntry {
                name: "Show Name S01E02 1080p".into(),
                logo: None,
                url: "http://srv/series/2.mp4".into(),
                headers: vec![("User-Agent".into(), "VLC".into())],
            },
            M3uEntry {
                name: "Show Name S02E01 1080p".into(),
                logo: None,
                url: "http://srv/series/3.mp4".into(),
                headers: Vec::new(),
            },
        ];
        let movies = m3u_movie_hits(
            &entries,
            "Free TV",
            &title_names::CatalogMatcher::new(&["الفيل الأزرق 2".into()], Some(2024)),
        );
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].url.as_deref(), Some("http://srv/movie/1.mp4"));
        assert_eq!(movies[0].addon_name, VOD_ADDON_NAME);

        let episodes = m3u_series_hits(
            &entries,
            "Free TV",
            &title_names::CatalogMatcher::new(&["Show Name".into()], None),
            Some(1),
            Some(2),
        );
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].url.as_deref(), Some("http://srv/series/2.mp4"));
        assert_eq!((episodes[0].season, episodes[0].episode), (Some(1), Some(2)));
        assert_eq!(episodes[0].playback_request_headers().len(), 1);
    }

    #[test]
    fn plausible_portal_drops_legacy_playlist_entries() {
        let bogus = Portal {
            name: "win.holol.com".into(),
            server: "https://win.holol.com".into(),
            username: "quran".into(),
            password: "playlist.m3u8".into(),
        };
        assert!(!plausible_portal(&bogus));
        let real = Portal {
            name: "Portal".into(),
            server: "http://portal.test:8080".into(),
            username: "user".into(),
            password: "pass".into(),
        };
        assert!(plausible_portal(&real));
    }
}

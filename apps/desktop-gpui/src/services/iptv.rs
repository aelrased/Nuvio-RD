//! Live TV / IPTV services: saved playlists and portals, favorites, TV channels from the addons
//! and the local sources, and Xtream VOD as a built-in source of the Sources window.
use super::{Data, Result, err, people};
use nuvio_core::addons::ManagedAddon;
use nuvio_core::meta::MetaDetails;
use nuvio_core::streams::StreamItem;
use nuvio_core::title_names::CatalogMatcher;
use nuvio_iptv::channels::{self, Channel};
use nuvio_iptv::epg;
use nuvio_iptv::m3u::{self, Playlist};
use nuvio_iptv::xtream::{self, Category, Episode, Portal, Section, VodItem};
use nuvio_net::{HttpClient, NetConfig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use nuvio_iptv::matches::Match;
use nuvio_iptv::xmltv;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const XTREAM_ADDON_ID: &str = "builtin:xtream";
pub(crate) const XTREAM_ADDON_NAME: &str = "IPTV";
const VOD_TTL: Duration = Duration::from_secs(10 * 60);

fn portals_key(profile: i32) -> String {
    format!("iptv_portals.profile_{profile}")
}
fn playlists_key(profile: i32) -> String {
    format!("iptv_playlists.profile_{profile}")
}
fn favorites_key(profile: i32) -> String {
    format!("iptv_favorites_{profile}")
}

fn vod_cache() -> &'static Mutex<HashMap<String, (Instant, Vec<VodItem>)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Vec<VodItem>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The Refresh button drops what portals answered about their catalogs.
pub(crate) fn clear_xtream_cache() {
    vod_cache().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// One Xtream section saved on the device (`live`, `movies` or `series`).
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct CachedCatalog {
    #[serde(default)]
    pub synced_at: u64,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub items: Vec<VodItem>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

const CATALOG_SYNC_HOURS: u64 = 24;
const AUTO_SYNC_KEY: &str = "iptv_auto_sync";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct ParentalSettings {
    pub pin_set: bool,
    pub hide_channels: bool,
    pub hide_library: bool,
}

fn cached_section_path(profile: i32, portal_id: &str, section: Section) -> Option<PathBuf> {
    let cache = dirs::cache_dir()?;
    let safe: String = portal_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir = nuvio_core::paths::app_dir(&cache, nuvio_core::paths::HostOs::current())
        .join("iptv-catalog")
        .join(format!("profile-{profile}"));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{safe}-{}.json", section.as_str())))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ChannelSource {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

pub(crate) struct XtreamTarget {
    pub portals: Vec<Portal>,
    pub kind: String,
    pub aliases: Vec<String>,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
}

/// IPTV portals (Xtream `player_api.php`, M3U hosts and their stream servers) commonly sit
/// behind WAFs that reject non-browser requests (HTTP 403 / reset). Use one browser User-Agent
/// for HTTP fetching and for the player's stream requests.
pub(crate) const IPTV_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

impl Data {
    pub fn iptv_http(&self) -> Result<HttpClient> {
        HttpClient::new(NetConfig {
            // Large Xtream catalogs (`get_series` / `get_vod_streams` can be ~50 MB) need more
            // than the default 25 seconds.
            timeout: Duration::from_secs(120),
            user_agent: IPTV_USER_AGENT.into(),
            ..Default::default()
        })
        .map_err(err)
    }

    pub fn iptv_portals(&self) -> Vec<Portal> {
        self.db
            .get_setting(&portals_key(self.profile))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<Portal>>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_iptv_portals(&self, portals: &[Portal]) -> Result<()> {
        if !self.db.provider_credentials_available() {
            return Err("Unlock the operating system credential store to save IPTV portals.".into());
        }
        self.db
            .set_setting(&portals_key(self.profile), &serde_json::to_string(portals).map_err(err)?)
            .map_err(err)
    }

    pub fn iptv_playlists(&self) -> Vec<Playlist> {
        self.db
            .get_setting(&playlists_key(self.profile))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<Playlist>>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_iptv_playlists(&self, playlists: &[Playlist]) -> Result<()> {
        if !self.db.provider_credentials_available() {
            return Err("Unlock the operating system credential store to save playlists.".into());
        }
        self.db
            .set_setting(
                &playlists_key(self.profile),
                &serde_json::to_string(playlists).map_err(err)?,
            )
            .map_err(err)
    }

    pub fn iptv_favorites(&self) -> Vec<String> {
        self.db
            .get_setting(&favorites_key(self.profile))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_iptv_favorites(&self, favorites: &[String]) -> Result<()> {
        self.db
            .set_setting(
                &favorites_key(self.profile),
                &serde_json::to_string(favorites).map_err(err)?,
            )
            .map_err(err)
    }

    fn parental_key(&self, name: &str) -> String {
        format!("iptv_parental_{name}.profile_{}", self.profile)
    }

    pub fn iptv_parental(&self) -> ParentalSettings {
        let pin_set = self
            .db
            .get_setting(&self.parental_key("pin"))
            .ok()
            .flatten()
            .is_some_and(|value| !value.is_empty());
        let flag = |name: &str| {
            self.db
                .get_setting(&self.parental_key(name))
                .ok()
                .flatten()
                .map_or(true, |value| value != "false")
        };
        ParentalSettings {
            pin_set,
            hide_channels: flag("hide_channels"),
            hide_library: flag("hide_library"),
        }
    }

    /// Saves a 4–8 digit PIN, hashed with a random salt, for child protection. The first PIN
    /// turns both protections on.
    pub fn save_iptv_parental_pin(&self, pin: &str) -> Result<()> {
        let pin = pin.trim();
        if !(4..=8).contains(&pin.len()) || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("The PIN must be 4 to 8 digits.".into());
        }
        let was_set = self
            .db
            .get_setting(&self.parental_key("pin"))
            .ok()
            .flatten()
            .is_some_and(|value| !value.is_empty());
        let salt = uuid::Uuid::new_v4().simple().to_string();
        let mut hasher = Sha256::new();
        hasher.update(salt.as_bytes());
        hasher.update(b":");
        hasher.update(pin.as_bytes());
        let digest = hasher.finalize();
        let stored = format!("v1:{salt}:{:x}", digest);
        self.db
            .set_setting(&self.parental_key("pin"), &stored)
            .map_err(err)?;
        if !was_set {
            self.save_iptv_parental_hide_channels(true)?;
            self.save_iptv_parental_hide_library(true)?;
        }
        Ok(())
    }

    pub fn verify_iptv_parental_pin(&self, pin: &str) -> bool {
        let Some(stored) = self
            .db
            .get_setting(&self.parental_key("pin"))
            .ok()
            .flatten()
            .filter(|value| !value.is_empty())
        else {
            return false;
        };
        let Some(rest) = stored.strip_prefix("v1:") else {
            return false;
        };
        let Some((salt, expected)) = rest.split_once(':') else {
            return false;
        };
        let mut hasher = Sha256::new();
        hasher.update(salt.as_bytes());
        hasher.update(b":");
        hasher.update(pin.trim().as_bytes());
        let actual = format!("{:x}", hasher.finalize());
        let same = actual.len() == expected.len()
            && actual
                .bytes()
                .zip(expected.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0;
        same
    }

    pub fn save_iptv_parental_hide_channels(&self, hide: bool) -> Result<()> {
        self.db
            .set_setting(
                &self.parental_key("hide_channels"),
                if hide { "true" } else { "false" },
            )
            .map_err(err)
    }

    pub fn save_iptv_parental_hide_library(&self, hide: bool) -> Result<()> {
        self.db
            .set_setting(
                &self.parental_key("hide_library"),
                if hide { "true" } else { "false" },
            )
            .map_err(err)
    }

    pub fn remove_iptv_parental_pin(&self) -> Result<()> {
        for name in ["pin", "hide_channels", "hide_library"] {
            self.db
                .remove_setting(&self.parental_key(name))
                .map_err(err)?;
        }
        Ok(())
    }

    /// Reads a playlist's entries: an HTTP(S) URL or a local `.m3u` file (at most 40 MB).
    pub async fn load_playlist_entries(
        &self,
        http: &HttpClient,
        playlist: &Playlist,
    ) -> std::result::Result<Vec<m3u::Entry>, String> {
        let source = playlist.source.trim();
        let text = if source.starts_with("http://") || source.starts_with("https://") {
            http.get_text(source, &[], false)
                .await
                .map_err(|_| "Could not download the playlist.".to_string())?
        } else {
            let path = std::path::Path::new(source);
            let meta = std::fs::metadata(path).map_err(|error| format!("Playlist file: {error}"))?;
            if meta.len() > m3u::MAX_BYTES as u64 {
                return Err("The playlist is larger than 40 MB.".into());
            }
            tokio::fs::read_to_string(path)
                .await
                .map_err(|error| format!("Playlist file: {error}"))?
        };
        let entries = m3u::parse(&text);
        if entries.is_empty() {
            return Err("The playlist contains no playable channels.".into());
        }
        Ok(entries)
    }

    /// Channels of the enabled addons' listable `tv` catalogs (at most 5 pages each).
    pub async fn load_addon_tv_channels(&self, addons: &[ManagedAddon]) -> Vec<Channel> {
        let mut channels = Vec::new();
        for addon in addons.iter().filter(|addon| addon.enabled) {
            let Some(manifest) = addon.manifest.as_ref() else { continue };
            let instance = super::stream_search::addon_instance_id(manifest);
            for catalog in manifest.catalogs.iter().filter(|catalog| {
                channels::catalog_is_listable(&catalog.kind, &catalog.extra_required)
            }) {
                for page in 0..channels::MAX_PAGES_PER_CATALOG {
                    let request = nuvio_addons::CatalogRequest {
                        skip: (page > 0).then_some(page * 100),
                        ..Default::default()
                    };
                    let Ok(found) = self
                        .client
                        .fetch_catalog(manifest, catalog, &request, None)
                        .await
                    else {
                        break;
                    };
                    let count = found.items.len();
                    for meta in found.items {
                        channels.push(Channel {
                            key: channels::channel_key(&instance, "tv", &meta.id),
                            meta_id: meta.id,
                            content_type: "tv".into(),
                            name: meta.name,
                            logo: meta.poster.filter(|url| url.starts_with("http")),
                            genres: meta.genres,
                            addon_name: manifest.name.clone(),
                            addon_id: instance.clone(),
                            url: None,
                            headers: Vec::new(),
                        });
                    }
                    if (count as u32) < 100 {
                        break;
                    }
                }
            }
        }
        channels
    }

    /// The stream of a channel: a direct address (M3U / Xtream) or the addon's `tv` stream.
    pub async fn resolve_channel(&self, channel: &Channel) -> std::result::Result<ChannelSource, String> {
        if let Some(url) = channel.url.as_deref().filter(|url| !url.trim().is_empty()) {
            return Ok(ChannelSource {
                url: url.to_string(),
                headers: channel.headers.clone(),
            });
        }
        if channel.key.starts_with("m3u:") || channel.key.starts_with("xtream:") {
            return Err("This channel has no address. Reload the playlist or portal.".into());
        }
        let addons = self.addon_list()?;
        let manifest = addons
            .iter()
            .filter(|addon| addon.enabled)
            .filter_map(|addon| addon.manifest.as_ref())
            .find(|manifest| super::stream_search::addon_instance_id(manifest) == channel.addon_id)
            .ok_or("The addon of this channel is not installed or is disabled.")?;
        let streams = self
            .client
            .fetch_streams(manifest, "tv", &channel.meta_id, false, None)
            .await
            .map_err(|error| error.to_string())?;
        for stream in streams {
            if let Some(url) = stream
                .url
                .clone()
                .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
            {
                let headers = nuvio_core::streams::sanitize_playback_headers(stream.request_headers());
                return Ok(ChannelSource { url, headers });
            }
        }
        Err("The addon returned no playable stream for this channel.".into())
    }

    /// Everything the Live TV screen shows: addon `tv` channels, M3U playlists and Xtream live
    /// channels. A source that fails is reported without hiding the others.
    pub async fn load_live_tv(
        &self,
        addons: &[ManagedAddon],
    ) -> (Vec<Channel>, HashMap<String, Vec<m3u::Entry>>, Vec<String>) {
        let http = match self.iptv_http() {
            Ok(http) => http,
            Err(error) => return (Vec::new(), HashMap::new(), vec![error]),
        };
        let mut errors = Vec::new();
        let mut channels = self.load_addon_tv_channels(addons).await;
        let mut entries_map = HashMap::new();
        for playlist in self.iptv_playlists() {
            match self.load_playlist_entries(&http, &playlist).await {
                Ok(entries) => {
                    channels.extend(m3u::channels(&playlist, &entries));
                    entries_map.insert(playlist.id.clone(), entries);
                }
                Err(error) => errors.push(format!("{}: {error}", playlist.name)),
            }
        }
        for portal in self.iptv_portals() {
            match self
                .fetch_catalog_section(&http, &portal, Section::Live, false)
                .await
            {
                Ok(catalog) => {
                    let category_names: HashMap<String, String> = catalog
                        .categories
                        .into_iter()
                        .map(|category| (category.id, category.name))
                        .collect();
                    let base = format!("xtream:{}", portal.id);
                    for item in catalog.items {
                        let genre = category_names
                            .get(&item.category_id)
                            .cloned()
                            .unwrap_or_else(|| portal.name.clone());
                        channels.push(Channel {
                            key: channels::channel_key(&base, "tv", &item.id),
                            meta_id: item.id.clone(),
                            content_type: "tv".into(),
                            name: item.name.clone(),
                            logo: item.image.clone(),
                            genres: vec![genre],
                            addon_name: portal.name.clone(),
                            addon_id: base.clone(),
                            url: Some(portal.stream_url(Section::Live, &item.id, "")),
                            headers: Vec::new(),
                        });
                    }
                }
                Err(error) => errors.push(format!("{}: {error}", portal.name)),
            }
        }
        let mut channels = channels::merge(channels);
        channels.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        (channels, entries_map, errors)
    }

    /// The EPG text of a channel: the `description` of the addon's channel meta.
    pub async fn channel_epg_text(&self, channel: &Channel) -> std::result::Result<String, String> {
        let addons = self.addon_list()?;
        let manifest = addons
            .iter()
            .filter(|addon| addon.enabled)
            .filter_map(|addon| addon.manifest.as_ref())
            .find(|manifest| super::stream_search::addon_instance_id(manifest) == channel.addon_id)
            .ok_or("This channel has no guide.")?;
        let meta = self
            .client
            .fetch_meta(manifest, "tv", &channel.meta_id, None)
            .await
            .map_err(|error| error.to_string())?;
        Ok(meta.description.unwrap_or_default())
    }
}

impl Data {
    pub fn iptv_auto_sync(&self) -> bool {
        self.db
            .get_setting(&format!("{AUTO_SYNC_KEY}.profile_{}", self.profile))
            .ok()
            .flatten()
            .map(|value| value != "false")
            .unwrap_or(true)
    }

    pub fn save_iptv_auto_sync(&self, enabled: bool) -> Result<()> {
        self.db
            .set_setting(
                &format!("{AUTO_SYNC_KEY}.profile_{}", self.profile),
                if enabled { "true" } else { "false" },
            )
            .map_err(err)
    }

    fn iptv_source_key(&self, key: &str) -> String {
        format!("{key}.profile_{}", self.profile)
    }

    /// Whether the built-in IPTV group is asked for streams. It is on by default once a portal
    /// is saved, and can be turned off in Add-ons without removing the portal from Live TV.
    pub fn iptv_source_enabled(&self) -> bool {
        self.db
            .get_setting(&self.iptv_source_key("iptv_source_enabled"))
            .ok()
            .flatten()
            .map(|value| value != "false")
            .unwrap_or(true)
    }

    pub fn save_iptv_source_enabled(&self, enabled: bool) -> Result<()> {
        self.db
            .set_setting(
                &self.iptv_source_key("iptv_source_enabled"),
                if enabled { "true" } else { "false" },
            )
            .map_err(err)
    }

    /// The addons listed above built-in IPTV, by URL; `None` keeps it after every addon.
    pub fn iptv_addons_above(&self) -> Option<Vec<String>> {
        self.db
            .get_setting(&self.iptv_source_key("iptv_addons_above"))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
    }

    pub fn save_iptv_addons_above(&self, above: Option<&[String]>) -> Result<()> {
        let key = self.iptv_source_key("iptv_addons_above");
        match above {
            Some(above) => self
                .db
                .set_setting(&key, &serde_json::to_string(above).map_err(err)?)
                .map_err(err),
            None => self.db.remove_setting(&key).map_err(err),
        }
    }

    /// Whether IPTV is listed before built-in Usenet when both have the same addons above them.
    pub fn iptv_before_usenet(&self) -> bool {
        self.db
            .get_setting(&self.iptv_source_key("iptv_before_usenet"))
            .ok()
            .flatten()
            .is_some_and(|value| value == "true")
    }

    pub fn save_iptv_before_usenet(&self, before: bool) -> Result<()> {
        self.db
            .set_setting(
                &self.iptv_source_key("iptv_before_usenet"),
                if before { "true" } else { "false" },
            )
            .map_err(err)
    }

    /// Reads one Xtream section saved on the device, if it belongs to the same portal account.
    pub fn iptv_cached_catalog(&self, portal: &Portal, section: Section) -> Option<CachedCatalog> {
        let path = cached_section_path(self.profile, &portal.id, section)?;
        let bytes = std::fs::read(&path).ok()?;
        let cached: CachedCatalog = serde_json::from_slice(&bytes).ok()?;
        (cached.server == portal.server && cached.username == portal.username).then_some(cached)
    }

    /// Saves one Xtream section on the device (atomic replace of the previous copy).
    pub fn save_iptv_cached_catalog(
        &self,
        portal: &Portal,
        section: Section,
        catalog: &CachedCatalog,
    ) -> Result<()> {
        let path = cached_section_path(self.profile, &portal.id, section)
            .ok_or("The device cache folder is unavailable.")?;
        let tmp = path.with_extension(format!(
            "json.{}.{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let file = std::fs::File::create(&tmp).map_err(err)?;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer(&mut writer, catalog).map_err(|error| err(error.to_string()))?;
        use std::io::Write;
        writer.flush().map_err(err)?;
        drop(writer);
        std::fs::rename(&tmp, &path).map_err(err)
    }

    /// When a portal's saved catalog is older than a day (or missing).
    pub fn portal_catalogs_stale(&self, portal: &Portal) -> bool {
        if !self.iptv_auto_sync() {
            return false;
        }
        let limit = Duration::from_secs(CATALOG_SYNC_HOURS * 3600);
        [Section::Live, Section::Movies, Section::Series]
            .into_iter()
            .any(|section| {
                cached_section_path(self.profile, &portal.id, section)
                    .and_then(|path| std::fs::metadata(path).ok())
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|modified| modified.elapsed().ok())
                    .is_none_or(|age| age >= limit)
            })
    }

    /// The newest local catalog timestamp of a portal, for the sync status line.
    pub fn portal_catalog_synced_at(&self, portal: &Portal) -> Option<u64> {
        let path = cached_section_path(self.profile, &portal.id, Section::Live)?;
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        modified
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs())
    }

    /// Loads one Xtream section from the device cache, fetching and saving it once when missing
    /// (or always when `force` is set for a sync).
    pub async fn fetch_catalog_section(
        &self,
        http: &HttpClient,
        portal: &Portal,
        section: Section,
        force: bool,
    ) -> std::result::Result<CachedCatalog, String> {
        if !force
            && let Some(cached) = self.iptv_cached_catalog(portal, section)
        {
            return Ok(cached);
        }
        let categories = xtream::fetch_categories(http, portal, section)
            .await
            .unwrap_or_default();
        let items = xtream::fetch_items(http, portal, section, None).await?;
        let cached = CachedCatalog {
            synced_at: unix_now(),
            server: portal.server.clone(),
            username: portal.username.clone(),
            categories,
            items,
        };
        let _ = self.save_iptv_cached_catalog(portal, section, &cached);
        Ok(cached)
    }

    /// Downloads live, movies and series of one portal and stores them on the device.
    pub async fn sync_portal_catalog(
        &self,
        http: &HttpClient,
        portal: &Portal,
    ) -> std::result::Result<(), String> {
        for section in [Section::Live, Section::Movies, Section::Series] {
            self.fetch_catalog_section(http, portal, section, true)
                .await?;
        }
        clear_xtream_cache();
        Ok(())
    }

    /// Downloads and parses an Xtream portal's XMLTV guide and keeps a compact copy for the day.
    pub async fn load_xtream_epg(
        &self,
        http: &HttpClient,
        portal: &Portal,
    ) -> std::result::Result<EpgCache, String> {
        self.load_xtream_epg_with(http, portal, false).await
    }

    async fn load_xtream_epg_with(
        &self,
        http: &HttpClient,
        portal: &Portal,
        force: bool,
    ) -> std::result::Result<EpgCache, String> {
        let path = epg_cache_path(self.profile, &portal.id)
            .ok_or("The device cache folder is unavailable.")?;
        if !force
            && let Ok(bytes) = std::fs::read(&path)
            && let Ok(cache) = serde_json::from_slice::<EpgCache>(&bytes)
            && cache.version == EPG_CACHE_VERSION
            && cache.server == portal.server
            && cache.username == portal.username
            && unix_now().saturating_sub(cache.fetched_at) < 12 * 3600
        {
            return Ok(cache);
        }
        let base = portal.server.trim_end_matches('/');
        let url = format!(
            "{base}/xmltv.php?username={}&password={}",
            portal.username, portal.password
        );
        let xml = tokio::time::timeout(
            Duration::from_secs(120),
            http.get_text_limited(&url, &[], false, 300 * 1024 * 1024),
        )
        .await
        .map_err(|_| "The guide took too long to answer.".to_string())?
        .map_err(|_| "Could not download the portal guide.".to_string())?;
        let now = unix_now() as i64 * 1000;
        let from = now - 12 * 3_600_000;
        let to = now + 36 * 3_600_000;
        let (channels, mut programs) = xmltv::parse(&xml, None, from, to);
        for program in &mut programs {
            truncate_chars(&mut program.title, 160);
            if let Some(description) = &mut program.description {
                truncate_chars(description, 320);
            }
        }
        let cache = EpgCache {
            version: EPG_CACHE_VERSION,
            fetched_at: unix_now(),
            server: portal.server.clone(),
            username: portal.username.clone(),
            channels,
            programs,
        };
        let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), unix_now()));
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = std::fs::write(&tmp, bytes);
            let _ = std::fs::rename(&tmp, &path);
        }
        Ok(cache)
    }

    /// The whole portal guide, kept once per run for the channel list and guide panel.
    pub async fn xtream_guide(
        &self,
        http: &HttpClient,
        portal: &Portal,
        force: bool,
    ) -> std::result::Result<Arc<LiveGuide>, String> {
        let key = live_guide_key(self.profile, portal);
        if !force
            && let Ok(guard) = live_guides().lock()
            && let Some(guide) = guard.get(&key)
        {
            return Ok(guide.clone());
        }
        let cache = self.load_xtream_epg_with(http, portal, force).await?;
        let guide = Arc::new(LiveGuide::from_cache(&cache));
        if let Ok(mut guard) = live_guides().lock() {
            guard.insert(key, guide.clone());
        }
        Ok(guide)
    }

    /// The guide programmes of one channel: the portal's XMLTV guide, then `get_short_epg`.
    pub async fn xtream_guide_for_channel(
        &self,
        http: &HttpClient,
        channel: &Channel,
        force: bool,
    ) -> std::result::Result<(Arc<LiveGuide>, Vec<epg::Program>), String> {
        let portal_id = channel
            .addon_id
            .strip_prefix("xtream:")
            .ok_or("This channel has no guide.")?;
        let portal = self
            .iptv_portals()
            .into_iter()
            .find(|portal| portal.id == portal_id)
            .ok_or("This channel's portal is not saved.")?;
        let guide = self.xtream_guide(http, &portal, force).await?;
        let now = unix_now() as i64 * 1000;
        let mut programs = guide.programs(&channel.name, now);
        if programs.is_empty() {
            if let Ok(list) = xtream::fetch_short_epg(http, &portal, &channel.meta_id, 8).await {
                programs = list
                    .into_iter()
                    .filter(|program| {
                        program.end_ms >= now - epg::BACK && program.start_ms <= now + epg::AHEAD
                    })
                    .map(|program| epg::Program {
                        start_ms: program.start_ms,
                        end_ms: program.end_ms,
                        title: program.title,
                        description: program.description,
                    })
                    .collect();
                programs.sort_by_key(|program| program.start_ms);
            }
        }
        Ok((guide, programs))
    }

    /// The saved sports channels whose guide lists `game` around kick-off.
    pub async fn channels_for_match(
        &self,
        http: &HttpClient,
        portals: &[Portal],
        local_channels: &[Channel],
        game: &Match,
    ) -> std::result::Result<Vec<Channel>, String> {
        let mut by_name: HashMap<String, &Channel> = HashMap::new();
        for channel in local_channels {
            if is_sports_channel(channel) {
                by_name
                    .entry(normalize_channel_name(&channel.name))
                    .or_insert(channel);
            }
        }
        let mut best: HashMap<String, usize> = HashMap::new();
        let mut errors: Vec<String> = Vec::new();
        for portal in portals {
            match self.load_xtream_epg(http, portal).await {
                Ok(epg) => {
                    let mut channel_by_id: HashMap<&str, &Channel> = HashMap::new();
                    for (id, display) in &epg.channels {
                        if let Some(channel) = by_name.get(&normalize_channel_name(display)) {
                            channel_by_id.insert(id.as_str(), *channel);
                        }
                    }
                    for program in &epg.programs {
                        if program.end_ms <= game.start_ms - 30 * 60_000
                            || program.start_ms >= game.start_ms + 150 * 60_000
                        {
                            continue;
                        }
                        let Some(channel) = channel_by_id.get(program.channel_id.as_str()) else {
                            continue;
                        };
                        let text = format!(
                            "{} {}",
                            program.title,
                            program.description.as_deref().unwrap_or("")
                        );
                        let score = match_program_score(game, &text);
                        let min = if !game.home.name.trim().is_empty()
                            && !game.away.name.trim().is_empty()
                        {
                            2
                        } else {
                            1
                        };
                        if score >= min {
                            let entry = best.entry(channel.key.clone()).or_insert(0);
                            *entry = (*entry).max(score);
                        }
                    }
                }
                Err(error) => errors.push(error),
            }
        }
        let mut out: Vec<Channel> = local_channels
            .iter()
            .filter(|channel| best.contains_key(&channel.key))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            best[&b.key]
                .cmp(&best[&a.key])
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if out.is_empty() && !errors.is_empty() && portals.len() == errors.len() {
            return Err(errors.join(" "));
        }
        Ok(out)
    }
}

const EPG_CACHE_VERSION: u32 = 2;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct EpgCache {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    fetched_at: u64,
    #[serde(default)]
    server: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    channels: Vec<(String, String)>,
    #[serde(default)]
    programs: Vec<xmltv::Program>,
}

fn truncate_chars(text: &mut String, max: usize) {
    if text.chars().count() > max {
        *text = text.chars().take(max).collect::<String>();
    }
}

fn live_guides() -> &'static Mutex<HashMap<String, Arc<LiveGuide>>> {
    static GUIDES: OnceLock<Mutex<HashMap<String, Arc<LiveGuide>>>> = OnceLock::new();
    GUIDES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn live_guide_key(profile: i32, portal: &Portal) -> String {
    format!("{profile}|{}|{}|{}", portal.id, portal.server, portal.username)
}

/// Tokens that say how a channel is encoded or packaged, not which channel it is, so a live
/// `BEIN SERIES 1 HEVC` can use the guide of `BEIN SERIES 1 FHD` when the exact name is absent.
fn soft_channel_name(name: &str) -> String {
    let mut plain = String::with_capacity(name.len());
    let mut depth = 0i32;
    for ch in name.chars() {
        match ch {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => plain.push(ch),
            _ => {}
        }
    }
    normalize_channel_name(&plain)
        .split_whitespace()
        .filter(|token| {
            !matches!(
                *token,
                "fhd" | "uhd" | "hd" | "sd" | "4k" | "8k" | "hevc" | "h265" | "multi" | "bk"
                    | "bk1" | "event" | "only" | "live" | "backup" | "backup1" | "replay" | "test"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A portal's XMLTV guide grouped by normalised channel display name.
pub(crate) struct LiveGuide {
    channels: HashMap<String, Vec<epg::Program>>,
    soft_channels: HashMap<String, Vec<epg::Program>>,
}

impl LiveGuide {
    fn from_cache(cache: &EpgCache) -> Self {
        let mut programs_by_id: HashMap<&str, Vec<&xmltv::Program>> = HashMap::new();
        for program in &cache.programs {
            programs_by_id
                .entry(program.channel_id.as_str())
                .or_default()
                .push(program);
        }
        let mut channels: HashMap<String, Vec<epg::Program>> = HashMap::new();
        for (id, display) in &cache.channels {
            let Some(list) = programs_by_id.get(id.as_str()) else {
                continue;
            };
            let name = normalize_channel_name(display);
            if name.is_empty() {
                continue;
            }
            let slot = channels.entry(name).or_default();
            for program in list {
                slot.push(epg::Program {
                    start_ms: program.start_ms,
                    end_ms: program.end_ms,
                    title: program.title.clone(),
                    description: program.description.clone(),
                });
            }
        }
        for list in channels.values_mut() {
            list.sort_by_key(|program| program.start_ms);
            list.dedup_by(|a, b| {
                a.start_ms == b.start_ms && a.end_ms == b.end_ms && a.title == b.title
            });
        }
        let mut soft_channels: HashMap<String, Vec<epg::Program>> = HashMap::new();
        for (name, programs) in &channels {
            let soft = soft_channel_name(name);
            if !soft.is_empty() {
                soft_channels
                    .entry(soft)
                    .or_insert_with(|| programs.clone());
            }
        }
        Self {
            channels,
            soft_channels,
        }
    }

    fn programs_ref(&self, channel_name: &str) -> Option<&Vec<epg::Program>> {
        let name = normalize_channel_name(channel_name);
        if let Some(list) = self.channels.get(&name) {
            return Some(list);
        }
        let soft = soft_channel_name(channel_name);
        if soft.is_empty() {
            return None;
        }
        self.soft_channels.get(&soft)
    }

    pub fn programs(&self, channel_name: &str, now_ms: i64) -> Vec<epg::Program> {
        let Some(list) = self.programs_ref(channel_name) else {
            return Vec::new();
        };
        list.iter()
            .filter(|program| {
                program.end_ms >= now_ms - epg::BACK && program.start_ms <= now_ms + epg::AHEAD
            })
            .cloned()
            .collect()
    }

    pub fn current(&self, channel_name: &str, now_ms: i64) -> Option<&epg::Program> {
        self.programs_ref(channel_name)?
            .iter()
            .find(|program| program.start_ms <= now_ms && now_ms < program.end_ms)
    }
}

fn epg_cache_path(profile: i32, portal_id: &str) -> Option<PathBuf> {
    let cache = dirs::cache_dir()?;
    let safe: String = portal_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir = nuvio_core::paths::app_dir(&cache, nuvio_core::paths::HostOs::current())
        .join("iptv-epg")
        .join(format!("profile-{profile}"));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{safe}.json")))
}

pub(crate) fn normalize_channel_name(name: &str) -> String {
    nuvio_core::title_names::latin_folded(name)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_sports_text(name: &str) -> bool {
    let folded = normalize_channel_name(name);
    [
        "sport",
        "espn",
        "bein",
        "sky",
        "fox",
        "tnt",
        "dazn",
        "nba",
        "nfl",
        "nhl",
        "ufc",
        "f1 ",
        "movistar",
        "canal plus",
        "canal+",
        "esporte",
        "futebol",
        "football",
        "soccer",
        "arena",
        "eleven",
        "match",
        "premier",
        "ligue",
        "serie",
        "liga",
        "bundesliga",
        "supersport",
        "optus",
        "viaplay",
        "voyo",
        "tsn",
        "sportsnet",
        "setanta",
        "starzplay",
        "ssc",
        "alkass",
        "dubai sport",
        "abu dhabi sport",
        "mbc action",
        "fodbold",
        "tv3 sport",
    ]
    .iter()
    .any(|keyword| folded.contains(keyword))
}

pub(crate) fn is_sports_channel(channel: &Channel) -> bool {
    is_sports_text(&format!("{} {}", channel.name, channel.genres.join(" ")))
}

const MATCH_GENERIC: &[&str] = &[
    "united",
    "city",
    "real",
    "club",
    "sporting",
    "athletic",
    "atletico",
    "inter",
    "state",
    "university",
    "town",
    "county",
    "rovers",
    "wanderers",
    "olympique",
    "racing",
    "deportivo",
    "sport",
    "sports",
    "team",
    "new",
    "saint",
];

fn fold_match(value: &str) -> String {
    nuvio_core::title_names::latin_folded(value)
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect()
}

fn match_tokens(value: &str) -> Vec<String> {
    fold_match(value)
        .split_whitespace()
        .filter(|token| token.len() >= 4 && !MATCH_GENERIC.contains(token))
        .map(str::to_string)
        .collect()
}

fn mentions(haystack: &str, needles: &[String]) -> bool {
    needles.iter().any(|token| {
        if token.len() >= 6 {
            haystack.contains(token)
        } else {
            haystack.contains(&format!(" {token} "))
        }
    })
}

fn match_program_score(game: &Match, program: &str) -> usize {
    let haystack = format!(" {}", fold_match(program));
    let sides: Vec<Vec<String>> = if !game.home.name.trim().is_empty()
        && !game.away.name.trim().is_empty()
    {
        let mut home = match_tokens(&game.home.name);
        if let Some(short) = &game.home.short {
            home.extend(match_tokens(short));
        }
        let mut away = match_tokens(&game.away.name);
        if let Some(short) = &game.away.short {
            away.extend(match_tokens(short));
        }
        vec![home, away]
    } else {
        let mut single = match_tokens(&game.title());
        single.extend(match_tokens(&game.league));
        vec![single]
    };
    sides
        .iter()
        .filter(|side| !side.is_empty() && mentions(&haystack, side))
        .count()
}

async fn portal_vod(
    http: &HttpClient,
    data: &Data,
    portal: &Portal,
) -> std::result::Result<Vec<VodItem>, String> {
    {
        let cache = vod_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, items)) = cache.get(&portal.id) {
            if at.elapsed() < VOD_TTL {
                return Ok(items.clone());
            }
        }
    }
    let movies = data
        .fetch_catalog_section(http, portal, Section::Movies, false)
        .await?
        .items;
    let series = data
        .fetch_catalog_section(http, portal, Section::Series, false)
        .await?
        .items;
    let mut items = movies;
    items.extend(series);
    vod_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(portal.id.clone(), (Instant::now(), items.clone()));
    Ok(items)
}

/// TMDB-first title aliases of a work for portal catalog matching.
pub(crate) async fn search_aliases(data: &Data, meta: &MetaDetails) -> Vec<String> {
    let title = nuvio_core::title_names::base_search_title(&meta.name);
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if !value.is_empty() && !out.iter().any(|existing| existing == value) {
            out.push(value.to_string());
        }
    };
    let mut tmdb_names = Vec::new();
    if let Some(settings) = data.metadata_preferences().ok().filter(|settings| settings.enabled) {
        let key = settings.effective_api_key(people::bundled_key());
        let valid = !key.is_empty() && key.len() <= 256 && !key.chars().any(|c| c.is_whitespace() || c.is_control());
        if valid {
            let tmdb = data.metadata.tmdb();
            if let Some(id) = tmdb
                .ensure_tmdb_id(key, &meta.id, &meta.kind, meta.imdb_id.as_deref())
                .await
            {
                tmdb_names = nuvio_metadata::tmdb::search_titles::alternative_titles_for_search(
                    tmdb,
                    key,
                    &id,
                    &meta.kind,
                )
                .await;
            }
        }
    }
    let el_names = tokio::time::timeout(
        Duration::from_millis(900),
        nuvio_metadata::title_search::elcinema_names(&title),
    )
    .await
    .unwrap_or_default();
    for name in nuvio_metadata::title_search::merge_aliases(&title, &[], &tmdb_names, &el_names, 6) {
        push(&name);
    }
    for name in nuvio_metadata::title_search::local_source_aliases(&title, None, 24) {
        push(&name);
    }
    out
}

/// Searches the saved portals' movie/series catalogs as one built-in source group. Returns the
/// rows and whether every portal failed.
pub(crate) async fn search_xtream_vod(
    data: &Data,
    target: &XtreamTarget,
) -> (Vec<StreamItem>, bool) {
    let Ok(http) = data.iptv_http() else {
        return (Vec::new(), true);
    };
    let series = !target.kind.eq_ignore_ascii_case("movie")
        || target.season.is_some()
        || target.episode.is_some();
    let mut rows: Vec<StreamItem> = Vec::new();
    let mut failed = 0usize;
    let matcher = CatalogMatcher::new(&target.aliases, target.year);
    for portal in &target.portals {
        let items = match portal_vod(&http, data, portal).await {
            Ok(items) => items,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        if series {
            let (Some(season), Some(episode)) = (target.season, target.episode) else {
                continue;
            };
            let mut matched: Vec<(u8, &VodItem)> = items
                .iter()
                .filter(|item| item.section == "series")
                .filter_map(|item| matcher.score(&item.name).map(|score| (score, item)))
                .collect();
            matched.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, show) in matched.into_iter().take(2) {
                let Ok(episodes) = xtream::fetch_episodes(&http, portal, &show.id).await else {
                    continue;
                };
                let found: Vec<&Episode> = episodes
                    .iter()
                    .filter(|ep| ep.season == season && ep.episode == episode)
                    .collect();
                for ep in found {
                    rows.push(episode_row(portal, show, ep));
                }
            }
        } else {
            let mut matched: Vec<(u8, &VodItem)> = items
                .iter()
                .filter(|item| item.section == "movies")
                .filter_map(|item| matcher.score(&item.name).map(|score| (score, item)))
                .collect();
            matched.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, movie) in matched.into_iter().take(5) {
                rows.push(movie_row(portal, movie));
            }
        }
    }
    let all_failed = failed == target.portals.len() && !target.portals.is_empty();
    (rows, all_failed)
}

fn movie_row(portal: &Portal, movie: &VodItem) -> StreamItem {
    StreamItem {
        name: Some(movie.name.clone()),
        title: Some(format!("{} · {}", movie.name, portal.name)),
        description: Some(format!("{} · IPTV", portal.name)),
        url: Some(portal.stream_url(
            Section::Movies,
            &movie.id,
            movie.container_extension.as_deref().unwrap_or("mp4"),
        )),
        addon_name: portal.name.clone(),
        addon_id: XTREAM_ADDON_ID.into(),
        stream_type: Some("iptv".into()),
        ..Default::default()
    }
}

fn episode_row(portal: &Portal, show: &VodItem, ep: &Episode) -> StreamItem {
    let title = format!("{} S{:02}E{:02}", show.name, ep.season, ep.episode);
    StreamItem {
        name: Some(show.name.clone()),
        title: Some(format!("{title} · {}", portal.name)),
        description: Some(format!("{} · {} · IPTV", title, ep.title)),
        url: Some(portal.stream_url(
            Section::Series,
            &ep.id,
            ep.container_extension.as_deref().unwrap_or("mp4"),
        )),
        addon_name: portal.name.clone(),
        addon_id: XTREAM_ADDON_ID.into(),
        stream_type: Some("iptv".into()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_and_episode_rows_are_direct_iptv_streams() {
        let portal = Portal {
            id: "p1".into(),
            name: "Portal".into(),
            server: "http://tv.test:8080".into(),
            username: "u".into(),
            password: "p".into(),
        };
        let movie = VodItem {
            id: "9".into(),
            name: "Film".into(),
            image: None,
            category_id: "1".into(),
            section: "movies".into(),
            container_extension: Some("mkv".into()),
        };
        let row = movie_row(&portal, &movie);
        assert_eq!(row.url.as_deref(), Some("http://tv.test:8080/movie/u/p/9.mkv"));
        assert_eq!(row.addon_id, XTREAM_ADDON_ID);
        assert!(row.behavior_hints.clear_keys.is_none());
        let show = VodItem {
            section: "series".into(),
            ..movie.clone()
        };
        let ep = Episode {
            id: "100".into(),
            season: 1,
            episode: 2,
            title: "Two".into(),
            image: None,
            container_extension: None,
        };
        let row = episode_row(&portal, &show, &ep);
        assert_eq!(row.title.as_deref(), Some("Film S01E02 · Portal"));
        assert_eq!(row.url.as_deref(), Some("http://tv.test:8080/series/u/p/100.mp4"));
    }
}

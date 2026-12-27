//! Addons of the active profile, loaded once and shared by every service.
//!
//! Same rules as the original (`AddonRepository.initialize`): the profile's own list, or profile 1's
//! for a secondary profile with `uses_primary_addons`; enabled addons only; user order kept.
//! Source: NextGen's store (`profiles.json`, `addons-<p>.json`, imported once from the original).
//!
//! Manifests are fetched concurrently and cached by URL. `invalidate` (profile switch, addon
//! change) only bumps an epoch: the next `loaded` rebuilds the list from the store and fetches just
//! the manifests it does not have yet (new, re-enabled or previously failed addons), so no change
//! makes every addon be asked again.
//!
//! Fast start: every manifest that loaded is also kept on disk (`manifests.dat`, encrypted by
//! Windows like the other private files, keyed by a hash of the address). On the next start the
//! list is built at once from that copy, without waiting for the network; the addons are asked
//! again in the background, and only when one really changed (or one without a copy arrived) is the
//! list rebuilt and the screens that use it reloaded. Only with no copy at all (first start) does
//! the list wait for the network, and for at most `MANIFEST_LIMIT`.

use nuvio_core::client::AddonClient;
use nuvio_core::manifest::AddonManifest;
use nuvio_store::nextgen::AppStore;
use nuvio_store::profiles::AddonSummary;
use nuvio_store::{LegacyStore, default_legacy_data_dir};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

const DISK_FILE: &str = "manifests.dat";

/// FNV-1a of a manifest address: the disk copy never holds the address itself (it may carry the
/// addon's configuration secrets).
fn disk_key(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Runs the background re-check of addons loaded from the disk copy (set at start-up, where the
/// app handle exists to reload the screens afterwards).
type Refresher = Box<dyn Fn(Vec<String>) + Send + Sync>;
static REFRESHER: OnceLock<Refresher> = OnceLock::new();
pub fn set_refresher(refresher: Refresher) {
    let _ = REFRESHER.set(refresher);
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    pub index: i64,
    pub name: String,
    pub avatar_id: Option<String>,
    /// The profile's own picture set in the Nuvio app (an address; animated GIFs too). It wins over
    /// the catalog avatar.
    pub avatar_url: Option<String>,
    pub avatar_color_hex: String,
    pub uses_primary_addons: bool,
    /// Protected by a PIN set with the account.
    pub pin_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedAddons {
    pub profile: i64,
    /// Effective profile whose addons are used (1 when `uses_primary_addons`).
    pub addon_profile: i64,
    /// Enabled manifests that loaded, in the user's order.
    #[serde(skip)]
    pub manifests: Vec<AddonManifest>,
    /// Manifest URL → load error (enabled addons that did not load; text without URL).
    #[serde(skip)]
    pub errors: HashMap<String, String>,
    pub enabled: usize,
    pub failed: usize,
}

/// The original app's data, read-only (migration only).
pub fn legacy_store() -> Result<LegacyStore, String> {
    LegacyStore::open(default_legacy_data_dir().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

/// Active profile and the list, from NextGen's `profiles.json`.
pub fn profiles(store: &AppStore) -> Result<(i64, Vec<ProfileInfo>), String> {
    let all = store.profiles().map_err(|e| e.to_string())?;
    Ok((
        all.active,
        all.profiles
            .iter()
            .map(|p| ProfileInfo {
                index: p.index,
                name: p.name.clone(),
                avatar_id: p.avatar_id.clone(),
                avatar_url: p
                    .avatar_url
                    .clone()
                    .filter(|u| u.starts_with("https://") || u.starts_with("http://")),
                avatar_color_hex: p.avatar_color_hex.clone(),
                uses_primary_addons: p.uses_primary_addons,
                pin_enabled: p.pin_enabled,
            })
            .collect(),
    ))
}

pub fn summary_of(m: &AddonManifest) -> AddonSummary {
    AddonSummary {
        id: m.id.clone(),
        name: m.name.clone(),
        description: m.description.clone(),
        version: m.version.clone(),
        logo: m.logo_url.clone(),
        types: m.types.clone(),
        catalogs: m.catalogs.len(),
    }
}

struct Cached {
    epoch: u64,
    loaded: Arc<LoadedAddons>,
    /// Every manifest loaded so far, by URL (kept across rebuilds).
    by_url: HashMap<String, AddonManifest>,
}

/// The disk copy of the manifests (hash of the address → manifest text), read once, written each
/// time a manifest arrives (so closing the app early never loses what already loaded).
struct DiskCopy {
    path: Option<PathBuf>,
    map: std::sync::Mutex<Option<HashMap<String, String>>>,
}

impl DiskCopy {
    fn new(dir: &std::path::Path) -> Self {
        let path = (!dir.as_os_str().is_empty()).then(|| dir.join(DISK_FILE));
        Self {
            path,
            map: std::sync::Mutex::new(None),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut HashMap<String, String>) -> R) -> Option<R> {
        let mut guard = self.map.lock().ok()?;
        if guard.is_none() {
            let read = self
                .path
                .as_ref()
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|cipher| nuvio_sync::crypto::unprotect(&cipher).ok())
                .and_then(|plain| serde_json::from_slice::<HashMap<String, String>>(&plain).ok())
                .unwrap_or_default();
            *guard = Some(read);
        }
        guard.as_mut().map(f)
    }

    fn text(&self, url: &str) -> Option<String> {
        self.with(|map| map.get(&disk_key(url)).cloned()).flatten()
    }

    /// Keeps one manifest text (written only when it changed).
    fn save(&self, url: &str, text: &str) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let plain = self.with(|map| {
            let key = disk_key(url);
            if map.get(&key).map(String::as_str) == Some(text) {
                return None;
            }
            map.insert(key, text.to_string());
            serde_json::to_vec(&*map).ok()
        });
        if let Some(Some(plain)) = plain {
            if let Ok(cipher) = nuvio_sync::crypto::protect(&plain) {
                let temp = path.with_extension("dat.tmp");
                if std::fs::write(&temp, cipher).is_ok() {
                    let _ = std::fs::rename(&temp, &path);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct AddonContext {
    pub client: AddonClient,
    dir: PathBuf,
    epoch: Arc<AtomicU64>,
    cache: Arc<Mutex<Option<Cached>>>,
    disk: Arc<DiskCopy>,
    /// Why an addon fetched in the background did not load (shown in Settings → Addons).
    late_errors: Arc<std::sync::Mutex<HashMap<String, String>>>,
}

impl AddonContext {
    pub fn new(client: AddonClient, dir: PathBuf) -> Self {
        let disk = Arc::new(DiskCopy::new(&dir));
        Self {
            client,
            dir,
            epoch: Arc::new(AtomicU64::new(0)),
            cache: Arc::new(Mutex::new(None)),
            disk,
            late_errors: Default::default(),
        }
    }

    /// Context with manifests already loaded (contract tests against a local addon server).
    #[cfg(test)]
    pub fn preloaded(client: AddonClient, loaded: LoadedAddons) -> Self {
        let by_url = loaded
            .manifests
            .iter()
            .map(|m| (m.transport_url.clone(), m.clone()))
            .collect();
        Self {
            client,
            dir: PathBuf::new(),
            epoch: Arc::new(AtomicU64::new(0)),
            cache: Arc::new(Mutex::new(Some(Cached {
                epoch: 0,
                loaded: Arc::new(loaded),
                by_url,
            }))),
            disk: Arc::new(DiskCopy::new(std::path::Path::new(""))),
            late_errors: Default::default(),
        }
    }

    /// Marks the list as stale (profile switch, addon installed/removed/enabled/moved). Never waits.
    pub fn invalidate(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// Addons of the active profile; rebuilt after `invalidate`, fetching only missing manifests.
    pub async fn loaded(&self) -> Result<Arc<LoadedAddons>, String> {
        let mut cache = self.cache.lock().await;
        let epoch = self.epoch();
        if let Some(c) = cache.as_ref().filter(|c| c.epoch == epoch) {
            return Ok(c.loaded.clone());
        }
        let mut by_url = cache.take().map(|c| c.by_url).unwrap_or_default();
        let result = self.build(&mut by_url).await;
        match result {
            Ok(loaded) => {
                let loaded = Arc::new(loaded);
                *cache = Some(Cached {
                    epoch,
                    loaded: loaded.clone(),
                    by_url,
                });
                Ok(loaded)
            }
            Err(e) => Err(e),
        }
    }

    /// Background re-check of addons that started from the disk copy (and of addons that have no
    /// copy yet): each one is applied as soon as it answers, so a silent addon never delays the
    /// others; `on_change` runs each time one changed the list (the screens reload).
    pub async fn refresh_from_network(
        &self,
        urls: Vec<String>,
        on_change: impl Fn() + Send + Sync + 'static,
    ) {
        let mut set = tokio::task::JoinSet::new();
        for url in urls {
            let client = self.client.clone();
            let disk = self.disk.clone();
            set.spawn(async move {
                let result =
                    tokio::time::timeout(REFRESH_LIMIT, fetch_manifest_text(&client, &url, false))
                        .await
                        .unwrap_or_else(|_| Err("Tempo esgotado ao carregar o manifesto.".into()));
                if let Ok((text, _)) = &result {
                    disk.save(&url, text);
                }
                (url, result.map(|(_, manifest)| manifest))
            });
        }
        while let Some(joined) = set.join_next().await {
            let Ok((url, result)) = joined else { continue };
            let manifest = match result {
                Ok(manifest) => {
                    if let Ok(mut late) = self.late_errors.lock() {
                        late.remove(&url);
                    }
                    manifest
                }
                Err(error) => {
                    if let Ok(mut late) = self.late_errors.lock() {
                        late.insert(url, error);
                    }
                    continue;
                }
            };
            if let Ok(store) = AppStore::open(&self.dir) {
                if let Ok(all) = store.profiles() {
                    let addon_profile = all.addon_profile(all.active);
                    let _ = store.update_addon_summary(addon_profile, &url, summary_of(&manifest));
                }
            }
            let mut cache = self.cache.lock().await;
            let changed = match cache.as_mut() {
                Some(c) if c.by_url.get(&url) != Some(&manifest) => {
                    c.by_url.insert(url, manifest);
                    true
                }
                Some(_) => false,
                None => true,
            };
            drop(cache);
            if changed {
                self.invalidate();
                on_change();
            }
        }
    }

    /// Why an addon fetched in the background did not load, if it did not.
    pub fn late_error(&self, url: &str) -> Option<String> {
        self.late_errors.lock().ok()?.get(url).cloned()
    }

    /// Fetches one addon's manifest again, bypassing caches (manual "Atualizar"), and keeps it.
    pub async fn refresh_one(&self, manifest_url: &str) -> Result<AddonManifest, String> {
        let manifest = fetch_manifest(&self.client, manifest_url, true).await?;
        if let Some(c) = self.cache.lock().await.as_mut() {
            c.by_url.insert(manifest_url.to_string(), manifest.clone());
        }
        self.invalidate(); // the list is rebuilt with the new manifest on next use
        Ok(manifest)
    }

    /// Adds a manifest fetched by the install preview to the cache (no second request).
    pub async fn remember(&self, manifest: AddonManifest) {
        let mut cache = self.cache.lock().await;
        if let Some(c) = cache.as_mut() {
            c.by_url.insert(manifest.transport_url.clone(), manifest);
        }
    }

    /// Fetches manifests without holding the screen: the shell's refresher when one is installed
    /// (it reloads the screens as answers arrive), otherwise an internal task that still updates
    /// the cache and disk copy.
    fn start_background_refresh(&self, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        if let Some(refresh) = REFRESHER.get() {
            refresh(urls);
            return;
        }
        if tokio::runtime::Handle::try_current().is_ok() {
            let worker = self.clone();
            tokio::spawn(async move {
                worker.refresh_from_network(urls, || {}).await;
            });
        }
    }

    async fn build(
        &self,
        by_url: &mut HashMap<String, AddonManifest>,
    ) -> Result<LoadedAddons, String> {
        let store = AppStore::open(&self.dir).map_err(|e| e.to_string())?;
        let all = store.profiles().map_err(|e| e.to_string())?;
        let profile = all.active;
        let addon_profile = all.addon_profile(profile);
        let urls: Vec<String> = store
            .addons(addon_profile)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|a| a.enabled)
            .map(|a| a.manifest_url)
            .collect();
        let mut missing: Vec<String> = urls
            .iter()
            .filter(|u| !by_url.contains_key(*u))
            .cloned()
            .collect();
        // Fast start: addons seen before come from the disk copy at once and are re-checked in the
        // background; only addons never seen before wait for the network.
        let mut from_disk = Vec::new();
        missing.retain(|url| {
            let Some(text) = self.disk.text(url) else {
                return true;
            };
            match nuvio_core::manifest::parse_manifest(url, &text) {
                Ok(manifest) => {
                    by_url.insert(url.clone(), manifest);
                    from_disk.push(url.clone());
                    false
                }
                Err(_) => true,
            }
        });
        // With the list already usable (some addon ready, from memory or from the disk copy), the
        // addons still missing (new, or one that is not answering) are fetched in the background
        // too, instead of holding the screen; only with nothing ready at all does the list wait.
        let usable = urls.iter().any(|u| by_url.contains_key(u));
        if usable && !(from_disk.is_empty() && missing.is_empty()) {
            let mut later = from_disk;
            later.append(&mut missing);
            self.start_background_refresh(later);
        }
        // Something is ready: never hold the screen for the remaining manifests. The ones still
        // missing keep loading in the background (`refresh` above) and join on the next reload.
        // Waiting here (up to 8 s) was why Home took so long to paint even with cached addons.
        if usable {
            let manifests: Vec<AddonManifest> =
                urls.iter().filter_map(|u| by_url.get(u).cloned()).collect();
            return Ok(LoadedAddons {
                profile,
                addon_profile,
                enabled: urls.len(),
                failed: urls.len().saturating_sub(manifests.len()),
                manifests,
                errors: HashMap::new(),
            });
        }
        // Nothing ready yet (first start): the screen waits only for the first addons. As soon as
        // one has answered, the others get `FIRST_PAINT` more, and the screen never waits more than
        // `MANIFEST_LIMIT` in all. Whatever is still on its way then is not given up: the request
        // goes on in the background (up to `REFRESH_LIMIT`) and the addon joins the list when it
        // arrives (Home updates in place), already kept on disk for the next start.
        let started = std::time::Instant::now();
        let mut set = tokio::task::JoinSet::new();
        for url in missing.iter().cloned() {
            let client = self.client.clone();
            let disk = self.disk.clone();
            set.spawn(async move {
                // The screen stops waiting at `MANIFEST_LIMIT` (below); the request itself may take
                // up to `REFRESH_LIMIT` before the addon counts as not responding.
                let result =
                    tokio::time::timeout(REFRESH_LIMIT, fetch_manifest_text(&client, &url, false))
                        .await
                        .unwrap_or_else(|_| Err("Tempo esgotado ao carregar o manifesto.".into()));
                if let Ok((text, _)) = &result {
                    disk.save(&url, text); // kept at once, even if another addon is still slow
                }
                (url, result.map(|(_, manifest)| manifest))
            });
        }
        let mut errors = HashMap::new();
        let mut first_at: Option<std::time::Instant> = None;
        loop {
            let deadline = match first_at {
                Some(at) => (at + FIRST_PAINT).min(started + MANIFEST_LIMIT),
                None => started + MANIFEST_LIMIT,
            };
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let joined = match tokio::time::timeout(left, set.join_next()).await {
                Ok(Some(joined)) => joined,
                Ok(None) | Err(_) => break,
            };
            let Ok((url, result)) = joined else { continue };
            match result {
                Ok(manifest) => {
                    let _ = store.update_addon_summary(addon_profile, &url, summary_of(&manifest));
                    by_url.insert(url, manifest);
                    first_at.get_or_insert_with(std::time::Instant::now);
                }
                Err(e) => {
                    errors.insert(url, e);
                }
            }
        }
        // Still on their way: they keep loading (and are kept on disk) in the background.
        let pending: Vec<String> = missing
            .iter()
            .filter(|u| !by_url.contains_key(*u) && !errors.contains_key(*u))
            .cloned()
            .collect();
        set.abort_all();
        if !pending.is_empty() {
            self.start_background_refresh(pending);
        }
        let manifests: Vec<AddonManifest> =
            urls.iter().filter_map(|u| by_url.get(u).cloned()).collect();
        Ok(LoadedAddons {
            profile,
            addon_profile,
            enabled: urls.len(),
            failed: urls.len() - manifests.len(),
            manifests,
            errors,
        })
    }
}

/// Longest the screen waits for the addons when nothing is ready yet (first start); slower addons
/// keep loading in the background and join when they answer.
const MANIFEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);
/// With no addon ready yet, how long the others get once the first one answered.
const FIRST_PAINT: std::time::Duration = std::time::Duration::from_millis(1500);
/// How long an addon may take to answer (nobody waits for it on screen) before it counts as not
/// responding. The client's own timeouts are per read, so this also stops a server that trickles.
const REFRESH_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The manifest and its text (kept on disk for the next start).
async fn fetch_manifest_text(
    client: &AddonClient,
    url: &str,
    force: bool,
) -> Result<(String, AddonManifest), String> {
    let payload = client
        .get_text(url, force)
        .await
        .map_err(|e| describe_error(&e))?;
    let manifest =
        nuvio_core::manifest::parse_manifest(url, &payload).map_err(|e| describe_error(&e))?;
    Ok((payload.to_string(), manifest))
}

/// Loads and validates a manifest; the error says what went wrong without the URL (it may carry
/// the addon's configuration secrets). Texts follow the original's messages.
pub async fn fetch_manifest(
    client: &AddonClient,
    url: &str,
    force: bool,
) -> Result<AddonManifest, String> {
    fetch_manifest_text(client, url, force)
        .await
        .map(|(_, manifest)| manifest)
}

fn describe_error(e: &nuvio_core::CoreError) -> String {
    use nuvio_core::CoreError;
    return describe(e);

    fn describe(e: &CoreError) -> String {
        match e {
            CoreError::MissingField(field) => format!("Campo ausente no manifesto: \"{field}\""),
            CoreError::Json(_) | CoreError::InvalidPayload(_) => {
                "A resposta não é um manifesto de addon válido.".into()
            }
            CoreError::HttpStatus { status } => {
                format!("O endereço respondeu com erro HTTP {status}.")
            }
            CoreError::Network { kind } => match kind {
                nuvio_core::error::NetworkErrorKind::Timeout => {
                    "Tempo esgotado ao carregar o manifesto.".into()
                }
                nuvio_core::error::NetworkErrorKind::Connect => {
                    "Não foi possível conectar ao endereço do addon.".into()
                }
                _ => "Não foi possível carregar o manifesto.".into(),
            },
        }
    }
}

/// Stream-addon instance id, as `ManagedAddon.streamAddonInstanceId` (`addon:<id>:<manifestUrl>`).
pub fn addon_instance_id(manifest: &AddonManifest) -> String {
    format!("addon:{}:{}", manifest.id, manifest.transport_url)
}

/// `localizedMediaTypeLabel` (pt-BR strings of the original).
pub fn media_type_label(content_type: &str) -> String {
    match content_type.trim().to_lowercase().as_str() {
        "movie" => "Filmes".into(),
        "series" => "Séries".into(),
        "anime" => "Anime".into(),
        "channel" => "Canais".into(),
        "tv" => "TV".into(),
        _ => {
            let mut chars = content_type.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuvio_store::profiles::AddonSummary;
    use std::io::{Read, Write};
    use std::sync::atomic::AtomicBool;

    fn manifest(id: &str) -> String {
        format!(
            r#"{{"id":"{id}","name":"{id}","version":"1.0.0","resources":["meta"],"types":["movie"],"catalogs":[]}}"#
        )
    }

    fn serve(listener: std::net::TcpListener, gate: Arc<AtomicBool>, cached: String, fresh: String) {
        listener.set_nonblocking(true).unwrap();
        while !gate.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut request = [0u8; 2048];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let line = String::from_utf8_lossy(&request[..read]);
                    let body = if line.starts_with("GET /cached/") {
                        cached.clone()
                    } else {
                        fresh.clone()
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    }

    /// A profile with one cached manifest and one new one: the known addon paints at once and
    /// the missing addon must still be fetched in the background and join the list.
    #[tokio::test]
    async fn missing_manifest_loads_in_background_after_fast_start() {
        let dir = std::env::temp_dir().join(format!("nuvio-addons-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = AppStore::open(&dir).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let cached_url = format!("http://127.0.0.1:{port}/cached/manifest.json");
        let fresh_url = format!("http://127.0.0.1:{port}/fresh/manifest.json");
        store
            .install_addon(1, &cached_url, AddonSummary { name: "Cached".into(), ..Default::default() })
            .unwrap()
            .unwrap();
        store
            .install_addon(1, &fresh_url, AddonSummary { name: "Fresh".into(), ..Default::default() })
            .unwrap()
            .unwrap();
        let cached = manifest("cached.addon");
        let fresh = manifest("fresh.addon");
        let disk = serde_json::json!({ disk_key(&cached_url): cached.clone() }).to_string();
        std::fs::write(
            dir.join(DISK_FILE),
            nuvio_sync::crypto::protect(disk.as_bytes()).unwrap(),
        )
        .unwrap();
        let gate = Arc::new(AtomicBool::new(false));
        let server_gate = gate.clone();
        let server = std::thread::spawn(move || serve(listener, server_gate, cached, fresh));

        let ctx = AddonContext::new(AddonClient::new().unwrap(), dir.clone());
        let first = ctx.loaded().await.unwrap();
        assert_eq!(first.manifests.len(), 1, "cached addon paints first");
        assert_eq!(first.manifests[0].id, "cached.addon");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut loaded_count = None;
        while std::time::Instant::now() < deadline {
            let loaded = ctx.loaded().await.unwrap();
            if loaded.manifests.iter().any(|m| m.id == "fresh.addon") {
                loaded_count = Some(loaded.manifests.len());
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        gate.store(true, Ordering::SeqCst);
        let _ = server.join();
        assert_eq!(loaded_count, Some(2), "the new addon joins the list in the background");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

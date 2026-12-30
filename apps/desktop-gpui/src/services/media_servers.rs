//! Media servers of the open profile. Signing in, the saved connections and finding titles on them is
//! the release's own code (`nuvio-gpui-tracking`); this file shows what they have and plays it.
//! Sign-ins and prepared addresses stay between it and the playback relay.
use super::{Data, Result, err};
use nuvio_core::{
    PlayerPlaybackSnapshot,
    meta::{MetaDetails, MetaPreview},
    streams::{StreamItem, StreamSubtitle},
};
pub(crate) use nuvio_engines::servers::ServerConnectionView as ConnectionView;
use nuvio_engines::servers::{
    ServerConnection, ServerError, ServerFailure, ServerSession, ServerSignInInput,
    models::{
        ServerCapability, ServerItemRef, ServerMediaKind, ServerPlayMethod, ServerPlaybackEvent,
        ServerPlaybackEventType, ServerPlaybackRequest, ServerPlaybackSession, ServerPlaybackTarget,
        ServerPlayerCapabilities, is_same_server_origin,
    },
    provider::ServerProvider,
    relay, server_provider_by_id,
};
use nuvio_gpui_tracking::servers as release;
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    future::Future,
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::{Duration, Instant},
};

pub(crate) mod home;
pub(crate) mod plex;
pub(crate) mod silo;

const PREFIX: &str = "server_credentials.";
/// How the result of a server is told from others, and which of them it is.
const DISPLAY_SOURCE: &str = "gpui-server:";
const CANDIDATE_LIMIT: usize = 160;

#[derive(Clone, Default)]
pub struct Access {
    state: Arc<Mutex<State>>,
    download_revocation: tokio::sync::watch::Sender<()>,
}
#[derive(Default)]
struct State {
    visited: VecDeque<(String, Vec<String>)>,
    candidates: VecDeque<Choice>,
    download_leases: Vec<Weak<relay::Lease>>,
    /// The titles that rows on Home showed.
    listed: VecDeque<String>,
}
struct Choice {
    /// The `stream_type` it is shown with.
    name: String,
    media: String,
    video: String,
    target: ServerPlaybackTarget,
    media_extension: Option<String>,
    force_transcode: bool,
}
impl Choice {
    /// Badges change how a result looks, and not what it is.
    fn is(&self, row: &StreamItem) -> bool {
        row.stream_type.as_ref() == Some(&self.name)
    }
}
impl Access {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn recognizes(row: &StreamItem) -> bool {
        row.stream_type
            .as_deref()
            .is_some_and(|v| v.starts_with(DISPLAY_SOURCE))
    }
    pub fn can_play(&self, row: &StreamItem) -> bool {
        Self::recognizes(row) && self.state().candidates.iter().any(|entry| entry.is(row))
    }
    fn register(&self, meta: &MetaDetails) {
        let mut state = self.state();
        state.visited.retain(|(id, _)| id != &meta.id);
        state.visited.push_back((
            meta.id.clone(),
            meta.videos.iter().take(2500).map(|v| v.id.clone()).collect(),
        ));
        if state.visited.len() > 16 {
            state.visited.pop_front();
        }
    }
    fn visited(&self, media: &str, video: &str) -> bool {
        self.state()
            .visited
            .iter()
            .any(|(id, videos)| id == media && (id == video || videos.iter().any(|vid| vid == video)))
    }
    fn clear(&self) {
        let mut state = self.state();
        self.download_revocation.send_modify(|_| {});
        for lease in state.download_leases.iter().filter_map(Weak::upgrade) {
            lease.revoke();
        }
        *state = State::default();
    }
}

/// What the settings show of the profile's servers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Servers {
    pub(crate) connections: Vec<ConnectionView>,
    pub(crate) failures: HashMap<String, ServerFailure>,
}
#[cfg(test)]
pub struct Shelf {
    pub titles: Vec<MetaPreview>,
}
/// What a server found of one kind.
pub struct SearchSection {
    pub connection: String,
    pub name: String,
    pub kind: ServerMediaKind,
    pub items: Vec<MetaPreview>,
}

fn text(raw: &str, secret: &str) -> String {
    let stripped = nuvio_engines::usenet::urls::redact_urls(raw);
    let known = if secret.is_empty() {
        stripped
    } else {
        stripped.replace(secret, "[hidden]")
    };
    known
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .take(4096)
        .collect()
}
fn connection_key(profile: i32) -> String {
    format!("profile.{profile}.connections")
}
/// What the app says about a failure, in English and as `ServerMessages.kt` names it.
const FAILURES: [(ServerFailure, &str, &str); 7] = [
    (
        ServerFailure::AuthRequired,
        "The server requires a new sign-in.",
        "servers_failure_auth",
    ),
    (
        ServerFailure::Forbidden,
        "This server account does not allow that operation.",
        "servers_error_forbidden",
    ),
    (
        ServerFailure::NotFound,
        "The requested server source does not exist.",
        "servers_failure_not_found",
    ),
    (
        ServerFailure::Unreachable,
        "Could not reach the configured server. Check its address.",
        "servers_failure_unreachable",
    ),
    (
        ServerFailure::Unsupported,
        "This server version or playback mode is not supported.",
        "servers_failure_unsupported",
    ),
    (
        ServerFailure::Incomplete,
        "The server's library is still being checked.",
        "servers_failure_incomplete",
    ),
    (
        ServerFailure::RemotePlaybackBlocked,
        "Plex does not allow playback from this server away from its network.",
        "servers_failure_remote_playback",
    ),
];
fn safe_error(error: ServerError) -> String {
    let known = FAILURES.iter().find(|(failure, ..)| *failure == error.failure());
    known
        .map_or("The server could not complete the request.", |(_, words, _)| {
            words
        })
        .into()
}
/// The key of the text that says the same as this error of a server.
pub(crate) fn failure_key(error: &str) -> &'static str {
    let known = FAILURES.iter().find(|(_, words, _)| *words == error);
    known.map_or("servers_error_failed", |(.., key)| key)
}
/// `ServerFailure.message()`.
pub(crate) fn message_key(failure: ServerFailure) -> &'static str {
    let known = FAILURES.iter().find(|(known, ..)| *known == failure);
    known.map_or("servers_error_failed", |(.., key)| key)
}
/// The failure a command of the release answered with, or none for a request that was given up.
pub(crate) fn failure(code: &str) -> Option<ServerFailure> {
    if code == nuvio_gpui_tracking::SERVER_REQUEST_CANCELLED {
        return None;
    }
    let known = serde_json::from_value(serde_json::Value::String(code.into()));
    Some(known.unwrap_or(ServerFailure::Failed))
}
fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}
fn provider_name(id: &str) -> &'static str {
    server_provider_by_id(id).map_or("Media server", |provider| provider.display_name)
}

/// The saved servers.
impl Data {
    /// The servers of this profile were exchanged with the account before.
    pub(super) fn servers_exchanged(&self) -> Result<bool> {
        let key = format!("{PREFIX}profile.{}.sync", self.profile);
        Ok(self.db.get_setting(&key).map_err(err)?.is_some())
    }
    pub(super) fn server_records(&self) -> Result<Vec<ServerConnection>> {
        self.db
            .get_setting(&format!("{PREFIX}{}", connection_key(self.profile)))
            .map_err(err)?
            .map(|raw| serde_json::from_str(&raw).map_err(|_| "Saved servers could not be decoded.".into()))
            .transpose()
            .map(Option::unwrap_or_default)
    }
    pub(crate) async fn media_servers(&self) -> Result<Servers> {
        let saved = release::servers_list(self.tracking().api()).await?;
        Ok(Servers {
            connections: saved.connections,
            failures: saved.failures,
        })
    }
    /// `servers_sign_in`. The error is a code ([`failure`]).
    pub(crate) async fn connect_media_server(
        &self,
        provider: &str,
        address: &str,
        username: &str,
        password: &str,
    ) -> Result<ConnectionView> {
        let input = ServerSignInInput {
            provider_id: provider.into(),
            address: address.trim().into(),
            username: Some(username.trim().into()),
            password: Some(password.into()),
            token: None,
            server_name: None,
            remote_server_id: None,
        };
        let connection = release::servers_sign_in(self.tracking().api(), input).await?;
        self.engines.servers.clear();
        Ok(connection)
    }
    pub(crate) async fn change_media_server(&self, patch: release::ServerUpdatePatch) -> Result<()> {
        release::servers_update(self.tracking().api(), patch).await?;
        self.engines.servers.clear();
        Ok(())
    }
    pub(crate) async fn set_media_server_library(
        &self,
        id: &str,
        library: &str,
        selected: bool,
    ) -> Result<()> {
        let api = self.tracking().api();
        release::servers_set_library_selected(api, id.into(), library.into(), selected).await?;
        self.engines.servers.clear();
        Ok(())
    }
    /// The error is a code ([`failure`]).
    pub(crate) async fn refresh_media_server(&self, id: &str) -> Result<()> {
        release::servers_refresh_libraries(self.tracking().api(), id.into()).await?;
        self.engines.servers.clear();
        Ok(())
    }
    pub(crate) async fn remove_media_server(&self, id: &str) -> Result<()> {
        release::servers_remove(self.tracking().api(), id.into()).await?;
        self.engines.servers.clear();
        Ok(())
    }

    /// Runs `ask` with a server the profile is signed in to, and tells how it is signed in.
    async fn on_server<T, F, Fut>(&self, id: &str, ask: F) -> Result<(T, ServerSession)>
    where
        T: Send,
        F: Fn(Arc<dyn ServerProvider>, ServerSession) -> Fut + Send + Sync,
        Fut: Future<Output = std::result::Result<T, ServerError>> + Send,
    {
        if !self.db.provider_credentials_available() {
            return Err("Unlock the operating system credential store to use media servers.".into());
        }
        let ask = &ask;
        let asked = self.tracking().ask_server(id, |api, session| {
            let used = session.clone();
            async move { Ok((ask(api, session).await?, used)) }
        });
        asked.await.map_err(safe_error)
    }
}

/// Their titles.
impl Data {
    pub async fn search_media_servers(&self, query: &str) -> Result<(Vec<SearchSection>, usize)> {
        use futures::{StreamExt, stream};
        let query = query.trim();
        if query.encode_utf16().count() < 2 {
            return Ok((Vec::new(), 0));
        }
        let targets = self
            .server_records()?
            .into_iter()
            .filter(|server| server.enabled)
            .flat_map(|server| {
                [ServerMediaKind::Movie, ServerMediaKind::Series]
                    .into_iter()
                    .filter(|kind| !server.selected_libraries_for(*kind).is_empty())
                    .map(|kind| (server.id.clone(), kind))
                    .collect::<Vec<_>>()
            });
        let mut results = stream::iter(targets.map(|(id, kind)| async move {
            let found = self.on_server(&id, |api, session| async move {
                let libraries = session.connection.selected_libraries_for(kind);
                if libraries.is_empty() || !api.supports(ServerCapability::Search) {
                    return Ok(Vec::new());
                }
                api.search(&session, kind, &libraries, query, 30).await
            });
            let (titles, session) = found.await?;
            let manifests = self.manifests_for(&session)?;
            let mut ids = std::collections::HashSet::new();
            let items = titles
                .into_iter()
                .take(30)
                .filter_map(|title| {
                    let row = &title.preview;
                    if row.kind != kind.content_type()
                        || row.id.contains(&session.token)
                        || !ids.insert(row.id.clone())
                    {
                        return None;
                    }
                    home::preview(title, &session, &manifests)
                })
                .collect::<Vec<_>>();
            self.list_server_titles(&items);
            let section: Result<_> = Ok((!items.is_empty()).then(|| SearchSection {
                connection: id,
                name: text(&session.connection.name, &session.token),
                kind,
                items,
            }));
            section
        }))
        .buffered(4);
        let mut sections = Vec::new();
        let mut failures = 0;
        while let Some(section) = results.next().await {
            match section {
                Ok(Some(section)) => sections.push(section),
                Ok(None) => {}
                Err(_) => failures += 1,
            }
        }
        Ok((sections, failures))
    }

    /// The first titles of a library, for the tests that open one.
    #[cfg(test)]
    pub async fn server_shelf(&self, id: &str, library: &str, offset: usize) -> Result<Shelf> {
        let listed = self.on_server(id, |api, session| async move {
            let chosen =
                |known: &&nuvio_engines::servers::ServerLibrary| known.id == library && known.selected;
            let library = session.connection.libraries.iter().find(chosen);
            let library = library.ok_or(ServerError::Failure(ServerFailure::NotFound))?;
            api.library_page(&session, library, offset, 48).await
        });
        let titles = listed.await?.0.items.into_iter().map(|title| title.preview);
        Ok(Shelf {
            titles: titles.collect(),
        })
    }

    pub async fn media_server_details(&self, id: &str, item: &str) -> Result<MetaDetails> {
        let asked = self.on_server(
            id,
            |api, session| async move { api.details(&session, item).await },
        );
        let (mut result, session) = asked.await?;
        let meta = &mut result.meta;
        if ServerItemRef::parse(Some(&meta.id)).is_none_or(|r| r.connection_id != id || r.item_id != item) {
            return Err("The server returned a different item than requested.".into());
        }
        meta.name = text(&meta.name, &session.token);
        meta.description = meta.description.take().map(|s| text(&s, &session.token));
        meta.poster = home::picture(meta.poster.take(), &session);
        meta.background = home::picture(meta.background.take(), &session);
        meta.logo = home::picture(meta.logo.take(), &session);
        meta.website = None;
        meta.links.clear();
        meta.trailers.clear();
        meta.more_like_this.clear();
        meta.collection_items.clear();
        meta.season_posters.clear();
        meta.cast.clear();
        meta.videos
            .retain(|v| ServerItemRef::parse(Some(&v.id)).is_some_and(|r| r.connection_id == id));
        for v in &mut meta.videos {
            v.title = text(&v.title, &session.token);
            v.overview = v.overview.take().map(|s| text(&s, &session.token));
            v.thumbnail = home::picture(v.thumbnail.take(), &session);
            v.season_poster = None;
            v.streams.clear();
        }
        if meta.imdb_id.is_none() {
            meta.imdb_id.clone_from(&result.external_ids.imdb);
        }
        self.engines.servers.register(meta);
        self.tracking().import_server_state(&result);
        Ok(result.meta)
    }

    /// The results of a title that is on a server itself.
    pub async fn media_server_streams(&self, meta: &MetaDetails, video: &str) -> Result<Vec<StreamItem>> {
        if !self.engines.servers.visited(&meta.id, video) {
            return Err("Open the item from its media server library first.".into());
        }
        let item = ServerItemRef::parse(Some(video)).ok_or("Invalid media server item.")?;
        let parent = ServerItemRef::parse(Some(&meta.id)).ok_or("Invalid media server title.")?;
        if parent.connection_id != item.connection_id {
            return Err("Mixed server selections are not permitted.".into());
        }
        let source = format!("server:{}", item.connection_id);
        self.server_results(meta, video, &source, (None, None), false)
            .await
    }

    /// `streamsForAddon`: what one server can play of a title, its own or an addon's.
    pub(super) async fn server_results(
        &self,
        meta: &MetaDetails,
        video: &str,
        source: &str,
        numbers: (Option<i32>, Option<i32>),
        force: bool,
    ) -> Result<Vec<StreamItem>> {
        if !self.db.provider_credentials_available() {
            return Err("Unlock the operating system credential store to use media servers.".into());
        }
        let tracking = self.tracking();
        let found = tracking.server_streams(&meta.kind, video, source, numbers, force);
        let found = found.await.map_err(safe_error)?;
        let mut state = self.engines.servers.state();
        let server = source.trim_start_matches("server:");
        state.candidates.retain(|known| {
            known.media != meta.id || known.video != video || known.target.item.connection_id != server
        });
        let shown = found.into_iter().take(CANDIDATE_LIMIT).filter_map(|mut row| {
            let target = row.server_target.clone()?;
            let name = format!("{DISPLAY_SOURCE}{}", uuid::Uuid::new_v4());
            row.stream_type = Some(name.clone());
            while state.candidates.len() >= CANDIDATE_LIMIT {
                state.candidates.pop_front();
            }
            state.candidates.push_back(Choice {
                name,
                media: meta.id.clone(),
                video: video.into(),
                media_extension: row.behavior_hints.filename.as_deref().and_then(media_extension),
                force_transcode: false,
                target: ServerPlaybackTarget {
                    item: ServerItemRef {
                        connection_id: target.item.connection_id,
                        item_id: target.item.item_id,
                    },
                    media_source_id: target.media_source_id,
                },
            });
            Some(row)
        });
        Ok(shown.collect())
    }

    /// What a result stands for, if it is the one of this title.
    fn chosen(
        &self,
        row: &StreamItem,
        media: &str,
        video: &str,
    ) -> Result<(ServerPlaybackTarget, Option<String>)> {
        let state = self.engines.servers.state();
        let mut known = state.candidates.iter();
        let known = known.find(|known| known.is(row) && known.media == media && known.video == video);
        let known = known.ok_or("Choose a current source from this media server first.")?;
        Ok((known.target.clone(), known.media_extension.clone()))
    }

    fn take_playback_choice(
        &self,
        row: &StreamItem,
        media: &str,
        video: &str,
    ) -> Result<(ServerPlaybackTarget, bool)> {
        let mut state = self.engines.servers.state();
        let known = state
            .candidates
            .iter_mut()
            .find(|known| known.is(row) && known.media == media && known.video == video)
            .ok_or("Choose a current source from this media server first.")?;
        let force_transcode = std::mem::take(&mut known.force_transcode);
        Ok((known.target.clone(), force_transcode))
    }

    /// Marks this candidate row so its next preparation asks the media server to transcode.
    pub(crate) fn request_server_transcode(&self, row: &StreamItem) -> bool {
        let mut state = self.engines.servers.state();
        let Some(known) = state.candidates.iter_mut().find(|known| known.is(row)) else {
            return false;
        };
        known.force_transcode = true;
        true
    }

    pub async fn prepare_server_download(
        &self,
        row: &StreamItem,
        media: &str,
        video: &str,
    ) -> Result<OriginalDownload> {
        if row.behavior_hints.clear_keys.is_some() {
            return Err("Protected streams cannot be downloaded.".into());
        }
        let access = &self.engines.servers;
        let revoked = access.download_revocation.subscribe();
        let (target, extension) = self.chosen(row, media, video)?;
        let server = target.item.connection_id.clone();
        let asked = self.on_server(&server, |api, session| {
            let target = target.clone();
            async move { api.download(&session, target).await }
        });
        let (download, session) = asked.await?;
        let lease = Arc::new(
            relay::open_original_download(&session.connection.address, server.clone(), &download)
                .await
                .map_err(|_| "The server's original file could not be opened safely.")?,
        );
        let mut state = access.state();
        if revoked.has_changed().unwrap_or(true) {
            return Err("The media server changed. Choose a new stream.".into());
        }
        state.download_leases.retain(|entry| entry.strong_count() > 0);
        state.download_leases.push(Arc::downgrade(&lease));
        Ok(OriginalDownload {
            lease,
            revoked,
            extension,
        })
    }

    /// `newerResumePositionMs`: how far this was watched on the server, when that was after
    /// `saved_at`. It is not waited for long.
    pub(super) async fn newer_server_position(
        &self,
        row: &StreamItem,
        media: &str,
        video: &str,
        saved_at: Option<i64>,
    ) -> Option<i64> {
        const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);
        let (target, _) = self.chosen(row, media, video).ok()?;
        let asked = self.on_server(&target.item.connection_id, |api, session| {
            let item = target.item.item_id.clone();
            async move { api.details(&session, &item).await }
        });
        let (details, _) = tokio::time::timeout(PATIENCE, asked).await.ok()?.ok()?;
        let state = details.user_states.into_iter().next()?;
        let there = !state.played && state.position_ms > 0 && state.duration_ms > 0;
        let played = state.last_played_epoch_ms.filter(|_| there)?;
        saved_at
            .is_none_or(|saved| saved < played)
            .then_some(state.position_ms)
    }

    pub async fn prepare_media_server(
        &self,
        row: &StreamItem,
        media: &str,
        video: &str,
    ) -> Result<ServerPlayback> {
        let (target, force_transcode) = self.take_playback_choice(row, media, video)?;
        let capabilities = ServerPlayerCapabilities {
            direct_play_all: !force_transcode,
            allow_direct_play: !force_transcode,
        };
        let request = ServerPlaybackRequest {
            target: target.clone(),
            capabilities,
            audio_stream_index: None,
            subtitle_stream_index: None,
        };
        let asked = self.on_server(&target.item.connection_id, |api, session| {
            let request = request.clone();
            async move {
                let supports_transcoding = api.supports(ServerCapability::Transcoding);
                let playback = api.prepare_playback(&session, request).await?;
                Ok((playback, supports_transcoding))
            }
        });
        let ((mut playback, supports_transcoding), session) = asked.await?;
        if playback.target.item != target.item {
            return Err("The server returned a different playback item.".into());
        }
        let source = target.media_source_id.as_ref();
        if source.is_some_and(|id| id != &playback.media_source_id) {
            return Err("The selected media server source changed. Reload the title's streams.".into());
        }
        let lease = relay::open(&session.connection.address, &playback)
            .await
            .map_err(err)?;
        // Scrub raw tokenized URLs and auth headers before retaining report metadata.
        playback.url.clear();
        playback.headers.clear();
        playback.subtitles.clear();
        Ok(ServerPlayback {
            lease,
            playback,
            supports_transcoding,
        })
    }

    pub(crate) async fn report_server_playback(
        &self,
        playback: &ServerPlaybackSession,
        event: ServerPlaybackEvent,
    ) -> Result<()> {
        const REPORT_PATIENCE: Duration = Duration::from_secs(5);
        let asked = self.on_server(&playback.target.item.connection_id, |api, session| {
            let playback = playback.clone();
            async move { api.report(&session, &playback, event).await }
        });
        tokio::time::timeout(REPORT_PATIENCE, asked)
            .await
            .map_err(|_| "Timed out reporting playback to media server.".to_owned())?
            .map(|((), _)| ())
    }

    /// Spawns an ordered playback reporter that emits Start/Progress/Pause/Resume/Stop events.
    pub(crate) fn watch_server_playback(&self, server: ServerPlayback) -> ServerWatcher {
        let ServerPlayback {
            lease,
            playback,
            supports_transcoding,
        } = server;
        let subtitles = lease.subtitles().to_vec();
        let connection_id = lease.connection_id().to_owned();
        let play_method = playback.play_method;
        let transcoding = play_method != ServerPlayMethod::DirectPlay;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let data = self.clone();
        let work = tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                let _ = data.report_server_playback(&playback, event).await;
            }
        });
        ServerWatcher {
            lease: Some(lease),
            connection_id,
            subtitles,
            supports_transcoding,
            play_method,
            monitor: Arc::new(Mutex::new(ServerMonitor::new(transcoding))),
            last_snapshot: Arc::new(Mutex::new((0, false))),
            events: Some(tx),
            work: Some(work),
        }
    }
}

/// Prepared loopback media server stream paired with sanitized session metadata for lifecycle reporting.
pub struct ServerPlayback {
    pub lease: relay::Lease,
    playback: ServerPlaybackSession,
    supports_transcoding: bool,
}

impl ServerPlayback {
    pub fn url(&self) -> &str {
        self.lease.url()
    }

    #[cfg(test)]
    pub fn play_method(&self) -> ServerPlayMethod {
        self.playback.play_method
    }

    #[cfg(test)]
    pub fn can_fallback_to_transcode(&self) -> bool {
        self.supports_transcoding && self.playback.play_method == ServerPlayMethod::DirectPlay
    }
}

impl fmt::Debug for ServerPlayback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerPlayback")
            .field("url", &self.lease.url())
            .field("play_method", &self.playback.play_method)
            .field("supports_transcoding", &self.supports_transcoding)
            .finish()
    }
}

const SERVER_PROGRESS_INTERVAL: Duration = Duration::from_secs(15);
const SERVER_SEEK_THRESHOLD_MS: i64 = 5_000;
const SERVER_SEEK_MIN_GAP: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
struct ServerMonitor {
    started: bool,
    paused: bool,
    stopped: bool,
    transcoding: bool,
    last_report_at: Option<Instant>,
    last_position_ms: i64,
}

impl ServerMonitor {
    fn new(transcoding: bool) -> Self {
        Self {
            transcoding,
            ..Self::default()
        }
    }

    fn observe(&mut self, p: &PlayerPlaybackSnapshot, shown: bool, at: Instant) -> Option<ServerPlaybackEvent> {
        if self.stopped || !shown {
            return None;
        }
        let pos = p.position_ms.max(0);
        if p.ended {
            self.stopped = true;
            return (self.started || self.transcoding).then_some(ServerPlaybackEvent {
                event_type: ServerPlaybackEventType::Stop,
                position_ms: if self.started { p.reached_ms().max(pos) } else { 0 },
                is_paused: p.paused,
            });
        }
        if !self.started {
            self.started = true;
            self.paused = p.paused;
            self.last_report_at = Some(at);
            self.last_position_ms = pos;
            return Some(ServerPlaybackEvent {
                event_type: ServerPlaybackEventType::Start,
                position_ms: pos,
                is_paused: p.paused,
            });
        }
        if p.paused != self.paused {
            self.paused = p.paused;
            self.last_report_at = Some(at);
            self.last_position_ms = pos;
            return Some(ServerPlaybackEvent {
                event_type: if p.paused {
                    ServerPlaybackEventType::Pause
                } else {
                    ServerPlaybackEventType::Resume
                },
                position_ms: pos,
                is_paused: p.paused,
            });
        }
        let elapsed = self
            .last_report_at
            .map_or(SERVER_PROGRESS_INTERVAL, |last| at.saturating_duration_since(last));
        let jumped = (pos - self.last_position_ms).abs() >= SERVER_SEEK_THRESHOLD_MS && elapsed >= SERVER_SEEK_MIN_GAP;
        if elapsed >= SERVER_PROGRESS_INTERVAL || jumped {
            self.last_report_at = Some(at);
            self.last_position_ms = pos;
            return Some(ServerPlaybackEvent {
                event_type: ServerPlaybackEventType::Progress,
                position_ms: pos,
                is_paused: p.paused,
            });
        }
        None
    }

    fn close(&mut self, pos_ms: i64, paused: bool) -> Option<ServerPlaybackEvent> {
        if self.stopped {
            return None;
        }
        self.stopped = true;
        (self.started || self.transcoding).then_some(ServerPlaybackEvent {
            event_type: ServerPlaybackEventType::Stop,
            position_ms: if self.started { pos_ms.max(0) } else { 0 },
            is_paused: paused,
        })
    }
}

/// Active media server session watcher used during GPUI playback.
pub(crate) struct ServerWatcher {
    lease: Option<relay::Lease>,
    connection_id: String,
    subtitles: Vec<StreamSubtitle>,
    supports_transcoding: bool,
    play_method: ServerPlayMethod,
    monitor: Arc<Mutex<ServerMonitor>>,
    last_snapshot: Arc<Mutex<(i64, bool)>>,
    events: Option<tokio::sync::mpsc::UnboundedSender<ServerPlaybackEvent>>,
    work: Option<tokio::task::JoinHandle<()>>,
}

impl ServerWatcher {
    pub(crate) fn connection_id(&self) -> &str {
        &self.connection_id
    }

    #[cfg(test)]
    pub(crate) fn url(&self) -> &str {
        self.lease.as_ref().map_or("", relay::Lease::url)
    }

    pub(crate) fn subtitles(&self) -> &[StreamSubtitle] {
        &self.subtitles
    }

    pub(crate) fn can_fallback_to_transcode(&self) -> bool {
        self.supports_transcoding && self.play_method == ServerPlayMethod::DirectPlay
    }

    pub(crate) fn observe(&self, p: &PlayerPlaybackSnapshot, shown: bool, closing: bool) {
        if shown {
            *self
                .last_snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = (p.position_ms.max(0), p.paused);
        }
        let mut monitor = self
            .monitor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(event) = monitor.observe(p, shown, Instant::now())
            && let Some(tx) = &self.events
        {
            let _ = tx.send(event);
        }
        if closing {
            let (pos, paused) = *self
                .last_snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(stop) = monitor.close(pos, paused)
                && let Some(tx) = &self.events
            {
                let _ = tx.send(stop);
            }
        }
    }

    fn send_stop(&mut self) {
        let Some(tx) = &self.events else { return };
        let (pos, paused) = *self
            .last_snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut monitor = self
            .monitor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(stop) = monitor.close(pos, paused) {
            let _ = tx.send(stop);
        }
    }

    /// Stops streaming upstream media immediately and flushes queued server lifecycle reports.
    pub(crate) fn finish(mut self) -> tokio::task::JoinHandle<()> {
        drop(self.lease.take());
        self.send_stop();
        drop(self.events.take());
        self.work.take().unwrap_or_else(|| tokio::spawn(async {}))
    }
}

impl Drop for ServerWatcher {
    fn drop(&mut self) {
        self.send_stop();
        drop(self.events.take());
    }
}

fn media_extension(file: &str) -> Option<String> {
    const VIDEO: [&str; 10] = [
        "mkv", "webm", "mp4", "mpeg", "mpg", "avi", "mov", "m4v", "ts", "m2ts",
    ];
    nuvio_core::downloads::extension_from_url(file).filter(|ext| VIDEO.contains(&ext.as_str()))
}

/// Ephemeral capability and scoped revocation signal; no signed route or headers persist.
#[derive(Clone)]
pub struct OriginalDownload {
    pub lease: Arc<relay::Lease>,
    pub revoked: tokio::sync::watch::Receiver<()>,
    pub extension: Option<String>,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nuvio_engines::servers::JELLYFIN_ID;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Duration,
    };

    const TOKEN: &str = "generated-server-fixture";
    /// The release keeps one repository of servers in memory, for the profile that is open. Tests
    /// that ask a server take turns with it.
    pub(crate) static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    impl Data {
        /// Saves servers as if they had been signed in to.
        pub(crate) fn seed_servers(&self, rows: &[ServerConnection], token: &str) {
            let set = |key: &str, value: &str| self.db.set_setting(&format!("{PREFIX}{key}"), value).unwrap();
            for row in rows {
                set(&format!("credential.{}", row.credential_ref), token);
            }
            set(
                &connection_key(self.profile),
                &serde_json::to_string(rows).unwrap(),
            );
        }
    }
    #[cfg(all(feature = "offscreen-fixtures", target_os = "linux"))]
    pub(crate) fn seed_saved_player_fixture(data: &Data, provider: &str, base: &str, token: &str) {
        let local = url::Url::parse(base).unwrap();
        assert!(
            local
                .host_str()
                .and_then(|host| host.parse::<std::net::IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback())
        );
        let credential_ref = format!("fixture-{provider}-key");
        let server = ServerConnection {
            id: format!("fixture-{provider}"),
            provider_id: provider.into(),
            name: format!("Saved {provider} fixture"),
            address: base.into(),
            remote_server_id: format!("fixture-{provider}-remote"),
            remote_user_id: "fixture-user".into(),
            user_name: "Synthetic account".into(),
            credential_ref,
            enabled: true,
            use_catalog_metadata: false,
            import_watch_state: false,
            libraries: vec![nuvio_engines::servers::ServerLibrary {
                id: "1".into(),
                name: "Fixture Movies".into(),
                kind: ServerMediaKind::Movie,
                selected: true,
            }],
        };
        let mut rows = data.server_records().unwrap();
        data.seed_servers(std::slice::from_ref(&server), token);
        rows.push(server);
        let rows = serde_json::to_string(&rows).unwrap();
        let key = format!("{PREFIX}{}", connection_key(data.profile));
        data.db.set_setting(&key, &rows).unwrap();
        data.tracking().servers_changed();
    }

    pub(crate) struct Fixture {
        pub(crate) base: String,
        end: Arc<AtomicBool>,
        media_hits: Arc<AtomicUsize>,
        download_hits: Arc<AtomicUsize>,
        pub(crate) search_hits: Arc<AtomicUsize>,
        worker: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.end.store(true, Ordering::Relaxed);
            if let Some(worker) = self.worker.take() {
                worker.join().unwrap()
            }
        }
    }
    impl Fixture {
        pub(crate) fn serve(media: Vec<u8>) -> Self {
            let socket = TcpListener::bind("127.0.0.1:0").unwrap();
            socket.set_nonblocking(true).unwrap();
            let base = format!("http://{}", socket.local_addr().unwrap());
            let end = Arc::new(AtomicBool::new(false));
            let finished = end.clone();
            let media_hits = Arc::new(AtomicUsize::new(0));
            let hit = media_hits.clone();
            let download_hits = Arc::new(AtomicUsize::new(0));
            let downloaded = download_hits.clone();
            let search_hits = Arc::new(AtomicUsize::new(0));
            let searched = search_hits.clone();
            let worker = std::thread::spawn(move || {
                let item = json!({"Id":"fixture-movie","Name":"Native server fixture","Type":"Movie","ProductionYear":2026,"Overview":"Local synthetic media","RunTimeTicks":72_000_000_000_i64,
                    "UserData":{"PlaybackPositionTicks":3_000_000_000_i64,"Played":false,"LastPlayedDate":"2026-12-20T10:00:00.0000000Z"},
                    "MediaSources":[{"Id":"fixture-source","Name":"Generated media","Path":"/synthetic/fixture.mp4","Container":"mp4","SupportsDirectPlay":true,"SupportsDirectStream":true,"MediaStreams":[]}]});
                while !finished.load(Ordering::Relaxed) {
                    let Ok((mut stream, _)) = socket.accept() else {
                        std::thread::sleep(Duration::from_millis(4));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or_default() == 0 {
                        continue;
                    }
                    let mut request = line.split_whitespace();
                    let verb = request.next().unwrap();
                    let head = verb == "HEAD";
                    let target =
                        url::Url::parse(&format!("http://fixture.invalid{}", request.next().unwrap()))
                            .unwrap();
                    let path = target.path();
                    let mut auth = target
                        .query_pairs()
                        .any(|(key, value)| key.eq_ignore_ascii_case("api_key") && value == TOKEN);
                    let mut range = None::<(usize, Option<usize>)>;
                    let mut length = 0usize;
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or_default() == 0 || header.trim().is_empty()
                        {
                            break;
                        }
                        if let Some(value) = header
                            .strip_prefix("authorization:")
                            .or_else(|| header.strip_prefix("Authorization:"))
                        {
                            auth |= value.contains(TOKEN)
                        }
                        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap();
                        }
                        if let Some((first, last)) = header
                            .to_ascii_lowercase()
                            .strip_prefix("range: bytes=")
                            .and_then(|r| r.trim().split_once('-'))
                            && let Ok(first) = first.parse()
                        {
                            range = Some((first, last.parse().ok()));
                        }
                    }
                    let mut received = vec![0; length];
                    reader.read_exact(&mut received).unwrap();
                    if (path == "/Videos/fixture-movie/stream" || path == "/Items/fixture-source/Download")
                        && auth
                    {
                        if path == "/Items/fixture-source/Download" {
                            downloaded.fetch_add(1, Ordering::Relaxed);
                        } else {
                            hit.fetch_add(1, Ordering::Relaxed);
                        }
                        let (start, end) = range.map_or((0, media.len() - 1), |(a, b)| {
                            (a, b.unwrap_or(media.len() - 1).min(media.len() - 1))
                        });
                        if start >= media.len() || end < start {
                            let _ = write!(
                                stream,
                                "HTTP/1.1 416 Range not satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            continue;
                        }
                        let status = if range.is_some() {
                            "206 Partial Content"
                        } else {
                            "200 OK"
                        };
                        let extra = if range.is_some() {
                            format!("Content-Range: bytes {start}-{end}/{}\r\n", media.len())
                        } else {
                            String::new()
                        };
                        let payload = &media[start..=end];
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{extra}Connection: close\r\n\r\n",
                            payload.len()
                        );
                        if !head {
                            let _ = stream.write_all(payload);
                        }
                        continue;
                    }
                    let body = if path == "/System/Info/Public" {
                        Some(
                            json!({"ServerName":"Generated Jellyfin","Version":"10.10.0","ProductName":"Jellyfin","Id":"fixture-server"}),
                        )
                    } else if path == "/Users/AuthenticateByName" {
                        let input: serde_json::Value = serde_json::from_slice(&received).unwrap();
                        (input["Username"]=="fixture-user" && input["Pw"]=="local-password").then(||json!({"User":{"Id":"fixture-user-id","Name":"Local user"},"AccessToken":TOKEN,"ServerId":"fixture-server"}))
                    } else if auth {
                        match path {
                            "/UserViews" => Some(
                                json!({"Items":[{"Id":"fixture-library","Name":"Generated Movies","Type":"CollectionFolder","CollectionType":"movies"}]}),
                            ),
                            "/Items" => {
                                let terms = target
                                    .query_pairs()
                                    .find(|(k, _)| k.eq_ignore_ascii_case("searchTerm"));
                                if let Some((_, query)) = terms {
                                    assert!(
                                        target
                                            .query_pairs()
                                            .any(|(k, v)| k.eq_ignore_ascii_case("parentId")
                                                && v == "fixture-library")
                                    );
                                    searched.fetch_add(1, Ordering::Relaxed);
                                    if query == "delayed title" {
                                        std::thread::sleep(Duration::from_millis(220));
                                    }
                                    if !matches!(query.as_ref(), "private movie" | "delayed title") {
                                        Some(json!({"Items":[],"TotalRecordCount":0}))
                                    } else {
                                        let mut found = item.clone();
                                        found["Name"] = json!(format!("Native server fixture {TOKEN}"));
                                        Some(json!({"Items":[found],"TotalRecordCount":1}))
                                    }
                                } else {
                                    Some(json!({"Items":[item],"TotalRecordCount":1}))
                                }
                            }
                            "/Items/fixture-movie" => Some(item.clone()),
                            "/Items/fixture-movie/PlaybackInfo" => Some(
                                json!({"MediaSources":item["MediaSources"],"PlaySessionId":"fixture-playback"}),
                            ),
                            "/Sessions/Playing"
                            | "/Sessions/Playing/Progress"
                            | "/Sessions/Playing/Stopped" => Some(json!({})),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let status = if body.is_some() {
                        "200 OK"
                    } else {
                        "401 Unauthorized"
                    };
                    let body = body.unwrap_or_default().to_string();
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Self {
                base,
                end,
                media_hits,
                download_hits,
                search_hits,
                worker: Some(worker),
            }
        }
    }

    #[tokio::test]
    async fn private_server_search_respects_selected_profile_and_libraries() {
        let _turn = TURN.lock().await;
        let fixture = Fixture::serve(Vec::new());
        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let data = Data::new(db.clone(), 3, 3).unwrap();
        let other_profile = Data::new(db, 4, 4).unwrap();
        let list = [data
            .connect_media_server(JELLYFIN_ID, &fixture.base, "fixture-user", "local-password")
            .await
            .unwrap()];
        let (sections, failed) = data.search_media_servers("private movie").await.unwrap();
        assert_eq!(failed, 0);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].kind, ServerMediaKind::Movie);
        assert_eq!(sections[0].items.len(), 1);
        let hit = &sections[0].items[0];
        assert!(!hit.name.contains(TOKEN) && hit.name.contains("[hidden]"));
        // Pictures are the server's own, and nothing says how to sign in to it.
        let pictures = [&hit.poster, &hit.banner, &hit.logo];
        assert!(pictures.into_iter().flatten().all(|url| url.starts_with(&fixture.base)));
        let told = [&hit.poster, &hit.banner, &hit.logo, &hit.description];
        assert!(told.into_iter().flatten().all(|text| !text.contains(TOKEN)));
        assert!(data.engines.servers.lists(&hit.id));
        assert_eq!(
            ServerItemRef::parse(Some(&hit.id)).unwrap().item_id,
            "fixture-movie"
        );
        assert_eq!(fixture.search_hits.load(Ordering::Relaxed), 1);
        assert!(
            other_profile
                .search_media_servers("private movie")
                .await
                .unwrap()
                .0
                .is_empty()
        );
        assert!(other_profile.search_history().unwrap().is_empty());
        assert_eq!(fixture.search_hits.load(Ordering::Relaxed), 1);
        data.set_media_server_library(&list[0].id, &list[0].libraries[0].id, false)
            .await
            .unwrap();
        assert!(
            data.search_media_servers("private movie")
                .await
                .unwrap()
                .0
                .is_empty()
        );
        assert_eq!(fixture.search_hits.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn a_later_place_on_the_server_is_where_it_goes_on() {
        let _turn = TURN.lock().await;
        let fixture = Fixture::serve(Vec::new());
        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let data = Data::new(db, 3, 3).unwrap();
        data.connect_media_server(JELLYFIN_ID, &fixture.base, "fixture-user", "local-password")
            .await
            .unwrap();
        let (sections, _) = data.search_media_servers("private movie").await.unwrap();
        let id = &sections[0].items[0].id;
        let title = Arc::new(data.meta("movie", id).await.unwrap());
        let (rows, _) = data.streams(&title, &title.id).await.unwrap();
        let row = rows.iter().find(|row| Access::recognizes(row)).unwrap();
        // 2026-12-20 10:00 UTC, and five minutes into the film.
        let (played, place) = (1_797_760_800_000, 300_000);
        for (saved, expected) in [
            (None, Some(place)),
            (Some(played - 1), Some(place)),
            (Some(played), None),
        ] {
            let found = data.newer_server_position(row, &title.id, &title.id, saved);
            assert_eq!(found.await, expected, "{saved:?}");
        }
    }

    #[tokio::test]
    async fn plex_artwork_downloads_through_ephemeral_token_signing() {
        let _turn = TURN.lock().await;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let end = Arc::new(AtomicBool::new(false));
        let stop = end.clone();
        let photo_hits = Arc::new(AtomicUsize::new(0));
        let photos = photo_hits.clone();
        let worker = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or_default() == 0 {
                    continue;
                }
                let raw_target = line.split_whitespace().nth(1).unwrap_or("/");
                let parsed = url::Url::parse(&format!("http://plex.invalid{raw_target}")).unwrap();
                let mut auth = parsed
                    .query_pairs()
                    .any(|(k, v)| k.eq_ignore_ascii_case("X-Plex-Token") && v == TOKEN);
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or_default() == 0 || header.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = header.split_once(':')
                        && k.trim().eq_ignore_ascii_case("X-Plex-Token")
                        && v.trim() == TOKEN
                    {
                        auth = true;
                    }
                }
                if !auth {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    continue;
                }
                match parsed.path() {
                    "/photo/:/transcode" => {
                        photos.fetch_add(1, Ordering::Relaxed);
                        let body = b"plex-poster-bytes";
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(body);
                    }
                    "/library/metadata/10" => {
                        let body = json!({
                            "MediaContainer": {
                                "Metadata": [{
                                    "ratingKey": "10",
                                    "type": "movie",
                                    "title": "Plex Artwork Film",
                                    "thumb": "/library/metadata/10/thumb/1",
                                    "art": "/library/metadata/10/art/1"
                                }]
                            }
                        })
                        .to_string();
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                    }
                    _ => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                }
            }
        });

        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let mut data = Data::new(db.clone(), 7, 7).unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let guard = crate::services::image_guard(&data.db, 7, 7);
        let resolver = crate::services::image_resolver(&data.db, 7);
        data.images = Some(
            nuvio_net::ImageCache::open(
                nuvio_net::HttpClient::new(nuvio_net::NetConfig::default()).unwrap(),
                cache_dir.path(),
                1024 * 1024,
            )
            .unwrap()
            .with_local_target_guard(guard)
            .unwrap()
            .with_request_resolver(resolver),
        );
        let plex_conn: ServerConnection = serde_json::from_value(json!({
            "id": "plex-c1",
            "providerId": nuvio_engines::servers::PLEX_ID,
            "name": "Local Plex",
            "address": base,
            "remoteServerId": "machine-1",
            "remoteUserId": "u1",
            "userName": "viewer",
            "credentialRef": "plex-cred",
            "libraries": [{"id": "1", "name": "Movies", "kind": "movie"}]
        }))
        .unwrap();
        data.seed_servers(&[plex_conn], TOKEN);

        let details = data.media_server_details("plex-c1", "10").await.unwrap();
        let poster = details.poster.as_deref().unwrap();
        assert!(poster.ends_with("#nuvio-plex=plex-c1"));
        assert!(!poster.contains(TOKEN));

        let cache = data.images.as_ref().unwrap();
        let image = cache.get(poster).await.unwrap();
        assert_eq!(image.bytes, b"plex-poster-bytes");
        assert_eq!(photo_hits.load(Ordering::Relaxed), 1);

        // Cache hit serves from disk cleanly without sending another network request.
        let cached = cache.get(poster).await.unwrap();
        assert!(cached.from_cache);
        assert_eq!(photo_hits.load(Ordering::Relaxed), 1);

        end.store(true, Ordering::Relaxed);
        worker.join().unwrap();
    }

    #[tokio::test]
    #[ignore = "run tools/verify-desktop.sh to create a disposable generated clip and load libmpv"]
    async fn real_desktop_media_server_title_to_playback() {
        let _turn = TURN.lock().await;
        #[cfg(target_os = "linux")]
        nuvio_player::mpv_ffi::init_linux_locale();
        let base =
            std::path::PathBuf::from(std::env::var_os("NUVIO_APP_SMOKE_DIR").expect("Use verify-desktop.sh"));
        let fixture = Fixture::serve(std::fs::read(base.join("clip.mp4")).unwrap());
        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let data = Data::new(db.clone(), 3, 3).unwrap();
        assert!(
            Data::new(db.clone(), 4, 4)
                .unwrap()
                .server_records()
                .unwrap()
                .is_empty()
        );
        let list = [data
            .connect_media_server(JELLYFIN_ID, &fixture.base, "fixture-user", "local-password")
            .await
            .unwrap()];
        assert!(!format!("{list:?}").contains(TOKEN));
        let credential = data.server_records().unwrap()[0].credential_ref.clone();
        let group = &list[0];
        let shelf = data
            .server_shelf(&group.id, &group.libraries[0].id, 0)
            .await
            .unwrap();
        let target = ServerItemRef::parse(Some(&shelf.titles[0].id)).unwrap();
        let meta = data
            .media_server_details(&target.connection_id, &target.item_id)
            .await
            .unwrap();
        assert_eq!(meta.name, "Native server fixture");
        let (sources, _) = data.streams(&Arc::new(meta.clone()), &meta.id).await.unwrap();
        assert!(!format!("{sources:?}").contains(TOKEN));
        let source = &sources[0];
        assert!(data.engines.can_play(source));
        assert!(
            data.prepare_playback(source, "foreign-title", &meta.id, None, None)
                .await
                .is_err()
        );
        let prepared = data
            .prepare_playback(source, &meta.id, &meta.id, None, None)
            .await
            .unwrap();
        assert!(prepared.server.is_some() && prepared.headers.is_empty() && !prepared.url.contains(TOKEN));
        let route = url::Url::parse(&prepared.url).unwrap();
        assert_eq!(route.host_str(), Some("127.0.0.1"));
        let (decoder, mut updates) = crate::player::open_config(nuvio_core::PlayerInitConfig {
            source_url: prepared.url.clone(),
            decoder_priority: nuvio_core::DecoderPriority::Software,
            ..Default::default()
        })
        .unwrap();
        let state = tokio::time::timeout(
            Duration::from_secs(9),
            updates.wait_for(|o| o.frame.is_some() && o.playback.position_ms > 0),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(state.error.is_none());
        assert!(
            fixture.media_hits.load(Ordering::Relaxed) > 0,
            "The generated video was actually read through authenticated server Range requests"
        );
        drop(state);
        drop(decoder);
        drop(prepared);
        let address = ("127.0.0.1", route.port().unwrap());
        tokio::time::timeout(Duration::from_secs(3), async {
            while tokio::net::TcpStream::connect(address).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        data.remove_media_server(&group.id).await.unwrap();
        assert!(data.media_servers().await.unwrap().connections.is_empty());
        let secret = format!("{PREFIX}credential.{credential}");
        assert!(data.db.get_setting(&secret).unwrap().is_none());
        assert!(
            data.prepare_playback(source, &meta.id, &meta.id, None, None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "run tools/verify-desktop.sh to create a disposable generated clip and load libmpv"]
    async fn real_desktop_media_server_original_download_offline() {
        let _turn = TURN.lock().await;
        use crate::services::downloads::Downloads;
        use nuvio_core::downloads::{DownloadItem, DownloadStatus};
        #[cfg(target_os = "linux")]
        nuvio_player::mpv_ffi::init_linux_locale();
        let base =
            std::path::PathBuf::from(std::env::var_os("NUVIO_APP_SMOKE_DIR").expect("Use verify-desktop.sh"));
        let root = base.join("original-server-download");
        std::fs::create_dir_all(&root).unwrap();
        let generated = std::fs::read(base.join("clip.mp4")).unwrap();
        let fixture = Fixture::serve(generated.clone());
        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let data = Data::new(db.clone(), 3, 3).unwrap();
        let other = Data::new(db.clone(), 4, 4).unwrap();
        let list = [data
            .connect_media_server(JELLYFIN_ID, &fixture.base, "fixture-user", "local-password")
            .await
            .unwrap()];
        let server = &list[0];
        let shelf = data
            .server_shelf(&server.id, &server.libraries[0].id, 0)
            .await
            .unwrap();
        let target = ServerItemRef::parse(Some(&shelf.titles[0].id)).unwrap();
        let meta = data
            .media_server_details(&target.connection_id, &target.item_id)
            .await
            .unwrap();
        let (sources, _) = data.streams(&Arc::new(meta.clone()), &meta.id).await.unwrap();
        let row = &sources[0];
        let downloads = Downloads::open(data.clone(), root.clone());
        let others = Downloads::open(other.clone(), root.clone());
        assert!(others.add(&meta, &meta.id, row).await.is_err());
        assert!(downloads.add(&meta, "another-reference", row).await.is_err());
        let mut protected = row.clone();
        protected.behavior_hints.clear_keys = Some("fixture".into());
        assert!(downloads.add(&meta, &meta.id, &protected).await.is_err());

        let mut news = downloads.news();
        assert_eq!(fixture.download_hits.load(Ordering::Acquire), 0);
        downloads.add(&meta, &meta.id, row).await.unwrap();
        let finished = |item: &DownloadItem| item.status == DownloadStatus::Completed;
        while !downloads.items().unwrap().iter().any(finished) {
            news.changed().await.unwrap();
        }
        let id = downloads.items().unwrap()[0].id.clone();
        assert!(fixture.download_hits.load(Ordering::Acquire) > 0);
        assert_eq!(
            fixture.media_hits.load(Ordering::Acquire),
            0,
            "Original file, not streaming endpoint"
        );
        assert!(others.items().unwrap().is_empty());
        assert!(other.downloaded_playback(&id, &root).is_err());
        let record = db
            .get_setting(&nuvio_storage::profile_setting_key("downloads", data.profile))
            .unwrap()
            .unwrap();
        assert!(!record.contains(TOKEN) && !record.contains(&fixture.base) && !record.contains("/media/"));

        let pending = data
            .prepare_server_download(row, &meta.id, &meta.id)
            .await
            .unwrap();
        let address = url::Url::parse(pending.lease.url()).unwrap();
        let socket = ("127.0.0.1", address.port().unwrap());
        assert!(tokio::net::TcpStream::connect(socket).await.is_ok());
        data.remove_media_server(&server.id).await.unwrap();
        assert!(pending.revoked.has_changed().unwrap());
        tokio::time::timeout(Duration::from_secs(3), async {
            while tokio::net::TcpStream::connect(socket).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(downloads.add(&meta, &meta.id, row).await.is_err());
        // Remove the server fixture outright; the next playback must succeed with local bytes only.
        drop(fixture);
        let (local, session) = data.downloaded_playback(&id, &root).unwrap();
        assert_eq!(std::fs::read(&local).unwrap(), generated);
        let mut config =
            crate::services::library::download_config(&local, &root, data.resume(&session).unwrap()).unwrap();
        config.decoder_priority = nuvio_core::DecoderPriority::Software;
        let (_decoder, mut output) = crate::player::open_config(config).unwrap();
        let final_state = tokio::time::timeout(
            Duration::from_secs(12),
            output.wait_for(|o| o.frame.is_some() && o.playback.position_ms > 0 && o.error.is_none()),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(final_state.error.is_none());
    }

    #[test]
    fn server_monitor_emits_start_pause_resume_progress_and_stop_once() {
        let mut monitor = ServerMonitor::new(false);
        let t0 = Instant::now();
        let snap = |pos_ms: i64, paused: bool, ended: bool| PlayerPlaybackSnapshot {
            position_ms: pos_ms,
            duration_ms: 120_000,
            paused,
            ended,
            has_played: true,
            ..Default::default()
        };

        // Before video frame renders, nothing is reported.
        assert!(monitor.observe(&snap(0, false, false), false, t0).is_none());

        // First visible frame triggers Start.
        let start = monitor.observe(&snap(1_000, false, false), true, t0).unwrap();
        assert_eq!(start.event_type, ServerPlaybackEventType::Start);
        assert_eq!(start.position_ms, 1_000);
        assert!(!start.is_paused);

        // Short unchanged polling interval produces no noise.
        assert!(
            monitor
                .observe(&snap(2_000, false, false), true, t0 + Duration::from_secs(2))
                .is_none()
        );

        // Pause and resume report exact transitions.
        let paused = monitor
            .observe(&snap(2_500, true, false), true, t0 + Duration::from_secs(3))
            .unwrap();
        assert_eq!(paused.event_type, ServerPlaybackEventType::Pause);
        assert!(paused.is_paused);

        let resumed = monitor
            .observe(&snap(2_500, false, false), true, t0 + Duration::from_secs(4))
            .unwrap();
        assert_eq!(resumed.event_type, ServerPlaybackEventType::Resume);
        assert!(!resumed.is_paused);

        // Heartbeat interval triggers Progress.
        let progress = monitor
            .observe(&snap(17_500, false, false), true, t0 + Duration::from_secs(19))
            .unwrap();
        assert_eq!(progress.event_type, ServerPlaybackEventType::Progress);
        assert_eq!(progress.position_ms, 17_500);

        // Explicit close reports Stop once.
        let stop = monitor.close(18_000, false).unwrap();
        assert_eq!(stop.event_type, ServerPlaybackEventType::Stop);
        assert_eq!(stop.position_ms, 18_000);
        assert!(monitor.close(18_000, false).is_none());

        // Aborting a transcode session before first rendered frame still emits Stop cleanly.
        let mut transcode_abort = ServerMonitor::new(true);
        let aborted = transcode_abort.close(9_000, false).unwrap();
        assert_eq!(aborted.event_type, ServerPlaybackEventType::Stop);
        assert_eq!(aborted.position_ms, 0);
    }

    #[tokio::test]
    async fn plex_transcode_fallback_negotiates_hls_streams_subtitles_and_reports_lifecycle() {
        let _turn = TURN.lock().await;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let end = Arc::new(AtomicBool::new(false));
        let stop = end.clone();
        let timeline_events: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded_timeline = timeline_events.clone();
        let transcode_stops = Arc::new(AtomicUsize::new(0));
        let stops = transcode_stops.clone();

        let worker = std::thread::spawn(move || {
            let metadata = json!({
                "MediaContainer": {
                    "Metadata": [{
                        "ratingKey": "10",
                        "key": "/library/metadata/10",
                        "type": "movie",
                        "title": "Transcode Test",
                        "year": 2026,
                        "duration": 120_000,
                        "librarySectionID": 1,
                        "Media": [{
                            "id": 20,
                            "container": "mkv",
                            "videoCodec": "hevc",
                            "audioCodec": "ac3",
                            "duration": 120_000,
                            "Part": [{
                                "id": 100,
                                "key": "/library/parts/100/file",
                                "container": "mkv",
                                "duration": 120_000,
                                "Stream": [
                                    {"id": 1, "streamType": 1, "codec": "hevc", "displayTitle": "4K HEVC"},
                                    {"id": 2, "streamType": 2, "codec": "ac3", "selected": true, "languageCode": "eng", "displayTitle": "English AC3"},
                                    {"id": 55, "streamType": 3, "codec": "srt", "key": "/library/streams/55", "languageCode": "eng", "displayTitle": "English"}
                                ]
                            }]
                        }]
                    }]
                }
            })
            .to_string();
            let decision = json!({
                "MediaContainer": {
                    "generalDecisionText": "Transcoding required",
                    "Metadata": [{
                        "Media": [{
                            "Part": [{
                                "Stream": [{"streamType": 1, "decision": "transcode"}]
                            }]
                        }]
                    }]
                }
            })
            .to_string();
            let direct_mkv: &[u8] = b"\x1A\x45\xDF\xA3direct-mkv-payload";
            let ts_seg: &[u8] = b"\x47\x40\x00\x10synthetic-ts-segment";
            let subtitle_srt: &[u8] = b"1\n00:00:01,000 --> 00:00:03,000\nRelayed subtitle\n";

            while !stop.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or_default() == 0 {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let verb = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("/");
                let parsed = url::Url::parse(&format!("http://plex.invalid{target}")).unwrap();
                let path = parsed.path();
                let mut has_token = false;
                let mut has_profile_extra = false;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or_default() == 0 || h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if lower.starts_with("x-plex-token:") && h.contains(TOKEN) {
                        has_token = true;
                    }
                    if lower.starts_with("x-plex-client-profile-extra:") {
                        has_profile_extra = true;
                    }
                }
                if !has_token {
                    let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                match path {
                    "/library/metadata/10" => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{metadata}",
                            metadata.len()
                        );
                    }
                    "/library/parts/100/file" => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            direct_mkv.len()
                        );
                        if verb != "HEAD" {
                            let _ = stream.write_all(direct_mkv);
                        }
                    }
                    "/video/:/transcode/universal/decision" => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{decision}",
                            decision.len()
                        );
                    }
                    "/video/:/transcode/universal/start.m3u8" => {
                        assert!(has_profile_extra, "Plex transcode must receive profile extra header");
                        let m3u8 = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=4000000\n/video/:/transcode/universal/session/s1/base/index.m3u8\n";
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{m3u8}",
                            m3u8.len()
                        );
                    }
                    "/video/:/transcode/universal/session/s1/base/index.m3u8" => {
                        let m3u8 = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\n/video/:/transcode/universal/session/s1/base/00000.ts\n#EXT-X-ENDLIST\n";
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{m3u8}",
                            m3u8.len()
                        );
                    }
                    "/video/:/transcode/universal/session/s1/base/00000.ts" => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            ts_seg.len()
                        );
                        let _ = stream.write_all(ts_seg);
                    }
                    "/library/streams/55" => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            subtitle_srt.len()
                        );
                        let _ = stream.write_all(subtitle_srt);
                    }
                    "/:/timeline" => {
                        let state = parsed
                            .query_pairs()
                            .find(|(k, _)| k == "state")
                            .map(|(_, v)| v.into_owned())
                            .unwrap_or_default();
                        let time = parsed
                            .query_pairs()
                            .find(|(k, _)| k == "time")
                            .map(|(_, v)| v.into_owned())
                            .unwrap_or_default();
                        recorded_timeline.lock().unwrap().push((state, time));
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    "/video/:/transcode/universal/stop" => {
                        stops.fetch_add(1, Ordering::Relaxed);
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    _ => {
                        let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });

        let protection = nuvio_storage::secrets::SecretProtection::required(Some(Arc::new(
            nuvio_storage::secrets::AesGcmCipher::new(&[0x4c; 32]),
        )));
        let db = Arc::new(nuvio_storage::Database::open_in_memory_with_protection(protection).unwrap());
        let data = Data::new(db, 8, 8).unwrap();
        let plex_conn: ServerConnection = serde_json::from_value(json!({
            "id": "plex-c1",
            "providerId": nuvio_engines::servers::PLEX_ID,
            "name": "Local Plex",
            "address": base,
            "remoteServerId": "machine-1",
            "remoteUserId": "u1",
            "userName": "viewer",
            "credentialRef": "plex-cred",
            "libraries": [{"id": "1", "name": "Movies", "kind": "movie"}]
        }))
        .unwrap();
        data.seed_servers(&[plex_conn], TOKEN);

        let details = data.media_server_details("plex-c1", "10").await.unwrap();
        let (rows, _) = data.streams(&Arc::new(details.clone()), &details.id).await.unwrap();
        let row = &rows[0];

        // 1) Initial playback negotiates DirectPlay with transcode fallback still available.
        let mut first = data
            .prepare_playback(row, &details.id, &details.id, None, None)
            .await
            .unwrap();
        let first_server = first.server.take().unwrap();
        assert_eq!(first_server.play_method(), ServerPlayMethod::DirectPlay);
        assert!(first_server.can_fallback_to_transcode());
        drop(first_server);

        // 2) Simulating DirectPlay failure triggers transcode request for that row.
        assert!(data.request_server_transcode(row));
        let mut retried = data
            .prepare_playback(row, &details.id, &details.id, None, None)
            .await
            .unwrap();
        let transcode_server = retried.server.take().unwrap();
        assert_eq!(transcode_server.play_method(), ServerPlayMethod::Transcode);
        assert!(!transcode_server.can_fallback_to_transcode());
        assert!(!transcode_server.url().contains(TOKEN));

        // 3) HLS master, media playlist, segment, and external subtitles all relay cleanly over loopback.
        let client = nuvio_net::HttpClient::new(nuvio_net::NetConfig::default()).unwrap();
        let master = String::from_utf8(client.get_binary(transcode_server.url(), &[]).await.unwrap().bytes).unwrap();
        let variant_url = master.lines().find(|l| l.starts_with("http://")).unwrap();
        let variant = String::from_utf8(client.get_binary(variant_url, &[]).await.unwrap().bytes).unwrap();
        let seg_url = variant.lines().find(|l| l.starts_with("http://")).unwrap();
        let seg_bytes = client.get_binary(seg_url, &[]).await.unwrap().bytes;
        assert_eq!(&seg_bytes[..4], b"\x47\x40\x00\x10");

        let watcher = data.watch_server_playback(transcode_server);
        assert_eq!(watcher.subtitles().len(), 1);
        assert!(watcher.subtitles()[0].headers.is_none());
        let sub_bytes = client.get_binary(&watcher.subtitles()[0].url, &[]).await.unwrap().bytes;
        let sub_text = String::from_utf8(sub_bytes).unwrap();
        assert!(sub_text.contains("Relayed subtitle"));

        // 4) Watcher reports Start -> Pause -> Resume -> Stop and terminates Plex transcode job.
        watcher.observe(
            &PlayerPlaybackSnapshot {
                position_ms: 1_000,
                duration_ms: 120_000,
                paused: false,
                has_played: true,
                ..Default::default()
            },
            true,
            false,
        );
        watcher.observe(
            &PlayerPlaybackSnapshot {
                position_ms: 2_500,
                duration_ms: 120_000,
                paused: true,
                has_played: true,
                ..Default::default()
            },
            true,
            false,
        );
        watcher.observe(
            &PlayerPlaybackSnapshot {
                position_ms: 2_500,
                duration_ms: 120_000,
                paused: false,
                has_played: true,
                ..Default::default()
            },
            true,
            false,
        );
        watcher.observe(
            &PlayerPlaybackSnapshot {
                position_ms: 5_000,
                duration_ms: 120_000,
                paused: false,
                has_played: true,
                ..Default::default()
            },
            true,
            true,
        );
        watcher.finish().await.unwrap();

        let states: Vec<String> = timeline_events
            .lock()
            .unwrap()
            .iter()
            .map(|(state, _)| state.clone())
            .collect();
        assert_eq!(states, vec!["playing", "paused", "playing", "stopped"]);
        assert_eq!(transcode_stops.load(Ordering::Relaxed), 1);

        end.store(true, Ordering::Relaxed);
        worker.join().unwrap();
    }
}

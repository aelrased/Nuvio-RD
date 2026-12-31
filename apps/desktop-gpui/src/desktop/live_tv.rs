//! Live TV / IPTV screen: channels from TV addons, M3U playlists and Xtream portals, with the
//! channel guide, ESPN matches, an Xtream browser (live / movies / series) and a manage tab.
use super::view::{col, row};
use super::*;
use gpui::{
    AnyElement, Div, ElementId, FontWeight, ObjectFit, Role, SharedString, Stateful, div, px, relative, rgb,
    rgba, uniform_list,
};
use nuvio_iptv::adult;
use nuvio_iptv::channels::{self as iptv_channels, Channel};
use nuvio_iptv::epg::{self, EpgStore, EpgView};
use nuvio_iptv::m3u;
use nuvio_iptv::matches::{self, Match};
use nuvio_iptv::xtream::{self, Category, Episode, Portal, PortalAccount, Section, VodItem};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The inline Live TV preview player (the small screen in the right column).
pub(crate) struct Preview {
    connection: crate::player::Connection,
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.connection.try_send(crate::player::Command::SetPaused(true));
    }
}

const MUTED: u32 = 0xbdbbc4;
const TEXT: u32 = 0xf5f7f8;
const CARD: u32 = 0xffffff0d;
const CARD_HOVER: u32 = 0xffffff1c;
const BORDER: u32 = 0xffffff1f;
const ACCENT: u32 = 0x3b82f6;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Tab {
    #[default]
    Live,
    Movies,
    Series,
    Matches,
    AddSource,
}

impl Tab {
    const SECTIONS: [Tab; 3] = [Tab::Live, Tab::Movies, Tab::Series];
    fn key(self) -> (&'static str, &'static str) {
        match self {
            Tab::Live => ("live_tv_source_tab_live", "Live"),
            Tab::Movies => ("live_tv_source_tab_movies", "Movies"),
            Tab::Series => ("live_tv_source_tab_series", "Series"),
            Tab::Matches => ("live_tv_source_tab_matches", "Matches"),
            Tab::AddSource => ("live_tv_source_tab_add", "Add source"),
        }
    }
}

pub(crate) struct State {
    pub tab: Tab,
    pub channels: Vec<Channel>,
    pub channel_categories: Vec<(String, usize)>,
    pub adult_channels: HashSet<String>,
    pub playlist_entries: HashMap<String, Vec<m3u::Entry>>,
    pub favorites: Vec<String>,
    pub favorites_only: bool,
    pub category: Option<String>,
    pub sort_desc: bool,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub selected: Option<String>,
    pub epg: EpgStore,
    pub guide: Option<EpgView>,
    pub guide_loading: bool,
    pub guide_error: Option<String>,
    /// Portal guides loaded this run, by portal id, for the channel list and guide panel.
    pub live_guides: HashMap<String, Arc<crate::services::iptv::LiveGuide>>,
    /// Set by the guide refresh button to bypass the saved guide once.
    pub guide_refresh: bool,
    pub matches: Vec<Match>,
    pub matches_loading: bool,
    pub matches_loaded: bool,
    pub portal: Option<String>,
    pub account: Option<(String, PortalAccount)>,
    pub section: usize,
    pub categories: Vec<Category>,
    pub items: Vec<VodItem>,
    pub adult_categories: HashSet<String>,
    pub adult_items: HashSet<String>,
    pub vod_counts_all: HashMap<String, usize>,
    pub vod_counts_visible: HashMap<String, usize>,
    pub vod_category: Option<String>,
    pub xtream_loading: bool,
    pub xtream_error: Option<String>,
    pub series: Option<VodItem>,
    pub episodes: Vec<Episode>,
    pub preview: Option<Preview>,
    pub preview_id: u64,
    pub preview_generation: u64,
    pub preview_key: Option<String>,
    pub preview_title: Option<String>,
    pub preview_frame: Option<Arc<gpui::RenderImage>>,
    pub preview_loading: bool,
    pub preview_error: Option<String>,
    pub preview_paused: bool,
    pub preview_muted: bool,
    pub preview_volume: f64,
    pub preview_volume_left: std::rc::Rc<std::cell::Cell<f32>>,
    pub preview_volume_drag: Option<(f32, f32, f64)>,
    pub preview_expanded: bool,
    pub match_channels_title: Option<String>,
    pub match_channels_keys: Option<Vec<String>>,
    pub match_channels_loading: bool,
    pub match_channels_error: Option<String>,
    pub match_request: u64,
    pub syncing: bool,
    pub sync_message: Option<String>,
    pub editing_portal: Option<String>,
    pub editing_playlist: Option<String>,
    pub parental: crate::services::iptv::ParentalSettings,
    pub parental_unlocked: bool,
    pub parental_prompt_error: Option<String>,
    pub parental_pending_category: Option<String>,
}

impl State {
    pub(crate) fn clear_match_channels(&mut self) {
        self.match_request = self.match_request.wrapping_add(1);
        self.match_channels_title = None;
        self.match_channels_keys = None;
        self.match_channels_loading = false;
        self.match_channels_error = None;
    }

    /// Stops the inline preview and drops its libmpv session (the audio stops with it).
    pub(crate) fn stop_preview(&mut self) {
        self.preview_id = self.preview_id.wrapping_add(1);
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview = None;
        self.preview_key = None;
        self.preview_title = None;
        self.preview_frame = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.preview_paused = false;
        self.preview_muted = false;
        self.preview_volume_drag = None;
        self.preview_expanded = false;
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            channels: Vec::new(),
            channel_categories: Vec::new(),
            adult_channels: HashSet::new(),
            playlist_entries: HashMap::new(),
            favorites: Vec::new(),
            favorites_only: false,
            category: None,
            sort_desc: false,
            loading: false,
            loaded: false,
            error: None,
            selected: None,
            epg: EpgStore::default(),
            guide: None,
            guide_loading: false,
            guide_error: None,
            live_guides: HashMap::new(),
            guide_refresh: false,
            matches: Vec::new(),
            matches_loading: false,
            matches_loaded: false,
            portal: None,
            account: None,
            section: 1,
            categories: Vec::new(),
            items: Vec::new(),
            adult_categories: HashSet::new(),
            adult_items: HashSet::new(),
            vod_counts_all: HashMap::new(),
            vod_counts_visible: HashMap::new(),
            vod_category: None,
            xtream_loading: false,
            xtream_error: None,
            series: None,
            episodes: Vec::new(),
            preview: None,
            preview_id: 0,
            preview_generation: 0,
            preview_key: None,
            preview_title: None,
            preview_frame: None,
            preview_loading: false,
            preview_error: None,
            preview_paused: false,
            preview_muted: false,
            preview_volume: 1.0,
            preview_volume_left: Default::default(),
            preview_volume_drag: None,
            preview_expanded: false,
            match_channels_title: None,
            match_channels_keys: None,
            match_channels_loading: false,
            match_channels_error: None,
            match_request: 0,
            syncing: false,
            sync_message: None,
            editing_portal: None,
            editing_playlist: None,
            parental: Default::default(),
            parental_unlocked: false,
            parental_prompt_error: None,
            parental_pending_category: None,
        }
    }
}

fn text(cx: &Context<Player>, key: &str, fallback: &'static str) -> &'static str {
    crate::locale::tr(cx, key, fallback)
}

fn blur_live_inputs(a: &mut Desktop) {
    if matches!(
        a.fields.focus,
        Some(Field::LiveTvParentalPin | Field::LiveTvSearch | Field::LiveTvCategorySearch)
    ) {
        a.fields.focus = None;
        a.fields.marked = None;
        a.fields.pending_focus.set(false);
    }
}

fn hide_adult_channels(a: &Desktop) -> bool {
    let parental = a.live_tv.parental;
    parental.pin_set && parental.hide_channels && !a.live_tv.parental_unlocked
}

fn hide_adult_library(a: &Desktop) -> bool {
    let parental = a.live_tv.parental;
    parental.pin_set && parental.hide_library && !a.live_tv.parental_unlocked
}

fn open_parental_prompt(v: &mut Player, category: Option<String>, cx: &mut Context<Player>) {
    if v.app().data.is_none() || !v.app().live_tv.parental.pin_set {
        return;
    }
    let a = v.app();
    a.live_tv.parental_prompt_error = None;
    a.live_tv.parental_pending_category = category;
    v.ask_in(
        Field::LiveTvParentalPin,
        String::new(),
        move |a, cx| {
            let input = super::text_field::input(
                Field::LiveTvParentalPin,
                "parental-pin",
                text(cx, "live_tv_parental_pin_hint", "Enter PIN"),
                a,
                cx,
            )
            .h(px(44.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(0xffffff44))
            .bg(rgba(0xffffff0a))
            .text_size(px(15.));
            super::settings::controls::Dialog {
                title: text(cx, "live_tv_parental_unlock_title", "Enter parental PIN").into(),
                error: a.live_tv.parental_prompt_error.clone().unwrap_or_default(),
                extra: Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(div().text_size(px(13.5)).text_color(rgb(MUTED_COLOR)).child(text(
                            cx,
                            "live_tv_parental_unlock_hint",
                            "Enter the PIN to show adult channels and the adult movies & series library.",
                        )))
                        .child(input)
                        .into_any_element(),
                ),
                buttons: vec![
                    super::dialog::Button::plain(
                        text(cx, "live_tv_manage_cancel", "Cancel"),
                        |v, window, cx| {
                            v.app().live_tv.parental_prompt_error = None;
                            v.app().live_tv.parental_pending_category = None;
                            v.app().fields.get_mut(Field::LiveTvParentalPin).clear();
                            v.close_setting_dialog(window, cx);
                        },
                    ),
                    super::dialog::Button::accent(
                        text(cx, "live_tv_parental_unlock", "Unlock"),
                        |v, _window, cx| submit_parental_pin(v, cx),
                    ),
                ],
                ..Default::default()
            }
        },
        |v, cx| submit_parental_pin(v, cx),
        cx,
    );
    cx.notify();
}

pub(super) fn submit_parental_pin(v: &mut Player, cx: &mut Context<Player>) {
    let Some(data) = v.app().data.clone() else { return };
    let pin = v.app().fields.get(Field::LiveTvParentalPin).trim().to_owned();
    if data.verify_iptv_parental_pin(&pin) {
        let a = v.app();
        a.live_tv.parental_unlocked = true;
        a.live_tv.parental_prompt_error = None;
        a.fields.get_mut(Field::LiveTvParentalPin).clear();
        a.fields.focus = None;
        a.fields.marked = None;
        a.fields.pending_focus.set(false);
        if let Some(category) = a.live_tv.parental_pending_category.take() {
            a.live_tv.category = Some(category);
            a.live_tv.favorites_only = false;
        }
        v.drop_setting_dialog(cx);
        cx.notify();
    } else {
        let a = v.app();
        a.live_tv.parental_prompt_error =
            Some(text(cx, "live_tv_parental_wrong_pin", "Incorrect PIN.").to_owned());
        a.fields.get_mut(Field::LiveTvParentalPin).clear();
        a.fields.focus_on(Field::LiveTvParentalPin);
        cx.notify();
    }
}

fn lock_parental(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    a.live_tv.parental_unlocked = false;
    a.live_tv.stop_preview();
    a.live_tv.selected = None;
    a.live_tv.parental_prompt_error = None;
    a.fields.focus = None;
    a.fields.marked = None;
    a.fields.pending_focus.set(false);
    cx.notify();
}

fn set_parental_pin(v: &mut Player, cx: &mut Context<Player>) {
    let Some(data) = v.app().data.clone() else { return };
    let pin = v.app().fields.get(Field::LiveTvParentalPin).trim().to_owned();
    match data.save_iptv_parental_pin(&pin) {
        Ok(()) => {
            let a = v.app();
            a.fields.get_mut(Field::LiveTvParentalPin).clear();
            a.fields.focus = None;
            a.fields.marked = None;
            a.fields.pending_focus.set(false);
            a.live_tv.parental = data.iptv_parental();
            a.live_tv.parental_unlocked = false;
            cx.notify();
        }
        Err(error) => v.app().notify(error),
    }
}

fn remove_parental_pin(v: &mut Player, cx: &mut Context<Player>) {
    let Some(data) = v.app().data.clone() else { return };
    match data.remove_iptv_parental_pin() {
        Ok(()) => {
            let a = v.app();
            a.fields.get_mut(Field::LiveTvParentalPin).clear();
            a.fields.focus = None;
            a.fields.marked = None;
            a.fields.pending_focus.set(false);
            a.live_tv.parental = data.iptv_parental();
            a.live_tv.parental_unlocked = false;
            a.live_tv.parental_prompt_error = None;
            cx.notify();
        }
        Err(error) => v.app().notify(error),
    }
}

/// Called when the Live TV tab is selected: loads favorites and reloads the channel list.
pub(super) fn opened(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    a.live_tv.favorites = data.iptv_favorites();
    a.live_tv.parental = data.iptv_parental();
    reload(v, cx);
    let stale = data
        .iptv_portals()
        .iter()
        .any(|portal| data.portal_catalogs_stale(portal));
    if stale {
        run_sync(v, cx);
    }
}

/// Downloads and saves every portal's live/movies/series catalog on the device.
fn run_sync(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    if a.live_tv.syncing {
        return;
    }
    let Some(data) = a.data.clone() else { return };
    let portals = data.iptv_portals();
    if portals.is_empty() {
        a.live_tv.sync_message = Some(text(cx, "live_tv_sync_empty", "No portals saved.").to_owned());
        cx.notify();
        return;
    }
    a.live_tv.syncing = true;
    a.live_tv.sync_message = None;
    let work = rt().spawn(async move {
        let http = data.iptv_http()?;
        let mut synced = 0usize;
        let mut failed = Vec::new();
        for portal in &portals {
            match data.sync_portal_catalog(&http, portal).await {
                Ok(()) => synced += 1,
                Err(error) => failed.push(format!("{}: {error}", portal.name)),
            }
        }
        Ok::<_, String>((synced, failed))
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let (tab, portal, section) = {
                let Some(a) = v.desktop.as_mut() else { return };
                a.live_tv.syncing = false;
                a.live_tv.sync_message = Some(match &done {
                    Ok(Ok((_, failed))) if failed.is_empty() => {
                        text(cx, "live_tv_sync_done", "Catalog synced.").to_owned()
                    }
                    Ok(Ok((synced, failed))) => format!(
                        "{} ({synced} ok): {}",
                        text(cx, "live_tv_sync_partial", "Some catalogs could not be synced."),
                        failed.join("; ")
                    ),
                    _ => text(cx, "live_tv_sync_failed", "Sync failed.").to_owned(),
                });
                (a.live_tv.tab, a.live_tv.portal.clone(), a.live_tv.section)
            };
            reload(v, cx);
            if matches!(tab, Tab::Movies | Tab::Series)
                && let Some(portal) = portal
            {
                open_xtream(v, portal, section, cx);
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn reload(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    a.live_tv.loading = true;
    a.live_tv.error = None;
    let profile = data.profile;
    let work = rt().spawn(async move {
        let addons = data.addon_list()?;
        let (channels, entries, errors) = data.load_live_tv(&addons).await;
        let channel_categories = iptv_channels::categories(&channels);
        let adult_channels: HashSet<String> = channels
            .iter()
            .filter(|channel| adult::is_adult_channel(channel))
            .map(|channel| channel.key.clone())
            .collect();
        Ok::<_, String>((channels, channel_categories, adult_channels, entries, errors))
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.data.as_ref().is_none_or(|data| data.profile != profile) {
                return;
            }
            let state = &mut a.live_tv;
            state.loading = false;
            state.loaded = true;
            match done {
                Ok(Ok((channels, channel_categories, adult_channels, entries, errors))) => {
                    state.channels = channels;
                    state.channel_categories = channel_categories;
                    state.adult_channels = adult_channels;
                    state.playlist_entries = entries;
                    state.error = (!errors.is_empty()).then(|| errors.join("\n"));
                }
                Ok(Err(error)) => state.error = Some(error),
                Err(_) => state.error = Some("Loading channels stopped.".into()),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn now_ms() -> i64 {
    crate::services::now()
}

fn toggle_favorite(v: &mut Player, key: &str, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let state = &mut a.live_tv;
    if let Some(index) = state.favorites.iter().position(|known| known == key) {
        state.favorites.remove(index);
    } else {
        state.favorites.push(key.to_string());
    }
    if let Err(error) = data.save_iptv_favorites(&state.favorites) {
        a.notify(error);
    }
    cx.notify();
}

fn play_channel(v: &mut Player, channel: Channel, cx: &mut Context<Player>) {
    if let Some(url) = channel.url.clone().filter(|url| !url.trim().is_empty()) {
        v.open_live_channel(channel.name, url, channel.headers, cx);
        return;
    }
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let name = channel.name.clone();
    a.notify(format!("Opening {name}…"));
    cx.spawn(async move |this, cx| {
        let result = data.resolve_channel(&channel).await;
        let _ = this.update(cx, |v, cx| {
            match result {
                Ok(source) => v.open_live_channel(name, source.url, source.headers, cx),
                Err(error) => v.app().notify(error),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn preview_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    let mut headers = headers.to_vec();
    if !headers
        .iter()
        .any(|(key, _)| key.trim().eq_ignore_ascii_case("user-agent"))
    {
        headers.push((
            "User-Agent".to_string(),
            crate::services::iptv::IPTV_USER_AGENT.to_string(),
        ));
    }
    headers
}

fn begin_preview(v: &mut Player, key: String, title: String) -> u64 {
    let state = &mut v.app().live_tv;
    state.stop_preview();
    let id = state.preview_id.wrapping_add(1);
    state.preview_id = id;
    state.preview_key = Some(key);
    state.preview_title = Some(title);
    state.preview_loading = true;
    id
}

fn attach_preview(
    v: &mut Player,
    id: u64,
    url: String,
    headers: &[(String, String)],
    cx: &mut Context<Player>,
) {
    let cfg = nuvio_core::PlayerInitConfig {
        source_url: url,
        header_lines: nuvio_core::PlayerInitConfig::header_lines_from_pairs(
            preview_headers(headers)
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str())),
        ),
        play_when_ready: true,
        // The small preview does not need hardware-copy decoder setup; software decode starts
        // immediately and avoids copy-back stalls on hybrid GPUs.
        decoder_priority: nuvio_core::DecoderPriority::Software,
        ..Default::default()
    };
    let (connection, mut receiver) = match crate::player::open_config(cfg) {
        Ok(opened) => opened,
        Err(error) => {
            let state = &mut v.app().live_tv;
            if state.preview_id == id {
                state.preview_loading = false;
                state.preview_error = Some(error.to_string());
            }
            cx.notify();
            return;
        }
    };
    if let Some(viewport) = crate::presentation::Viewport::new([640., 360.], 1.0, nuvio_core::ResizeMode::Fit)
    {
        connection.set_viewport(viewport);
    }
    let state = &mut v.app().live_tv;
    if state.preview_id != id {
        return;
    }
    let volume = state.preview_volume;
    let _ = connection.try_send(crate::player::Command::Volume(volume));
    state.preview = Some(Preview { connection });
    state.preview_loading = true;
    cx.notify();
    cx.spawn(async move |this, cx| {
        loop {
            if receiver.changed().await.is_err() {
                break;
            }
            let (frame, error, paused) = {
                let view = receiver.borrow_and_update();
                (
                    view.frame.clone(),
                    view.error.map(str::to_string),
                    view.playback.paused,
                )
            };
            let keep = this.update(cx, |v, cx| {
                let Some(a) = v.desktop.as_mut() else {
                    return false;
                };
                if a.live_tv.preview_id != id {
                    return false;
                }
                if let Some(frame) = frame {
                    a.live_tv.preview_frame = Some(frame);
                    a.live_tv.preview_loading = false;
                }
                if let Some(error) = error {
                    a.live_tv.preview_error = Some(error);
                    a.live_tv.preview_loading = false;
                }
                a.live_tv.preview_paused = paused;
                cx.notify();
                true
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }
        // The playback thread has ended; let go of the dead session so the next channel starts
        // fresh. Its error (if any) stays on screen.
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.live_tv.preview_id == id && !preview_reusable(&a.live_tv) {
                a.live_tv.preview = None;
                cx.notify();
            }
        });
    })
    .detach();
}

fn preview_header_lines(headers: &[(String, String)]) -> Vec<String> {
    nuvio_core::PlayerInitConfig::header_lines_from_pairs(
        preview_headers(headers)
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str())),
    )
}

/// A preview session can take another channel only while its playback thread runs. One that
/// failed or ended cannot, so the next channel opens a fresh session instead of waiting forever.
fn preview_reusable(state: &State) -> bool {
    state
        .preview
        .as_ref()
        .is_some_and(|preview| preview.connection.is_alive())
}

fn start_preview_url(
    v: &mut Player,
    key: String,
    title: String,
    url: String,
    headers: &[(String, String)],
    cx: &mut Context<Player>,
) {
    if preview_reusable(&v.app().live_tv) {
        let lines = preview_header_lines(headers);
        let state = &mut v.app().live_tv;
        state.preview_generation = state.preview_generation.wrapping_add(1);
        state.preview_key = Some(key);
        state.preview_title = Some(title);
        state.preview_frame = None;
        state.preview_error = None;
        state.preview_loading = true;
        state.preview_paused = false;
        if let Some(preview) = &state.preview {
            preview.connection.switch_source(url, lines);
        }
        cx.notify();
        return;
    }
    let id = begin_preview(v, key, title);
    v.app().live_tv.preview_generation = v.app().live_tv.preview_generation.wrapping_add(1);
    attach_preview(v, id, url, headers, cx);
}

fn start_channel_preview(v: &mut Player, channel: Channel, cx: &mut Context<Player>) {
    let key = channel.key.clone();
    let title = channel.name.clone();
    if let Some(url) = channel.url.clone().filter(|url| !url.trim().is_empty()) {
        start_preview_url(v, key, title, url, &channel.headers, cx);
        return;
    }
    let Some(data) = v.app().data.clone() else { return };
    let reuse = preview_reusable(&v.app().live_tv);
    let (id, generation) = if reuse {
        let state = &mut v.app().live_tv;
        state.preview_generation = state.preview_generation.wrapping_add(1);
        state.preview_key = Some(key.clone());
        state.preview_title = Some(title.clone());
        state.preview_frame = None;
        state.preview_error = None;
        state.preview_loading = true;
        state.preview_paused = false;
        (state.preview_id, state.preview_generation)
    } else {
        let id = begin_preview(v, key.clone(), title.clone());
        let state = &mut v.app().live_tv;
        state.preview_generation = state.preview_generation.wrapping_add(1);
        let generation = state.preview_generation;
        (id, generation)
    };
    cx.notify();
    cx.spawn(async move |this, cx| {
        let result = rt()
            .spawn(async move { data.resolve_channel(&channel).await })
            .await
            .map_err(|_| "Could not resolve the channel.".to_string())
            .and_then(|result| result);
        let _ = this.update(cx, |v, cx| {
            if v.app().live_tv.preview_generation != generation {
                return;
            }
            match result {
                Ok(source) => {
                    if v.app().live_tv.preview_id != id {
                        return;
                    }
                    if preview_reusable(&v.app().live_tv) {
                        let lines = preview_header_lines(&source.headers);
                        let state = &mut v.app().live_tv;
                        if let Some(preview) = &state.preview {
                            preview.connection.switch_source(source.url, lines);
                        }
                        state.preview_loading = true;
                        cx.notify();
                    } else {
                        // The session died while the address was resolving: open a new one.
                        v.app().live_tv.preview = None;
                        attach_preview(v, id, source.url, &source.headers, cx);
                    }
                }
                Err(error) => {
                    if v.app().live_tv.preview_id == id {
                        let state = &mut v.app().live_tv;
                        state.preview_loading = false;
                        state.preview_error = Some(error);
                        cx.notify();
                    }
                }
            }
        });
    })
    .detach();
}

/// Starts the inline preview for `channel` unless it is already loading/playing.
fn ensure_channel_preview(v: &mut Player, channel: Channel, cx: &mut Context<Player>) {
    let state = &v.app().live_tv;
    if state.preview_key.as_deref() == Some(channel.key.as_str())
        && (preview_reusable(state) || state.preview_loading)
    {
        return;
    }
    start_channel_preview(v, channel, cx);
}

fn preview_button_action(v: &mut Player, channel: Channel, cx: &mut Context<Player>) {
    let state = &v.app().live_tv;
    let same = state.preview_key.as_deref() == Some(channel.key.as_str());
    if same && state.preview_error.is_none() && preview_reusable(state) {
        if state.preview_loading {
            return;
        }
        let paused = !state.preview_paused;
        if let Some(preview) = &state.preview {
            let _ = preview
                .connection
                .try_send(crate::player::Command::SetPaused(paused));
        }
        let state = &mut v.app().live_tv;
        state.preview_paused = paused;
        cx.notify();
        return;
    }
    start_channel_preview(v, channel, cx);
}

const PREVIEW_VOLUME_WIDTH: f32 = 90.;

fn preview_volume_at(x: f32, left: f32, width: f32) -> f64 {
    if width <= 0. {
        return 0.;
    }
    (((x - left) / width).clamp(0., 1.)) as f64
}

fn set_preview_volume(v: &mut Player, level: f64, cx: &mut Context<Player>) {
    let level = level.clamp(0., 1.);
    let state = &mut v.app().live_tv;
    if let Some(preview) = &state.preview {
        let _ = preview.connection.try_send(crate::player::Command::Volume(level));
    }
    state.preview_volume = level;
    state.preview_muted = level <= 0.001;
    cx.notify();
}

fn preview_toggle_mute(v: &mut Player, cx: &mut Context<Player>) {
    let next = if v.app().live_tv.preview_volume > 0.001 {
        0.
    } else {
        1.
    };
    set_preview_volume(v, next, cx);
}

fn toggle_preview_expanded(v: &mut Player, window: &mut gpui::Window, cx: &mut Context<Player>) {
    let expanded = !v.app().live_tv.preview_expanded;
    v.app().live_tv.preview_expanded = expanded;
    if expanded {
        if !window.is_fullscreen() {
            window.toggle_fullscreen();
        }
    } else if window.is_fullscreen() {
        window.toggle_fullscreen();
    }
    cx.notify();
}

fn drag_preview_volume(v: &mut Player, event: &gpui::MouseMoveEvent, cx: &mut Context<Player>) {
    let state = &mut v.app().live_tv;
    if event.pressed_button != Some(gpui::MouseButton::Left) {
        if state.preview_volume_drag.take().is_some() {
            cx.notify();
        }
        return;
    }
    let Some((left, width, _)) = state.preview_volume_drag else {
        return;
    };
    let level = preview_volume_at(f32::from(event.position.x), left, width);
    if let Some(preview) = &state.preview {
        let _ = preview.connection.try_send(crate::player::Command::Volume(level));
    }
    state.preview_volume = level;
    state.preview_muted = level <= 0.001;
    state.preview_volume_drag = Some((left, width, level));
    cx.notify();
}

fn open_guide(v: &mut Player, channel: Channel, cx: &mut Context<Player>) {
    let a = v.app();
    a.live_tv.selected = Some(channel.key.clone());
    a.live_tv.tab = Tab::Live;
    ensure_channel_preview(v, channel.clone(), cx);
    let a = v.app();
    let now = now_ms();
    if let Some(view) = a.live_tv.epg.cached(&channel.key, now) {
        a.live_tv.guide = Some(view);
        a.live_tv.guide_loading = false;
        a.live_tv.guide_error = None;
        cx.notify();
        return;
    }
    if channel.key.starts_with("xtream:") {
        let portal_id = channel
            .addon_id
            .strip_prefix("xtream:")
            .unwrap_or_default()
            .to_string();
        if !a.live_tv.guide_refresh
            && let Some(guide) = a.live_tv.live_guides.get(&portal_id).cloned()
        {
            let programs = guide.programs(&channel.name, now);
            if !programs.is_empty() {
                let view = a.live_tv.epg.update(&channel.key, programs, now);
                a.live_tv.guide = Some(view);
                a.live_tv.guide_loading = false;
                a.live_tv.guide_error = None;
                cx.notify();
                return;
            }
        }
        let Some(data) = a.data.clone() else { return };
        let force = std::mem::take(&mut a.live_tv.guide_refresh);
        a.live_tv.guide = None;
        a.live_tv.guide_loading = true;
        a.live_tv.guide_error = None;
        let key = channel.key.clone();
        let portal = Some(portal_id);
        let channel_clone = channel.clone();
        let work = rt().spawn(async move {
            let http = data.iptv_http()?;
            data.xtream_guide_for_channel(&http, &channel_clone, force).await
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |v, cx| {
                let Some(a) = v.desktop.as_mut() else { return };
                let selected_matches = a.live_tv.selected.as_deref() == Some(key.as_str());
                match done {
                    Ok(Ok((guide, programs))) => {
                        if let Some(portal_id) = portal {
                            a.live_tv.live_guides.insert(portal_id.clone(), guide.clone());
                            if selected_matches {
                                a.live_tv.guide_loading = false;
                                a.live_tv.guide_error = None;
                                let now = now_ms();
                                let view = a.live_tv.epg.update(&key, programs, now);
                                a.live_tv.guide = Some(view);
                            } else if let Some(selected) = a.live_tv.selected.clone()
                                && let Some(selected_channel) = a
                                    .live_tv
                                    .channels
                                    .iter()
                                    .find(|channel| channel.key == selected)
                                    .cloned()
                                && selected_channel.addon_id.strip_prefix("xtream:")
                                    == Some(portal_id.as_str())
                            {
                                let now = now_ms();
                                let programs = guide.programs(&selected_channel.name, now);
                                let view = a.live_tv.epg.update(&selected, programs, now);
                                a.live_tv.guide = Some(view);
                                a.live_tv.guide_loading = false;
                                a.live_tv.guide_error = None;
                            }
                        } else if selected_matches {
                            a.live_tv.guide_loading = false;
                            let now = now_ms();
                            let view = a.live_tv.epg.update(&key, programs, now);
                            a.live_tv.guide = Some(view);
                        }
                    }
                    Ok(Err(error)) => {
                        if selected_matches {
                            a.live_tv.guide_loading = false;
                            a.live_tv.guide_error = Some(error);
                        }
                    }
                    Err(_) => {
                        if selected_matches {
                            a.live_tv.guide_loading = false;
                            a.live_tv.guide_error = Some("The guide did not load.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        return;
    }
    if channel.url.is_some() && channel.key.starts_with("m3u:") {
        a.live_tv.guide = Some(EpgView {
            now_ms: now,
            programs: Vec::new(),
            has_schedule: false,
        });
        a.live_tv.guide_loading = false;
        a.live_tv.guide_error = None;
        cx.notify();
        return;
    }
    let Some(data) = a.data.clone() else { return };
    a.live_tv.guide = None;
    a.live_tv.guide_loading = true;
    a.live_tv.guide_error = None;
    let key = channel.key.clone();
    let work = rt().spawn(async move {
        let description = data.channel_epg_text(&channel).await?;
        let now = now_ms();
        let offset_min = -(chrono::Local::now().offset().local_minus_utc() as i64) / 60;
        Ok::<_, String>((description, now, offset_min))
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.live_tv.selected.as_deref() != Some(key.as_str()) {
                return;
            }
            a.live_tv.guide_loading = false;
            match done {
                Ok(Ok((description, now, offset_min))) => {
                    let programs = epg::parse_schedule(&description, now, offset_min);
                    let view = a.live_tv.epg.update(&key, programs, now);
                    a.live_tv.guide = Some(view);
                }
                Ok(Err(error)) => a.live_tv.guide_error = Some(error),
                Err(_) => a.live_tv.guide_error = Some("The guide did not load.".into()),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn refresh_matches(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    if a.live_tv.matches_loading {
        return;
    }
    let Some(data) = a.data.clone() else { return };
    a.live_tv.matches_loading = true;
    let work = rt().spawn(async move {
        let http = data.iptv_http()?;
        Ok::<_, String>(matches::fetch_matches(&http).await)
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            a.live_tv.matches_loading = false;
            a.live_tv.matches_loaded = true;
            if let Ok(Ok(list)) = done {
                a.live_tv.matches = list;
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn ensure_matches(v: &mut Player, cx: &mut Context<Player>) {
    if !v.app().live_tv.matches_loaded && !v.app().live_tv.matches_loading {
        refresh_matches(v, cx);
    }
}

/// Opens the Live channels list filtered to the channels whose guide lists this match.
fn open_match_channels(v: &mut Player, game: Match, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let state = &mut a.live_tv;
    state.tab = Tab::Live;
    state.stop_preview();
    state.match_request = state.match_request.wrapping_add(1);
    let request = state.match_request;
    state.match_channels_title = Some(format!("{} · {}", game.league, game.title()));
    state.match_channels_keys = None;
    state.match_channels_loading = true;
    state.match_channels_error = None;
    let candidates: Vec<Channel> = state
        .channels
        .iter()
        .filter(|channel| crate::services::iptv::is_sports_channel(channel))
        .cloned()
        .collect();
    cx.notify();
    cx.spawn(async move |this, cx| {
        let work = rt().spawn(async move {
            let http = data.iptv_http()?;
            let portals = data.iptv_portals();
            let mut local = candidates;
            if local.is_empty() {
                let addons = data.addon_list().unwrap_or_default();
                let (all, _, _) = data.load_live_tv(&addons).await;
                local = all
                    .into_iter()
                    .filter(|channel| crate::services::iptv::is_sports_channel(channel))
                    .collect();
            }
            data.channels_for_match(&http, &portals, &local, &game).await
        });
        let result = work
            .await
            .unwrap_or_else(|_| Err("Could not find channels for this match.".to_string()));
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.live_tv.match_request != request {
                return;
            }
            a.live_tv.match_channels_loading = false;
            match result {
                Ok(list) => {
                    let keys: Vec<String> = list.into_iter().map(|channel| channel.key).collect();
                    if let Some(first) = keys.first() {
                        a.live_tv.selected = Some(first.clone());
                    }
                    a.live_tv.match_channels_keys = Some(keys);
                }
                Err(error) => {
                    a.live_tv.match_channels_error = Some(error);
                    a.live_tv.match_channels_keys = Some(Vec::new());
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn open_xtream(v: &mut Player, portal_id: String, section: usize, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let Some(portal) = data
        .iptv_portals()
        .into_iter()
        .find(|portal| portal.id == portal_id)
    else {
        return;
    };
    let state = &mut a.live_tv;
    state.tab = match section {
        1 => Tab::Movies,
        2 => Tab::Series,
        _ => Tab::Live,
    };
    state.portal = Some(portal_id.clone());
    state.section = section;
    state.vod_category = None;
    state.series = None;
    state.episodes.clear();
    state.xtream_loading = true;
    state.xtream_error = None;
    state.items.clear();
    state.categories.clear();
    state.adult_categories.clear();
    state.adult_items.clear();
    state.vod_counts_all.clear();
    state.vod_counts_visible.clear();
    let sec = match section {
        0 => Section::Live,
        1 => Section::Movies,
        _ => Section::Series,
    };
    let account_portal = portal.clone();
    let account_data = data.clone();
    let account_portal_id = portal_id.clone();
    let work = rt().spawn(async move {
        let http = data.iptv_http()?;
        let catalog = data.fetch_catalog_section(&http, &portal, sec, false).await?;
        let adult_categories = adult::adult_category_ids(&catalog.categories);
        let adult_items: HashSet<String> = catalog
            .items
            .iter()
            .filter(|item| adult::is_adult_item(item, &adult_categories))
            .map(|item| item.id.clone())
            .collect();
        let mut vod_counts_all = HashMap::new();
        let mut vod_counts_visible = HashMap::new();
        for item in &catalog.items {
            *vod_counts_all.entry(item.category_id.clone()).or_insert(0) += 1;
            if !adult_items.contains(&item.id) {
                *vod_counts_visible.entry(item.category_id.clone()).or_insert(0) += 1;
            }
        }
        Ok::<_, String>((
            catalog.categories,
            catalog.items,
            adult_categories,
            adult_items,
            vod_counts_all,
            vod_counts_visible,
        ))
    });
    cx.spawn(async move |this, cx| {
        let account = rt()
            .spawn(async move {
                let Ok(http) = account_data.iptv_http() else {
                    return None;
                };
                xtream::fetch_account(&http, &account_portal).await.ok()
            })
            .await
            .ok()
            .flatten();
        if let Some(account) = account {
            let _ = this.update(cx, |v, cx| {
                let Some(a) = v.desktop.as_mut() else { return };
                if a.live_tv.portal.as_deref() != Some(account_portal_id.as_str()) {
                    return;
                }
                a.live_tv.account = Some((account_portal_id.clone(), account));
                cx.notify();
            });
        }
    })
    .detach();
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.live_tv.portal.as_deref() != Some(portal_id.as_str()) {
                return;
            }
            a.live_tv.xtream_loading = false;
            match done {
                Ok(Ok((
                    categories,
                    items,
                    adult_categories,
                    adult_items,
                    vod_counts_all,
                    vod_counts_visible,
                ))) => {
                    a.live_tv.categories = categories;
                    a.live_tv.items = items;
                    a.live_tv.adult_categories = adult_categories;
                    a.live_tv.adult_items = adult_items;
                    a.live_tv.vod_counts_all = vod_counts_all;
                    a.live_tv.vod_counts_visible = vod_counts_visible;
                }
                Ok(Err(error)) => a.live_tv.xtream_error = Some(error),
                Err(_) => a.live_tv.xtream_error = Some("The portal did not answer.".into()),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn open_series(v: &mut Player, portal_id: String, item: VodItem, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let Some(portal) = data
        .iptv_portals()
        .into_iter()
        .find(|portal| portal.id == portal_id)
    else {
        return;
    };
    let state = &mut a.live_tv;
    state.series = Some(item.clone());
    state.episodes.clear();
    state.xtream_loading = true;
    state.xtream_error = None;
    let series_id = item.id.clone();
    let work = rt().spawn(async move {
        let http = data.iptv_http()?;
        xtream::fetch_episodes(&http, &portal, &series_id).await
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |v, cx| {
            let Some(a) = v.desktop.as_mut() else { return };
            if a.live_tv
                .series
                .as_ref()
                .is_none_or(|series| series.id != item.id)
            {
                return;
            }
            a.live_tv.xtream_loading = false;
            match done {
                Ok(Ok(episodes)) => a.live_tv.episodes = episodes,
                Ok(Err(error)) => a.live_tv.xtream_error = Some(error),
                Err(_) => a.live_tv.xtream_error = Some("The series did not load.".into()),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

fn add_portal(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let raw_server = a.fields.get(Field::PortalServer).trim().to_string();
    let mut name = a.fields.get(Field::PortalName).trim().to_string();
    let (server, username, password) = if let Some(inferred) = xtream::infer_from_url(&raw_server) {
        if name.is_empty() {
            name = inferred.name.clone();
        }
        (inferred.server, inferred.username, inferred.password)
    } else {
        (
            xtream::normalize_server(&raw_server),
            a.fields.get(Field::PortalUsername).trim().to_string(),
            a.fields.get(Field::PortalPassword).to_string(),
        )
    };
    if server.is_empty() || username.is_empty() || password.is_empty() {
        a.notify(
            text(
                cx,
                "live_tv_manage_required",
                "Fill the server, username and password.",
            )
            .to_owned(),
        );
        cx.notify();
        return;
    }
    if name.is_empty() {
        name = server.clone();
    }
    let mut portals = data.iptv_portals();
    let editing = a.live_tv.editing_portal.clone();
    if let Some(id) = editing.as_deref()
        && let Some(existing) = portals.iter_mut().find(|portal| portal.id == id)
    {
        existing.name = name;
        existing.server = server;
        existing.username = username;
        existing.password = password;
    } else {
        portals.push(Portal {
            id: format!("p{}-{}", now_ms(), portals.len()),
            name,
            server,
            username,
            password,
        });
    }
    match data.save_iptv_portals(&portals) {
        Ok(()) => {
            for field in [
                Field::PortalName,
                Field::PortalServer,
                Field::PortalUsername,
                Field::PortalPassword,
            ] {
                a.fields.get_mut(field).clear();
            }
            a.live_tv.editing_portal = None;
            a.notify(text(cx, "live_tv_portal_saved", "Portal saved.").to_owned());
            reload(v, cx);
            run_sync(v, cx);
        }
        Err(error) => a.notify(error),
    }
    cx.notify();
}

fn add_playlist(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let source = a.fields.get(Field::PlaylistSource).trim().to_string();
    let mut name = a.fields.get(Field::PlaylistName).trim().to_string();
    if source.is_empty() {
        a.notify(
            text(
                cx,
                "live_tv_manage_required_source",
                "Enter the playlist URL or file path.",
            )
            .to_owned(),
        );
        cx.notify();
        return;
    }
    if let Some(id) = a.live_tv.editing_playlist.clone() {
        let mut playlists = data.iptv_playlists();
        if let Some(existing) = playlists.iter_mut().find(|playlist| playlist.id == id) {
            if name.is_empty() {
                name = existing.name.clone();
            }
            if name.is_empty() {
                name = "M3U".into();
            }
            existing.name = name;
            existing.source = source;
        }
        match data.save_iptv_playlists(&playlists) {
            Ok(()) => {
                a.fields.get_mut(Field::PlaylistName).clear();
                a.fields.get_mut(Field::PlaylistSource).clear();
                a.live_tv.editing_playlist = None;
                a.notify(text(cx, "live_tv_playlist_saved", "Playlist saved.").to_owned());
                reload(v, cx);
            }
            Err(error) => a.notify(error),
        }
        cx.notify();
        return;
    }
    let inferred_portal = xtream::infer_from_url(&source).filter(|_| {
        let lower = source.to_lowercase();
        lower.contains("get.php") || lower.contains("player_api") || lower.contains("type=m3u")
    });
    if let Some(mut portal) = inferred_portal {
        if name.is_empty() {
            name = portal.name.clone();
        }
        portal.id = format!("p{}", now_ms());
        portal.name = name;
        let mut portals = data.iptv_portals();
        portals.push(portal);
        match data.save_iptv_portals(&portals) {
            Ok(()) => {
                a.fields.get_mut(Field::PlaylistName).clear();
                a.fields.get_mut(Field::PlaylistSource).clear();
                a.notify(text(cx, "live_tv_portal_saved", "Portal saved.").to_owned());
                reload(v, cx);
                run_sync(v, cx);
            }
            Err(error) => a.notify(error),
        }
        cx.notify();
        return;
    }
    if name.is_empty() {
        name = "M3U".into();
    }
    let mut playlists = data.iptv_playlists();
    playlists.push(m3u::Playlist {
        id: format!("l{}-{}", now_ms(), playlists.len()),
        name,
        source,
    });
    match data.save_iptv_playlists(&playlists) {
        Ok(()) => {
            a.fields.get_mut(Field::PlaylistName).clear();
            a.fields.get_mut(Field::PlaylistSource).clear();
            a.notify(text(cx, "live_tv_playlist_saved", "Playlist saved.").to_owned());
            reload(v, cx);
        }
        Err(error) => a.notify(error),
    }
    cx.notify();
}

fn edit_portal(v: &mut Player, id: &str, cx: &mut Context<Player>) {
    let Some(data) = v.app().data.clone() else { return };
    let Some(portal) = data.iptv_portals().into_iter().find(|portal| portal.id == id) else {
        return;
    };
    let a = v.app();
    a.live_tv.editing_portal = Some(portal.id.clone());
    a.live_tv.editing_playlist = None;
    *a.fields.get_mut(Field::PortalName) = portal.name.clone();
    *a.fields.get_mut(Field::PortalServer) = portal.server.clone();
    *a.fields.get_mut(Field::PortalUsername) = portal.username.clone();
    *a.fields.get_mut(Field::PortalPassword) = portal.password.clone();
    for field in [Field::PlaylistName, Field::PlaylistSource] {
        a.fields.get_mut(field).clear();
    }
    cx.notify();
}

fn edit_playlist(v: &mut Player, id: &str, cx: &mut Context<Player>) {
    let Some(data) = v.app().data.clone() else { return };
    let Some(playlist) = data
        .iptv_playlists()
        .into_iter()
        .find(|playlist| playlist.id == id)
    else {
        return;
    };
    let a = v.app();
    a.live_tv.editing_playlist = Some(playlist.id.clone());
    a.live_tv.editing_portal = None;
    *a.fields.get_mut(Field::PlaylistName) = playlist.name.clone();
    *a.fields.get_mut(Field::PlaylistSource) = playlist.source.clone();
    for field in [
        Field::PortalName,
        Field::PortalServer,
        Field::PortalUsername,
        Field::PortalPassword,
    ] {
        a.fields.get_mut(field).clear();
    }
    cx.notify();
}

fn cancel_portal_edit(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    a.live_tv.editing_portal = None;
    for field in [
        Field::PortalName,
        Field::PortalServer,
        Field::PortalUsername,
        Field::PortalPassword,
    ] {
        a.fields.get_mut(field).clear();
    }
    cx.notify();
}

fn cancel_playlist_edit(v: &mut Player, cx: &mut Context<Player>) {
    let a = v.app();
    a.live_tv.editing_playlist = None;
    for field in [Field::PlaylistName, Field::PlaylistSource] {
        a.fields.get_mut(field).clear();
    }
    cx.notify();
}

fn remove_portal(v: &mut Player, id: &str, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let mut portals = data.iptv_portals();
    portals.retain(|portal| portal.id != id);
    if let Err(error) = data.save_iptv_portals(&portals) {
        a.notify(error);
    } else {
        if a.live_tv.editing_portal.as_deref() == Some(id) {
            a.live_tv.editing_portal = None;
        }
        if a.live_tv.portal.as_deref() == Some(id) {
            a.live_tv.portal = None;
            a.live_tv.items.clear();
            a.live_tv.episodes.clear();
            a.live_tv.series = None;
        }
        a.live_tv.epg.clear();
        a.live_tv.live_guides.clear();
        reload(v, cx);
    }
    cx.notify();
}

fn remove_playlist(v: &mut Player, id: &str, cx: &mut Context<Player>) {
    let a = v.app();
    let Some(data) = a.data.clone() else { return };
    let mut playlists = data.iptv_playlists();
    playlists.retain(|playlist| playlist.id != id);
    if let Err(error) = data.save_iptv_playlists(&playlists) {
        a.notify(error);
    } else {
        if a.live_tv.editing_playlist.as_deref() == Some(id) {
            a.live_tv.editing_playlist = None;
        }
        a.live_tv.playlist_entries.remove(id);
        reload(v, cx);
    }
    cx.notify();
}

// ------------------------------------------------------------------ rendering

const MUTED_COLOR: u32 = MUTED;
const TEXT_COLOR: u32 = TEXT;

fn rtl(cx: &Context<Player>) -> bool {
    crate::locale::is_rtl(cx)
}

fn pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &Context<Player>,
    action: impl Fn(&mut Player, &mut Context<Player>) + 'static,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .cursor_pointer()
        .flex_none()
        .px(px(12.))
        .py(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(if active { rgba(0xffffff00) } else { rgba(BORDER) })
        .bg(if active { rgb(ACCENT) } else { rgba(0xffffff0d) })
        .text_size(px(13.))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(TEXT_COLOR))
        .hover(move |s| if active { s } else { s.bg(rgba(CARD_HOVER)) })
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            action(v, cx);
        }))
        .child(label)
}

fn card(a: &Desktop) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgba(0x252a2a8c))
        .bg(rgb(shell::colors(a).background_elevated.to_rgb_u32()))
}

fn pane(a: &Desktop) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .h_full()
        .min_h_0()
        .p(px(10.))
        .rounded(px(14.))
        .border_1()
        .border_color(rgba(0x252a2a8c))
        .bg(rgb(shell::colors(a).background_elevated.to_rgb_u32()))
        .overflow_hidden()
}

fn input_field(
    field: Field,
    id: &'static str,
    hint: &str,
    a: &Desktop,
    cx: &Context<Player>,
) -> Stateful<Div> {
    let active = a.fields.focus == Some(field);
    super::text_field::input(field, id, hint, a, cx)
        .h(px(40.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded(px(10.))
        .border_1()
        .border_color(if active { rgba(0xffffff66) } else { rgba(BORDER) })
        .bg(rgba(0xffffff0a))
        .text_size(px(13.5))
        .aria_label(hint.to_owned())
}

fn error_note(message: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(0xff8a80))
        .child(message.into())
}

fn clock(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|at| at.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn pane_heading(title: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_COLOR))
        .child(title.into())
}

fn muted_text(value: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED_COLOR))
        .child(value.into())
}

fn switch_section(v: &mut Player, tab: Tab, cx: &mut Context<Player>) {
    let a = v.app();
    blur_live_inputs(a);
    a.live_tv.tab = tab;
    if tab != Tab::Live {
        a.live_tv.stop_preview();
        a.live_tv.clear_match_channels();
    }
    a.fields.get_mut(Field::LiveTvSearch).clear();
    cx.notify();
    if matches!(tab, Tab::Movies | Tab::Series) {
        let section = if tab == Tab::Movies { 1 } else { 2 };
        let portals = a
            .data
            .as_ref()
            .map(|data| data.iptv_portals())
            .unwrap_or_default();
        if let Some(portal) = portals.first() {
            let id = portal.id.clone();
            let stale = a.live_tv.portal.as_deref() != Some(id.as_str())
                || a.live_tv.section != section
                || (a.live_tv.items.is_empty() && !a.live_tv.xtream_loading);
            if stale {
                open_xtream(v, id, section, cx);
            }
        }
    }
}

fn expanded_preview(a: &Desktop, width: f32, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let frame = state.preview_frame.clone();
    let title = state
        .preview_title
        .clone()
        .or_else(|| {
            state
                .selected
                .as_ref()
                .and_then(|key| state.channels.iter().find(|channel| &channel.key == key))
                .map(|channel| channel.name.clone())
        })
        .unwrap_or_default();
    let pause_label = if state.preview_paused { "▶" } else { "II" };
    let loading = state.preview_loading && frame.is_none();
    let error = state.preview_error.clone();
    let overlay = row()
        .absolute()
        .bottom(px(18.))
        .left(px(18.))
        .right(px(18.))
        .gap(px(10.))
        .items_center()
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(pill("ltv-expanded-play", pause_label, true, cx, |v, cx| {
            toggle_preview_pause(v, cx)
        }))
        .child(preview_volume_controls(a, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_COLOR))
                .child(title),
        )
        .child(pill_window(
            "ltv-expanded-collapse",
            "⛶",
            false,
            cx,
            |v, window, cx| toggle_preview_expanded(v, window, cx),
        ));
    div()
        .relative()
        .w(px(width))
        .h_full()
        .min_h_0()
        .overflow_hidden()
        .bg(rgb(0x000000))
        .when_some(frame, |root, frame| {
            root.child(
                gpui::img(frame)
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
        })
        .when(loading, |root| {
            root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(muted_text(text(
                        cx,
                        "live_tv_loading_channel",
                        "Loading channel…",
                    ))),
            )
        })
        .when_some(error, |root, error| {
            root.child(
                div()
                    .absolute()
                    .top(px(24.))
                    .left(px(24.))
                    .right(px(24.))
                    .flex()
                    .justify_center()
                    .child(error_note(error)),
            )
        })
        .child(overlay)
        .on_mouse_move(cx.listener(|v, event, _, cx| drag_preview_volume(v, event, cx)))
        .on_mouse_up(
            gpui::MouseButton::Left,
            cx.listener(|v, _, _, cx| {
                if v.app().live_tv.preview_volume_drag.take().is_some() {
                    cx.notify();
                }
            }),
        )
}

pub(super) fn page(
    a: &Desktop,
    width: f32,
    _height: f32,
    _window: &mut Window,
    cx: &mut Context<Player>,
) -> Div {
    if a.live_tv.preview_expanded {
        return expanded_preview(a, width, cx);
    }
    let is_rtl = rtl(cx);
    let top = top_bar(a, cx);
    let body: AnyElement = match a.live_tv.tab {
        Tab::Live => live_body(a, cx).into_any_element(),
        Tab::Movies | Tab::Series => vod_body(a, cx).into_any_element(),
        Tab::Matches => matches_body(a, cx).into_any_element(),
        Tab::AddSource => manage_body(a, cx),
    };
    col()
        .w(px(width))
        .min_w_0()
        .h_full()
        .min_h_0()
        .overflow_hidden()
        .gap(px(12.))
        .px(px(16.))
        .pt(px(12.))
        .pb(px(12.))
        .when(is_rtl, |c| c.items_end())
        .child(top)
        .when_some(
            a.live_tv.error.as_ref().filter(|_| a.live_tv.tab == Tab::Live),
            |col, error| col.child(error_note(error.clone())),
        )
        .child(body)
        .on_mouse_move(cx.listener(|v, event, _, cx| drag_preview_volume(v, event, cx)))
        .on_mouse_up(
            gpui::MouseButton::Left,
            cx.listener(|v, _, _, cx| {
                if v.app().live_tv.preview_volume_drag.take().is_some() {
                    cx.notify();
                }
            }),
        )
}

fn top_bar(a: &Desktop, cx: &Context<Player>) -> Div {
    let state = &a.live_tv;
    let tabs = row().gap(px(6.)).flex_none().children(Tab::SECTIONS.map(|tab| {
        let (key, fallback) = tab.key();
        let label = text(cx, key, fallback);
        pill(
            ElementId::Name(format!("ltv-section-{}", tab as usize).into()),
            label,
            state.tab == tab,
            cx,
            move |v, cx| switch_section(v, tab, cx),
        )
    }));
    let matches_label = text(cx, "live_tv_source_tab_matches", "Matches");
    let matches = pill(
        "ltv-top-matches",
        matches_label,
        state.tab == Tab::Matches,
        cx,
        |v, cx| {
            let a = v.app();
            blur_live_inputs(a);
            a.live_tv.stop_preview();
            a.live_tv.tab = Tab::Matches;
            ensure_matches(v, cx);
            cx.notify();
        },
    );
    let add_label = text(cx, "live_tv_source_tab_add", "Add source");
    let add = pill(
        "ltv-top-add",
        add_label,
        state.tab == Tab::AddSource,
        cx,
        |v, cx| {
            let a = v.app();
            blur_live_inputs(a);
            a.live_tv.stop_preview();
            a.live_tv.tab = Tab::AddSource;
            cx.notify();
        },
    );
    let search = div().flex_1().min_w(px(160.)).child(input_field(
        Field::LiveTvSearch,
        "livetv-search",
        text(cx, "live_tv_search_channels_placeholder", "Search for a channel…"),
        a,
        cx,
    ));
    row()
        .w_full()
        .min_w_0()
        .gap(px(8.))
        .child(tabs)
        .child(matches)
        .child(add)
        .child(search)
}

fn live_body(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    row()
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h_0()
        .gap(px(12.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .when(a.live_tv.match_channels_title.is_none(), |r| {
            r.child(categories_column(a, cx))
        })
        .child(channels_column(a, cx))
        .child(preview_column(a, cx))
}

fn list_row(
    id: impl Into<ElementId>,
    label: String,
    count: Option<usize>,
    active: bool,
    dot: bool,
    is_rtl: bool,
    cx: &Context<Player>,
    action: impl Fn(&mut Player, &mut Context<Player>) + 'static,
) -> Stateful<Div> {
    let mut content = row()
        .w_full()
        .min_w_0()
        .justify_between()
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(
            row()
                .min_w_0()
                .gap(px(6.))
                .when(dot, |r| {
                    r.child(div().size(px(7.)).rounded_full().bg(rgb(ACCENT)))
                })
                .child(div().min_w_0().truncate().text_size(px(13.5)).child(label)),
        );
    if let Some(count) = count {
        content = content.child(
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(rgb(MUTED_COLOR))
                .child(count.to_string()),
        );
    }
    div()
        .id(id)
        .role(Role::Button)
        .w_full()
        .flex_none()
        .cursor_pointer()
        .px(px(10.))
        .py(px(9.))
        .rounded(px(9.))
        .border_1()
        .border_color(if active {
            rgba(0x3b82f680)
        } else {
            rgba(0xffffff00)
        })
        .bg(if active {
            rgba(0x1d4ed84d)
        } else {
            rgba(0xffffff00)
        })
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            action(v, cx);
        }))
        .child(content)
}

/// A category that stays hidden until the parental PIN is entered. Clicking it, or right-clicking
/// it, asks for the PIN before its channels are shown.
fn locked_category_row(
    id: impl Into<ElementId>,
    name: String,
    count: usize,
    is_rtl: bool,
    cx: &Context<Player>,
) -> Stateful<Div> {
    let label = format!("🔒 {name}");
    let click_name = name.clone();
    let right_name = name;
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(format!("{label} (locked)"))
        .w_full()
        .flex_none()
        .justify_between()
        .cursor_pointer()
        .px(px(10.))
        .py(px(9.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgba(0xffffff00))
        .bg(rgba(0xffffff00))
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .when(is_rtl, |r| r.flex_row_reverse())
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            open_parental_prompt(v, Some(click_name.clone()), cx);
        }))
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |v, _: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                open_parental_prompt(v, Some(right_name.clone()), cx);
            }),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .text_color(rgb(MUTED_COLOR))
                .child(label),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(rgb(MUTED_COLOR))
                .child(count.to_string()),
        )
}

fn categories_column(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let query = a.fields.get(Field::LiveTvCategorySearch).trim().to_lowercase();
    let hide_adult = hide_adult_channels(a);
    let total = if hide_adult {
        state.channels.len().saturating_sub(state.adult_channels.len())
    } else {
        state.channels.len()
    };
    let fav_count = state
        .favorites
        .iter()
        .filter(|key| !(hide_adult && state.adult_channels.contains(*key)))
        .count();
    let now = now_ms();
    let today_matches = state
        .matches
        .iter()
        .filter(|game| game.start_ms >= now - 12 * 3_600_000 && game.start_ms <= now + 36 * 3_600_000)
        .count();
    let mut categories = state.channel_categories.clone();
    if !query.is_empty() {
        categories.retain(|(name, _)| name.to_lowercase().contains(&query));
    }
    let header = row()
        .w_full()
        .justify_between()
        .gap(px(6.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(pane_heading(text(cx, "live_tv_categories_title", "Categories")))
        .child(
            row()
                .gap(px(6.))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(
                    div()
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .bg(rgba(0xffffff14))
                        .text_size(px(11.5))
                        .child("A–Z"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(MUTED_COLOR))
                        .child(format!(
                            "{} {}",
                            categories.len(),
                            text(cx, "live_tv_category_unit", "categories")
                        )),
                ),
        );
    let mut list: Vec<Stateful<Div>> = Vec::new();
    if query.is_empty() {
        let all_active = state.category.is_none() && !state.favorites_only;
        list.push(list_row(
            "ltv-cat-all",
            text(cx, "live_tv_all", "All").to_string(),
            Some(total),
            all_active,
            false,
            is_rtl,
            cx,
            |v, cx| {
                let state = &mut v.app().live_tv;
                state.category = None;
                state.favorites_only = false;
                cx.notify();
            },
        ));
        list.push(list_row(
            "ltv-cat-fav",
            format!("★ {}", text(cx, "live_tv_favorites", "Favorites")),
            Some(fav_count),
            state.favorites_only,
            false,
            is_rtl,
            cx,
            |v, cx| {
                let state = &mut v.app().live_tv;
                state.favorites_only = true;
                state.category = None;
                cx.notify();
            },
        ));
        list.push(list_row(
            "ltv-cat-matches",
            text(cx, "live_tv_today_matches", "Today's matches").to_string(),
            Some(today_matches),
            state.tab == Tab::Matches,
            true,
            is_rtl,
            cx,
            |v, cx| switch_section(v, Tab::Matches, cx),
        ));
    }
    for (index, (name, count)) in categories.iter().enumerate() {
        if hide_adult && adult::is_adult_text(name) {
            list.push(locked_category_row(
                ElementId::Name(format!("ltv-cat-{index}").into()),
                name.clone(),
                *count,
                is_rtl,
                cx,
            ));
            continue;
        }
        let active = state.category.as_deref() == Some(name.as_str());
        let value = name.clone();
        list.push(list_row(
            ElementId::Name(format!("ltv-cat-{index}").into()),
            name.clone(),
            Some(*count),
            active,
            false,
            is_rtl,
            cx,
            move |v, cx| {
                let state = &mut v.app().live_tv;
                state.category = Some(value.clone());
                state.favorites_only = false;
                cx.notify();
            },
        ));
    }
    pane(a)
        .w(px(250.))
        .flex_none()
        .child(header)
        .child(input_field(
            Field::LiveTvCategorySearch,
            "ltv-category-search",
            text(cx, "live_tv_search_categories", "Search categories"),
            a,
            cx,
        ))
        .child(
            div()
                .id("ltv-categories-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(list),
        )
}

fn channel_guide_label(a: &Desktop, channel: &Channel, now: i64, cx: &Context<Player>) -> String {
    let state = &a.live_tv;
    if state.selected.as_deref() == Some(channel.key.as_str()) {
        if state.guide_loading {
            return text(cx, "live_tv_guide_loading", "Loading guide…").to_string();
        }
        if state.guide_error.is_none()
            && let Some(view) = &state.guide
            && let Some(current) = view
                .programs
                .iter()
                .find(|program| program.start_ms <= now && now < program.end_ms)
        {
            return current.title.clone();
        }
    }
    if let Some(portal_id) = channel.addon_id.strip_prefix("xtream:")
        && let Some(guide) = state.live_guides.get(portal_id)
        && let Some(current) = guide.current(&channel.name, now)
    {
        return current.title.clone();
    }
    text(cx, "live_tv_no_guide", "No guide").to_string()
}

fn channels_column(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let query = a.fields.get(Field::LiveTvSearch).trim().to_string();
    let match_mode = state.match_channels_title.is_some();
    let hide_adult = hide_adult_channels(a);
    let mut filtered: Vec<usize> = if match_mode {
        state
            .match_channels_keys
            .as_ref()
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| {
                        let index = state.channels.iter().position(|channel| &channel.key == key)?;
                        (!(hide_adult && state.adult_channels.contains(&state.channels[index].key)))
                            .then_some(index)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        state
            .channels
            .iter()
            .enumerate()
            .filter_map(|(index, channel)| {
                ((!state.favorites_only || state.favorites.contains(&channel.key))
                    && !(hide_adult && state.adult_channels.contains(&channel.key))
                    && channel.in_category(state.category.as_deref())
                    && channel.matches_search(&query))
                .then_some(index)
            })
            .collect()
    };
    if !match_mode && state.sort_desc {
        filtered.sort_by(|&a, &b| {
            state.channels[b]
                .name
                .to_lowercase()
                .cmp(&state.channels[a].name.to_lowercase())
        });
    } else if !match_mode {
        filtered.sort_by(|&a, &b| {
            state.channels[a]
                .name
                .to_lowercase()
                .cmp(&state.channels[b].name.to_lowercase())
        });
    }
    let title = if let Some(title) = &state.match_channels_title {
        title.clone()
    } else if state.favorites_only {
        text(cx, "live_tv_favorites", "Favorites").to_string()
    } else {
        state
            .category
            .clone()
            .unwrap_or_else(|| text(cx, "live_tv_all_channels", "All channels").to_string())
    };
    let count_text = format!(
        "{} {}",
        filtered.len(),
        text(cx, "live_tv_channel_unit", "channels")
    );
    let header = row()
        .w_full()
        .justify_between()
        .gap(px(6.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(
            col()
                .gap(px(0.))
                .flex_1()
                .min_w_0()
                .child(pane_heading(title))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(MUTED_COLOR))
                        .child(count_text),
                ),
        )
        .child(
            row()
                .gap(px(6.))
                .flex_none()
                .when(is_rtl, |r| r.flex_row_reverse())
                .when(match_mode, |r| {
                    r.child(pill(
                        "ltv-match-back",
                        text(cx, "live_tv_matches_back", "‹ Matches"),
                        false,
                        cx,
                        |v, cx| {
                            let a = v.app();
                            a.live_tv.clear_match_channels();
                            a.live_tv.tab = Tab::Matches;
                            cx.notify();
                        },
                    ))
                })
                .when(!match_mode, |r| {
                    r.child(pill(
                        "ltv-sort",
                        if state.sort_desc { "Z–A" } else { "A–Z" },
                        false,
                        cx,
                        |v, cx| {
                            let state = &mut v.app().live_tv;
                            state.sort_desc = !state.sort_desc;
                            cx.notify();
                        },
                    ))
                    .child(pill(
                        "ltv-reload",
                        if state.loading {
                            "…".to_string()
                        } else {
                            "↻".to_string()
                        },
                        false,
                        cx,
                        |v, cx| reload(v, cx),
                    ))
                }),
        );
    let match_error = match_mode.then(|| state.match_channels_error.clone()).flatten();
    let body = if match_mode && state.match_channels_loading {
        div()
            .flex_1()
            .min_h_0()
            .p(px(8.))
            .child(muted_text(text(
                cx,
                "live_tv_match_channels_loading",
                "Finding channels…",
            )))
            .into_any_element()
    } else if let Some(error) = match_error {
        div()
            .flex_1()
            .min_h_0()
            .p(px(8.))
            .child(error_note(error))
            .into_any_element()
    } else if state.loading && !state.loaded {
        div()
            .flex_1()
            .min_h_0()
            .p(px(8.))
            .child(muted_text(text(cx, "live_tv_loading", "Loading channels…")))
            .into_any_element()
    } else if filtered.is_empty() {
        div()
            .flex_1()
            .min_h_0()
            .p(px(8.))
            .child(muted_text(if match_mode {
                text(
                    cx,
                    "live_tv_match_channels_empty",
                    "No channels found for this match.",
                )
            } else if state.channels.is_empty() {
                text(
                    cx,
                    "live_tv_empty",
                    "No channels yet. Add a TV addon, an M3U playlist or an Xtream portal in Add source.",
                )
            } else {
                text(cx, "live_tv_no_matches", "No channels match.")
            }))
            .into_any_element()
    } else {
        let weak = cx.weak_entity();
        let indices = std::rc::Rc::new(filtered);
        let row_indices = indices.clone();
        uniform_list("ltv-channels-list", indices.len(), move |rows, _window, app| {
            let indices = row_indices.clone();
            weak.update(app, |v, cx| {
                let Some(a) = v.desktop.as_ref() else {
                    return Vec::new();
                };
                let state = &a.live_tv;
                let now = now_ms();
                rows.filter_map(|row| {
                    let channel = state.channels.get(*indices.get(row)?)?;
                    let selected = state.selected.as_deref() == Some(channel.key.as_str());
                    let favorite = state.favorites.contains(&channel.key);
                    let guide = channel_guide_label(a, channel, now, cx);
                    Some(
                        div()
                            .h(px(62.))
                            .pb(px(6.))
                            .child(channel_list_row(a, channel, selected, favorite, guide, cx)),
                    )
                })
                .collect()
            })
            .unwrap_or_default()
        })
        .size_full()
        .into_any_element()
    };
    pane(a).w(px(340.)).flex_none().child(header).child(body)
}

fn channel_list_row(
    a: &Desktop,
    channel: &Channel,
    selected: bool,
    favorite: bool,
    guide: String,
    cx: &Context<Player>,
) -> Stateful<Div> {
    let is_rtl = rtl(cx);
    let logo = channel
        .logo
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty() && a.artwork.variant_outcome(url, 192) != Some(false))
        .map(str::to_string);
    let letter = channel
        .name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .collect::<String>();
    let mut avatar = div()
        .relative()
        .flex_none()
        .w(px(52.))
        .h(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .overflow_hidden()
        .bg(rgba(0xffffff14))
        .text_size(px(15.))
        .font_weight(FontWeight::BOLD)
        .child(letter);
    if let (Some(cache), Some(url)) = (a.data.as_ref().and_then(|data| data.images.clone()), logo) {
        avatar = avatar.child(
            div().absolute().inset_0().child(
                a.artwork
                    .fitted(cache, url, 192, 8., ObjectFit::Contain)
                    .size_full(),
            ),
        );
    }
    let fav_key = channel.key.clone();
    let select = channel.clone();
    let main_select = channel.clone();
    div()
        .id(ElementId::Name(format!("ltv-channel-{}", channel.key).into()))
        .role(Role::Button)
        .aria_label(channel.name.clone())
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .rounded(px(10.))
        .border_1()
        .border_color(if selected {
            rgba(0x3b82f680)
        } else {
            rgba(0xffffff12)
        })
        .bg(if selected { rgba(0x1d4ed84d) } else { rgba(CARD) })
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            open_guide(v, select.clone(), cx);
        }))
        .child(
            div()
                .id(ElementId::Name(format!("ltv-ch-main-{}", channel.key).into()))
                .role(Role::Button)
                .aria_label(format!("{} — {}", channel.name, guide))
                .flex()
                .items_center()
                .gap(px(10.))
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(8.))
                .cursor_pointer()
                .when(is_rtl, |r| r.flex_row_reverse())
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    open_guide(v, main_select.clone(), cx);
                }))
                .child(avatar)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.))
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(channel.name.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(MUTED_COLOR))
                                .child(guide),
                        ),
                ),
        )
        .child(
            div()
                .id(ElementId::Name(format!("ltv-fav-{}", channel.key).into()))
                .role(Role::Button)
                .aria_label(if favorite {
                    text(cx, "live_tv_remove_favorite", "Remove from favorites")
                } else {
                    text(cx, "live_tv_add_favorite", "Add to favorites")
                })
                .flex_none()
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(17.))
                .text_color(rgb(if favorite { 0xfacc15 } else { MUTED_COLOR }))
                .hover(|s| s.bg(rgba(CARD_HOVER)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    toggle_favorite(v, &fav_key, cx);
                }))
                .child(if favorite { "★" } else { "☆" }),
        )
}

fn preview_action_button(
    channel: Option<Channel>,
    id: &'static str,
    label: &'static str,
    active: bool,
    cx: &Context<Player>,
) -> Stateful<Div> {
    pill(id, label, active, cx, move |v, cx| {
        if let Some(channel) = channel.clone() {
            preview_button_action(v, channel, cx);
        }
    })
}

fn preview_full_button(
    channel: Option<Channel>,
    id: &'static str,
    label: &'static str,
    active: bool,
    cx: &Context<Player>,
) -> Stateful<Div> {
    let _ = channel;
    pill_window(id, label, active, cx, |v, window, cx| {
        toggle_preview_expanded(v, window, cx)
    })
}

fn pill_window(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &Context<Player>,
    action: impl Fn(&mut Player, &mut gpui::Window, &mut Context<Player>) + 'static,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .cursor_pointer()
        .flex_none()
        .px(px(14.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(if active { rgba(0xffffff00) } else { rgba(BORDER) })
        .bg(if active { rgb(ACCENT) } else { rgba(0xffffff0d) })
        .text_size(px(13.5))
        .text_color(rgb(TEXT_COLOR))
        .hover(move |s| if active { s } else { s.bg(rgba(CARD_HOVER)) })
        .on_click(cx.listener(move |v, _, window, cx| {
            cx.stop_propagation();
            action(v, window, cx);
        }))
        .child(label)
}

fn toggle_preview_pause(v: &mut Player, cx: &mut Context<Player>) {
    let state = &mut v.app().live_tv;
    let paused = !state.preview_paused;
    if let Some(preview) = &state.preview {
        let _ = preview
            .connection
            .try_send(crate::player::Command::SetPaused(paused));
        state.preview_paused = paused;
    }
    cx.notify();
}

fn preview_volume_controls(a: &Desktop, cx: &Context<Player>) -> Div {
    let state = &a.live_tv;
    let level = state.preview_volume.clamp(0., 1.);
    let muted = level <= 0.001;
    let width = PREVIEW_VOLUME_WIDTH;
    let fraction = level as f32;
    let left = state.preview_volume_left.clone();
    let speaker = div()
        .id("ltv-preview-mute")
        .role(Role::Button)
        .aria_label("Mute")
        .cursor_pointer()
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .on_click(cx.listener(|v, _, _, cx| preview_toggle_mute(v, cx)))
        .child(
            gpui::svg()
                .path(if muted { "icon-volume-muted" } else { "icon-volume" })
                .size(px(20.))
                .flex_none()
                .text_color(rgb(TEXT_COLOR)),
        );
    let track = div()
        .on_children_prepainted({
            let left = left.clone();
            move |bounds, _, _| {
                if let Some(first) = bounds.first() {
                    left.set(first.origin.x.into());
                }
            }
        })
        .id("ltv-preview-volume")
        .role(Role::Slider)
        .aria_label("Volume")
        .relative()
        .w(px(width))
        .h(px(24.))
        .flex()
        .items_center()
        .occlude()
        .cursor_pointer()
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |v, event: &gpui::MouseDownEvent, _, cx| {
                let left = left.get();
                let level = preview_volume_at(f32::from(event.position.x), left, width);
                v.app().live_tv.preview_volume_drag = Some((left, width, level));
                set_preview_volume(v, level, cx);
            }),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .overflow_hidden()
                .bg(rgba(0xffffff38))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(width * fraction))
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(rgb(0x3b82f6), 0.),
                            gpui::linear_color_stop(rgb(0x60a5fa), 1.),
                        )),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left(px((width - 16.) * fraction))
                .size(px(16.))
                .rounded_full()
                .bg(rgb(0xffffff)),
        );
    row().items_center().gap(px(6.)).child(speaker).child(track)
}

fn preview_column(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let selected = state
        .selected
        .as_ref()
        .and_then(|key| state.channels.iter().find(|channel| &channel.key == key))
        .cloned();
    let same_preview = selected
        .as_ref()
        .is_some_and(|channel| state.preview_key.as_deref() == Some(channel.key.as_str()));
    let frame = same_preview.then(|| state.preview_frame.clone()).flatten();
    let preview_error = same_preview.then(|| state.preview_error.clone()).flatten();
    let preview_loading = same_preview && state.preview_loading && frame.is_none();
    let play_label = if same_preview && !preview_loading && !state.preview_paused {
        "II"
    } else {
        "▶"
    };
    let screen_play = preview_action_button(selected.clone(), "ltv-preview-play", play_label, true, cx);
    let controls_play = preview_action_button(
        selected.clone(),
        "ltv-preview-play-controls",
        play_label,
        true,
        cx,
    );
    let volume = preview_volume_controls(a, cx);
    let full = preview_full_button(selected.clone(), "ltv-preview-full", "⛶", false, cx);
    let screen = div()
        .relative()
        .w_full()
        .h(px(300.))
        .flex_none()
        .rounded(px(12.))
        .overflow_hidden()
        .bg(rgb(0x05070d))
        .when_some(frame.clone(), |screen, frame| {
            screen.child(
                gpui::img(frame)
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
        })
        .when(frame.is_none(), |screen| {
            screen.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .when_some(selected.as_ref(), |s, channel| {
                        s.child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(TEXT_COLOR))
                                .child(channel.name.clone()),
                        )
                    })
                    .when(preview_loading, |s| {
                        s.child(muted_text(text(
                            cx,
                            "live_tv_loading_channel",
                            "Loading channel…",
                        )))
                    })
                    .when_some(preview_error.clone(), |s, error| s.child(error_note(error)))
                    .child(screen_play),
            )
        })
        .child(
            row()
                .absolute()
                .bottom(px(10.))
                .left(px(10.))
                .right(px(10.))
                .gap(px(8.))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(controls_play)
                .child(volume)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(40.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgba(0xffffff33))
                        .child(div().w(px(48.)).h(px(4.)).rounded_full().bg(rgb(ACCENT))),
                )
                .child(full),
        );
    let favorite = selected
        .as_ref()
        .is_some_and(|channel| state.favorites.contains(&channel.key));
    let favorite_button = selected.as_ref().map(|channel| {
        let key = channel.key.clone();
        let label = if favorite {
            text(cx, "live_tv_remove_favorite", "Remove from favorites")
        } else {
            text(cx, "live_tv_add_favorite", "Add to favorites")
        };
        div()
            .id("ltv-preview-fav")
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(px(16.))
            .text_color(rgb(if favorite { 0xfacc15 } else { MUTED_COLOR }))
            .hover(|s| s.bg(rgba(CARD_HOVER)))
            .on_click(cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                toggle_favorite(v, &key, cx);
            }))
            .child(if favorite { "★" } else { "☆" })
    });
    let caption = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(8.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(rgb(MUTED_COLOR))
                .when(is_rtl, |c| c.text_align(gpui::TextAlign::Right))
                .child(selected.as_ref().map_or_else(
                    || text(cx, "live_tv_preview_hint", "Choose a channel to show it here.").to_string(),
                    |channel| format!("{} · {}", channel.name, channel.addon_name),
                )),
        )
        .children(favorite_button);
    let guide_area = guide_panel(a, selected.as_ref(), cx);
    pane(a)
        .flex_1()
        .min_w_0()
        .child(screen)
        .child(caption)
        .child(guide_area)
}

fn guide_panel(a: &Desktop, selected: Option<&Channel>, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let Some(channel) = selected else {
        return col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(10.))
            .child(muted_text(text(
                cx,
                "live_tv_guide_hint",
                "Choose a channel to show the program guide.",
            )));
    };
    let channel_clone = channel.clone();
    let head = row()
        .w_full()
        .justify_between()
        .gap(px(8.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(pane_heading(channel.name.clone()))
        .child(pill("ltv-guide-reload", "↻", false, cx, move |v, cx| {
            let key = channel_clone.key.clone();
            {
                let state = &mut v.app().live_tv;
                state.epg.forget(&key);
                if let Some(portal_id) = channel_clone.addon_id.strip_prefix("xtream:") {
                    state.live_guides.remove(portal_id);
                    state.guide_refresh = true;
                }
            }
            open_guide(v, channel_clone.clone(), cx);
        }));
    let body: AnyElement = if state.guide_loading {
        muted_text(text(cx, "live_tv_guide_loading", "Loading guide…")).into_any_element()
    } else if let Some(error) = &state.guide_error {
        error_note(error.clone()).into_any_element()
    } else if let Some(view) = &state.guide {
        let now = now_ms();
        let current = view
            .programs
            .iter()
            .find(|program| program.start_ms <= now && now < program.end_ms);
        let upcoming: Vec<&epg::Program> = view
            .programs
            .iter()
            .filter(|program| program.start_ms > now)
            .take(24)
            .collect();
        if current.is_none() && upcoming.is_empty() {
            muted_text(text(
                cx,
                "live_tv_guide_empty",
                "No guide is available for this channel.",
            ))
            .into_any_element()
        } else {
            let mut list = col().w_full().gap(px(8.));
            if let Some(program) = current {
                let span = (program.end_ms - program.start_ms).max(1) as f32;
                let progress = ((now - program.start_ms) as f32 / span).clamp(0.0, 1.0);
                let minutes_left = ((program.end_ms - now) as f32 / 60_000.0).ceil().max(0.0) as i64;
                list = list.child(
                    col()
                        .w_full()
                        .gap(px(6.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .bg(rgba(0x1d4ed84d))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0x8ab4ff))
                                .child(text(cx, "live_tv_on_now", "ON NOW")),
                        )
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .gap(px(8.))
                                .when(is_rtl, |r| r.flex_row_reverse())
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(program.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(rgb(MUTED_COLOR))
                                        .child(format!(
                                            "{} - {}",
                                            clock(program.start_ms),
                                            clock(program.end_ms)
                                        )),
                                ),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(px(8.))
                                .items_center()
                                .when(is_rtl, |r| r.flex_row_reverse())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(4.))
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(rgba(0xffffff2e))
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(progress))
                                                .rounded_full()
                                                .bg(rgb(ACCENT)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.))
                                        .text_color(rgb(MUTED_COLOR))
                                        .child(format!(
                                            "{} {}",
                                            minutes_left,
                                            text(cx, "live_tv_min_left", "min left")
                                        )),
                                ),
                        )
                        .when_some(program.description.clone(), |col, description| {
                            col.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(MUTED_COLOR))
                                    .child(description),
                            )
                        }),
                );
            }
            if !upcoming.is_empty() {
                list = list.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(MUTED_COLOR))
                        .child(text(cx, "live_tv_up_next", "UP NEXT")),
                );
                list = list.children(upcoming.into_iter().map(|program| {
                    row()
                        .w_full()
                        .gap(px(10.))
                        .items_center()
                        .p(px(9.))
                        .rounded(px(8.))
                        .bg(rgba(CARD))
                        .when(is_rtl, |r| r.flex_row_reverse())
                        .child(
                            div()
                                .flex_none()
                                .w(px(92.))
                                .text_size(px(11.5))
                                .text_color(rgb(MUTED_COLOR))
                                .child(format!("{} - {}", clock(program.start_ms), clock(program.end_ms))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(program.title.clone()),
                        )
                }));
            }
            list.into_any_element()
        }
    } else {
        muted_text(text(
            cx,
            "live_tv_guide_empty",
            "No guide is available for this channel.",
        ))
        .into_any_element()
    };
    col().flex_1().min_h_0().w_full().gap(px(8.)).child(head).child(
        div()
            .id("ltv-guide-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(body),
    )
}

fn vod_body(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let hide_library = hide_adult_library(a);
    let portals = a
        .data
        .as_ref()
        .map(|data| data.iptv_portals())
        .unwrap_or_default();
    if portals.is_empty() {
        return pane(a)
            .flex_1()
            .min_h_0()
            .child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(muted_text(text(
                        cx,
                        "live_tv_xtream_no_portals",
                        "Add an Xtream portal in Add source first.",
                    ))),
            );
    }
    let section = if state.tab == Tab::Series { 2usize } else { 1usize };
    let portal_chips = row()
        .gap(px(6.))
        .flex_wrap()
        .when(is_rtl, |r| r.flex_row_reverse())
        .children(portals.iter().map(|portal| {
            let id = portal.id.clone();
            pill(
                ElementId::Name(format!("xt-portal-{}", portal.id).into()),
                portal.name.clone(),
                state.portal.as_deref() == Some(portal.id.as_str()),
                cx,
                move |v, cx| open_xtream(v, id.clone(), section, cx),
            )
        }));
    let account = match &state.account {
        Some((id, account)) if state.portal.as_deref() == Some(id.as_str()) => {
            let mut parts = Vec::new();
            match account.active {
                Some(true) => parts.push(text(cx, "live_tv_xtream_active", "Active").to_string()),
                Some(false) => parts.push(text(cx, "live_tv_xtream_inactive", "Inactive").to_string()),
                None => {}
            }
            if let Some(expires) = account.expires {
                parts.push(format!(
                    "{} {}",
                    text(cx, "live_tv_xtream_expires", "Expires"),
                    xtream::format_unix_date(expires)
                ));
            }
            muted_text(parts.join(" · "))
        }
        _ => div(),
    };
    let content: AnyElement = if state.portal.is_none() {
        pane(a)
            .flex_1()
            .min_h_0()
            .child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(muted_text(text(
                        cx,
                        "live_tv_xtream_choose",
                        "Choose a portal to browse its catalog.",
                    ))),
            )
            .into_any_element()
    } else if state.xtream_loading && state.items.is_empty() && state.episodes.is_empty() {
        pane(a)
            .flex_1()
            .min_h_0()
            .child(muted_text(text(cx, "live_tv_loading", "Loading channels…")))
            .into_any_element()
    } else if let Some(error) = &state.xtream_error {
        pane(a)
            .flex_1()
            .min_h_0()
            .child(error_note(error.clone()))
            .into_any_element()
    } else if let Some(series) = &state.series {
        let series_value = series.clone();
        let portal_id = state.portal.clone().unwrap_or_default();
        let back = pill("xt-series-back", "‹", false, cx, move |v, cx| {
            let _ = &series_value;
            v.app().live_tv.series = None;
            v.app().live_tv.episodes.clear();
            cx.notify();
        });
        let head = row()
            .gap(px(8.))
            .when(is_rtl, |r| r.flex_row_reverse())
            .child(back)
            .child(pane_heading(series.name.clone()));
        let rows: Vec<AnyElement> = state
            .episodes
            .iter()
            .map(|episode| {
                let url = portal_url(
                    a,
                    &portal_id,
                    Section::Series,
                    &episode.id,
                    episode.container_extension.as_deref().unwrap_or("mp4"),
                );
                let title = format!(
                    "S{:02}E{:02} · {}",
                    episode.season, episode.episode, episode.title
                );
                let label = format!("{} {}", series.name, title);
                let base = row()
                    .id(ElementId::Name(format!("xt-episode-{}", episode.id).into()))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .w_full()
                    .p(px(10.))
                    .rounded(px(9.))
                    .bg(rgba(CARD))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(CARD_HOVER)))
                    .when(is_rtl, |r| r.flex_row_reverse())
                    .child(div().text_size(px(13.5)).child(title));
                let item = if let Some(url) = url {
                    base.on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.open_live_channel(label.clone(), url.clone(), Vec::new(), cx);
                    }))
                } else {
                    base
                };
                item.into_any_element()
            })
            .collect();
        pane(a)
            .flex_1()
            .min_h_0()
            .child(head)
            .child(
                div()
                    .id("xt-episodes-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(rows),
            )
            .into_any_element()
    } else {
        let query = a.fields.get(Field::LiveTvSearch).trim().to_lowercase();
        let mut category_list: Vec<Stateful<Div>> = Vec::new();
        let cat_query = a.fields.get(Field::LiveTvCategorySearch).trim().to_lowercase();
        let all_active = state.vod_category.is_none();
        let visible_total = if hide_library {
            state.items.len().saturating_sub(state.adult_items.len())
        } else {
            state.items.len()
        };
        category_list.push(list_row(
            "xt-cat-all",
            text(cx, "live_tv_all", "All").to_string(),
            Some(visible_total),
            all_active,
            false,
            is_rtl,
            cx,
            |v, cx| {
                v.app().live_tv.vod_category = None;
                cx.notify();
            },
        ));
        let category_counts = if hide_library {
            &state.vod_counts_visible
        } else {
            &state.vod_counts_all
        };
        let visible_categories = state
            .categories
            .iter()
            .filter(|category| !hide_library || !state.adult_categories.contains(&category.id))
            .count();
        for (index, category) in state.categories.iter().enumerate() {
            if hide_library && state.adult_categories.contains(&category.id) {
                continue;
            }
            if !cat_query.is_empty() && !category.name.to_lowercase().contains(&cat_query) {
                continue;
            }
            let active = state.vod_category.as_deref() == Some(category.id.as_str());
            let count = category_counts.get(category.id.as_str()).copied().unwrap_or(0);
            let id = category.id.clone();
            category_list.push(list_row(
                ElementId::Name(format!("xt-cat-{index}").into()),
                category.name.clone(),
                Some(count),
                active,
                false,
                is_rtl,
                cx,
                move |v, cx| {
                    v.app().live_tv.vod_category = Some(id.clone());
                    cx.notify();
                },
            ));
        }
        let categories = pane(a)
            .w(px(250.))
            .flex_none()
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .when(is_rtl, |r| r.flex_row_reverse())
                    .child(pane_heading(text(cx, "live_tv_categories_title", "Categories")))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED_COLOR))
                            .child(format!(
                                "{} {}",
                                visible_categories,
                                text(cx, "live_tv_category_unit", "categories")
                            )),
                    ),
            )
            .child(input_field(
                Field::LiveTvCategorySearch,
                "ltv-category-search",
                text(cx, "live_tv_search_categories", "Search categories"),
                a,
                cx,
            ))
            .child(
                div()
                    .id("xt-categories-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(category_list),
            );
        let sec = match section {
            1 => Section::Movies,
            _ => Section::Series,
        };
        let visible: Vec<&VodItem> = state
            .items
            .iter()
            .filter(|item| !hide_library || !state.adult_items.contains(&item.id))
            .filter(|item| {
                state
                    .vod_category
                    .as_ref()
                    .is_none_or(|id| &item.category_id == id)
            })
            .filter(|item| query.is_empty() || item.name.to_lowercase().contains(&query))
            .collect();
        let cards: Vec<AnyElement> = visible
            .iter()
            .take(300)
            .map(|item| xstream_card(a, cx, &portal_id_of(state), sec, item).into_any_element())
            .collect();
        let items_pane = pane(a)
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .when(is_rtl, |r| r.flex_row_reverse())
                    .child(pane_heading(if sec == Section::Movies {
                        text(cx, "live_tv_xtream_movies", "Movies")
                    } else {
                        text(cx, "live_tv_xtream_series", "Series")
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED_COLOR))
                            .child(format!(
                                "{} {}",
                                visible.len(),
                                if sec == Section::Movies {
                                    text(cx, "live_tv_movie_unit", "movies")
                                } else {
                                    text(cx, "live_tv_series_unit", "series")
                                }
                            )),
                    ),
            )
            .child(if visible.is_empty() && !state.xtream_loading {
                muted_text(text(cx, "live_tv_xtream_no_items", "Nothing to show here.")).into_any_element()
            } else {
                div()
                    .id("xt-items-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .w_full()
                    .child(div().w_full().flex().flex_wrap().gap(px(10.)).children(cards))
                    .into_any_element()
            });
        row()
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .when(is_rtl, |r| r.flex_row_reverse())
            .child(categories)
            .child(items_pane)
            .into_any_element()
    };
    col()
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h_0()
        .gap(px(8.))
        .when(is_rtl, |c| c.items_end())
        .child(
            row()
                .w_full()
                .gap(px(8.))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(portal_chips)
                .child(account),
        )
        .child(content)
}

fn portal_id_of(state: &State) -> String {
    state.portal.clone().unwrap_or_default()
}

fn portal_url(a: &Desktop, portal_id: &str, section: Section, id: &str, ext: &str) -> Option<String> {
    let data = a.data.as_ref()?;
    let portal = data
        .iptv_portals()
        .into_iter()
        .find(|portal| portal.id == portal_id)?;
    Some(portal.stream_url(section, id, ext))
}

const VOD_IMAGE_EDGE: u32 = 384;

fn xstream_card(
    a: &Desktop,
    cx: &Context<Player>,
    portal_id: &str,
    section: Section,
    item: &VodItem,
) -> Stateful<Div> {
    let name = item.name.clone();
    let letter = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .collect::<String>();
    let item_play = item.clone();
    let portal_key = portal_id.to_string();
    let section_index = match section {
        Section::Live => 0,
        Section::Movies => 1,
        Section::Series => 2,
    };
    let cache = a.data.as_ref().and_then(|data| data.images.clone());
    let poster_url = item
        .image
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .filter(|url| a.artwork.variant_outcome(url, VOD_IMAGE_EDGE) != Some(false))
        .map(str::to_string);
    let mut poster = div()
        .relative()
        .w_full()
        .h(px(200.))
        .flex_none()
        .rounded(px(8.))
        .overflow_hidden()
        .bg(rgba(0xffffff12))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(0xffffff66))
                .child(letter),
        );
    if let (Some(cache), Some(url)) = (cache, poster_url) {
        poster = poster.child(
            div()
                .absolute()
                .inset_0()
                .child(a.artwork.panel(cache, url, VOD_IMAGE_EDGE, 8.).size_full()),
        );
    }
    div()
        .id(ElementId::Name(
            format!("xt-item-{}-{}", item.section, item.id).into(),
        ))
        .role(Role::Button)
        .aria_label(name.clone())
        .cursor_pointer()
        .w(px(150.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(8.))
        .rounded(px(12.))
        .border_1()
        .border_color(rgba(BORDER))
        .bg(rgba(CARD))
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            match section_index {
                2 => open_series(v, portal_key.clone(), item_play.clone(), cx),
                _ => {
                    let a = v.app();
                    if let Some(url) = portal_url(
                        a,
                        &portal_key,
                        section,
                        &item_play.id,
                        item_play.container_extension.as_deref().unwrap_or("mp4"),
                    ) {
                        let portal_name = a
                            .data
                            .as_ref()
                            .and_then(|data| data.iptv_portals().into_iter().find(|p| p.id == portal_key))
                            .map(|p| p.name)
                            .unwrap_or_default();
                        let title = format!("{} · {}", item_play.name, portal_name);
                        v.open_live_channel(title, url, Vec::new(), cx);
                    }
                }
            }
        }))
        .child(poster)
        .child(div().w_full().truncate().text_size(px(13.5)).child(name))
}

fn match_logo(a: &Desktop, url: Option<&str>, size: f32, fallback: &str) -> Div {
    let remote = url
        .map(str::trim)
        .filter(|url| url.starts_with("http"))
        .map(str::to_owned);
    let letter = fallback
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .collect::<String>();
    let mut badge = div()
        .relative()
        .flex_none()
        .w(px(size))
        .h(px(size))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.38))
        .font_weight(FontWeight::BOLD)
        .text_color(rgba(0xffffffb3))
        .child(letter);
    if remote.is_none() {
        badge = badge.rounded_full().bg(rgba(0xffffff14));
    }
    if let (Some(cache), Some(url)) = (a.data.as_ref().and_then(|data| data.images.clone()), remote) {
        badge = badge.child(
            div().absolute().inset_0().child(
                a.artwork
                    .fitted(cache, url, (size * 2.) as u32, 8., ObjectFit::Contain)
                    .size_full(),
            ),
        );
    }
    badge
}

fn match_side(team: &nuvio_iptv::matches::Team, a: &Desktop) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(5.))
        .child(match_logo(a, team.logo.as_deref(), 42., &team.name))
        .child(
            div()
                .w_full()
                .truncate()
                .text_align(gpui::TextAlign::Center)
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_COLOR))
                .child(team.name.clone()),
        )
}

fn match_card(index: usize, game: &Match, a: &Desktop, is_rtl: bool, cx: &Context<Player>) -> Stateful<Div> {
    let live = game.state == "in";
    let finished = game.state == "post";
    let upcoming = !live && !finished;
    let detail = game.detail.clone().unwrap_or_default();
    let click = game.clone();
    let top = {
        let mut top = row()
            .w_full()
            .items_center()
            .gap(px(7.))
            .when(is_rtl, |r| r.flex_row_reverse())
            .child(match_logo(a, game.league_logo.as_deref(), 18., &game.league))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED_COLOR))
                    .child(game.league.clone()),
            );
        if live {
            let words = if detail.trim().is_empty() {
                text(cx, "live_tv_live", "LIVE").to_owned()
            } else {
                format!("{} {}", text(cx, "live_tv_live", "LIVE"), detail.trim())
            };
            top = top.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(7.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .bg(rgb(0xe5383b))
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child("●")
                    .child(words),
            );
        } else {
            let when = if !detail.trim().is_empty() {
                detail.clone()
            } else if finished {
                "FT".to_owned()
            } else {
                clock(game.start_ms)
            };
            top = top.child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if finished {
                        rgb(MUTED_COLOR)
                    } else {
                        rgb(TEXT_COLOR)
                    })
                    .child(when),
            );
        }
        top
    };
    let has_teams = !game.home.name.trim().is_empty() && !game.away.name.trim().is_empty();
    let body = if has_teams {
        let score = if upcoming {
            text(cx, "live_tv_vs", "vs").to_owned()
        } else {
            let value =
                |team: &nuvio_iptv::matches::Team| team.score.clone().unwrap_or_else(|| "-".to_owned());
            format!("{}  {}", value(&game.home), value(&game.away))
        };
        row()
            .w_full()
            .flex_1()
            .items_center()
            .gap(px(10.))
            .when(is_rtl, |r| r.flex_row_reverse())
            .child(match_side(&game.home, a))
            .child(
                div()
                    .w(px(66.))
                    .flex_none()
                    .text_center()
                    .text_size(px(if upcoming { 13. } else { 20. }))
                    .font_weight(if upcoming {
                        FontWeight::BOLD
                    } else {
                        FontWeight::BLACK
                    })
                    .text_color(if upcoming {
                        rgba(0xffffff8c)
                    } else {
                        rgb(TEXT_COLOR)
                    })
                    .child(score),
            )
            .child(match_side(&game.away, a))
    } else {
        let title = if !game.home.name.trim().is_empty() {
            game.home.name.clone()
        } else {
            game.title()
        };
        row()
            .w_full()
            .flex_1()
            .items_center()
            .gap(px(12.))
            .when(is_rtl, |r| r.flex_row_reverse())
            .child(match_logo(a, game.league_logo.as_deref(), 38., &game.league))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT_COLOR))
                    .line_clamp(2)
                    .child(title),
            )
    };
    let channels = game
        .broadcasts
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("   ");
    let channel_line = if channels.trim().is_empty() {
        text(cx, "live_tv_matches_search_channels", "Search your portals").to_owned()
    } else {
        channels
    };
    let footer = row()
        .w_full()
        .items_center()
        .gap(px(6.))
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(div().flex_none().text_size(px(11.)).child("📺"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(rgb(MUTED_COLOR))
                .child(channel_line),
        );
    div()
        .id(ElementId::Name(format!("match-{index}").into()))
        .role(Role::Button)
        .aria_label(game.title())
        .cursor_pointer()
        .flex_none()
        .w(px(300.))
        .h(px(184.))
        .p(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(rgba(0xffffff12))
        .bg(rgba(CARD))
        .hover(|s| s.bg(rgba(CARD_HOVER)))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(8.))
        .on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            open_match_channels(v, click.clone(), cx);
        }))
        .child(top)
        .child(body)
        .child(footer)
}

fn matches_body(a: &Desktop, cx: &Context<Player>) -> Div {
    let is_rtl = rtl(cx);
    let state = &a.live_tv;
    let head = row()
        .w_full()
        .justify_between()
        .when(is_rtl, |r| r.flex_row_reverse())
        .child(pane_heading(text(cx, "live_tv_source_tab_matches", "Matches")))
        .child(pill(
            "matches-refresh",
            if state.matches_loading {
                text(cx, "live_tv_matches_loading", "Loading matches…").to_string()
            } else {
                text(cx, "live_tv_matches_refresh", "Refresh matches").to_string()
            },
            false,
            cx,
            |v, cx| refresh_matches(v, cx),
        ));
    let list: AnyElement = if state.matches_loading && state.matches.is_empty() {
        muted_text(text(cx, "live_tv_matches_loading", "Loading matches…")).into_any_element()
    } else if state.matches.is_empty() {
        muted_text(text(cx, "live_tv_matches_empty", "No matches right now.")).into_any_element()
    } else {
        let mut shelves: Vec<(String, Vec<usize>)> = Vec::new();
        let live: Vec<usize> = state
            .matches
            .iter()
            .enumerate()
            .filter_map(|(index, game)| (game.state == "in").then_some(index))
            .collect();
        if !live.is_empty() {
            shelves.push((text(cx, "live_tv_matches_live_now", "Live now").to_owned(), live));
        }
        for (index, game) in state.matches.iter().enumerate() {
            if game.state == "in" {
                continue;
            }
            if let Some((_, games)) = shelves.iter_mut().find(|(name, _)| name == &game.league) {
                games.push(index);
            } else {
                shelves.push((game.league.clone(), vec![index]));
            }
        }
        col()
            .w_full()
            .gap(px(18.))
            .pt(px(4.))
            .children(shelves.into_iter().enumerate().map(|(shelf, (title, indices))| {
                col()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(4.))
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT_COLOR))
                            .child(title),
                    )
                    .child(
                        row()
                            .id(ElementId::Name(format!("match-shelf-{shelf}").into()))
                            .w_full()
                            .gap(px(12.))
                            .overflow_x_scroll()
                            .restrict_scroll_to_axis()
                            .steer(gpui::Axis::Horizontal, cx)
                            .children(indices.into_iter().map(|index| {
                                match_card(index, &state.matches[index], a, is_rtl, cx).into_any_element()
                            })),
                    )
                    .into_any_element()
            }))
            .into_any_element()
    };
    pane(a).flex_1().min_h_0().child(head).child(
        div()
            .id("matches-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(list),
    )
}

fn manage_body(a: &Desktop, cx: &Context<Player>) -> AnyElement {
    let Some(data) = a.data.as_ref() else {
        return pane(a)
            .flex_1()
            .min_h_0()
            .child(muted_text("No profile"))
            .into_any_element();
    };
    let portals = data.iptv_portals();
    let playlists = data.iptv_playlists();
    let is_rtl = rtl(cx);
    let mut portal_list: Vec<AnyElement> = portals
        .iter()
        .map(|portal| {
            let id = portal.id.clone();
            let edit_id = portal.id.clone();
            row()
                .w_full()
                .justify_between()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(rgba(CARD))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(portal.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(MUTED_COLOR))
                                .child(format!("{} · {}", portal.server, portal.username)),
                        ),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .flex_none()
                        .when(is_rtl, |r| r.flex_row_reverse())
                        .child(pill(
                            ElementId::Name(format!("portal-edit-{}", portal.id).into()),
                            text(cx, "live_tv_manage_edit", "Edit"),
                            false,
                            cx,
                            move |v, cx| edit_portal(v, &edit_id, cx),
                        ))
                        .child(pill(
                            ElementId::Name(format!("portal-remove-{}", portal.id).into()),
                            text(cx, "live_tv_manage_remove", "Remove"),
                            false,
                            cx,
                            move |v, cx| remove_portal(v, &id, cx),
                        )),
                )
                .into_any_element()
        })
        .collect();
    if portal_list.is_empty() {
        portal_list
            .push(muted_text(text(cx, "live_tv_manage_no_portals", "No portals saved.")).into_any_element());
    }
    let mut playlist_list: Vec<AnyElement> = playlists
        .iter()
        .map(|playlist| {
            let id = playlist.id.clone();
            let edit_id = playlist.id.clone();
            row()
                .w_full()
                .justify_between()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(rgba(CARD))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(playlist.name.clone()),
                        )
                        .child(
                            div()
                                .max_w(px(520.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(MUTED_COLOR))
                                .child(playlist.source.clone()),
                        ),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .flex_none()
                        .when(is_rtl, |r| r.flex_row_reverse())
                        .child(pill(
                            ElementId::Name(format!("playlist-edit-{}", playlist.id).into()),
                            text(cx, "live_tv_manage_edit", "Edit"),
                            false,
                            cx,
                            move |v, cx| edit_playlist(v, &edit_id, cx),
                        ))
                        .child(pill(
                            ElementId::Name(format!("playlist-remove-{}", playlist.id).into()),
                            text(cx, "live_tv_manage_remove", "Remove"),
                            false,
                            cx,
                            move |v, cx| remove_playlist(v, &id, cx),
                        )),
                )
                .into_any_element()
        })
        .collect();
    if playlist_list.is_empty() {
        playlist_list.push(
            muted_text(text(cx, "live_tv_manage_no_playlists", "No playlists saved.")).into_any_element(),
        );
    }
    let portals_card = card(a)
        .child(section_label(text(
            cx,
            "live_tv_manage_portals",
            "XTREAM PORTALS",
        )))
        .child(muted_text(text(
            cx,
            "live_tv_manage_portal_hint",
            "Xtream Codes portal (live, movies and series).",
        )))
        .children(portal_list)
        .child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(div().flex_1().min_w(px(150.)).child(input_field(
                    Field::PortalName,
                    "portal-name",
                    text(cx, "live_tv_manage_name", "Name"),
                    a,
                    cx,
                )))
                .child(div().flex_1().min_w(px(220.)).child(input_field(
                    Field::PortalServer,
                    "portal-server",
                    text(cx, "live_tv_manage_server", "Server URL or get.php link"),
                    a,
                    cx,
                )))
                .child(div().flex_1().min_w(px(140.)).child(input_field(
                    Field::PortalUsername,
                    "portal-username",
                    text(cx, "live_tv_manage_username", "Username"),
                    a,
                    cx,
                )))
                .child(div().flex_1().min_w(px(140.)).child(input_field(
                    Field::PortalPassword,
                    "portal-password",
                    text(cx, "live_tv_manage_password", "Password"),
                    a,
                    cx,
                ))),
        )
        .child(
            row()
                .gap(px(10.))
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(pill(
                    "portal-add",
                    if a.live_tv.editing_portal.is_some() {
                        text(cx, "live_tv_manage_save_portal", "Save portal")
                    } else {
                        text(cx, "live_tv_manage_add_portal", "Add portal")
                    },
                    true,
                    cx,
                    |v, cx| add_portal(v, cx),
                ))
                .when(a.live_tv.editing_portal.is_some(), |r| {
                    r.child(pill(
                        "portal-cancel",
                        text(cx, "live_tv_manage_cancel", "Cancel"),
                        false,
                        cx,
                        |v, cx| cancel_portal_edit(v, cx),
                    ))
                })
                .child(muted_text(text(
                    cx,
                    "live_tv_manage_infer_hint",
                    "Paste a get.php or player_api.php link to fill the portal.",
                ))),
        );
    let playlists_card = card(a)
        .child(section_label(text(
            cx,
            "live_tv_manage_playlists",
            "M3U PLAYLISTS",
        )))
        .child(muted_text(text(
            cx,
            "live_tv_manage_playlist_hint",
            "M3U or M3U8 playlist from a URL or a local file.",
        )))
        .children(playlist_list)
        .child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(div().flex_1().min_w(px(150.)).child(input_field(
                    Field::PlaylistName,
                    "playlist-name",
                    text(cx, "live_tv_manage_name", "Name"),
                    a,
                    cx,
                )))
                .child(div().flex_1().min_w(px(260.)).child(input_field(
                    Field::PlaylistSource,
                    "playlist-source",
                    text(cx, "live_tv_manage_source", "Playlist URL or file path"),
                    a,
                    cx,
                )))
                .child(pill(
                    "playlist-add",
                    if a.live_tv.editing_playlist.is_some() {
                        text(cx, "live_tv_manage_save_playlist", "Save playlist")
                    } else {
                        text(cx, "live_tv_manage_add_playlist", "Add playlist")
                    },
                    true,
                    cx,
                    |v, cx| add_playlist(v, cx),
                ))
                .when(a.live_tv.editing_playlist.is_some(), |r| {
                    r.child(pill(
                        "playlist-cancel",
                        text(cx, "live_tv_manage_cancel", "Cancel"),
                        false,
                        cx,
                        |v, cx| cancel_playlist_edit(v, cx),
                    ))
                }),
        );
    let parental = a.live_tv.parental;
    let unlocked = a.live_tv.parental_unlocked;
    let mut parental_card = card(a)
        .child(section_label(text(cx, "live_tv_parental_title", "PARENTAL CONTROLS")))
        .child(muted_text(text(
            cx,
            "live_tv_parental_hint",
            "Protect children from adult channels and hide the adult movies & series library. Right-click a locked category in Live TV to enter the PIN.",
        )));
    if !parental.pin_set {
        parental_card = parental_card.child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(div().flex_1().min_w(px(180.)).child(input_field(
                    Field::LiveTvParentalPin,
                    "parental-pin",
                    text(cx, "live_tv_parental_pin_placeholder", "Set a 4–8 digit PIN"),
                    a,
                    cx,
                )))
                .child(pill(
                    "parental-set-pin",
                    text(cx, "live_tv_parental_set_pin", "Set PIN"),
                    true,
                    cx,
                    |v, cx| set_parental_pin(v, cx),
                )),
        );
    } else {
        parental_card = parental_card.child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(pill(
                    "parental-hide-channels",
                    if parental.hide_channels {
                        text(cx, "live_tv_parental_hide_channels_on", "Hide adult channels: On")
                    } else {
                        text(
                            cx,
                            "live_tv_parental_hide_channels_off",
                            "Hide adult channels: Off",
                        )
                    },
                    parental.hide_channels,
                    cx,
                    move |v, cx| {
                        let Some(data) = v.app().data.clone() else { return };
                        if !v.app().live_tv.parental_unlocked {
                            open_parental_prompt(v, None, cx);
                            return;
                        }
                        let now = v.app().live_tv.parental;
                        let _ = data.save_iptv_parental_hide_channels(!now.hide_channels);
                        v.app().live_tv.parental = data.iptv_parental();
                        cx.notify();
                    },
                ))
                .child(pill(
                    "parental-hide-library",
                    if parental.hide_library {
                        text(
                            cx,
                            "live_tv_parental_hide_library_on",
                            "Hide adult movies & series: On",
                        )
                    } else {
                        text(
                            cx,
                            "live_tv_parental_hide_library_off",
                            "Hide adult movies & series: Off",
                        )
                    },
                    parental.hide_library,
                    cx,
                    move |v, cx| {
                        let Some(data) = v.app().data.clone() else { return };
                        if !v.app().live_tv.parental_unlocked {
                            open_parental_prompt(v, None, cx);
                            return;
                        }
                        let now = v.app().live_tv.parental;
                        let _ = data.save_iptv_parental_hide_library(!now.hide_library);
                        v.app().live_tv.parental = data.iptv_parental();
                        cx.notify();
                    },
                ))
                .when(unlocked, |r| {
                    r.child(pill(
                        "parental-lock",
                        text(cx, "live_tv_parental_lock", "Lock now"),
                        false,
                        cx,
                        |v, cx| lock_parental(v, cx),
                    ))
                })
                .when(!unlocked, |r| {
                    r.child(pill(
                        "parental-unlock",
                        text(cx, "live_tv_parental_unlock_button", "Unlock with PIN"),
                        false,
                        cx,
                        |v, cx| open_parental_prompt(v, None, cx),
                    ))
                }),
        );
        if unlocked {
            parental_card = parental_card.child(
                row()
                    .gap(px(8.))
                    .flex_wrap()
                    .when(is_rtl, |r| r.flex_row_reverse())
                    .child(div().flex_1().min_w(px(180.)).child(input_field(
                        Field::LiveTvParentalPin,
                        "parental-new-pin",
                        text(cx, "live_tv_parental_new_pin", "New PIN (4–8 digits)"),
                        a,
                        cx,
                    )))
                    .child(pill(
                        "parental-change-pin",
                        text(cx, "live_tv_parental_change_pin", "Change PIN"),
                        false,
                        cx,
                        |v, cx| set_parental_pin(v, cx),
                    ))
                    .child(pill(
                        "parental-remove-pin",
                        text(cx, "live_tv_parental_remove_pin", "Remove PIN"),
                        false,
                        cx,
                        |v, cx| remove_parental_pin(v, cx),
                    )),
            );
        } else {
            parental_card = parental_card.child(muted_text(text(
                cx,
                "live_tv_parental_locked_hint",
                "Enter the PIN to change these settings. Right-click the locked category in Live TV to unlock it.",
            )));
        }
    }
    let auto_sync = data.iptv_auto_sync();
    let syncing = a.live_tv.syncing;
    let sync_card = card(a)
        .child(section_label(text(cx, "live_tv_sync_title", "CATALOG SYNC")))
        .child(muted_text(text(
            cx,
            "live_tv_sync_hint",
            "Catalogs are saved on this device and synced automatically once a day when enabled.",
        )))
        .child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .when(is_rtl, |r| r.flex_row_reverse())
                .child(pill(
                    "iptv-sync-auto",
                    if auto_sync {
                        text(cx, "live_tv_sync_auto_on", "Auto sync (daily): On")
                    } else {
                        text(cx, "live_tv_sync_auto_off", "Auto sync (daily): Off")
                    },
                    auto_sync,
                    cx,
                    move |v, cx| {
                        let Some(data) = v.app().data.clone() else { return };
                        let _ = data.save_iptv_auto_sync(!auto_sync);
                        v.app().live_tv.sync_message = None;
                        cx.notify();
                    },
                ))
                .child(pill(
                    "iptv-sync-now",
                    if syncing {
                        text(cx, "live_tv_syncing", "Syncing…")
                    } else {
                        text(cx, "live_tv_sync_now", "Sync now")
                    },
                    false,
                    cx,
                    |v, cx| run_sync(v, cx),
                )),
        )
        .when_some(a.live_tv.sync_message.clone(), |card, message| {
            card.child(muted_text(message))
        });
    div()
        .id("ltv-manage-scroll")
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            col()
                .w_full()
                .gap(px(14.))
                .child(portals_card)
                .child(playlists_card)
                .child(parental_card)
                .child(sync_card),
        )
        .into_any_element()
}

fn section_label(title: &'static str) -> Div {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(MUTED_COLOR))
        .child(title)
}

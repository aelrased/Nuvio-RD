//! Easynews settings and search helpers: Settings → Services → Easynews and the built-in
//! Easynews source in the Sources window. The credentials live in one sealed per-profile row.
use super::{Data, Result, err, people};
use nuvio_core::meta::MetaDetails;
use nuvio_engines::usenet::easynews::{Query, Settings};

fn setting_key(profile: i32) -> String {
    format!("easynews_credentials.profile_{profile}")
}

fn year_of(info: &str) -> Option<i32> {
    let digits: String = info
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take(4)
        .collect();
    (digits.len() == 4).then(|| digits.parse().ok()).flatten()
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 256
        && !key.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Data {
    pub fn easynews_settings(&self) -> Settings {
        self.db
            .get_setting(&setting_key(self.profile))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_easynews_settings(&self, settings: &Settings) -> Result<()> {
        if !self.db.provider_credentials_available() {
            return Err("Unlock the operating system credential store to save Easynews.".into());
        }
        let settings = Settings {
            enabled: settings.enabled,
            username: settings.username.trim().to_string(),
            password: settings.password.clone(),
            min_size_mb: settings.min_size_mb.clamp(0, 100_000),
        };
        if settings.enabled && (settings.username.is_empty() || settings.password.is_empty()) {
            return Err("Enter the Easynews username and password first.".into());
        }
        self.db
            .set_setting(
                &setting_key(self.profile),
                &serde_json::to_string(&settings).map_err(err)?,
            )
            .map_err(err)
    }

    /// Whether this profile can search and play Easynews rows.
    pub fn easynews_available(&self) -> bool {
        self.engines.usenet.installed() && self.easynews_settings().usable()
    }

    /// The Easynews query for a title: TMDB alternative titles and the elCinema English name
    /// first, then the local Arabic/Franco/folded variants.
    pub(crate) async fn easynews_query(
        &self,
        meta: &MetaDetails,
        numbers: (Option<i32>, Option<i32>),
    ) -> Option<Query> {
        if !self.easynews_available() {
            return None;
        }
        if !nuvio_engines::usenet::streams::can_search(
            &meta.kind,
            &meta.id,
            numbers.0,
            numbers.1,
        ) {
            return None;
        }
        let year = meta.release_info.as_deref().and_then(year_of);
        let title = nuvio_core::title_names::base_search_title(&meta.name);
        let mut query = Query::from_playback(&title, &meta.kind, year, numbers.0, numbers.1)?;
        let mut tmdb_names = Vec::new();
        if let Some(settings) = self.metadata_preferences().ok().filter(|settings| settings.enabled) {
            let key = settings.effective_api_key(people::bundled_key());
            if valid_key(key) {
                let tmdb = self.metadata.tmdb();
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
            std::time::Duration::from_millis(900),
            nuvio_metadata::title_search::elcinema_names(&title),
        )
        .await
        .unwrap_or_default();
        let merged = nuvio_metadata::title_search::merge_aliases(&title, &[], &tmdb_names, &el_names, 6);
        let mut alt: Vec<String> = Vec::new();
        let mut push = |value: &str| {
            let value = value.trim();
            if value.is_empty() || value == title || alt.iter().any(|existing| existing == value) {
                return;
            }
            alt.push(value.to_string());
        };
        for value in &merged {
            push(value);
        }
        for value in &query.alt_titles {
            push(value);
        }
        query.alt_titles = alt;
        Some(query)
    }
}

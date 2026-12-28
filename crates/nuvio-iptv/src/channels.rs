//! Live TV channels from the addons' `tv` catalogs and the shared channel model.
//!
//! Listable `tv` catalogs only (no required extra besides `skip`), up to 5 pages per catalog,
//! channel identity = `<addon instance id>|<type>|<meta id>` (same key as NuvioAstra, so
//! favorites keep working), duplicates of one addon merged (genres united), channels without a
//! genre grouped under [`FALLBACK_CATEGORY`].
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

/// Channels a source may bring (large free IPTV portals often list 20k-60k live streams).
pub const MAX_CHANNELS: usize = 100_000;
/// Pages read from one `tv` catalog.
pub const MAX_PAGES_PER_CATALOG: u32 = 5;
pub const FALLBACK_CATEGORY: &str = "Other";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    /// `<addon instance>|tv|<meta id>`, `m3u:<playlist>|tv|<index>` or `xtream:<portal>|tv|<stream id>`.
    pub key: String,
    pub meta_id: String,
    pub content_type: String,
    pub name: String,
    pub logo: Option<String>,
    pub genres: Vec<String>,
    pub addon_name: String,
    pub addon_id: String,
    /// Direct stream address for M3U and Xtream live channels; addon channels resolve through
    /// the addon's `stream` resource by `meta_id`.
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

impl Channel {
    pub fn in_category(&self, category: Option<&str>) -> bool {
        let Some(category) = category else { return true };
        if category == FALLBACK_CATEGORY {
            return self.genres.iter().all(|genre| genre.trim().is_empty());
        }
        self.genres.iter().any(|genre| genre.trim() == category.trim())
    }

    pub fn matches_search(&self, query: &str) -> bool {
        let query = query.trim();
        if query.is_empty() {
            return true;
        }
        let lower = self.name.to_lowercase();
        lower.contains(&query.to_lowercase())
            || nuvio_core::title_names::arabic_normalized(&self.name)
                .contains(&nuvio_core::title_names::arabic_normalized(query))
    }
}

/// `addon_instance_id`-style key: `<instance>|tv|<meta id>`.
pub fn channel_key(instance: &str, content_type: &str, meta_id: &str) -> String {
    format!("{instance}|{content_type}|{meta_id}")
}

/// Splits `<instance>|<type>|<id>`; the id may itself contain `|`.
pub fn split_key(key: &str) -> Option<(&str, &str, &str)> {
    let mut parts = key.splitn(3, '|');
    let instance = parts.next()?;
    let kind = parts.next()?;
    let id = parts.next()?;
    (!instance.is_empty() && !kind.is_empty() && !id.is_empty()).then_some((instance, kind, id))
}

/// Duplicate channels of one key merge their genres (order kept), keeping the first name/logo.
pub fn merge(channels: Vec<Channel>) -> Vec<Channel> {
    let mut out: Vec<Channel> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for channel in channels {
        if let Some(&index) = positions.get(&channel.key) {
            let existing = &mut out[index];
            for genre in channel.genres {
                let genre = genre.trim().to_string();
                if !genre.is_empty() && !existing.genres.contains(&genre) {
                    existing.genres.push(genre);
                }
            }
            if existing.logo.is_none() {
                existing.logo = channel.logo;
            }
            if existing.url.is_none() {
                existing.url = channel.url;
                existing.headers = channel.headers;
            }
        } else if out.len() < MAX_CHANNELS {
            positions.insert(channel.key.clone(), out.len());
            out.push(channel);
        }
    }
    out
}

/// Category names with their channel counts, A–Z, [`FALLBACK_CATEGORY`] last.
pub fn categories(channels: &[Channel]) -> Vec<(String, usize)> {
    categories_filtered(channels.iter())
}

/// The same for any iterator of channels, so hidden channels can be skipped without cloning.
pub fn categories_filtered<'a>(channels: impl Iterator<Item = &'a Channel>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for channel in channels {
        let genres: Vec<&String> = channel
            .genres
            .iter()
            .filter(|genre| !genre.trim().is_empty())
            .collect();
        if genres.is_empty() {
            *counts.entry(FALLBACK_CATEGORY.into()).or_default() += 1;
        } else {
            let mut seen: Vec<&str> = Vec::new();
            for genre in genres {
                let name = genre.trim();
                if !name.is_empty() && !seen.contains(&name) {
                    seen.push(name);
                    *counts.entry(name.to_string()).or_default() += 1;
                }
            }
        }
    }
    let other = counts.remove(FALLBACK_CATEGORY);
    let mut list: Vec<(String, usize)> = counts.into_iter().collect();
    if let Some(other) = other {
        list.push((FALLBACK_CATEGORY.into(), other));
    }
    list
}

/// Whether a `tv` catalog can be listed without required extra properties other than `skip`.
pub fn catalog_is_listable(kind: &str, required_extras: &[String]) -> bool {
    kind.eq_ignore_ascii_case("tv")
        && required_extras
            .iter()
            .all(|extra| extra.eq_ignore_ascii_case("skip"))
}

/// Whether an addon's display name looks like a TV channel source (used for empty states).
pub fn looks_numeric_id(id: &str) -> bool {
    static NUMERIC: OnceLock<Regex> = OnceLock::new();
    NUMERIC
        .get_or_init(|| Regex::new(r"^[A-Za-z0-9_.:-]+$").expect("id regex"))
        .is_match(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(key: &str, name: &str, genres: &[&str]) -> Channel {
        Channel {
            key: key.into(),
            meta_id: key.rsplit('|').next().unwrap_or_default().into(),
            content_type: "tv".into(),
            name: name.into(),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            addon_name: "Addon".into(),
            addon_id: "addon".into(),
            ..Default::default()
        }
    }

    #[test]
    fn keys_split_and_merge_duplicates() {
        assert_eq!(
            split_key("addon:x|tv|42"),
            Some(("addon:x", "tv", "42"))
        );
        assert_eq!(split_key("m3u"), None);
        assert_eq!(
            channel_key("addon:x", "tv", "42"),
            "addon:x|tv|42"
        );
        let merged = merge(vec![
            channel("a|tv|1", "One", &["News"]),
            channel("a|tv|1", "One", &["Sport", "News"]),
            channel("b|tv|2", "Two", &[]),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].genres, ["News", "Sport"]);
        assert_eq!(merged[1].name, "Two");
    }

    #[test]
    fn categories_sort_alphabetically_with_other_last() {
        let channels = vec![
            channel("a|tv|1", "A", &["Sport"]),
            channel("a|tv|2", "B", &["News", " Sport "]),
            channel("a|tv|3", "C", &[]),
            channel("a|tv|4", "D", &[""]),
        ];
        assert_eq!(
            categories(&channels),
            vec![
                ("News".to_string(), 1),
                ("Sport".to_string(), 2),
                (FALLBACK_CATEGORY.to_string(), 2),
            ]
        );
        assert!(channels[2].in_category(Some(FALLBACK_CATEGORY)));
        assert!(channels[0].in_category(Some("Sport")));
        assert!(channels[0].in_category(None));
        assert!(!channels[0].in_category(Some("News")));
    }

    #[test]
    fn search_folds_arabic_spelling_variants() {
        let ch = channel("a|tv|1", "قناة الأخبار", &["News"]);
        assert!(ch.matches_search("الاخبار"));
        assert!(ch.matches_search("  "));
        assert!(!ch.matches_search("رياضة"));
        assert!(catalog_is_listable("tv", &["skip".into()]));
        assert!(!catalog_is_listable("tv", &["genre".into()]));
        assert!(!catalog_is_listable("movie", &[]));
    }
}

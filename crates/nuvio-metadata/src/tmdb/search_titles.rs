//! Search-title lookups for source searches (`Sources` window): TMDB alternative titles and
//! translations ordered English/Latin first, and the original-language title looked up from a
//! translated catalog name. Ported from NuvioAstra (`services/tmdb.rs`).
use super::TmdbService;
use super::normalize_media_type;
use nuvio_core::title_names;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const CACHE_LIMIT: usize = 512;

fn alt_titles_cache() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn original_title_cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn add_alt_title(
    english: &mut Vec<String>,
    latin: &mut Vec<String>,
    other: &mut Vec<String>,
    value: &str,
    english_hint: bool,
) {
    let value = value.trim();
    if value.is_empty()
        || english
            .iter()
            .chain(latin.iter())
            .chain(other.iter())
            .any(|existing| existing == value)
    {
        return;
    }
    if title_names::contains_arabic(value) {
        other.push(value.to_string());
    } else if english_hint {
        english.push(value.to_string());
    } else {
        latin.push(value.to_string());
    }
}

/// Parses TMDB `alternative_titles` + `translations` payloads and orders the names so English
/// and other Latin spellings come before Arabic/other-script names. Release searches use the
/// first few aliases, so English/transliterated names must be at the front.
pub fn collect_alt_titles(alt_payload: Option<&str>, trans_payload: Option<&str>) -> Vec<String> {
    let mut english: Vec<String> = Vec::new();
    let mut latin: Vec<String> = Vec::new();
    let mut other: Vec<String> = Vec::new();
    if let Some(payload) = alt_payload {
        if let Ok(body) = serde_json::from_str::<Value>(payload) {
            for key in ["titles", "results"] {
                if let Some(rows) = body.get(key).and_then(Value::as_array) {
                    for row in rows {
                        let Some(title) = row.get("title").and_then(Value::as_str) else {
                            continue;
                        };
                        let country = row
                            .get("iso_3166_1")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let english_hint = matches!(country, "US" | "GB" | "AU" | "CA" | "NZ" | "IE");
                        add_alt_title(&mut english, &mut latin, &mut other, title, english_hint);
                    }
                }
            }
        }
    }
    if let Some(payload) = trans_payload {
        if let Ok(body) = serde_json::from_str::<Value>(payload) {
            if let Some(rows) = body.get("translations").and_then(Value::as_array) {
                for row in rows {
                    let Some(data) = row.get("data") else { continue };
                    let Some(title) = data
                        .get("title")
                        .or_else(|| data.get("name"))
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    let language = row
                        .get("iso_639_1")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let english_hint = language.eq_ignore_ascii_case("en");
                    add_alt_title(&mut english, &mut latin, &mut other, title, english_hint);
                }
            }
        }
    }
    let mut out = english;
    out.extend(latin);
    out.extend(other);
    out.truncate(40);
    out
}

/// Other-language titles of one work (TMDB `alternative_titles` + `translations`), e.g. the
/// English and French names of an Arabic film, for catalog searches that use a different spelling
/// than the localized title shown in the app. Empty when the id is unknown or TMDB is off.
pub async fn alternative_titles_for_search(
    service: &TmdbService,
    api_key: &str,
    tmdb_id: &str,
    media_type: &str,
) -> Vec<String> {
    let tmdb_id = tmdb_id.trim();
    if tmdb_id.is_empty() || api_key.trim().is_empty() {
        return Vec::new();
    }
    let kind = match normalize_media_type(media_type).as_str() {
        "tv" => "tv",
        _ => "movie",
    };
    let cache_key = format!("{kind}:{tmdb_id}");
    if let Some(hit) = alt_titles_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&cache_key).cloned())
    {
        return hit;
    }
    let alt_endpoint = format!("{kind}/{tmdb_id}/alternative_titles");
    let trans_endpoint = format!("{kind}/{tmdb_id}/translations");
    let (alt, trans) = tokio::join!(
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            service.fetch::<Value>(&alt_endpoint, api_key, &[])
        ),
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            service.fetch::<Value>(&trans_endpoint, api_key, &[])
        ),
    );
    let alt_payload = alt.ok().flatten().map(|value| value.to_string());
    let trans_payload = trans.ok().flatten().map(|value| value.to_string());
    let out = collect_alt_titles(alt_payload.as_deref(), trans_payload.as_deref());
    if let Ok(mut cache) = alt_titles_cache().lock() {
        if cache.len() > CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(cache_key, out.clone());
    }
    out
}

#[derive(Debug, Deserialize, Default)]
struct SearchResults {
    #[serde(default)]
    results: Vec<SearchItem>,
}

#[derive(Debug, Deserialize, Default)]
struct SearchItem {
    #[serde(default)]
    original_name: Option<String>,
    #[serde(default)]
    original_title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    popularity: Option<f64>,
}

fn non_blank(value: Option<&String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The translated catalog name and its Arabic spelling variants (`ي/ى`, `ة/ه`, hamzas): TMDB
/// stores an Arabic title in exactly one of those forms (`الحب الاول` only answers as
/// `الحب الأول`). Also tries the clean title before the decorated one.
pub(crate) fn original_name_queries(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: String| {
        let value = value.trim().to_string();
        if !value.is_empty() && !out.iter().any(|existing| existing == &value) {
            out.push(value);
        }
    };
    let name = name.trim();
    let base = [" · ", " • ", " | "]
        .iter()
        .find_map(|separator| name.split_once(separator).map(|(head, _)| head.trim()))
        .unwrap_or(name);
    for candidate in [base, name] {
        push(candidate.to_string());
        let hamza: String = candidate
            .chars()
            .filter_map(|c| match c {
                'أ' | 'إ' | 'ؤ' | 'ٱ' => Some('ا'),
                '\u{0640}' | '\u{064B}'..='\u{065F}' | '\u{0670}' => None,
                other => Some(other),
            })
            .collect();
        push(hamza.clone());
        push(hamza.replace('ة', "ه"));
        push(hamza.replace('ى', "ي"));
        push(hamza.replace('ة', "ه").replace('ى', "ي"));
        push(title_names::arabic_normalized(candidate));
        if base == name {
            break;
        }
    }
    out
}

fn choose_original(results: &[SearchItem], query: &str, year: Option<i32>) -> Option<String> {
    let original = |item: &SearchItem| {
        non_blank(item.original_name.as_ref()).or_else(|| non_blank(item.original_title.as_ref()))
    };
    // Prefer a candidate whose release year matches the metadata (two translated series can
    // share a name), then an exact localized-name match; otherwise keep TMDB's order.
    let query_key = title_names::arabic_normalized(query).to_lowercase();
    let exact_name = |item: &SearchItem| {
        non_blank(item.name.as_ref())
            .or_else(|| non_blank(item.title.as_ref()))
            .is_some_and(|title| title_names::arabic_normalized(&title).to_lowercase() == query_key)
    };
    if let Some(year) = year {
        let year_text = year.to_string();
        if let Some(item) = results
            .iter()
            .filter(|item| original(item).is_some())
            .filter(|item| {
                item.first_air_date
                    .as_deref()
                    .or(item.release_date.as_deref())
                    .is_some_and(|date| date.starts_with(&year_text))
            })
            .max_by(|a, b| {
                exact_name(a).cmp(&exact_name(b)).then_with(|| {
                    a.popularity
                        .unwrap_or(0.0)
                        .total_cmp(&b.popularity.unwrap_or(0.0))
                })
            })
        {
            return original(item);
        }
    }
    if let Some(item) = results
        .iter()
        .find(|item| exact_name(item) && original(item).is_some())
    {
        return original(item);
    }
    results.iter().find_map(original)
}

async fn search_original_name(
    service: &TmdbService,
    api_key: &str,
    language: &str,
    media_type: &str,
    query: &str,
    year: Option<i32>,
) -> Option<String> {
    let endpoint = match media_type {
        "tv" => "search/tv",
        _ => "search/movie",
    };
    let language = if language.trim().is_empty() { "en" } else { language };
    let body: SearchResults = service
        .fetch(
            endpoint,
            api_key,
            &[
                ("language", language),
                ("query", query),
                ("page", "1"),
                ("include_adult", "false"),
            ],
        )
        .await?;
    choose_original(&body.results, query, year)
}

/// Looks up the original-language title of an addon work whose id is not a TMDB/IMDb one, via
/// TMDB's search on its displayed (possibly translated) name and year. Keyed by
/// language/media/name/year.
pub async fn original_title_for_search(
    service: &TmdbService,
    api_key: &str,
    language: &str,
    name: &str,
    content_type: &str,
    year: Option<i32>,
) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || api_key.trim().is_empty() {
        return None;
    }
    let media = match normalize_media_type(content_type).as_str() {
        "tv" => "tv",
        _ => "movie",
    };
    let cache_key = format!("{language}:{media}:{name}:{year:?}");
    if let Some(hit) = original_title_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&cache_key).cloned())
    {
        return Some(hit);
    }
    let mut found = None;
    for query in original_name_queries(name) {
        if let Some(value) = search_original_name(service, api_key, language, media, &query, year).await {
            found = Some(value);
            break;
        }
    }
    if let Some(value) = &found {
        if let Ok(mut cache) = original_title_cache().lock() {
            if cache.len() > CACHE_LIMIT {
                cache.clear();
            }
            cache.insert(cache_key, value.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternative_titles_prioritize_english_then_latin_then_arabic() {
        let alt = r#"{"titles":[
            {"iso_3166_1":"EG","title":"فيلم عربي"},
            {"iso_3166_1":"FR","title":"Le Film Arabe"},
            {"iso_3166_1":"US","title":"The Arabic Film"}
        ]}"#;
        let trans = r#"{"translations":[
            {"iso_639_1":"ar","data":{"title":"فيلم عربي"}},
            {"iso_639_1":"en","data":{"title":"The Arabic Movie"}},
            {"iso_639_1":"es","data":{"title":"La Pelicula Arabe"}}
        ]}"#;
        let names = collect_alt_titles(Some(alt), Some(trans));
        assert_eq!(names[0], "The Arabic Film");
        assert_eq!(names[1], "The Arabic Movie");
        assert!(names.iter().any(|name| name == "Le Film Arabe"));
        assert_eq!(names.last().map(String::as_str), Some("فيلم عربي"));
        assert!(collect_alt_titles(None, None).is_empty());
    }

    #[test]
    fn catalog_decorations_are_stripped_and_arabic_spellings_expand() {
        let queries = original_name_queries("الكذبة · ترتيب شاهد");
        assert_eq!(queries[0], "الكذبة");
        assert!(queries.contains(&"الكذبه".to_string()));
        assert!(queries.len() < 20);
    }

    #[test]
    fn original_title_prefers_matching_year_then_exact_name() {
        let item = |original: &str, name: &str, year: &str, popularity: f64| SearchItem {
            original_title: Some(original.into()),
            title: Some(name.into()),
            release_date: Some(format!("{year}-01-01")),
            popularity: Some(popularity),
            ..Default::default()
        };
        let results = vec![
            item("Original A", "Translated", "2020", 50.0),
            item("Original B", "Translated", "1999", 99.0),
        ];
        assert_eq!(
            choose_original(&results, "Translated", Some(1999)).as_deref(),
            Some("Original B")
        );
        assert_eq!(
            choose_original(&results, "Translated", None).as_deref(),
            Some("Original A")
        );
        assert_eq!(choose_original(&[], "Translated", None), None);
    }
}

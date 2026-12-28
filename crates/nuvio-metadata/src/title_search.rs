//! Search-title helpers shared by the Sources window and the indexer-backed sources:
//! the elCinema English-name fallback for Arabic titles, TMDB-first alias merging and local
//! Arabic/Franco/folded variants. Ported from NuvioAstra (`services/title_names.rs` and
//! `screens/streams.rs`); every variant is only a search query, never displayed.
use nuvio_core::title_names;
use nuvio_net::{HttpClient, NetConfig};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const ELCINEMA_BASE: &str = "https://elcinema.com";
const ELCINEMA_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const ELCINEMA_LOOKUP_TIMEOUT: Duration = Duration::from_secs(4);

fn elcinema_cache() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

type ElcinemaCell = Arc<tokio::sync::OnceCell<Vec<String>>>;

fn elcinema_inflight() -> &'static Mutex<HashMap<String, ElcinemaCell>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<String, ElcinemaCell>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn elcinema_client() -> Option<&'static HttpClient> {
    static CLIENT: OnceLock<Option<HttpClient>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            HttpClient::new(NetConfig {
                ipv4_only: false,
                timeout: Duration::from_secs(4),
                user_agent: "Atlas/1.0".into(),
            })
            .ok()
        })
        .as_ref()
}

async fn elcinema_get(url: &str) -> Option<String> {
    let client = elcinema_client()?;
    let headers = vec![
        ("User-Agent".to_string(), "Atlas/1.0".to_string()),
        ("Accept".to_string(), "text/html".to_string()),
    ];
    let response = tokio::time::timeout(
        ELCINEMA_REQUEST_TIMEOUT,
        client.request("GET", url, &headers, None, ELCINEMA_REQUEST_TIMEOUT),
    )
    .await
    .ok()?
    .ok()?;
    if !(200..300).contains(&response.status) {
        return None;
    }
    Some(response.body)
}

/// English names of an Arabic title from elCinema's English search page, best first, at most
/// two. The lookup is single-flight per normalized title (the Sources window asks for the same
/// title from several sources at once), and a timeout/failure is not cached so the next search
/// can retry. Empty for non-Arabic titles, offline, or no match.
pub async fn elcinema_names(title: &str) -> Vec<String> {
    if !title_names::contains_arabic(title) {
        return Vec::new();
    }
    let key = title_names::arabic_normalized(title);
    if let Some(names) = elcinema_cache()
        .lock()
        .expect("elcinema cache")
        .get(&key)
        .cloned()
    {
        return names;
    }
    let cell = elcinema_inflight()
        .lock()
        .expect("elcinema inflight")
        .entry(key.clone())
        .or_insert_with(|| Arc::new(tokio::sync::OnceCell::new()))
        .clone();
    let names = cell
        .get_or_init(|| async {
            let fetched = tokio::time::timeout(
                ELCINEMA_LOOKUP_TIMEOUT,
                elcinema_names_uncached(title),
            )
            .await
            .ok()
            .flatten();
            match fetched {
                Some(names) => {
                    if let Ok(mut cache) = elcinema_cache().lock() {
                        cache.insert(key.clone(), names.clone());
                    }
                    names
                }
                // Timed out or offline: let the caller continue with local variants, and do not
                // poison the cache with an empty answer.
                None => Vec::new(),
            }
        })
        .await
        .clone();
    if let Ok(mut inflight) = elcinema_inflight().lock() {
        if inflight.get(&key).is_some_and(|entry| Arc::ptr_eq(entry, &cell)) {
            inflight.remove(&key);
        }
    }
    names
}

async fn elcinema_names_uncached(title: &str) -> Option<Vec<String>> {
    // The English search page lists each work's English/Latin title next to its id, so one
    // request is enough.
    let search_url = format!("{ELCINEMA_BASE}/en/search/?q={}", percent_encode(title));
    let page = elcinema_get(&search_url).await?;
    let mut out: Vec<String> = Vec::new();
    // elCinema search also returns unrelated works with similar names; only keep a name whose
    // skeleton matches the searched title's own Franco forms.
    let franco = title_names::franco_variants(title);
    for name in title_names::search_work_titles(&page).into_iter().take(5) {
        if !title_names::title_matches(&franco, &name) {
            continue;
        }
        if !out.iter().any(|existing| existing == &name) {
            out.push(name);
        }
        if out.len() >= 2 {
            break;
        }
    }
    Some(out)
}

/// TMDB-first release aliases: original-title forms, English/Latin TMDB names, elCinema
/// fallback names, then the remaining TMDB spellings. Capped so indexer query slots are not
/// filled with unrelated translations. The title itself is never included.
pub fn merge_aliases(
    title: &str,
    original_forms: &[String],
    tmdb_names: &[String],
    el_names: &[String],
    max: usize,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if value.is_empty() || value == title.trim() || out.len() >= max {
            return;
        }
        if !out.iter().any(|existing| existing == value) {
            out.push(value.to_string());
        }
    };
    for form in original_forms {
        push(form);
    }
    let latin: Vec<&str> = tmdb_names
        .iter()
        .map(String::as_str)
        .filter(|value| !title_names::contains_arabic(value))
        .collect();
    let arabic: Vec<&str> = tmdb_names
        .iter()
        .map(String::as_str)
        .filter(|value| title_names::contains_arabic(value))
        .collect();
    for value in latin.iter().take(2) {
        push(value);
    }
    for value in el_names.iter().take(2) {
        push(value);
    }
    for value in latin.iter().skip(2).take(2) {
        push(value);
    }
    for value in arabic.iter().take(1) {
        push(value);
    }
    for value in el_names.iter().skip(2) {
        push(value);
    }
    for value in arabic.iter().skip(1) {
        push(value);
    }
    out.truncate(max);
    out
}

/// Local spellings of a work worth asking an indexer for: the cleaned title, its Arabic/Franco
/// or folded variants, and the original title's short forms and variants. Includes the title
/// itself first.
pub fn local_source_aliases(title: &str, original: Option<&str>, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if value.is_empty() || out.len() >= max || out.iter().any(|existing| existing == value) {
            return;
        }
        out.push(value.to_string());
    };
    let base = title_names::base_search_title(title);
    push(&base);
    for variant in title_names::variants(&base) {
        push(&variant);
    }
    if let Some(original) = original.map(str::trim).filter(|value| !value.is_empty()) {
        for form in title_names::original_title_forms(original) {
            push(&form);
            for variant in title_names::variants(&form) {
                push(&variant);
            }
        }
        for variant in title_names::variants(original) {
            push(&variant);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_aliases_puts_original_then_latin_then_cinema_before_arabic() {
        let tmdb = vec![
            "فيلم عربي".to_string(),
            "The Arabic Film".to_string(),
            "Le Film Arabe".to_string(),
            "Another Latin Name".to_string(),
        ];
        let el = vec!["El Film El Araby".to_string()];
        let merged = merge_aliases(
            "الفيلم العربي",
            &["Original Name".to_string()],
            &tmdb,
            &el,
            6,
        );
        assert_eq!(
            merged,
            vec![
                "Original Name",
                "The Arabic Film",
                "Le Film Arabe",
                "El Film El Araby",
                "Another Latin Name",
                "فيلم عربي"
            ]
        );
        // The title itself and duplicates are never included.
        let merged = merge_aliases("The Arabic Film", &[], &tmdb, &[], 6);
        assert!(!merged.iter().any(|value| value == "The Arabic Film"));
        assert_eq!(merged.iter().filter(|v| *v == "Le Film Arabe").count(), 1);
    }

    #[test]
    fn local_aliases_cover_arabic_franco_and_original_forms() {
        let aliases = local_source_aliases("ولاد رزق 3", Some("Welad Rizk 3 - The Return"), 20);
        assert_eq!(aliases[0], "ولاد رزق 3");
        assert!(aliases.iter().any(|value| value.contains("Welad Rizk 3")));
        assert!(!aliases.iter().any(|value| value == "El Feel El Azraq 2"));
        let franco = local_source_aliases("الحب الأول", None, 20);
        assert!(franco.iter().any(|value| value == "Al Hb alawl"));
        let decorated = local_source_aliases("الكذبة · ترتيب شاهد", None, 20);
        assert_eq!(decorated[0], "الكذبة");
        assert!(!decorated.iter().any(|value| value.contains("ترتيب شاهد")));
    }
}

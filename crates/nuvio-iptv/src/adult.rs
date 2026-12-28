//! Recognition of adult categories, channels and catalog items for child protection.
//! Matching is intentionally conservative: explicit words and phrases only, so ordinary titles
//! that merely contain a short substring are not hidden.

use crate::channels::Channel;
use crate::xtream::{Category, VodItem};
use std::collections::HashSet;

fn folded(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut space = true;
    for letter in value.to_lowercase().chars() {
        if letter.is_alphanumeric() {
            out.push(letter);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out
}

fn latin_adult(normalized: &str) -> bool {
    let without_adult_swim = normalized.replace("adult swim", " ");
    let tokens: Vec<&str> = without_adult_swim.split_whitespace().collect();
    const WORDS: &[&str] = &[
        "adult",
        "adults",
        "porn",
        "porno",
        "xxx",
        "erotic",
        "erotica",
        "hentai",
        "brazzers",
        "onlyfans",
        "playboy",
        "nude",
        "nudes",
        "naked",
        "nsfw",
        "r18",
        "xrated",
        "milf",
        "hardcore",
    ];
    tokens.iter().any(|token| WORDS.contains(token))
        || without_adult_swim.contains("for adult")
        || without_adult_swim.contains("adults only")
        || without_adult_swim.contains("x rated")
}

fn arabic_adult(value: &str) -> bool {
    let normalized = nuvio_core::title_names::arabic_normalized(value).to_lowercase();
    const WORDS: &[&str] = &[
        "للكبار",
        "للكبارفقط",
        "افلامالكبار",
        "قنواتالكبار",
        "كبارفقط",
        "اباحي",
        "اباحية",
        "سكس",
        "جنسي",
        "شهواني",
        "شهوانية",
        "عاري",
        "عارية",
    ];
    WORDS.iter().any(|word| normalized.contains(word))
}

/// Whether a category or channel name explicitly names adult content.
pub fn is_adult_text(value: &str) -> bool {
    let lower = value.to_lowercase();
    if lower.contains("+18") || lower.contains("18+") || lower.contains("18 +") {
        return true;
    }
    let normalized = folded(value);
    latin_adult(&normalized) || arabic_adult(value)
}

/// Whether an Xtream category is an adult category.
pub fn is_adult_category(category: &Category) -> bool {
    is_adult_text(&category.name)
}

/// Whether a Live TV channel belongs to adult content by its genre or name.
pub fn is_adult_channel(channel: &Channel) -> bool {
    is_adult_text(&channel.name) || channel.genres.iter().any(|genre| is_adult_text(genre))
}

/// IDs of the adult categories in a portal catalog.
pub fn adult_category_ids(categories: &[Category]) -> HashSet<String> {
    categories
        .iter()
        .filter(|category| is_adult_category(category))
        .map(|category| category.id.clone())
        .collect()
}

/// Whether a movie or series belongs to the hidden adult library.
pub fn is_adult_item(item: &VodItem, adult_categories: &HashSet<String>) -> bool {
    adult_categories.contains(&item.category_id) || is_adult_text(&item.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_portal_names_are_adult() {
        for name in [
            "XX | FOR ADULT",
            "ADULT +18 PORN",
            "XXX",
            "18+ Movies",
            "For Adults Only",
            "افلام للكبار فقط",
            "قنوات إباحية",
        ] {
            assert!(is_adult_text(name), "{name}");
        }
    }

    #[test]
    fn ordinary_names_are_not_adult() {
        for name in [
            "FIFA WC-REPLAYS",
            "KURDISH MOVIES",
            "Adult Swim",
            "Middlesex",
            "The Sex Lives of College Girls",
            "Sports",
        ] {
            assert!(!is_adult_text(name), "{name}");
        }
    }
}

//! Device-wide DNS-over-HTTPS preference kept in the shared global preferences file
//! (`nuvio_theme_settings.properties`, next to the app language). Every unrelated key is
//! preserved and multi-line or unbounded values are rejected.
use crate::{StorageError, settings_file::write_atomically};
use std::path::Path;

const MODE_KEY: &str = "dns_mode";
const URL_KEY: &str = "dns_custom_url";
const MODES: [&str; 5] = ["off", "cloudflare", "google", "quad9", "custom"];

fn valid_mode(mode: &str) -> bool {
    MODES.contains(&mode)
}

fn valid_url(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 2048 && !value.chars().any(|c| c.is_control() || c.is_whitespace()))
}

/// `Some((mode, custom_url))` when a valid choice was saved; `None` when absent or unreadable.
pub fn load(path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let props = crate::properties::parse_properties(&text);
    let mode = props.get(MODE_KEY)?.trim().to_ascii_lowercase();
    if !valid_mode(&mode) {
        return None;
    }
    let custom = props
        .get(URL_KEY)
        .map(|value| value.trim().to_string())
        .filter(|value| valid_url(value))
        .unwrap_or_default();
    Some((mode, custom))
}

/// Stores the choice without touching any other preference in the shared file.
pub fn save(path: &Path, mode: &str, custom_url: &str) -> Result<(), StorageError> {
    let mode = mode.trim().to_ascii_lowercase();
    let custom_url = custom_url.trim();
    if !valid_mode(&mode) || !valid_url(custom_url) {
        return Err(StorageError::Io("Invalid DNS preference.".into()));
    }
    let old = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(StorageError::Io(e.to_string())),
    };
    let mut text = old
        .lines()
        .filter(|l| {
            !l.split_once(['=', ':'])
                .is_some_and(|(k, _)| matches!(k.trim(), MODE_KEY | URL_KEY))
        })
        .collect::<Vec<_>>()
        .join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(MODE_KEY);
    text.push('=');
    text.push_str(&mode);
    text.push('\n');
    text.push_str(URL_KEY);
    text.push('=');
    text.push_str(custom_url);
    text.push('\n');
    write_atomically(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_the_dns_keys_and_rejects_multiline_values() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("nuvio_theme_settings.properties");
        std::fs::write(
            &p,
            "selected_app_language=ar\ndns_mode=off\ndns_custom_url=https://old.test/dns-query\n",
        )
        .unwrap();
        assert_eq!(
            load(&p),
            Some(("off".into(), "https://old.test/dns-query".into()))
        );
        save(&p, "custom", "https://dns.example.test/dns-query").unwrap();
        assert_eq!(
            load(&p),
            Some(("custom".into(), "https://dns.example.test/dns-query".into()))
        );
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("selected_app_language=ar"));
        let original = std::fs::read(&p).unwrap();
        assert!(save(&p, "custom", "https://x.test/\nselected_app_language=de").is_err());
        assert!(save(&p, "bogus", "https://x.test/dns-query").is_err());
        assert_eq!(original, std::fs::read(&p).unwrap());
    }

    #[test]
    fn absent_or_unknown_modes_are_not_a_saved_choice() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("nuvio_theme_settings.properties");
        assert_eq!(load(&p), None);
        std::fs::write(&p, "selected_app_language=en\n").unwrap();
        assert_eq!(load(&p), None);
        std::fs::write(&p, "dns_mode=unknown\n").unwrap();
        assert_eq!(load(&p), None);
    }
}

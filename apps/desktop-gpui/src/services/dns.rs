//! Settings → Network: the device-wide DNS-over-HTTPS choice.
//!
//! The value lives in the shared global preferences file (`nuvio_theme_settings.properties`),
//! not in a profile: it changes how this device resolves every host the app talks to.
//! `nuvio-net` applies it to new requests immediately; existing clients rebuild their DNS cache
//! when the provider changes.
use std::path::{Path, PathBuf};

pub use nuvio_net::doh::{DnsConfig, valid_custom_url};

fn preferences_path(root: &Path) -> PathBuf {
    root.join(nuvio_storage::app_language::FILE_NAME)
}

/// Reads the saved choice; when none was saved the environment/default choice applies.
pub fn load(root: &Path) -> DnsConfig {
    match nuvio_storage::dns_prefs::load(&preferences_path(root)) {
        Some((mode, custom_url)) => DnsConfig { mode, custom_url }.sanitized(),
        None => DnsConfig::from_env(),
    }
}

/// Applies the saved choice before any HTTP client is created.
pub fn apply_at_startup(root: &Path) -> DnsConfig {
    let config = load(root);
    nuvio_net::doh::set_dns_config(config.clone());
    config
}

/// Saves the choice and applies it to the running app.
pub fn set(root: &Path, config: DnsConfig) -> Result<DnsConfig, String> {
    let config = config.sanitized();
    if config.mode == "custom" && !valid_custom_url(&config.custom_url) {
        return Err("Enter an HTTPS DNS JSON address with a host.".into());
    }
    nuvio_storage::dns_prefs::save(&preferences_path(root), &config.mode, &config.custom_url)
        .map_err(|error| error.to_string())?;
    nuvio_net::doh::set_dns_config(config.clone());
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choice_is_read_back_and_applied() {
        let t = tempfile::tempdir().unwrap();
        let config = DnsConfig {
            mode: "google".into(),
            custom_url: "https://dns.example.test/dns-query".into(),
        };
        let saved = set(t.path(), config.clone()).unwrap();
        assert_eq!(saved, config);
        assert_eq!(load(t.path()), config);
        assert_eq!(nuvio_net::doh::current_dns_config(), config);
    }

    #[test]
    fn custom_mode_requires_an_https_endpoint() {
        let t = tempfile::tempdir().unwrap();
        let bad = DnsConfig {
            mode: "custom".into(),
            custom_url: "http://dns.example.test/dns-query".into(),
        };
        assert!(set(t.path(), bad).is_err());
    }
}

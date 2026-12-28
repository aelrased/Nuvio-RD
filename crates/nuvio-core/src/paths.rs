//! Runtime data directory naming.
//!
//! Nuvio RD writes only to its own directories (`Nuvio RD` / `nuvio-rd`), never to the
//! Compose app's `Nuvio` / `nuvio` folders. An existing installation from the previous
//! name (`Nuvio-rs` / `nuvio-rs`) is moved over once at startup.

use std::path::{Path, PathBuf};

/// Directory name under `%APPDATA%` / `%LOCALAPPDATA%` (Windows) and
/// `~/Library/Application Support` / `~/Library/Caches` (macOS).
pub const APP_DIR_NAME: &str = named("Nuvio RD");
/// Directory name under `$XDG_CONFIG_HOME` / `$XDG_CACHE_HOME` (Linux).
pub const APP_DIR_NAME_LINUX: &str = named("nuvio-rd");
/// The service that the system's store keeps the session of an account under.
pub const CREDENTIAL_SERVICE: &str = named("Nuvio RD");

/// A build for a test has a name of its own (`NUVIO_APP_NAME` while it is compiled), and with it its
/// own data, caches and session. It then lives beside the installed app and changes nothing of it.
const fn named(usual: &'static str) -> &'static str {
    match option_env!("NUVIO_APP_NAME") {
        Some(name) => name,
        None => usual,
    }
}
/// Directory names of the app before the rename to Nuvio RD. Migrated once on startup.
pub const PREVIOUS_APP_DIR_NAME: &str = "Nuvio-rs";
pub const PREVIOUS_APP_DIR_NAME_LINUX: &str = "nuvio-rs";
/// Directory names used by NuvioDesktop (Compose). Read-only for optional imports.
pub const LEGACY_APP_DIR_NAMES: [&str; 2] = ["Nuvio", "nuvio"];

/// Host operating system families supported by the desktop app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOs {
    Windows,
    MacOs,
    Linux,
}

impl HostOs {
    /// The OS this binary is compiled for.
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Stable lowercase name exposed to the UI (`data-platform` attribute).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::MacOs => "macos",
            Self::Linux => "linux",
        }
    }

    /// The app directory name for this OS.
    pub const fn app_dir_name(self) -> &'static str {
        match self {
            Self::Linux => APP_DIR_NAME_LINUX,
            _ => APP_DIR_NAME,
        }
    }

    /// The previous name's app directory for this OS.
    pub const fn previous_app_dir_name(self) -> &'static str {
        match self {
            Self::Linux => PREVIOUS_APP_DIR_NAME_LINUX,
            _ => PREVIOUS_APP_DIR_NAME,
        }
    }
}

/// Resolves the Nuvio RD directory below a platform base directory
/// (for example `%APPDATA%` → `%APPDATA%\Nuvio RD`).
pub fn app_dir(base: &Path, os: HostOs) -> PathBuf {
    base.join(os.app_dir_name())
}

/// Resolves a named sub-directory of the Nuvio RD directory below `base`.
pub fn app_subdir(base: &Path, os: HostOs, name: &str) -> PathBuf {
    app_dir(base, os).join(name)
}

/// Moves a previous-name data folder (`Nuvio-rs` / `nuvio-rs`) to the Nuvio RD folder once.
///
/// The new folder always wins: if it already exists nothing is touched. A development build with
/// `NUVIO_APP_NAME` never migrates the real installation's folder. Returns whether a folder moved.
pub fn migrate_previous_dir(base: &Path, os: HostOs) -> bool {
    if option_env!("NUVIO_APP_NAME").is_some() {
        return false;
    }
    let previous_name = os.previous_app_dir_name();
    if previous_name == os.app_dir_name() {
        return false;
    }
    let target = app_dir(base, os);
    if target.exists() {
        return false;
    }
    let previous = base.join(previous_name);
    if !previous.is_dir() {
        return false;
    }
    if std::fs::rename(&previous, &target).is_ok() {
        return true;
    }
    if copy_tree(&previous, &target).is_ok() {
        return true;
    }
    let _ = std::fs::remove_dir_all(&target);
    false
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// Returns `true` when `path` points inside a legacy NuvioDesktop (Compose) directory
/// directly below `base`. Writers use it as a guard: those folders are read-only.
pub fn is_legacy_app_path(base: &Path, path: &Path) -> bool {
    LEGACY_APP_DIR_NAMES
        .iter()
        .any(|name| path.starts_with(base.join(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_macos_use_capitalized_isolated_dir() {
        let base = Path::new("C:/Users/test/AppData/Roaming");
        assert_eq!(app_dir(base, HostOs::Windows), base.join("Nuvio RD"));
        assert_eq!(app_dir(base, HostOs::MacOs), base.join("Nuvio RD"));
    }

    #[test]
    fn linux_uses_lowercase_isolated_dir() {
        let base = Path::new("/home/test/.config");
        assert_eq!(app_dir(base, HostOs::Linux), base.join("nuvio-rd"));
    }

    #[test]
    fn isolated_dirs_are_never_legacy_dirs() {
        let base = Path::new("C:/Users/test/AppData/Local");
        for os in [HostOs::Windows, HostOs::MacOs, HostOs::Linux] {
            let dir = app_subdir(base, os, "WebView2");
            assert!(
                !is_legacy_app_path(base, &dir),
                "{dir:?} must not be a legacy path"
            );
        }
        assert!(is_legacy_app_path(base, &base.join("Nuvio").join("WebView2")));
        assert!(is_legacy_app_path(base, &base.join("nuvio")));
    }

    #[test]
    fn migrates_the_previous_own_folder_only() {
        let base = std::env::temp_dir().join(format!("nuvio-rd-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old = base.join("Nuvio-rs");
        std::fs::create_dir_all(old.join("nested")).unwrap();
        std::fs::write(old.join("nested").join("file.txt"), b"data").unwrap();
        if option_env!("NUVIO_APP_NAME").is_none() {
            assert!(migrate_previous_dir(&base, HostOs::Windows));
            assert!(!old.exists());
            assert_eq!(
                std::fs::read_to_string(base.join("Nuvio RD").join("nested").join("file.txt"))
                    .unwrap(),
                "data"
            );
        }
        // Existing new folder wins; the previous one stays untouched.
        let old_linux = base.join("nuvio-rs");
        std::fs::create_dir_all(old_linux.join("nested")).unwrap();
        std::fs::create_dir_all(base.join("nuvio-rd")).unwrap();
        assert!(!migrate_previous_dir(&base, HostOs::Linux));
        assert!(old_linux.exists());
        // Never moves the Compose app's folder.
        let other = base.join("other");
        std::fs::create_dir_all(other.join("Nuvio")).unwrap();
        assert!(!migrate_previous_dir(&other, HostOs::Windows));
        assert!(other.join("Nuvio").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn host_os_names_match_ui_contract() {
        assert_eq!(HostOs::Windows.as_str(), "windows");
        assert_eq!(HostOs::MacOs.as_str(), "macos");
        assert_eq!(HostOs::Linux.as_str(), "linux");
    }
}

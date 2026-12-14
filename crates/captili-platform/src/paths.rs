//! Where things live.
//!
//! Windows keeps one folder per app under `%LOCALAPPDATA%` and puts everything
//! in it. Linux splits by *purpose*: configuration, cached data you can delete,
//! and user documents each have their own root, and the split is a convention
//! users rely on — a backup tool that skips the cache is only correct if the
//! cache is where it should be.
//!
//! That difference is a real trap here rather than a formality. The Windows
//! code reaches for `data_local_dir()` for `settings.json`, which is right
//! there and wrong on Linux: `dirs` maps it to `~/.local/share`, the *data*
//! directory. Settings belong in `~/.config`. Getting this wrong does not fail
//! — it just quietly scatters files where nobody looks for them.

use std::path::{Path, PathBuf};

/// Marker file next to the executable that turns on portable mode. The
/// portable zip ships it; a normal install never has one, so nothing changes
/// for installed users.
const PORTABLE_MARKER: &str = "captili.portable";

/// The data folder for a portable copy: `CaptiliData` beside the executable,
/// used only when the marker file is there (and the folder is writable).
///
/// This is what makes the portable zip honest: settings, thumbnails, the
/// search index and captures all stay on the stick instead of leaking into
/// `%APPDATA%` on whichever machine it runs on.
fn portable_root(exe_dir: &Path) -> Option<PathBuf> {
    if !exe_dir.join(PORTABLE_MARKER).is_file() {
        return None;
    }
    let data = exe_dir.join("CaptiliData");
    // Probe by creating it: a zip extracted somewhere read-only must fall
    // back to the normal per-user folders, not lose settings on save.
    std::fs::create_dir_all(&data).ok()?;
    Some(data)
}

/// `portable_root` for this executable.
fn portable_data() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    portable_root(exe.parent()?)
}

/// Folder captures are saved to by default.
///
/// The user can override it, so this is only the fallback — but the fallback
/// is what almost everyone gets.
#[must_use]
pub fn captures() -> PathBuf {
    if let Some(root) = portable_data() {
        return root.join("Captures");
    }
    dirs::picture_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Captili")
}

/// Settings and anything else that is precious and small.
///
/// `%LOCALAPPDATA%\Captili` on Windows, `~/.config/captili` on Linux. Losing this
/// loses the user's preferences, so it is never the cache directory.
#[must_use]
pub fn config() -> PathBuf {
    if let Some(root) = portable_data() {
        return root;
    }
    #[cfg(windows)]
    let base = dirs::data_local_dir();
    #[cfg(not(windows))]
    let base = dirs::config_dir();
    base.unwrap_or_else(std::env::temp_dir).join(APP_DIR)
}

/// Thumbnails and anything else that can be regenerated.
///
/// `~/.cache/captili` on Linux, where a cleaner is allowed to delete it — which
/// is why nothing irreplaceable goes here. On Windows it shares the config
/// folder, matching where the app already puts its thumbs.
#[must_use]
pub fn cache() -> PathBuf {
    if let Some(root) = portable_data() {
        return root;
    }
    #[cfg(windows)]
    let base = dirs::data_local_dir();
    #[cfg(not(windows))]
    let base = dirs::cache_dir();
    base.unwrap_or_else(std::env::temp_dir).join(APP_DIR)
}

/// Lowercase on Linux, where directory names under a dotfile root are
/// conventionally lowercase; capitalised on Windows, where `%LOCALAPPDATA%`
/// entries are vendor- or product-named.
#[cfg(windows)]
const APP_DIR: &str = "Captili";
#[cfg(not(windows))]
const APP_DIR: &str = "captili";

/// A capture filename: `captili-<unix-millis>.<ext>`.
///
/// Milliseconds rather than a formatted date because it sorts correctly as
/// text, never collides within a session, and carries no locale.
#[must_use]
pub fn capture_name(ext: &str) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("captili-{ms}.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_and_cache_are_the_same_on_windows_and_split_on_linux() {
        // The whole point of the module: Windows keeps one folder, Linux does
        // not, and a shared implementation would silently pick one convention.
        if cfg!(windows) {
            assert_eq!(config(), cache());
        } else {
            assert_ne!(config(), cache());
        }
    }

    #[test]
    fn config_is_not_the_data_directory_on_linux() {
        // The specific bug this module exists to prevent: settings.json landing
        // in ~/.local/share because data_local_dir() was the obvious call.
        if let Some(data) = dirs::data_local_dir().filter(|_| !cfg!(windows)) {
            assert!(
                !config().starts_with(&data),
                "settings must not live under the data directory: {}",
                config().display()
            );
        }
    }

    #[test]
    fn every_path_ends_in_an_app_folder() {
        for path in [captures(), config(), cache()] {
            let last = path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
            assert!(
                last.eq_ignore_ascii_case("captili"),
                "{} should end in an app folder",
                path.display()
            );
        }
    }

    #[test]
    fn the_portable_marker_moves_everything_next_to_the_exe() {
        let dir = std::env::temp_dir().join(format!("captili-portable-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(portable_root(&dir), None, "no marker, no portable mode");
        std::fs::write(dir.join(PORTABLE_MARKER), b"").unwrap();
        let root = portable_root(&dir).expect("marker turns portable mode on");
        assert_eq!(root, dir.join("CaptiliData"));
        assert!(root.is_dir(), "the data folder is created");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn capture_names_sort_chronologically_and_do_not_collide() {
        let a = capture_name("png");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = capture_name("png");
        assert!(a.starts_with("captili-"), "{a}");
        // The extension is ours, not user input, so the exact bytes are the
        // thing under test — not a case-insensitive match on a filename.
        assert!(std::path::Path::new(&a).extension().is_some_and(|e| e == "png"), "{a}");
        assert_ne!(a, b);
        // Text ordering must match time ordering, which is why this is millis
        // and not a formatted date.
        assert!(a < b, "{a} should sort before {b}");
    }
}

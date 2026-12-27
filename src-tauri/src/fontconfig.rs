//! Flatpak fontconfig cache cleanup (issue #147).
//!
//! Inside Flatpak, fontconfig keeps its cache in the app's own
//! `$XDG_CACHE_HOME/fontconfig`. After a runtime or host-font update that cache
//! can go stale: emoji glyphs then fail to resolve and render blank in
//! WebKitGTK (reactions, emoji picker). `fc-cache` does not reliably replace
//! it; deleting the directory makes fontconfig rebuild it from the fonts that
//! are actually available in the sandbox.
//!
//! Clear it before the first webview exists so the WebKit web process starts
//! with the fresh cache. Only the app's own cache is touched.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

fn is_flatpak(smoke_id: Option<&OsStr>, flatpak_info: bool) -> bool {
    smoke_id.is_some_and(|id| !id.is_empty()) || flatpak_info
}

/// The per-app fontconfig cache directory, or `None` outside Flatpak / without
/// an app-specific cache home. `$XDG_CACHE_HOME` is required on purpose: falling
/// back to `$HOME/.cache` could clear the host cache instead.
fn flatpak_cache_dir(flatpak: bool, xdg_cache_home: Option<&OsStr>) -> Option<PathBuf> {
    if !flatpak {
        return None;
    }
    let base = xdg_cache_home.filter(|v| !v.is_empty())?;
    Some(Path::new(base).join("fontconfig"))
}

/// Remove `path` if it is a real directory (never following a symlink).
/// Returns whether anything was removed.
fn clear_cache(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path).map(|()| true),
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Clear the Flatpak per-app fontconfig cache. Returns a diagnostic line when
/// Flatpak was detected and the cache was cleared or could not be removed.
pub fn clear_stale_flatpak_cache() -> Option<String> {
    let flatpak = is_flatpak(
        std::env::var_os("FLATPAK_ID").as_deref(),
        Path::new("/.flatpak-info").exists(),
    );
    let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME");
    let dir = flatpak_cache_dir(flatpak, xdg_cache_home.as_deref())?;
    match clear_cache(&dir) {
        Ok(true) => Some("fontconfig: cleared stale Flatpak cache".to_string()),
        Ok(false) => None,
        Err(e) => Some(format!("fontconfig: could not clear Flatpak cache: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{clear_cache, flatpak_cache_dir, is_flatpak};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wr-fontconfig-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn detects_flatpak_by_id_or_info_file() {
        assert!(is_flatpak(
            Some(OsStr::new("io.github.karem505.whatRust")),
            false
        ));
        assert!(is_flatpak(None, true));
        assert!(!is_flatpak(Some(OsStr::new("")), false));
        assert!(!is_flatpak(None, false));
    }

    #[test]
    fn only_resolves_cache_inside_flatpak_with_cache_home() {
        assert_eq!(
            flatpak_cache_dir(true, Some(OsStr::new("/tmp/app-cache"))),
            Some(PathBuf::from("/tmp/app-cache/fontconfig"))
        );
        assert_eq!(
            flatpak_cache_dir(false, Some(OsStr::new("/tmp/app-cache"))),
            None
        );
        assert_eq!(flatpak_cache_dir(true, None), None);
        assert_eq!(flatpak_cache_dir(true, Some(OsStr::new(""))), None);
    }

    #[test]
    fn removes_the_cache_directory_only() {
        let root = temp("remove");
        let cache = root.join("fontconfig");
        let sibling = root.join("other");
        std::fs::create_dir_all(cache.join("sub")).unwrap();
        std::fs::write(cache.join("sub/cache-9"), b"stale").unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::write(sibling.join("keep"), b"ok").unwrap();

        assert!(clear_cache(&cache).unwrap());
        assert!(!cache.exists());
        assert!(sibling.join("keep").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_cache_and_non_directories_are_left_alone() {
        let root = temp("missing");
        let cache = root.join("fontconfig");
        assert!(!clear_cache(&cache).unwrap());
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&cache, b"not a directory").unwrap();
        assert!(!clear_cache(&cache).unwrap());
        assert!(cache.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

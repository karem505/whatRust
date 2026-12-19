//! Bounded eviction of per-account web caches (issue #226, item 6).
//!
//! Each account owns an isolated webview data directory (`data_directory` on
//! Linux/Windows, a named `WKWebsiteDataStore` on macOS). Over weeks of WhatsApp
//! Web use those directories accumulate gigabytes of transient data: the HTTP
//! disk cache, `CacheStorage` (the Cache API) and service-worker bundles. The
//! login itself lives in IndexedDB / localStorage / cookies and must survive a
//! purge.
//!
//! This module therefore works from a strict *allowlist of cache directory
//! names*: it walks a small number of engine-owned roots, collects only the
//! directories whose leaf name is a known transient cache, and deletes their
//! contents. Authentication state is never matched (and a deny-list guards the
//! allowlist), so "Clear Web Cache (Keep Login)" cannot sign a user out. Two
//! entry points use it: the Settings button and an optional periodic size cap.

use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// Normalize a directory leaf name for matching: ASCII-lowercase, whitespace
/// removed, so `CacheStorage`, `cache storage` and `CACHESTORAGE` compare equal.
fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Transient cache directory names it is safe to empty. Everything that can
/// hold authentication state is deliberately absent (see `AUTH_DIR_NAMES`).
const CACHE_DIR_NAMES: &[&str] = &[
    "cache",          // HTTP disk cache (Chromium/WebKitGTK)
    "cachestorage",   // Cache API entries
    "codecache",      // compiled script cache ("Code Cache")
    "gpucache",       // shader cache
    "serviceworkers", // service-worker bundles ("Service Workers")
    "serviceworker",  // some WebKit builds use the singular
    "http",           // WebKitGTK's HTTP cache subdirectory
];

/// Defence in depth: even if a name were added to the allowlist by mistake,
/// these are never cleared — they hold logins, cookies or site data.
const AUTH_DIR_NAMES: &[&str] = &[
    "indexeddb",
    "localstorage",
    "sessionstorage",
    "websql",
    "databases",
    "cookies",
    "storage",
];

/// Is this leaf directory one of the engine's transient caches?
pub fn is_cache_dir(name: &str) -> bool {
    let key = normalize(name);
    if AUTH_DIR_NAMES.contains(&key.as_str()) {
        return false;
    }
    CACHE_DIR_NAMES.contains(&key.as_str())
}

/// A completed purge (also returned to the Settings UI).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheReport {
    /// Number of cache directories emptied.
    pub directories: u32,
    /// Number of files removed.
    pub files: u32,
    /// Bytes freed.
    pub bytes: u64,
}

#[derive(Default)]
struct Stats {
    files: u32,
    bytes: u64,
}

/// Sum file counts and sizes under `dir`. Symlinks are skipped so a crafted
/// link in a profile cannot make the walker escape its root.
fn stats(dir: &Path) -> Stats {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Stats::default();
    };
    let mut total = Stats::default();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            let inner = stats(&path);
            total.files += inner.files;
            total.bytes += inner.bytes;
        } else if kind.is_file() {
            total.files += 1;
            total.bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

/// Remove the *contents* of a cache directory, keeping the directory itself so
/// the engine can recreate its files without a restart. Failures are best
/// effort (a running WebView2 may briefly hold a cache file open).
fn empty_cache_dir(dir: &Path) -> Stats {
    let freed = stats(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Stats::default();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let removed = if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(e) = removed {
            crate::dlog::log(&format!("webcache: skipped {:?}: {e}", path.file_name()));
        }
    }
    freed
}

/// Recursively collect cache directories under one root, up to `depth` levels.
/// Descending is bounded: webview data trees are shallow and a deep/unexpected
/// tree should not turn a Settings click into a long disk crawl.
fn collect(root: &Path, out: &mut Vec<PathBuf>, depth: u8) {
    if depth == 0 || !root.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() || kind.is_symlink() {
            continue;
        }
        let is_cache = entry
            .file_name()
            .to_str()
            .is_some_and(is_cache_dir);
        if is_cache {
            out.push(entry.path());
            // Its whole content is cleared; do not crawl inside it.
            continue;
        }
        collect(&entry.path(), out, depth - 1);
    }
}

const WALK_DEPTH: u8 = 5;

/// The roots the engines own. `app_data_dir` covers Linux/Windows profiles
/// (including the default account's store) and the single-window management
/// profile; `app_cache_dir` covers HTTP caches wry keeps outside the data dir.
fn roots(app: &AppHandle) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = app.path().app_data_dir() {
        out.push(dir);
    }
    if let Ok(dir) = app.path().app_cache_dir() {
        out.push(dir);
    }
    #[cfg(target_os = "macos")]
    {
        // WKWebView's WebsiteDataStore lives under ~/Library/WebKit/<bundle>
        // (sandboxed builds add the Containers prefix), not in app_data_dir.
        if let Some(home) = std::env::var_os("HOME") {
            let id = &app.config().identifier;
            out.push(PathBuf::from(&home).join("Library/WebKit").join(id));
            out.push(
                PathBuf::from(&home)
                    .join("Library/Containers")
                    .join(id)
                    .join("Data/Library/WebKit")
                    .join(id),
            );
        }
    }
    out
}

/// Every transient cache directory currently on disk.
fn cache_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots(app) {
        collect(&root, &mut out, WALK_DEPTH);
    }
    out
}

/// Clear every account's transient web cache, preserving login state.
pub fn clear_all(app: &AppHandle) -> CacheReport {
    let mut report = CacheReport::default();
    for dir in cache_dirs(app) {
        let freed = empty_cache_dir(&dir);
        report.directories += 1;
        report.files += freed.files;
        report.bytes += freed.bytes;
    }
    crate::dlog::log(&format!(
        "webcache: cleared {} dir(s), {} file(s), {} bytes",
        report.directories, report.files, report.bytes
    ));
    report
}

/// Total bytes held in transient caches right now.
pub fn total_bytes(app: &AppHandle) -> u64 {
    cache_dirs(app)
        .iter()
        .map(|d| stats(d).bytes)
        .sum()
}

/// If the cache exceeds `cap_mb` megabytes, empty it once. `0` disables the
/// cap. Returns the purge report when a purge happened.
pub fn enforce_cap(app: &AppHandle, cap_mb: u32) -> Option<CacheReport> {
    if cap_mb == 0 {
        return None;
    }
    let cap = u64::from(cap_mb).saturating_mul(1024 * 1024);
    if total_bytes(app) <= cap {
        return None;
    }
    let report = clear_all(app);
    crate::dlog::log(&format!(
        "webcache: cap {cap_mb} MB exceeded; purged {} bytes",
        report.bytes
    ));
    Some(report)
}

/// Settings → "Clear Web Cache (Keep Login)". Only the trusted local Settings
/// window may call it, and the app must be unlocked.
#[tauri::command]
pub fn clear_web_cache(
    window: tauri::Webview,
    app: AppHandle,
) -> Result<CacheReport, String> {
    if !crate::integration::trusted_local(&window) {
        return Err("forbidden".into());
    }
    crate::lock::require_unlocked(&app)?;
    Ok(clear_all(&app))
}

/// Periodic cap watcher: checks shortly after launch, then every six hours.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let cap = crate::settings::load(&app).web_cache_cap_mb;
        let _ = enforce_cap(&app, cap);
        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_matches_engine_caches_case_insensitively() {
        for name in [
            "Cache",
            "CACHESTORAGE",
            "cache storage",
            "Code Cache",
            "GPUCache",
            "Service Workers",
            "serviceworker",
            "http",
        ] {
            assert!(is_cache_dir(name), "{name} should be a cache dir");
        }
    }

    #[test]
    fn authentication_and_site_data_are_never_matched() {
        for name in [
            "IndexedDB",
            "Local Storage",
            "localstorage",
            "SessionStorage",
            "WebSQL",
            "Databases",
            "Cookies",
            "Storage",
            "accounts.json",
        ] {
            assert!(!is_cache_dir(name), "{name} must never be cleared");
        }
    }

    fn test_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whatrust-webcache-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn walk_collects_only_cache_directories() {
        let root = test_root("walk");
        let profile = root.join("profiles").join("acct-2");
        std::fs::create_dir_all(profile.join("CacheStorage/sub")).unwrap();
        std::fs::create_dir_all(profile.join("IndexedDB")).unwrap();
        std::fs::create_dir_all(profile.join("Local Storage")).unwrap();
        std::fs::write(profile.join("CacheStorage/sub/blob"), b"12345").unwrap();
        std::fs::write(profile.join("IndexedDB/session"), b"keep-login").unwrap();

        let mut found = Vec::new();
        collect(&root, &mut found, WALK_DEPTH);
        assert_eq!(found, vec![profile.join("CacheStorage")]);

        let freed = empty_cache_dir(&found[0]);
        assert_eq!(freed.files, 1);
        assert_eq!(freed.bytes, 5);
        assert!(!profile.join("CacheStorage/sub/blob").exists());
        // Authentication state is untouched.
        assert_eq!(
            std::fs::read_to_string(profile.join("IndexedDB/session")).unwrap(),
            "keep-login"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn walk_does_not_follow_symlinks_out_of_the_root() {
        let root = test_root("symlink");
        let outside = test_root("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), b"x").unwrap();
        std::fs::create_dir_all(root.join("profiles")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("profiles/link")).unwrap();

        let mut found = Vec::new();
        collect(&root, &mut found, WALK_DEPTH);
        assert!(found.is_empty());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }
}

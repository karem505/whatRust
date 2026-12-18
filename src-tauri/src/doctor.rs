//! `whatrust --doctor` (issue #227, item 15): a single, copy-pasteable
//! environment dump for bug reports.
//!
//! Failures that only happen on one desktop stack (WebKitGTK/Wayland, WebView2,
//! a missing keyring, a stale renderer flag) are hard to report because the app
//! is a GUI process with no console. This module renders a bounded, PII-free
//! report — no account names, no message content, and home-directory paths are
//! shortened to `~`. It also records the release binary size against a budget so
//! a lost `strip`/LTO setting is visible before shipping.

use std::path::{Path, PathBuf};

/// Guard against a release binary silently ballooning after a dependency bump.
/// The current stripped/LTO build is well under this; crossing it is a signal
/// that `strip`, `lto`, or `opt-level` regressed.
const BINARY_BUDGET_BYTES: u64 = 60 * 1024 * 1024;

/// True when `--doctor` was passed. `argv[0]` is the program name and is never
/// treated as a flag.
pub fn requested<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().skip(1).any(|a| a.as_ref() == "--doctor")
}

/// Write the report to stdout and keep a copy next to the diagnostic log, so a
/// Windows GUI-subsystem build (no attached console) still has something to
/// attach to a bug report.
pub fn print() {
    use std::io::Write;

    let report = report();
    let saved = crate::dlog::log_path().and_then(|log| {
        let path = log.with_file_name("whatrust-doctor.txt");
        std::fs::write(&path, &report).ok().map(|()| path)
    });

    // A Windows GUI-subsystem build may have no attached console; never panic
    // just because stdout is unavailable.
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{report}");
    if let Some(path) = saved {
        let _ = writeln!(out, "saved to {}", display_path(&path));
    }
    for line in report.lines() {
        crate::dlog::log(line);
    }
}

/// The report itself. Kept separate from [`print`] so it can be unit-tested.
pub fn report() -> String {
    let mut out = String::new();
    out.push_str("whatRust diagnostics (--doctor)\n");
    out.push_str("--------------------------------\n");
    out.push_str(&format!("version:   {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!(
        "os / arch: {} / {} ({})\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::env::consts::FAMILY
    ));
    out.push_str(&format!(
        "build:     {}\n",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    ));
    out.push_str(&format!(
        "webview:   {} {}\n",
        webview_name(),
        webview_version()
    ));
    out.push_str(&format!("session:   {}\n", session_kind()));
    out.push_str(&format!("display:   {}\n", display_backend()));
    out.push_str(&format!("keyring:   {}\n", keyring_status()));
    out.push_str(&format!(
        "flatpak:   {}\n",
        if flatpak() { "yes" } else { "no" }
    ));
    out.push_str(&format!("log file:  {}\n", log_path_text()));
    out.push_str("environment:\n");
    for key in [
        "LANG",
        "XDG_SESSION_TYPE",
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "GDK_BACKEND",
        "JSC_useSharedArrayBuffer",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
        "WEBKIT_DISABLE_COMPOSITING_MODE",
    ] {
        out.push_str(&format!("  {key} = {}\n", env_value(key)));
    }
    out.push_str(&format!("binary:    {}\n", binary_size_text()));
    out
}

fn env_value(key: &str) -> String {
    match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => v,
        _ => "<unset>".to_string(),
    }
}

fn webview_version() -> String {
    #[cfg(target_os = "linux")]
    {
        // Ask pkg-config for the webkit2gtk library version the Linux
        // WebKitGTK links against (Debian/Ubuntu name it 4.1, Fedora 4.0).
        for module in ["webkit2gtk-4.1", "webkit2gtk-4.0"] {
            if let Ok(output) = std::process::Command::new("pkg-config")
                .args(["--modversion", module])
                .output()
            {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    let version = text.trim();
                    if !version.is_empty() {
                        return version.to_string();
                    }
                }
            }
        }
        "unknown".to_string()
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Windows WebView2 and macOS WKWebView versions are system-provided.
        "system".to_string()
    }
}

/// The display backend for this session: wayland, x11 or none.
fn display_backend() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            "wayland"
        } else if std::env::var_os("DISPLAY").is_some() {
            "x11"
        } else {
            "none"
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        "none"
    }
}

/// Best-effort probe for the OS keyring tooling, so a missing secret service
/// shows up in the dump instead of only in a crash report.
fn keyring_status() -> String {
    #[cfg(target_os = "linux")]
    {
        if command_available("secret-tool") {
            "available (Secret Service)".to_string()
        } else {
            "unavailable".to_string()
        }
    }
    #[cfg(target_os = "windows")]
    {
        if command_available("reg") {
            "available (Windows Credential Manager)".to_string()
        } else {
            "unavailable".to_string()
        }
    }
    #[cfg(target_os = "macos")]
    {
        if command_available("security") {
            "available (Keychain)".to_string()
        } else {
            "unavailable".to_string()
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        "unavailable".to_string()
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn command_available(cmd: &str) -> bool {
    std::process::Command::new(cmd)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(windows)]
fn webview_name() -> &'static str {
    "WebView2 (Evergreen)"
}

#[cfg(target_os = "macos")]
fn webview_name() -> &'static str {
    "WKWebView"
}

#[cfg(target_os = "linux")]
fn webview_name() -> &'static str {
    "WebKitGTK"
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn webview_name() -> &'static str {
    "unknown"
}

#[cfg(windows)]
fn session_kind() -> &'static str {
    "windows desktop"
}

#[cfg(target_os = "macos")]
fn session_kind() -> &'static str {
    "macos aqua"
}

#[cfg(target_os = "linux")]
fn session_kind() -> &'static str {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "wayland"
    } else if std::env::var_os("DISPLAY").is_some() {
        "x11"
    } else {
        "unknown (no WAYLAND_DISPLAY or DISPLAY)"
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn session_kind() -> &'static str {
    "unknown"
}

fn flatpak() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn log_path_text() -> String {
    match crate::dlog::log_path() {
        Some(path) => {
            let state = if path.exists() { "present" } else { "missing" };
            format!("{} ({state})", display_path(&path))
        }
        None => "<unavailable>".to_string(),
    }
}

fn binary_size_text() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return "<unknown>".to_string();
    };
    let Ok(meta) = exe.metadata() else {
        return "<unknown>".to_string();
    };
    let bytes = meta.len();
    let mib = bytes as f64 / (1024.0 * 1024.0);
    let budget = BINARY_BUDGET_BYTES / (1024 * 1024);
    let status = if cfg!(debug_assertions) {
        "debug build; binary size budget applies to release"
    } else if bytes <= BINARY_BUDGET_BYTES {
        "within binary size budget"
    } else {
        "OVER binary size budget"
    };
    format!("{mib:.1} MiB ({status}; budget {budget} MiB)")
}

/// Shorten a path under the user's home directory to `~/…` so a pasted report
/// does not leak the account name.
fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(home) = home_dir() {
        let home = home.display().to_string();
        if !home.is_empty() && text.starts_with(&home) {
            return format!("~{}", &text[home.len()..]);
        }
    }
    text
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_flag_is_recognized_only_as_an_argument() {
        assert!(requested(&["whatrust", "--doctor"]));
        assert!(requested(&["whatrust", "--minimized", "--doctor"]));
        assert!(!requested(&["whatrust"]));
        assert!(!requested(&["whatrust", "--toggle"]));
        // argv[0] is the program name, not a flag.
        assert!(!requested(&["--doctor"]));
    }

    #[test]
    fn report_names_version_os_and_size_budget() {
        let report = report();
        assert!(report.contains(env!("CARGO_PKG_VERSION")));
        assert!(report.contains(std::env::consts::OS));
        assert!(report.contains("binary size budget"));
    }

    #[test]
    fn report_lists_display_webview_runtime_and_keyring() {
        let report = report();
        assert!(report.contains("display:"));
        assert!(report.contains("webview:"));
        assert!(report.contains("keyring:"));
    }

    #[test]
    fn report_is_pii_free_about_the_home_directory() {
        let Some(home) = home_dir() else {
            return;
        };
        let rendered = display_path(&home.join("secret-account-name"));
        assert_eq!(rendered, "~/secret-account-name");
        assert!(!rendered.contains(&home.display().to_string()));
    }
}

//! Issue #101: lower WebView2's memory for hidden account views and windows.
//!
//! WebView2 has an official hint for this, `ICoreWebView2_19::MemoryUsageTargetLevel`.
//! `LOW` makes the browser process trim its working set, but - unlike suspending
//! the page (`TrySuspend`) or unloading the account ("Sleep unused accounts") -
//! scripts and timers keep running, so WhatsApp Web still receives messages and
//! notifications. A shown account in a visible window uses `NORMAL`; background
//! account views and views in hidden/minimized windows use `LOW`.
//!
//! Windows only; a no-op elsewhere. A small poller catches main-window visibility
//! changes (close button, tray click, lock, shortcut), while account selection
//! updates its view directly.

/// WebView2 memory target for an account view.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Level {
    Normal,
    Low,
}

/// Tracks the level last applied; yields a level only when it must change.
#[cfg(any(windows, test))]
#[derive(Default)]
pub struct Tracker {
    applied: Option<Level>,
}

#[cfg(any(windows, test))]
impl Tracker {
    pub fn observe(&mut self, visible: bool) -> Option<Level> {
        let wanted = if visible { Level::Normal } else { Level::Low };
        match (self.applied, wanted) {
            // Webviews start at NORMAL: nothing to do until the window is hidden.
            (None, Level::Normal) => {
                self.applied = Some(wanted);
                None
            }
            (Some(prev), w) if prev == w => None,
            _ => {
                self.applied = Some(wanted);
                Some(wanted)
            }
        }
    }
}

#[cfg(any(windows, test))]
fn view_level(view_visible: bool, window_visible: bool, minimized: bool) -> Level {
    if view_visible && window_visible && !minimized {
        Level::Normal
    } else {
        Level::Low
    }
}

#[cfg(windows)]
pub fn start(app: &tauri::AppHandle) {
    use tauri::Manager;
    let app = app.clone();
    std::thread::spawn(move || {
        let mut tracker = Tracker::default();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let Some(main) = app.get_window("main") else {
                continue;
            };
            let visible =
                main.is_visible().unwrap_or(true) && !main.is_minimized().unwrap_or(false);
            if let Some(level) = tracker.observe(visible) {
                apply(&app, level);
            }
        }
    });
}

#[cfg(not(windows))]
pub fn start(_app: &tauri::AppHandle) {}

/// Update one account view as it is selected or hidden.
#[cfg(windows)]
pub fn account_visibility_changed(app: &tauri::AppHandle, label: &str, visible: bool) {
    use tauri::Manager;
    let Some(view) = app.get_webview(label) else {
        return;
    };
    let window = view.window();
    let level = view_level(
        visible,
        window.is_visible().unwrap_or(false),
        window.is_minimized().unwrap_or(false),
    );
    apply_view(&view, level);
}

#[cfg(not(windows))]
pub fn account_visibility_changed(_app: &tauri::AppHandle, _label: &str, _visible: bool) {}

/// Set memory targets on account webviews. Hidden accounts stay at LOW even
/// when another account keeps the shared main window visible.
#[cfg(windows)]
fn apply(app: &tauri::AppHandle, level: Level) {
    use tauri::Manager;
    let mut done = 0;
    for (label, view) in app.webviews() {
        if !label.starts_with("wa-") {
            continue;
        }
        let window = view.window();
        let target_level = view_level(
            crate::sessions::view_is_visible(app, &label),
            window.is_visible().unwrap_or(false),
            window.is_minimized().unwrap_or(false),
        );
        apply_view(&view, target_level);
        done += 1;
    }
    crate::dlog::log(&format!(
        "memory: rechecked account views after window state {level:?} ({done})"
    ));
}

#[cfg(windows)]
fn apply_view(view: &tauri::Webview, level: Level) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let target = match level {
        Level::Low => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        Level::Normal => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    let _ = view.with_webview(move |platform| {
        // SAFETY: with_webview runs on the UI thread that owns the controller.
        unsafe {
            if let Ok(core) = platform.controller().CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19.SetMemoryUsageTargetLevel(target);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_are_applied() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(true), None);
        assert_eq!(t.observe(true), None);
        assert_eq!(t.observe(false), Some(Level::Low));
        assert_eq!(t.observe(false), None);
        assert_eq!(t.observe(true), Some(Level::Normal));
        assert_eq!(t.observe(false), Some(Level::Low));
    }

    #[test]
    fn hidden_from_the_start_goes_low() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(false), Some(Level::Low));
    }

    #[test]
    fn only_a_visible_account_in_a_visible_window_uses_normal_memory() {
        assert_eq!(view_level(true, true, false), Level::Normal);
        assert_eq!(view_level(false, true, false), Level::Low);
        assert_eq!(view_level(true, false, false), Level::Low);
        assert_eq!(view_level(true, true, true), Level::Low);
    }
}

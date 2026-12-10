//! Issue #101: lower WebView2's memory while the window is hidden to the tray.
//!
//! WebView2 has an official hint for this, `ICoreWebView2_19::MemoryUsageTargetLevel`.
//! `LOW` makes the browser process trim its working set, but - unlike suspending
//! the page (`TrySuspend`) or unloading the account ("Sleep unused accounts") -
//! scripts and timers keep running, so WhatsApp Web still receives messages and
//! notifications. The level goes back to `NORMAL` when the window is shown.
//!
//! Transitions to `LOW` are debounced so startup loading and brief hides/tray
//! flips do not squeeze WebView2 mid-fetch, and each webview follows the
//! visibility of its own hosting window (main or detached).

#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

/// Wait until a window has stayed hidden/minimized this long before trimming
/// WebView2's working set, so initial page load and quick switches stay fast.
#[cfg(any(windows, test))]
const LOW_DELAY: Duration = Duration::from_secs(30);

/// What to do after observing a window's visibility.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Level {
    Normal,
    Low,
}

/// Tracks the level last applied; yields a level only when it must change.
#[cfg(any(windows, test))]
pub struct Tracker {
    applied: Option<Level>,
    hidden_since: Option<Instant>,
    low_delay: Duration,
}

#[cfg(any(windows, test))]
impl Default for Tracker {
    fn default() -> Self {
        Self::with_delay(LOW_DELAY)
    }
}

#[cfg(any(windows, test))]
impl Tracker {
    pub fn with_delay(low_delay: Duration) -> Self {
        Self {
            applied: None,
            hidden_since: None,
            low_delay,
        }
    }

    pub fn observe_at(&mut self, visible: bool, now: Instant) -> Option<Level> {
        if visible {
            self.hidden_since = None;
            return match self.applied {
                // Webviews start at NORMAL: nothing to do until the window is hidden.
                None => {
                    self.applied = Some(Level::Normal);
                    None
                }
                Some(Level::Normal) => None,
                Some(Level::Low) => {
                    self.applied = Some(Level::Normal);
                    Some(Level::Normal)
                }
            };
        }

        let since = *self.hidden_since.get_or_insert(now);
        if now.saturating_duration_since(since) < self.low_delay {
            return None;
        }
        match self.applied {
            Some(Level::Low) => None,
            _ => {
                self.applied = Some(Level::Low);
                Some(Level::Low)
            }
        }
    }
}

#[cfg(windows)]
pub fn start(app: &tauri::AppHandle) {
    use std::collections::HashMap;
    use tauri::Manager;
    let app = app.clone();
    std::thread::spawn(move || {
        let mut trackers: HashMap<String, Tracker> = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            let now = Instant::now();
            let views: Vec<(String, tauri::Webview)> = app
                .webviews()
                .into_iter()
                .filter(|(label, _)| label.starts_with("wa-"))
                .collect();
            trackers.retain(|label, _| views.iter().any(|(l, _)| l == label));
            let mut low_views = Vec::new();
            let mut normal_views = Vec::new();
            for (label, view) in views {
                let win = view.window();
                let visible =
                    win.is_visible().unwrap_or(true) && !win.is_minimized().unwrap_or(false);
                let tracker = trackers.entry(label).or_default();
                if let Some(level) = tracker.observe_at(visible, now) {
                    match level {
                        Level::Low => low_views.push(view),
                        Level::Normal => normal_views.push(view),
                    }
                }
            }
            if !low_views.is_empty() {
                apply_views(low_views, Level::Low);
            }
            if !normal_views.is_empty() {
                apply_views(normal_views, Level::Normal);
            }
        }
    });
}

#[cfg(not(windows))]
pub fn start(_app: &tauri::AppHandle) {}

/// Set the level on a batch of account webviews.
#[cfg(windows)]
fn apply_views(views: Vec<tauri::Webview>, level: Level) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let target = match level {
        Level::Low => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        Level::Normal => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    let done = views.len();
    for view in views {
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
    crate::dlog::log(&format!("memory: target {level:?} on {done} webview(s)"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_are_applied_after_low_delay() {
        let mut t = Tracker::with_delay(Duration::from_secs(30));
        let t0 = Instant::now();
        assert_eq!(t.observe_at(true, t0), None);
        assert_eq!(t.observe_at(true, t0 + Duration::from_secs(5)), None);
        // Brief hide does not drop to Low.
        assert_eq!(t.observe_at(false, t0 + Duration::from_secs(10)), None);
        assert_eq!(t.observe_at(false, t0 + Duration::from_secs(39)), None);
        // Re-showing before delay resets the timer and stays Normal.
        assert_eq!(t.observe_at(true, t0 + Duration::from_secs(39)), None);
        assert_eq!(t.observe_at(false, t0 + Duration::from_secs(40)), None);
        assert_eq!(
            t.observe_at(false, t0 + Duration::from_secs(70)),
            Some(Level::Low)
        );
        assert_eq!(t.observe_at(false, t0 + Duration::from_secs(75)), None);
        // Showing returns to Normal immediately.
        assert_eq!(
            t.observe_at(true, t0 + Duration::from_secs(76)),
            Some(Level::Normal)
        );
    }

    #[test]
    fn hidden_from_the_start_goes_low_after_delay() {
        let mut t = Tracker::with_delay(Duration::from_secs(30));
        let t0 = Instant::now();
        assert_eq!(t.observe_at(false, t0), None);
        assert_eq!(
            t.observe_at(false, t0 + Duration::from_secs(30)),
            Some(Level::Low)
        );
    }
}

//! System sleep/wake, network-change and disconnected-account recovery
//! (issue #226, item 7).
//!
//! After laptop suspend/resume or a transient Wi-Fi/VPN drop, WhatsApp Web's
//! internal WebSocket can stall silently while the tray icon and dock badge
//! keep showing the last unread counts. This module:
//!
//! 1. watches for an OS resume (a wall-clock gap much longer than the poll
//!    interval) and for local network changes (route/interface signature),
//! 2. marks every account unverified, clears stale unread counters, and asks
//!    each account page to run a soft network check,
//! 3. records the online/offline state each page reports; a disconnect clears
//!    that account's stale unread count too, and
//! 4. optionally reloads a page that stays disconnected beyond the configured
//!    timeout (`auto_reload_disconnected_secs`, 0 = off).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Poll interval for resume/network/watchdog checks.
const POLL: Duration = Duration::from_secs(5);
/// A wall-clock gap this much longer than one poll means the process was
/// suspended (the sleep call returned late) or the system clock jumped.
const RESUME_EXTRA: Duration = Duration::from_secs(15);

/// Connection state of one account page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The page is connected and its unread count is trustworthy.
    Online,
    /// Suspend/resume or a network change happened; waiting for a soft check.
    Awaiting,
    /// The page told us it is offline.
    Offline,
}

#[derive(Debug, Clone, Copy)]
struct Conn {
    phase: Phase,
    /// When the current Awaiting/Offline episode began.
    since: Instant,
    /// At most one reload per episode, so a long outage cannot reload-loop.
    reload_attempted: bool,
}

/// Per-account connection state, keyed by account id. Managed app state.
#[derive(Default)]
pub struct Connections(Mutex<HashMap<String, Conn>>);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Should a suspended process be assumed to have resumed?
fn resume_detected(wall_gap: Option<Duration>, poll: Duration) -> bool {
    wall_gap.is_some_and(|gap| gap > poll + RESUME_EXTRA)
}

/// Has a disconnected/unverified account stayed that way for `timeout`?
fn reload_due(
    phase: Phase,
    elapsed: Duration,
    reload_attempted: bool,
    timeout: Duration,
) -> bool {
    !reload_attempted
        && matches!(phase, Phase::Awaiting | Phase::Offline)
        && timeout.as_secs() > 0
        && elapsed >= timeout
}

/// A compact signature of the host's current network path. Read from the
/// kernel route table on Linux and from a no-packet UDP route lookup on every
/// platform; a changed signature means the route/interface changed.
fn network_signature() -> String {
    let mut sig = String::new();
    #[cfg(target_os = "linux")]
    {
        if let Ok(route) = std::fs::read_to_string("/proc/net/route") {
            sig.push_str(&route);
        }
        sig.push('|');
        if let Ok(v6) = std::fs::read_to_string("/proc/net/if_inet6") {
            sig.push_str(&v6);
        }
    }
    // UDP connect only resolves the local source address; it sends no packet.
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:53").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                sig.push_str("|ip=");
                sig.push_str(&addr.ip().to_string());
            }
        }
    }
    sig
}

/// Apply a page's reported connection state. Returns (old phase, new phase).
fn update_phase(
    map: &mut HashMap<String, Conn>,
    id: &str,
    online: bool,
    now: Instant,
) -> (Phase, Phase) {
    let entry = map.entry(id.to_string()).or_insert(Conn {
        phase: if online { Phase::Online } else { Phase::Offline },
        since: now,
        reload_attempted: false,
    });
    let prev = entry.phase;
    if online {
        entry.phase = Phase::Online;
        entry.reload_attempted = false;
    } else if prev == Phase::Offline {
        // Repeated offline reports belong to the same outage: keep its start
        // and any reload attempt.
    } else {
        entry.phase = Phase::Offline;
        entry.since = now;
        entry.reload_attempted = false;
    }
    (prev, entry.phase)
}

/// Drop unread counts for one account, or every account when `id` is None,
/// then refresh the tray, badge, single-window titles and account views.
fn clear_unread(app: &AppHandle, id: Option<&str>) {
    let (total, changed) = {
        let state = app.state::<crate::accounts::UnreadMap>();
        let mut map = crate::lock::guard(&state);
        let changed = if let Some(id) = id {
            map.remove(id).is_some()
        } else {
            !map.is_empty()
        };
        if id.is_none() {
            map.clear();
        }
        (crate::accounts::aggregate_unread(&map), changed)
    };
    if !changed {
        return;
    }
    crate::tray::update_badge(app, total);
    crate::tray::rebuild_menu(app);
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || crate::sessions::refresh_titles(&ui));
    crate::integration::broadcast(app);
}

/// Resume or network change: every account's count is now suspect, so clear
/// the stale badges, mark the pages unverified and trigger a soft check.
fn mark_all_stale(app: &AppHandle, reason: &str) {
    let labels: Vec<String> = app
        .webviews()
        .into_keys()
        .filter(|label| label.starts_with("wa-"))
        .collect();
    let now = Instant::now();
    {
        let state = app.state::<Connections>();
        let mut map = lock(&state.0);
        for label in &labels {
            let Some(id) = crate::accounts::id_from_label(label) else {
                continue;
            };
            let entry = map.entry(id.to_string()).or_insert(Conn {
                phase: Phase::Awaiting,
                since: now,
                reload_attempted: false,
            });
            entry.phase = Phase::Awaiting;
            entry.since = now;
            entry.reload_attempted = false;
        }
    }
    clear_unread(app, None);
    for label in &labels {
        if let Some(view) = app.get_webview(label) {
            let _ = view.eval(
                "window.__whatrustCheckNetwork&&window.__whatrustCheckNetwork(true)",
            );
        }
    }
    crate::dlog::log(&format!(
        "reconnect: {reason}; checked {} account page(s)",
        labels.len()
    ));
}

/// Reload pages whose disconnect/unverified episode exceeded the setting.
fn tick_watchdog(app: &AppHandle) {
    let secs = crate::settings::load(app).auto_reload_disconnected_secs;
    if secs == 0 {
        return;
    }
    let timeout = Duration::from_secs(u64::from(secs));
    let now = Instant::now();
    let due: Vec<String> = {
        let state = app.state::<Connections>();
        let map = lock(&state.0);
        map.iter()
            .filter(|(_, c)| {
                reload_due(c.phase, now.duration_since(c.since), c.reload_attempted, timeout)
            })
            .map(|(id, _)| id.clone())
            .collect()
    };
    for id in due {
        {
            let state = app.state::<Connections>();
            let mut map = lock(&state.0);
            if let Some(conn) = map.get_mut(&id) {
                if conn.reload_attempted {
                    continue;
                }
                conn.reload_attempted = true;
            } else {
                continue;
            }
        }
        let label = crate::accounts::window_label(&id);
        let Some(view) = app.get_webview(&label) else {
            continue;
        };
        clear_unread(app, Some(&id));
        crate::dlog::log(&format!(
            "reconnect: reloading {label} after {secs}s disconnected"
        ));
        let _ = view.eval("window.location.reload()");
    }
}

/// Page reports whether it is online. Clears stale unread counts on a
/// disconnect and asks the page to resync its count when it comes back.
#[tauri::command]
pub fn set_connection(
    window: tauri::Webview,
    app: AppHandle,
    online: bool,
) -> Result<(), String> {
    crate::integration::remote(&window)?;
    let Some(id) = crate::accounts::id_from_label(window.label()).map(str::to_owned) else {
        return Ok(());
    };
    let now = Instant::now();
    let (prev, next) = {
        let state = app.state::<Connections>();
        let mut map = lock(&state.0);
        update_phase(&mut map, &id, online, now)
    };
    if !online {
        if prev != Phase::Offline {
            crate::dlog::log(&format!(
                "reconnect: {} went offline; cleared unread",
                window.label()
            ));
            clear_unread(&app, Some(&id));
        }
    } else if prev != Phase::Online {
        crate::dlog::log(&format!(
            "reconnect: {} reconnected",
            window.label()
        ));
        // Re-read the title even when it did not change while reconnecting.
        let _ = window.eval("window.__whatrustReportUnread&&window.__whatrustReportUnread(true)");
    }
    let _ = next;
    Ok(())
}

/// Start the resume/network/watchdog poll thread.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last_wall = std::time::SystemTime::now();
        let mut last_net = network_signature();
        loop {
            std::thread::sleep(POLL);
            let now_wall = std::time::SystemTime::now();
            let wall_gap = now_wall.duration_since(last_wall).ok();
            last_wall = now_wall;
            let net = network_signature();
            let net_changed = net != last_net;
            last_net = net;
            if resume_detected(wall_gap, POLL) {
                mark_all_stale(&app, "system resume");
            } else if net_changed {
                mark_all_stale(&app, "network change");
            }
            tick_watchdog(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_needs_a_gap_well_past_the_poll_interval() {
        assert!(!resume_detected(None, POLL));
        assert!(!resume_detected(Some(Duration::from_secs(6)), POLL));
        assert!(!resume_detected(Some(POLL + RESUME_EXTRA), POLL));
        assert!(resume_detected(
            Some(POLL + RESUME_EXTRA + Duration::from_millis(1)),
            POLL
        ));
        assert!(resume_detected(Some(Duration::from_secs(3600)), POLL));
    }

    #[test]
    fn watchdog_reloads_only_after_timeout_once_per_episode() {
        let timeout = Duration::from_secs(60);
        assert!(!reload_due(Phase::Online, timeout, false, timeout));
        assert!(!reload_due(
            Phase::Offline,
            Duration::from_secs(59),
            false,
            timeout
        ));
        assert!(reload_due(Phase::Offline, timeout, false, timeout));
        assert!(!reload_due(Phase::Offline, timeout, true, timeout));
        assert!(reload_due(Phase::Awaiting, timeout, false, timeout));
        // 0 disables the watchdog.
        assert!(!reload_due(Phase::Offline, timeout, false, Duration::ZERO));
    }

    #[test]
    fn offline_starts_one_episode_and_online_resets_it() {
        let mut map = HashMap::new();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(10);
        let (prev, next) = update_phase(&mut map, "acct-2", false, t0);
        assert_eq!((prev, next), (Phase::Offline, Phase::Offline));
        assert_eq!(map["acct-2"].since, t0);

        // A repeat offline report keeps the original start time.
        map.get_mut("acct-2").unwrap().reload_attempted = true;
        let (_, next) = update_phase(&mut map, "acct-2", false, t1);
        assert_eq!(next, Phase::Offline);
        assert_eq!(map["acct-2"].since, t0);
        assert!(map["acct-2"].reload_attempted);

        // Coming back online clears the episode and re-arms the watchdog.
        let (prev, next) = update_phase(&mut map, "acct-2", true, t1);
        assert_eq!((prev, next), (Phase::Offline, Phase::Online));
        assert!(!map["acct-2"].reload_attempted);

        // A fresh drop starts a new episode at the new time.
        let (prev, next) = update_phase(&mut map, "acct-2", false, t1);
        assert_eq!((prev, next), (Phase::Online, Phase::Offline));
        assert_eq!(map["acct-2"].since, t1);
    }
}

//! Account-scoped delivery policy and bounded, content-free session diagnostics.
use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Mutex,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Page,
    #[cfg_attr(not(windows), allow(dead_code))]
    WebView2,
    UnreadFallback,
    Visual,
    Test,
}

#[derive(Clone, Serialize)]
pub struct Notice {
    pub id: String,
    pub account_id: String,
    pub source: Source,
    pub time: u64,
    pub status: String,
    pub reason: Option<String>,
    /// Logged while the activity log was paused (issue #99). The delivery logic
    /// still needs the entry (see `finish`), but it is never shown or sent to
    /// the UI.
    #[serde(skip)]
    hidden: bool,
}
#[derive(Default)]
pub struct Recent {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    /// Diagnosis → "Activity this session" is paused (issue #99): new events
    /// are not recorded. Default false, so recording is on.
    paused: AtomicBool,
    #[cfg(windows)]
    delivery_gate: Mutex<()>,
    #[cfg(windows)]
    cleared_generation: AtomicU64,
}
#[derive(Default)]
struct Inner {
    delivered: HashMap<String, (String, Instant)>,
    coverage: HashMap<String, VecDeque<(String, Instant)>>,
    seen: HashMap<(String, String), Instant>,
    native: HashSet<String>,
    records: VecDeque<Notice>,
    #[cfg(windows)]
    toasts: HashMap<String, windows::UI::Notifications::ToastNotification>,
    #[cfg(target_os = "linux")]
    linux_actions: VecDeque<(u32, ClickAction)>,
    #[cfg(target_os = "macos")]
    mac_actions: VecDeque<(String, ClickAction)>,
}

/// Where a notification click should take the user. Serialized into macOS
/// notification metadata and the Windows toast closure, so every platform
/// follows the same focus, account and chat path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
struct ClickAction {
    notice_id: Option<String>,
    account: Option<String>,
    page_id: Option<String>,
    open_updates: bool,
}
static NEXT: AtomicU64 = AtomicU64::new(1);
pub fn event_id() -> String {
    format!("event-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}
const DEDUP: Duration = Duration::from_secs(60);
pub const FALLBACK_WAIT: Duration = Duration::from_secs(3);
impl Recent {
    pub fn epoch(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    #[cfg(any(windows, test))]
    fn cancel_pending(&self, label: &str, id: &str, identity: &str) {
        self.finish(label, id, identity, false);
        let mut inner = crate::lock::guard(&self.inner);
        if let Some(n) = inner.records.iter_mut().find(|n| n.id == id) {
            n.status = "suppressed".into();
            n.reason = Some("locked".into());
        }
    }
    fn reserve(&self, label: &str, identity: &str, now: Instant) -> bool {
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        i.seen.retain(|_, t| now.duration_since(*t) <= DEDUP);
        // Bound both memory and burst bookkeeping. IDs are not message content.
        if i.seen.len() >= 2048 {
            i.seen.clear();
        }
        if i.seen.contains_key(&(label.into(), identity.into())) {
            return false;
        }
        i.seen.insert((label.into(), identity.into()), now);
        true
    }
    pub fn notified_since(&self, label: &str, since: Instant) -> bool {
        self.inner
            .lock()
            .unwrap()
            .delivered
            .get(label)
            .is_some_and(|(_, t)| *t >= since)
    }
    pub fn consume_coverage(&self, label: &str, since: Instant) -> bool {
        let mut inner = crate::lock::guard(&self.inner);
        let receipts = inner.coverage.entry(label.into()).or_default();
        while receipts.front().is_some_and(|(_, time)| *time < since) {
            receipts.pop_front();
        }
        receipts.pop_front().is_some()
    }
    pub fn native_ready(&self, label: &str) -> bool {
        crate::lock::guard(&self.inner).native.contains(label)
    }
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn set_native(&self, label: &str, ready: bool) {
        let mut i = crate::lock::guard(&self.inner);
        if ready {
            i.native.insert(label.into());
        } else {
            i.native.remove(label);
        }
    }
    pub fn recording(&self) -> bool {
        !self.paused.load(Ordering::Relaxed)
    }
    pub fn set_recording(&self, on: bool) {
        self.paused.store(!on, Ordering::Relaxed);
    }
    pub fn clear_records(&self) {
        // Entries the delivery logic still depends on stay, but invisible.
        for n in crate::lock::guard(&self.inner).records.iter_mut() {
            n.hidden = true;
        }
    }
    pub fn records(&self) -> Vec<Notice> {
        self.inner
            .lock()
            .unwrap()
            .records
            .iter()
            .rev()
            .filter(|n| !n.hidden)
            .cloned()
            .collect()
    }
    fn record(&self, label: &str, id: &str, source: Source, status: &str, reason: Option<&str>) {
        let hidden = !self.recording();
        let mut i = crate::lock::guard(&self.inner);
        i.records.push_back(Notice {
            id: id.into(),
            account_id: crate::accounts::id_from_label(label).unwrap_or("").into(),
            source,
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            status: status.into(),
            reason: reason.map(str::to_string),
            hidden,
        });
        while i.records.len() > 100 {
            i.records.pop_front();
        }
    }
    fn finish(&self, label: &str, id: &str, identity: &str, success: bool) {
        let mut i = crate::lock::guard(&self.inner);
        let success = success && !i.records.iter().any(|r| r.id == id && r.status == "failed");
        let real_source = i
            .records
            .iter()
            .find(|r| r.id == id)
            .is_none_or(|r| matches!(r.source, Source::Page | Source::WebView2));
        if success && real_source {
            let receipts = i.coverage.entry(label.into()).or_default();
            receipts.push_back((id.into(), Instant::now()));
            while receipts.len() > 256 {
                receipts.pop_front();
            }
            i.delivered
                .insert(label.into(), (id.into(), Instant::now()));
        } else if !success {
            if let Some(receipts) = i.coverage.get_mut(label) {
                receipts.retain(|(key, _)| key != id);
            }
            i.seen.remove(&(label.into(), identity.into()));
            if i.delivered.get(label).is_some_and(|(last, _)| last == id) {
                i.delivered.remove(label);
            }
        }
        if let Some(r) = i.records.iter_mut().find(|r| r.id == id) {
            r.status = if success { "submitted" } else { "failed" }.into();
            r.reason = if success {
                None
            } else {
                Some("windows_rejected".into())
            };
        }
    }
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn lifecycle(&self, id: &str, status: &str) {
        if let Some(r) = self
            .inner
            .lock()
            .unwrap()
            .records
            .iter_mut()
            .find(|r| r.id == id)
        {
            r.status = status.into();
        }
    }
    #[cfg(target_os = "linux")]
    fn track_linux(&self, notif_id: u32, action: ClickAction) {
        let mut inner = crate::lock::guard(&self.inner);
        inner.linux_actions.retain(|(id, _)| *id != notif_id);
        inner.linux_actions.push_back((notif_id, action));
        while inner.linux_actions.len() > 100 {
            inner.linux_actions.pop_front();
        }
    }
    #[cfg(target_os = "linux")]
    fn take_linux(&self, notif_id: u32) -> Option<ClickAction> {
        let mut inner = crate::lock::guard(&self.inner);
        let pos = inner
            .linux_actions
            .iter()
            .position(|(id, _)| *id == notif_id)?;
        inner.linux_actions.remove(pos).map(|(_, a)| a)
    }
    #[cfg(target_os = "macos")]
    fn track_mac(&self, key: String, action: ClickAction) {
        let mut inner = crate::lock::guard(&self.inner);
        inner.mac_actions.retain(|(id, _)| *id != key);
        inner.mac_actions.push_back((key, action));
        while inner.mac_actions.len() > 100 {
            inner.mac_actions.pop_front();
        }
    }
    #[cfg(target_os = "macos")]
    fn take_mac(&self, key: &str) -> Option<ClickAction> {
        let mut inner = crate::lock::guard(&self.inner);
        let pos = inner.mac_actions.iter().position(|(id, _)| id == key)?;
        inner.mac_actions.remove(pos).map(|(_, a)| a)
    }
}

pub fn fallback_due(previous: Option<u32>, now: u32, focused: bool, settled: bool) -> bool {
    settled && matches!(previous,Some(p)if now>p) && !focused
}
pub fn fallback_text(n: u32) -> (String, String) {
    (
        tr("Nova mensagem").into_owned(),
        if n == 1 {
            tr("Você tem uma nova mensagem.").into_owned()
        } else {
            trf("Você tem novas mensagens em {0} conversas.", &[&n])
        },
    )
}

pub fn suppression(
    s: &crate::settings::Settings,
    unlocked: bool,
    focused: bool,
    active: bool,
    source: Source,
    muted: Option<bool>,
) -> Option<&'static str> {
    if !unlocked {
        return Some("locked");
    }
    if !s.notifications {
        return Some("notifications_disabled");
    }
    if source != Source::Test && crate::settings::quiet_now(s) {
        return Some("quiet_hours");
    }
    if source != Source::Test && focused && !s.notify_when_focused {
        return Some("foreground_disabled");
    }
    if source != Source::Test && active && focused && !s.notify_active_chat {
        return Some("active_chat_disabled");
    }
    if source == Source::Visual && s.respect_muted {
        match muted {
            Some(false) => {}
            Some(true) => return Some("muted"),
            None => return Some("mute_state_unknown"),
        }
    }
    None
}

pub fn from_page(
    app: &AppHandle,
    label: &str,
    title: &str,
    body: &str,
    icon: Option<&str>,
    epoch: Option<u64>,
    page_id: Option<&str>,
) {
    let recent = app.state::<Recent>();
    if epoch.is_some_and(|e| e != recent.epoch()) {
        recent.record(
            label,
            &event_id(),
            Source::Page,
            "suppressed",
            Some("locked"),
        );
        crate::dlog::log("notification: stale page event suppressed after lock transition");
        return;
    }
    from_event(
        app,
        label,
        title,
        body,
        icon,
        Source::Page,
        &event_id(),
        false,
        None,
        page_id,
    );
}
/// Advance again on unlock so work detected during initial locked startup
/// cannot become deliverable merely because authentication just completed.
pub fn on_unlock(app: &AppHandle) {
    app.state::<Recent>()
        .generation
        .fetch_add(1, Ordering::SeqCst);
}

pub fn from_account(
    app: &AppHandle,
    label: &str,
    title: &str,
    body: &str,
    icon: Option<&str>,
    source: Source,
) {
    from_event(
        app,
        label,
        title,
        body,
        icon,
        source,
        &event_id(),
        false,
        None,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn from_event(
    app: &AppHandle,
    label: &str,
    title: &str,
    body: &str,
    icon: Option<&str>,
    source: Source,
    identity: &str,
    active: bool,
    muted: Option<bool>,
    page_id: Option<&str>,
) {
    #[cfg(windows)]
    let focused = crate::sessions::account_focused(app, label);
    #[cfg(not(windows))]
    let focused = if crate::sessions::enabled() {
        // One shared window: only the selected account counts as being looked at.
        crate::sessions::account_focused(app, label)
    } else {
        app.get_webview(label).is_some_and(|v| {
            v.window().is_focused().unwrap_or(false) && v.window().is_visible().unwrap_or(false)
        })
    };
    let s = crate::settings::load(app);
    let id = event_id();
    let r = app.state::<Recent>();
    // Per-account switch (issues #118, #103). Tests from Settings still show.
    let account_off = (source != Source::Test
        && !crate::accounts::notifications_on(&crate::accounts::load(app), label))
    .then_some("account_notifications_disabled");
    if let Some(reason) = account_off.or_else(|| {
        suppression(
            &s,
            crate::lock::is_unlocked(app),
            focused,
            active,
            source,
            muted,
        )
    }) {
        r.record(label, &id, source, "suppressed", Some(reason));
        crate::dlog::log(&format!("notification: {source:?} suppressed ({reason})"));
        #[cfg(windows)]
        if source == Source::WebView2 {
            crate::window::native_report(app, identity, "discard");
        }
        return;
    }
    if !r.reserve(label, identity, Instant::now()) {
        return;
    }
    r.record(label, &id, source, "pending", None);
    let title: String = title.chars().take(256).collect();
    let body: String = body.chars().take(4096).collect();
    let title = attributed_title(app, label, &title);
    let icon = icon.and_then(|b64| crate::notif_icon::store(app, b64));
    let click = ClickAction {
        notice_id: Some(id.clone()),
        account: Some(label.into()),
        page_id: page_id.map(str::to_string),
        open_updates: false,
    };
    #[cfg(windows)]
    windows_toast(
        app,
        &title,
        &body,
        icon,
        Some(click),
        Some(Delivery {
            label: label.into(),
            id,
            identity: identity.into(),
            native: source == Source::WebView2,
        }),
    );
    #[cfg(target_os = "linux")]
    {
        r.finish(
            label,
            &id,
            identity,
            os_notify(app, &title, &body, icon.as_deref(), Some(click)),
        );
    }
    #[cfg(target_os = "macos")]
    {
        r.finish(
            label,
            &id,
            identity,
            os_notify(app, &title, &body, icon.as_deref(), click),
        );
    }
}

/// Apply a notification click on the UI thread: app lock first, then update
/// settings or switch/focus the originating account and open its chat.
fn dispatch_click(app: &AppHandle, action: ClickAction) {
    if let Some(ref notice_id) = action.notice_id {
        app.state::<Recent>().lifecycle(notice_id, "activated");
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if !crate::lock::is_unlocked(&handle) {
            crate::lock::show_lock_window(&handle);
            return;
        }
        if action.open_updates {
            crate::update_service::open_updates(&handle);
            return;
        }
        if let Some(label) = action.account {
            crate::window::show_account_on_main(&handle, &label);
            if let Some(page_id) = action.page_id {
                forward_page_click(&handle, &label, &page_id);
            }
        } else {
            crate::window::show_main(&handle);
        }
    });
}

#[cfg(target_os = "macos")]
fn dispatch_click_or_main(app: &AppHandle, action: Option<ClickAction>) {
    if let Some(action) = action {
        dispatch_click(app, action);
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if !crate::lock::is_unlocked(&handle) {
            crate::lock::show_lock_window(&handle);
        } else {
            crate::window::show_main(&handle);
        }
    });
}

fn forward_page_click(app: &AppHandle, label: &str, page_id: &str) {
    if let Some(view) = app.get_webview(label) {
        if let Ok(arg) = serde_json::to_string(page_id) {
            let _ = view.eval(format!(
                "window.__whatrustNotifClick&&window.__whatrustNotifClick({arg})"
            ));
        }
    }
}
fn attributed_title(app: &AppHandle, label: &str, title: &str) -> String {
    let f = crate::accounts::load(app);
    if f.accounts.len() > 1 {
        if let Some(a) = f
            .accounts
            .iter()
            .find(|a| Some(a.id.as_str()) == crate::accounts::id_from_label(label))
        {
            return format!("{}: {title}", a.name);
        }
    }
    title.into()
}

pub fn unread_increased(app: &AppHandle, label: &str, n: u32) {
    let app = app.clone();
    let label = label.to_string();
    let started = Instant::now();
    let epoch = app.state::<Recent>().epoch();
    std::thread::spawn(move || {
        std::thread::sleep(FALLBACK_WAIT);
        if app.state::<Recent>().epoch() != epoch || !crate::lock::is_unlocked(&app) {
            return;
        }
        if app
            .state::<Recent>()
            .notified_since(&label, started - Duration::from_secs(5))
        {
            return;
        }
        let unread = crate::accounts::id_from_label(&label).is_some_and(|id| {
            app.state::<crate::accounts::UnreadMap>()
                .lock()
                .unwrap()
                .get(id)
                .is_some_and(|c| *c >= n)
        });
        if unread {
            let (t, b) = fallback_text(n);
            from_account(&app, &label, &t, &b, None, Source::UnreadFallback);
        }
    });
}

pub fn visual_signal(
    app: &AppHandle,
    label: &str,
    identity: &str,
    active: bool,
    muted: Option<bool>,
) {
    let app = app.clone();
    let label = label.to_string();
    let identity: String = identity.chars().take(180).collect();
    // The queue is bounded by the adapter's batch/rate limit; native delivery
    // gets first refusal. No content is taken from the DOM or kept in history.
    let epoch = app.state::<Recent>().epoch();
    tauri::async_runtime::spawn(async move {
        let start = Instant::now();
        tokio::time::sleep(Duration::from_millis(1800)).await;
        if app.state::<Recent>().epoch() != epoch || !crate::lock::is_unlocked(&app) {
            return;
        }
        if app
            .state::<Recent>()
            .consume_coverage(&label, start - Duration::from_millis(300))
        {
            return;
        }
        from_event(
            &app,
            &label,
            tr("Nova mensagem").as_ref(),
            tr("Você recebeu uma mensagem no WhatsApp.").as_ref(),
            None,
            Source::Visual,
            &format!("visual:{identity}"),
            active,
            muted,
            None,
        );
    });
}

pub fn show(app: &AppHandle, title: &str, body: &str) {
    show_with_icon(app, title, body, None);
}

/// A notice about an app update. Invoking the notification opens
/// Settings → Updates on every desktop platform.
pub fn show_update(app: &AppHandle, title: &str, body: &str) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(
        app,
        title,
        body,
        None,
        Some(ClickAction {
            open_updates: true,
            ..Default::default()
        }),
        None,
    );
    #[cfg(target_os = "linux")]
    {
        let _ = os_notify(
            app,
            title,
            body,
            None,
            Some(ClickAction {
                open_updates: true,
                ..Default::default()
            }),
        );
    }
    #[cfg(target_os = "macos")]
    {
        let _ = os_notify(
            app,
            title,
            body,
            None,
            ClickAction {
                open_updates: true,
                ..Default::default()
            },
        );
    }
}
pub fn show_for_account(app: &AppHandle, label: &str, title: &str, body: &str) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(
        app,
        title,
        body,
        None,
        Some(ClickAction {
            account: Some(label.into()),
            ..Default::default()
        }),
        None,
    );
    #[cfg(target_os = "linux")]
    {
        let _ = os_notify(
            app,
            title,
            body,
            None,
            Some(ClickAction {
                account: Some(label.into()),
                ..Default::default()
            }),
        );
    }
    #[cfg(target_os = "macos")]
    {
        let _ = os_notify(
            app,
            title,
            body,
            None,
            ClickAction {
                account: Some(label.into()),
                ..Default::default()
            },
        );
    }
}
pub fn show_with_icon(app: &AppHandle, title: &str, body: &str, icon: Option<&Path>) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(app, title, body, icon.map(Path::to_path_buf), None, None);
    #[cfg(target_os = "linux")]
    {
        let _ = os_notify(app, title, body, icon, Some(ClickAction::default()));
    }
    #[cfg(target_os = "macos")]
    {
        let _ = os_notify(app, title, body, icon, ClickAction::default());
    }
}

/// The desktop file id GNOME and KDE match a notification to, without the
/// `.desktop` suffix. It must be the name of the desktop file the package
/// installed, or GNOME treats the sender as an unknown app and lists the
/// notification without ever showing a banner (issue #119).
/// - Flatpak: the Flatpak id.
/// - AppImage: `whatrust`, the entry `install.sh` writes.
/// - Otherwise (.deb/.rpm): `whatRust`, named after Tauri's productName.
#[cfg(any(target_os = "linux", test))]
fn desktop_entry(flatpak_id: Option<&str>, appimage: bool) -> String {
    match (flatpak_id, appimage) {
        (Some(id), _) => id.to_string(),
        (None, true) => "whatrust".to_string(),
        (None, false) => "whatRust".to_string(),
    }
}

/// Linux: send over a single shared session-bus `zbus` connection to
/// `org.freedesktop.Notifications.Notify` so the notification carries its
/// desktop file (`desktop-entry`), normal urgency, instant-message category,
/// and a `default` action. Sharing one connection keeps its unique bus name
/// alive so daemons that unicast `ActionInvoked` to the sender (such as Dunst)
/// reach our listener and focus the right window.
#[cfg(target_os = "linux")]
fn os_notify(
    app: &AppHandle,
    title: &str,
    body: &str,
    icon: Option<&Path>,
    action: Option<ClickAction>,
) -> bool {
    use zbus::zvariant::Value;
    let conn = match linux_notification_connection(app) {
        Ok(c) => c,
        Err(e) => {
            crate::dlog::log(&format!("notification: session bus unavailable ({e})"));
            return os_notify_without_actions(title, body, icon);
        }
    };
    let app_icon = icon
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "whatrust".into());
    let open_label = tr("Abrir");
    let actions: [&str; 2] = ["default", open_label.as_ref()];
    let entry = desktop_entry(
        crate::settings::flatpak_id().as_deref(),
        std::env::var_os("APPIMAGE").is_some(),
    );
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", Value::from(entry.as_str()));
    hints.insert("urgency", Value::from(1u8));
    hints.insert("category", Value::from("im.received"));
    let reply = conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "whatRust",
            0u32,
            app_icon.as_str(),
            title,
            body,
            actions.as_slice(),
            hints,
            -1i32,
        ),
    );
    match reply.and_then(|m| m.body().deserialize::<u32>()) {
        Ok(id) => {
            if let Some(action) = action {
                app.state::<Recent>().track_linux(id, action);
            }
            true
        }
        Err(e) => {
            crate::dlog::log(&format!("notification: desktop service refused it ({e})"));
            // A dead connection must not stay cached for the rest of the run.
            *crate::lock::guard(&LINUX_CONN) = None;
            os_notify_without_actions(title, body, icon)
        }
    }
}

/// The notification as it was sent before click actions: through notify-rust,
/// one connection per notification. Used when the shared connection cannot be
/// made or the daemon refuses the call, so a notification is not lost.
#[cfg(target_os = "linux")]
fn os_notify_without_actions(title: &str, body: &str, icon: Option<&Path>) -> bool {
    use notify_rust::{Hint, Notification, Urgency};
    let mut n = Notification::new();
    n.appname("whatRust")
        .summary(title)
        .body(body)
        .hint(Hint::DesktopEntry(desktop_entry(
            crate::settings::flatpak_id().as_deref(),
            std::env::var_os("APPIMAGE").is_some(),
        )))
        .hint(Hint::Urgency(Urgency::Normal))
        .hint(Hint::Category("im.received".into()));
    match icon {
        Some(p) => n.icon(&p.to_string_lossy()),
        None => n.auto_icon(),
    };
    match n.show() {
        Ok(_) => true,
        Err(e) => {
            crate::dlog::log(&format!("notification: desktop service refused it ({e})"));
            false
        }
    }
}

/// The shared session-bus connection of [`linux_notification_connection`].
#[cfg(target_os = "linux")]
static LINUX_CONN: Mutex<Option<zbus::blocking::Connection>> = Mutex::new(None);

/// Shared session-bus connection for Linux notifications and their
/// `ActionInvoked` / `NotificationClosed` listener thread.
#[cfg(target_os = "linux")]
fn linux_notification_connection(app: &AppHandle) -> zbus::Result<zbus::blocking::Connection> {
    use zbus::{
        blocking::{Connection, MessageIterator},
        message::Type,
        MatchRule,
    };
    let mut slot = crate::lock::guard(&LINUX_CONN);
    if let Some(conn) = slot.as_ref() {
        return Ok(conn.clone());
    }
    let conn = Connection::session()?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        // Only the notification daemon's signals: another client on the bus
        // must not be able to "click" a notification of ours.
        .sender("org.freedesktop.Notifications")?
        .interface("org.freedesktop.Notifications")?
        .path("/org/freedesktop/Notifications")?
        .build();
    let iter = MessageIterator::for_match_rule(rule, &conn, None)?;
    let listener_app = app.clone();
    std::thread::spawn(move || {
        for msg in iter {
            let Ok(msg) = msg else { continue };
            match msg.header().member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    let Ok((id, key)) = msg.body().deserialize::<(u32, String)>() else {
                        continue;
                    };
                    if key != "default" {
                        continue;
                    }
                    let Some(target) = listener_app.state::<Recent>().take_linux(id) else {
                        continue;
                    };
                    dispatch_click(&listener_app, target);
                }
                Some("NotificationClosed") => {
                    let Ok((id, _reason)) = msg.body().deserialize::<(u32, u32)>() else {
                        continue;
                    };
                    if let Some(target) = listener_app.state::<Recent>().take_linux(id) {
                        if let Some(ref notice_id) = target.notice_id {
                            listener_app
                                .state::<Recent>()
                                .lifecycle(notice_id, "dismissed");
                        }
                    }
                }
                _ => {}
            }
        }
    });
    *slot = Some(conn.clone());
    Ok(conn)
}

/// macOS: custom NSUserNotification delivery so the notification click carries
/// the same account/page target as Linux and Windows. The notification plugin
/// version pinned in the lockfile has no click callback on macOS.
#[cfg(target_os = "macos")]
static MAC_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

#[cfg(target_os = "macos")]
objc2::define_class!(
    // SAFETY: NSObject has no subclassing requirements; the class only adds
    // delegate methods and stores no instance variables.
    #[unsafe(super(objc2_foundation::NSObject))]
    #[name = "WhatRustNotificationDelegate"]
    #[ivars = ()]
    struct MacNotificationDelegate;

    impl MacNotificationDelegate {
        #[unsafe(method(userNotificationCenter:shouldPresentNotification:))]
        fn should_present(
            &self,
            _center: &objc2::runtime::AnyObject,
            _notification: &objc2::runtime::AnyObject,
        ) -> objc2::runtime::Bool {
            objc2::runtime::Bool::YES
        }

        #[unsafe(method(userNotificationCenter:didActivateNotification:))]
        fn did_activate(
            &self,
            _center: &objc2::runtime::AnyObject,
            notification: &objc2::runtime::AnyObject,
        ) {
            // SAFETY: AppKit passes a live NSUserNotification for the callback.
            unsafe { mac_notification_activated(notification) };
        }

        #[unsafe(method(userNotificationCenter:didDismissNotification:))]
        fn did_dismiss(
            &self,
            _center: &objc2::runtime::AnyObject,
            notification: &objc2::runtime::AnyObject,
        ) {
            // SAFETY: AppKit passes a live NSUserNotification for the callback.
            unsafe { mac_notification_dismissed(notification) };
        }
    }
);

#[cfg(target_os = "macos")]
impl MacNotificationDelegate {
    fn create() -> objc2::rc::Retained<Self> {
        #[allow(unused_imports)]
        use objc2::{AllocAnyThread, ClassType, DefinedClass};
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init has no extra requirements for an ivar-less subclass.
        unsafe { objc2::msg_send![super(this), init] }
    }
}

#[cfg(target_os = "macos")]
fn install_mac_delegate() {
    use objc2::runtime::{AnyClass, AnyObject};
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: NSUserNotificationCenter is a system singleton and the delegate
        // is leaked for process lifetime because AppKit stores it unretained.
        unsafe {
            let Some(center_class) = AnyClass::get(c"NSUserNotificationCenter") else {
                return;
            };
            let center: *mut AnyObject =
                objc2::msg_send![center_class, defaultUserNotificationCenter];
            if center.is_null() {
                return;
            }
            let delegate = MacNotificationDelegate::create();
            let _: () = objc2::msg_send![center, setDelegate: &*delegate];
            std::mem::forget(delegate);
        }
    });
}

/// Install the macOS notification click delegate during app setup.
#[cfg(target_os = "macos")]
pub fn setup_mac(app: &AppHandle) {
    let _ = MAC_APP.set(app.clone());
    install_mac_delegate();
}

#[cfg(target_os = "macos")]
unsafe fn mac_notification_key(notification: &objc2::runtime::AnyObject) -> Option<String> {
    let identifier: *mut objc2_foundation::NSString =
        unsafe { objc2::msg_send![notification, identifier] };
    if identifier.is_null() {
        return None;
    }
    Some(unsafe { &*identifier }.to_string())
}

#[cfg(target_os = "macos")]
unsafe fn mac_notification_activated(notification: &objc2::runtime::AnyObject) {
    let Some(app) = MAC_APP.get() else {
        return;
    };
    let Some(key) = (unsafe { mac_notification_key(notification) }) else {
        return;
    };
    let action = app.state::<Recent>().take_mac(&key);
    dispatch_click_or_main(app, action);
}

#[cfg(target_os = "macos")]
unsafe fn mac_notification_dismissed(notification: &objc2::runtime::AnyObject) {
    let Some(app) = MAC_APP.get() else {
        return;
    };
    let Some(key) = (unsafe { mac_notification_key(notification) }) else {
        return;
    };
    if let Some(action) = app.state::<Recent>().take_mac(&key) {
        if let Some(notice_id) = action.notice_id {
            app.state::<Recent>().lifecycle(&notice_id, "dismissed");
        }
    }
}

#[cfg(target_os = "macos")]
fn os_notify(
    app: &AppHandle,
    title: &str,
    body: &str,
    _icon: Option<&Path>,
    action: ClickAction,
) -> bool {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    setup_mac(app);
    let key = action.notice_id.clone().unwrap_or_else(event_id);
    app.state::<Recent>().track_mac(key.clone(), action);
    let sent = unsafe {
        let Some(notification_class) = AnyClass::get(c"NSUserNotification") else {
            return false;
        };
        let Some(center_class) = AnyClass::get(c"NSUserNotificationCenter") else {
            return false;
        };
        let allocated: *mut AnyObject = objc2::msg_send![notification_class, alloc];
        if allocated.is_null() {
            return false;
        }
        let notification: *mut AnyObject = objc2::msg_send![allocated, init];
        if notification.is_null() {
            let _: () = objc2::msg_send![allocated, release];
            return false;
        }
        let title = NSString::from_str(title);
        let body = NSString::from_str(body);
        let identifier = NSString::from_str(&key);
        let _: () = objc2::msg_send![notification, setTitle: &*title];
        let _: () = objc2::msg_send![notification, setInformativeText: &*body];
        let _: () = objc2::msg_send![notification, setIdentifier: &*identifier];
        let center: *mut AnyObject = objc2::msg_send![center_class, defaultUserNotificationCenter];
        if center.is_null() {
            let _: () = objc2::msg_send![notification, release];
            return false;
        }
        let _: () = objc2::msg_send![center, deliverNotification: notification];
        let _: () = objc2::msg_send![notification, release];
        true
    };
    if !sent {
        app.state::<Recent>().take_mac(&key);
    }
    sent
}
#[derive(Clone)]
#[cfg(windows)]
struct Delivery {
    label: String,
    id: String,
    identity: String,
    native: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn escape_xml(s: &str) -> String {
    s.chars().filter(|c| matches!(*c, '\t'|'\n'|'\r'|'\u{20}'..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..='\u{10ffff}')).collect::<String>().replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Toast XML for a message. Windows plays its default notification sound unless
/// the XML carries a silent audio element; Settings → Notifications →
/// Notification sound decides that.
#[cfg_attr(not(windows), allow(dead_code))]
fn toast_xml(title: &str, body: &str, image: &str, silent: bool) -> String {
    let audio = if silent {
        "<audio silent=\"true\"/>"
    } else {
        ""
    };
    format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{image}</binding></visual>{audio}</toast>", escape_xml(title), escape_xml(body))
}

#[cfg(windows)]
fn clear_history_before_delivery(app: &AppHandle, generation: u64) {
    use windows::{core::HSTRING, UI::Notifications::ToastNotificationManager};
    let recent = app.state::<Recent>();
    if recent.cleared_generation.load(Ordering::SeqCst) < generation {
        if let Ok(history) = ToastNotificationManager::History() {
            let _ = history.ClearWithId(&HSTRING::from(&app.config().identifier));
        }
        recent
            .cleared_generation
            .store(generation, Ordering::SeqCst);
    }
}

/// Called immediately on lock. Old asynchronous work must remain cancelled
/// even if the user unlocks before its timer or icon conversion finishes.
pub fn on_lock(app: &AppHandle) {
    let recent = app.state::<Recent>();
    recent.generation.fetch_add(1, Ordering::SeqCst);
    #[cfg(windows)]
    {
        let generation = recent.epoch();
        let toasts = std::mem::take(&mut crate::lock::guard(&recent.inner).toasts);
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let recent = handle.state::<Recent>();
            let _gate = crate::lock::guard(&recent.delivery_gate);
            use windows::{core::HSTRING, UI::Notifications::ToastNotificationManager};
            if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(
                &HSTRING::from(&handle.config().identifier),
            ) {
                for toast in toasts.into_values() {
                    let _ = notifier.Hide(&toast);
                }
            }
            clear_history_before_delivery(&handle, generation);
        });
    }
}

/// Deliver a held WebView2 notification on the UI thread, with the picture the
/// page supplied (if any). The same `from_event` path as an immediate delivery.
#[cfg(windows)]
fn deliver_held(app: &AppHandle, held: crate::native_icon::Held, icon: Option<String>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        from_event(
            &handle,
            &held.label,
            &held.title,
            &held.body,
            icon.as_deref(),
            Source::WebView2,
            &held.identity,
            false,
            None,
            None,
        );
    });
}

/// A native notification whose picture the page must supply: hold it until
/// `native_icon_arrived` or the deadline, whichever is first.
#[cfg(windows)]
pub fn native_hold(app: &AppHandle, held: crate::native_icon::Held) {
    use crate::native_icon::{Arrival, Broker, WAIT};
    match app.state::<Broker>().native_arrived(held, Instant::now()) {
        Arrival::Ready(held, icon) => deliver_held(app, held, icon),
        Arrival::Wait(token) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(WAIT).await;
                if let Some(held) = app.state::<Broker>().expire(token) {
                    crate::dlog::log("notification: page picture did not arrive in time");
                    deliver_held(&app, held, None);
                }
            });
        }
    }
}

#[cfg(windows)]
pub fn native_icon_arrived(
    app: &AppHandle,
    label: &str,
    title: &str,
    body: &str,
    icon: Option<String>,
) {
    if let Some((held, icon)) = app.state::<crate::native_icon::Broker>().icon_arrived(
        label,
        title,
        body,
        icon,
        Instant::now(),
    ) {
        deliver_held(app, held, icon);
    }
}

#[cfg(windows)]
pub fn cancel_native(app: &AppHandle, identity: &str) {
    // CloseRequested runs on the WebView2 UI thread. WinRT history removal
    // can wait for Shell callbacks; never do that in this browser callback.
    let handle = app.clone();
    let identity = identity.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        use windows::{core::HSTRING, UI::Notifications::ToastNotificationManager};
        if let Ok(history) = ToastNotificationManager::History() {
            let _ = history.RemoveGroupedTagWithId(
                &HSTRING::from(&identity),
                &HSTRING::from("messages"),
                &HSTRING::from(&handle.config().identifier),
            );
        }
        native_report_if_needed(&handle, &identity, "closed");
    });
}

#[cfg(windows)]
fn native_report_if_needed(app: &AppHandle, id: &str, status: &str) {
    crate::window::native_report(app, id, status);
}

#[cfg(windows)]
fn windows_toast(
    app: &AppHandle,
    title: &str,
    body: &str,
    icon: Option<std::path::PathBuf>,
    click: Option<ClickAction>,
    delivery: Option<Delivery>,
) {
    use windows::{
        core::{IInspectable, HSTRING},
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{
            ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification,
            ToastNotificationManager,
        },
    };
    let settings = crate::settings::load(app);
    // A sound whatRust plays itself goes over a silent toast.
    let sound = crate::sound::for_toast(&settings);
    let silent = sound != crate::sound::ToastSound::Windows;
    let volume = settings.notification_volume;
    let app = app.clone();
    let title = title.to_string();
    let body = body.to_string();
    let epoch = app.state::<Recent>().epoch();
    let toast_key = delivery
        .as_ref()
        .map(|d| d.id.clone())
        .unwrap_or_else(event_id);
    std::thread::spawn(move || {
        let recent = app.state::<Recent>();
        let _gate = crate::lock::guard(&recent.delivery_gate);
        clear_history_before_delivery(&app, epoch);
        if !crate::lock::is_unlocked(&app) || app.state::<Recent>().epoch() != epoch {
            if let Some(d) = &delivery {
                app.state::<Recent>()
                    .cancel_pending(&d.label, &d.id, &d.identity);
                if d.native {
                    crate::window::native_report(&app, &d.identity, "discard");
                }
            }
            return;
        }
        let send = (|| -> windows::core::Result<ToastNotification> {
            let document = XmlDocument::new()?;
            let image = icon
                .as_ref()
                .and_then(|p| tauri::Url::from_file_path(p).ok())
                .map(|u| {
                    format!(
                        "<image placement=\"appLogoOverride\" hint-crop=\"circle\" src=\"{}\"/>",
                        escape_xml(u.as_str())
                    )
                })
                .unwrap_or_default();
            document.LoadXml(&HSTRING::from(toast_xml(&title, &body, &image, silent)))?;
            let toast = ToastNotification::CreateToastNotification(&document)?;
            if let Some(d) = &delivery {
                toast.SetTag(&HSTRING::from(
                    d.identity.chars().take(64).collect::<String>(),
                ))?;
                toast.SetGroup(&HSTRING::from("messages"))?;
            }
            let clicked_app = app.clone();
            let clicked_delivery = delivery.clone();
            let clicked_action = click.clone();
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    if let Some(d) = &clicked_delivery {
                        if d.native {
                            crate::window::native_report(&clicked_app, &d.identity, "clicked");
                        }
                    }
                    dispatch_click(&clicked_app, clicked_action.clone().unwrap_or_default());
                    Ok(())
                },
            ))?;
            let dismiss = app.clone();
            let dismissed = delivery.clone();
            let dismissed_key = toast_key.clone();
            toast.Dismissed(&TypedEventHandler::<
                ToastNotification,
                ToastDismissedEventArgs,
            >::new(move |_, _| {
                if let Some(d) = &dismissed {
                    let r = dismiss.state::<Recent>();
                    r.lifecycle(&d.id, "dismissed");
                    if d.native {
                        crate::window::native_report(&dismiss, &d.identity, "closed");
                    }
                }
                let retired = dismiss
                    .state::<Recent>()
                    .inner
                    .lock()
                    .unwrap()
                    .toasts
                    .remove(&dismissed_key);
                drop(retired);
                Ok(())
            }))?;
            let fail = app.clone();
            let failed = delivery.clone();
            let failed_key = toast_key.clone();
            toast.Failed(
                &TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, _| {
                    if let Some(d) = &failed {
                        let r = fail.state::<Recent>();
                        r.finish(&d.label, &d.id, &d.identity, false);
                        if d.native {
                            crate::window::native_report(&fail, &d.identity, "discard");
                        }
                    }
                    let retired = fail
                        .state::<Recent>()
                        .inner
                        .lock()
                        .unwrap()
                        .toasts
                        .remove(&failed_key);
                    drop(retired);
                    crate::dlog::log("notification: Windows reported asynchronous failure");
                    Ok(())
                }),
            )?;
            if !crate::lock::is_unlocked(&app) || app.state::<Recent>().epoch() != epoch {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x800704C7u32 as i32,
                )));
            }
            let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
                &app.config().identifier,
            ))?;
            notifier.Show(&toast)?;
            if !crate::lock::is_unlocked(&app) || app.state::<Recent>().epoch() != epoch {
                let _ = notifier.Hide(&toast);
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x800704C7u32 as i32,
                )));
            }
            if let crate::sound::ToastSound::File(file) = &sound {
                crate::sound::play(file, volume);
            }
            Ok(toast)
        })();
        if let Ok(toast) = &send {
            let retired = {
                let mut inner = crate::lock::guard(&recent.inner);
                let retired = if inner.toasts.len() >= 100 {
                    inner
                        .toasts
                        .keys()
                        .next()
                        .cloned()
                        .and_then(|key| inner.toasts.remove(&key))
                } else {
                    None
                };
                if crate::lock::is_unlocked(&app) && recent.epoch() == epoch {
                    inner.toasts.insert(toast_key, toast.clone());
                }
                retired
            };
            drop(retired); // Never release an external COM object while holding our state lock.
        }
        if let Some(d) = &delivery {
            let recent = app.state::<Recent>();
            if !crate::lock::is_unlocked(&app) || recent.epoch() != epoch {
                recent.cancel_pending(&d.label, &d.id, &d.identity);
            } else {
                recent.finish(&d.label, &d.id, &d.identity, send.is_ok());
            }
            if d.native {
                crate::window::native_report(
                    &app,
                    &d.identity,
                    if send.is_ok() && crate::lock::is_unlocked(&app) && recent.epoch() == epoch {
                        "shown"
                    } else {
                        "discard"
                    },
                );
            }
        }
        if let Err(error) = &send {
            crate::dlog::log(&format!("notification: HRESULT={:#x}", error.code().0));
        }
        crate::dlog::log(if send.is_ok() {
            "notification: submitted to Windows (banner visibility unconfirmed)"
        } else {
            "notification: Windows rejected delivery"
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_entry_names_the_installed_desktop_file() {
        assert_eq!(
            desktop_entry(Some("io.github.karem505.whatRust"), false),
            "io.github.karem505.whatRust"
        );
        assert_eq!(desktop_entry(None, true), "whatrust");
        assert_eq!(desktop_entry(None, false), "whatRust");
    }
    #[test]
    fn notification_xml_cannot_be_broken_by_message_content() {
        assert_eq!(escape_xml("<&\"'\0"), "&lt;&amp;&quot;&apos;");
    }
    #[test]
    fn toast_sound_obeys_the_setting() {
        let loud = toast_xml("Bob", "hi", "", false);
        assert!(!loud.contains("silent"));
        let quiet = toast_xml("Bob", "hi", "", true);
        assert!(quiet.contains("<audio silent=\"true\"/>"));
        assert!(quiet.contains("<text>Bob</text><text>hi</text>"));
    }
    #[test]
    fn each_real_receipt_covers_only_one_visual_signal() {
        let r = Recent::default();
        let t = Instant::now();
        r.record("wa-a", "one", Source::WebView2, "pending", None);
        r.finish("wa-a", "one", "native-1", true);
        assert!(r.consume_coverage("wa-a", t));
        assert!(!r.consume_coverage("wa-a", t));
        r.record("wa-a", "visual", Source::Visual, "pending", None);
        r.finish("wa-a", "visual", "visual-2", true);
        assert!(!r.consume_coverage("wa-a", t));
    }
    #[test]
    fn paused_log_hides_new_events_and_clear_hides_old_ones() {
        let r = Recent::default();
        r.record("wa-a", "one", Source::Page, "pending", None);
        assert_eq!(r.records().len(), 1);
        r.set_recording(false);
        r.record("wa-a", "two", Source::Page, "pending", None);
        assert_eq!(r.records().len(), 1, "nothing new while paused");
        r.set_recording(true);
        r.record("wa-a", "three", Source::Page, "pending", None);
        assert_eq!(r.records().len(), 2);
        r.clear_records();
        assert!(r.records().is_empty());
        r.record("wa-a", "four", Source::Page, "pending", None);
        assert_eq!(r.records().len(), 1);
    }
    #[test]
    fn asynchronous_failure_removes_the_delivery_receipt() {
        let r = Recent::default();
        let t = Instant::now();
        r.record("wa-a", "one", Source::WebView2, "pending", None);
        r.finish("wa-a", "one", "native-1", true);
        r.finish("wa-a", "one", "native-1", false);
        assert!(!r.consume_coverage("wa-a", t));
        assert!(!r.notified_since("wa-a", t));
        r.finish("wa-a", "one", "native-1", true);
        assert!(!r.notified_since("wa-a", t));
    }
    #[test]
    fn failed_delivery_does_not_cover_fallback_and_can_retry() {
        let r = Recent::default();
        let t = Instant::now();
        assert!(r.reserve("wa-a", "id", t));
        r.record("wa-a", "receipt", Source::Page, "pending", None);
        r.finish("wa-a", "receipt", "id", false);
        assert!(!r.notified_since("wa-a", t));
        assert!(r.reserve("wa-a", "id", t));
    }
    #[test]
    fn identity_is_account_scoped_and_repeated_content_does_not_matter() {
        let r = Recent::default();
        let t = Instant::now();
        assert!(r.reserve("wa-a", "msg1", t));
        assert!(!r.reserve("wa-a", "msg1", t));
        assert!(r.reserve("wa-a", "msg2", t));
        assert!(r.reserve("wa-b", "msg1", t));
    }
    #[test]
    fn success_covers_only_its_account() {
        let r = Recent::default();
        let t = Instant::now();
        r.finish("wa-a", "r", "i", true);
        assert!(r.notified_since("wa-a", t));
        assert!(!r.notified_since("wa-b", t));
    }
    #[test]
    fn foreground_and_active_default_to_enabled() {
        let s = crate::settings::Settings::default();
        assert_eq!(
            suppression(&s, true, true, true, Source::Visual, Some(false)),
            None
        );
    }
    #[test]
    fn silence_lock_and_unknown_are_conservative() {
        let s = crate::settings::Settings::default();
        assert_eq!(
            suppression(&s, false, true, true, Source::Visual, Some(false)),
            Some("locked")
        );
        assert_eq!(
            suppression(&s, true, true, true, Source::Visual, None),
            Some("mute_state_unknown")
        );
        assert_eq!(
            suppression(&s, true, true, true, Source::Visual, Some(true)),
            Some("muted")
        );
    }
    #[test]
    fn settings_can_suppress_foreground_or_current_chat() {
        let mut s = crate::settings::Settings {
            notify_active_chat: false,
            ..Default::default()
        };
        assert_eq!(
            suppression(&s, true, true, true, Source::Visual, Some(false)),
            Some("active_chat_disabled")
        );
        s.notify_when_focused = false;
        assert_eq!(
            suppression(&s, true, true, false, Source::Page, None),
            Some("foreground_disabled")
        );
    }
    #[test]
    fn history_is_bounded_and_has_no_content() {
        let r = Recent::default();
        for _ in 0..150 {
            r.record("wa-a", "id", Source::Page, "pending", None);
        }
        assert_eq!(r.records().len(), 100);
        let value = serde_json::to_value(r.records()).unwrap();
        assert!(value[0].get("body").is_none());
    }
    #[test]
    fn old_unread_fallback_requires_settled_background_increase() {
        assert!(fallback_due(Some(1), 2, false, true));
        assert!(!fallback_due(None, 2, false, true));
        assert!(!fallback_due(Some(1), 2, true, true));
        assert!(!fallback_due(Some(1), 2, false, false));
    }
    #[test]
    fn lock_generation_invalidates_queued_work_across_unlocks() {
        let recent = Recent::default();
        let queued = recent.epoch();
        recent.generation.fetch_add(1, Ordering::SeqCst);
        assert_ne!(queued, recent.epoch());
        recent.record("wa-a", "queued", Source::Page, "pending", None);
        recent.cancel_pending("wa-a", "queued", "event");
        let record = &recent.records()[0];
        assert_eq!(record.status, "suppressed");
        assert_eq!(record.reason.as_deref(), Some("locked"));
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_actions_are_bounded_and_consumed_once() {
        let recent = Recent::default();
        for id in 1..=120 {
            recent.track_linux(
                id,
                ClickAction {
                    notice_id: Some(format!("event-{id}")),
                    account: Some("wa-default".into()),
                    page_id: Some(format!("n{id}")),
                    open_updates: false,
                },
            );
        }
        // Oldest 20 evicted, newest 100 kept.
        assert_eq!(recent.take_linux(1), None);
        assert_eq!(recent.take_linux(20), None);
        let taken = recent.take_linux(120).expect("newest action kept");
        assert_eq!(taken.account.as_deref(), Some("wa-default"));
        assert_eq!(taken.page_id.as_deref(), Some("n120"));
        assert_eq!(recent.take_linux(120), None, "consumed once");
        // Re-using an id replaces the earlier target cleanly.
        recent.track_linux(
            50,
            ClickAction {
                notice_id: None,
                account: None,
                page_id: None,
                open_updates: true,
            },
        );
        let replaced = recent.take_linux(50).expect("replaced action kept");
        assert!(replaced.open_updates);
    }
}

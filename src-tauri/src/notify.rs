//! Account-scoped delivery policy and bounded, content-free session diagnostics.
use crate::i18n::{tr, trf};
use serde::Serialize;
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
    #[cfg_attr(not(windows), allow(dead_code))]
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
    notif: Option<u32>,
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
    from_account(app, label, title, body, icon, Source::Page, notif);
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
    notif: Option<u32>,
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
        notif,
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
    notif: Option<u32>,
) {
    // The page id is only used by the macOS click path.
    #[cfg(windows)]
    let _ = notif;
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
    #[cfg(windows)]
    windows_toast(
        app,
        &title,
        &body,
        icon,
        Some(label.into()),
        Some(Delivery {
            label: label.into(),
            id,
            identity: identity.into(),
            native: source == Source::WebView2,
        }),
        false,
    );
    #[cfg(not(windows))]
    {
        r.finish(
            label,
            &id,
            identity,
            os_notify(app, Some(label), notif, &title, &body, icon.as_deref()),
        );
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
            from_account(&app, &label, &t, &b, None, Source::UnreadFallback, None);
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

/// A notice about an app update. On Windows, clicking the toast opens
/// Settings → Updates; the other platforms' notification plugin has no click
/// callback, so there the tray item "Update to X" leads to the same page.
pub fn show_update(app: &AppHandle, title: &str, body: &str) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(app, title, body, None, None, None, true);
    #[cfg(not(windows))]
    show(app, title, body);
}
pub fn show_for_account(app: &AppHandle, label: &str, title: &str, body: &str) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(app, title, body, None, Some(label.into()), None, false);
    #[cfg(not(windows))]
    {
        let _ = label;
        show(app, title, body);
    }
}
pub fn show_with_icon(app: &AppHandle, title: &str, body: &str, icon: Option<&Path>) {
    if !crate::lock::is_unlocked(app) {
        return;
    }
    #[cfg(windows)]
    windows_toast(
        app,
        title,
        body,
        icon.map(Path::to_path_buf),
        None,
        None,
        false,
    );
    #[cfg(not(windows))]
    {
        let _ = os_notify(app, None, None, title, body, icon);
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

/// Linux: send through notify-rust directly so the notification names its
/// desktop file (`desktop-entry`), uses normal urgency and the instant-message
/// category. The notification plugin sends none of these.
#[cfg(target_os = "linux")]
fn os_notify(
    _app: &AppHandle,
    _label: Option<&str>,
    _notif: Option<u32>,
    title: &str,
    body: &str,
    icon: Option<&Path>,
) -> bool {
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


/// The app handle, so the delegate below can reach the windows. Set on the first
/// banner; it never changes after that.
#[cfg(target_os = "macos")]
static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// The one delegate for the process. NSUserNotificationCenter holds its delegate
/// weakly and mac-notification-sys puts a fresh one on every send, so the pointer
/// is kept here and put back after each banner. Never released: it has to outlive
/// every notification.
#[cfg(target_os = "macos")]
static DELEGATE: std::sync::atomic::AtomicPtr<objc2::runtime::NSObject> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// One line per step, appended to ~/Library/Logs/whatRust-notif.log. Control
/// flow and ids only - never a message title or body.
#[cfg(target_os = "macos")]
pub fn notif_log(line: &str) {
    use std::io::Write;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let path = std::path::PathBuf::from(home).join("Library/Logs/whatRust-notif.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{stamp} {line}");
    }
}

/// The banner's own identifier: the window it belongs to and the page's
/// notification id. Written when the banner is created, read back on the click.
#[cfg(target_os = "macos")]
fn click_id(label: Option<&str>, notif: Option<u32>) -> String {
    match (label, notif) {
        (Some(label), Some(id)) => format!("whatrust:{label}:{id}"),
        (Some(label), None) => format!("whatrust:{label}:"),
        _ => String::new(),
    }
}

#[cfg(target_os = "macos")]
fn parse_click_id(identifier: &str) -> Option<(String, Option<u32>)> {
    let rest = identifier.strip_prefix("whatrust:")?;
    let (label, notif) = rest.split_once(':')?;
    if label.is_empty() {
        return None;
    }
    Some((label.to_string(), notif.parse::<u32>().ok()))
}

/// The identifier string of a notification AppKit handed us.
#[cfg(target_os = "macos")]
unsafe fn notification_identifier(banner: *mut objc2::runtime::NSObject) -> Option<String> {
    if banner.is_null() {
        return None;
    }
    let raw: *mut objc2::runtime::NSObject = objc2::msg_send![banner, identifier];
    if raw.is_null() {
        return None;
    }
    let bytes: *const std::ffi::c_char = objc2::msg_send![raw, UTF8String];
    if bytes.is_null() {
        return None;
    }
    Some(std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned())
}

/// The WhatsApp chime when it is installed, the system default otherwise.
#[cfg(target_os = "macos")]
fn chime_sound_name() -> String {
    let chime = std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Library/Sounds/whatrust-chime.aiff"))
        .filter(|path| path.is_file());
    chime
        .as_deref()
        .and_then(std::path::Path::file_stem)
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_string)
        .unwrap_or_else(|| "default".to_string())
}

#[cfg(target_os = "macos")]
unsafe fn ns_image(path: &std::path::Path) -> Option<*mut objc2::runtime::NSObject> {
    use objc2::runtime::{AnyClass, NSObject};
    use objc2_foundation::NSString;
    let cls = AnyClass::get(c"NSImage")?;
    let file = NSString::from_str(&path.to_string_lossy());
    let allocated: *mut NSObject = objc2::msg_send![cls, alloc];
    if allocated.is_null() {
        return None;
    }
    let image: *mut NSObject = objc2::msg_send![allocated, initWithContentsOfFile: &*file];
    if image.is_null() {
        None
    } else {
        Some(image)
    }
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    // SAFETY: a plain NSObject subclass with no ivars. Both methods only read the
    // statics above and AppKit calls them on the main thread.
    #[unsafe(super(objc2::runtime::NSObject))]
    #[name = "WhatrustNotificationDelegate"]
    struct NotificationDelegate;

    impl NotificationDelegate {
        #[unsafe(method(userNotificationCenter:didActivateNotification:))]
        fn did_activate(
            &self,
            center: *mut objc2::runtime::NSObject,
            notification: *mut objc2::runtime::NSObject,
        ) {
            notif_log("activation received");
            let kind: isize = unsafe { objc2::msg_send![notification, activationType] };
            notif_log(&format!("activation type {kind}"));
            let identifier = unsafe { notification_identifier(notification) };
            notif_log(&format!("identifier {identifier:?}"));
            // 1 is a click on the banner itself (contents clicked); 2 would be
            // an action button, which these banners never carry.
            if kind == 1 {
                match identifier.as_deref().and_then(parse_click_id) {
                    Some((label, notif)) => {
                        if let Some(app) = APP.get().cloned() {
                            // The window first: a hidden WKWebView is throttled, so
                            // the page has to be on screen and awake before its own
                            // click handler can run. Then the hook, twice, 400 ms
                            // apart in case the page was still waking up.
                            crate::window::show_for_notification(&app, &label);
                            std::thread::spawn(move || {
                                let script = match notif {
                                    Some(id) => format!(
                                        "window.__whatrustNotifClick&&window.__whatrustNotifClick({id});"
                                    ),
                                    None => "window.__whatrustNotifClick&&window.__whatrustNotifClick();"
                                        .to_string(),
                                };
                                for attempt in 1..=2 {
                                    std::thread::sleep(Duration::from_millis(400));
                                    match app.get_webview(&label) {
                                        Some(view) => match view.eval(&script) {
                                            Ok(()) => notif_log(&format!("hook evaluated (try {attempt})")),
                                            Err(error) => {
                                                notif_log(&format!("hook failed (try {attempt}): {error}"))
                                            }
                                        },
                                        None => notif_log("no webview for that window"),
                                    }
                                }
                            });
                        } else {
                            notif_log("no app handle");
                        }
                    }
                    None => notif_log("identifier did not parse"),
                }
            }
            // SAFETY: both objects are the ones AppKit handed this callback;
            // removing the banner is what mac-notification-sys did on activation.
            let _: () = unsafe { objc2::msg_send![center, removeDeliveredNotification: notification] };
            notif_log("activation handled");
        }

        #[unsafe(method(userNotificationCenter:didDismissAlert:))]
        fn did_dismiss(
            &self,
            center: *mut objc2::runtime::NSObject,
            notification: *mut objc2::runtime::NSObject,
        ) {
            notif_log("dismissed");
            let _: () = unsafe { objc2::msg_send![center, removeDeliveredNotification: notification] };
        }
    }
);

/// Put our delegate back on the notification centre. mac-notification-sys sets
/// its own on every send, so this runs after each banner.
#[cfg(target_os = "macos")]
fn install_delegate() {
    use objc2::runtime::NSObject;
    use objc2::ClassType;
    use std::sync::atomic::Ordering;
    // SAFETY: the centre is a process-wide singleton; the delegate pointer is
    // either null or the object created below, which is never released.
    unsafe {
        let mut delegate = DELEGATE.load(Ordering::Acquire);
        if delegate.is_null() {
            let created: *mut NSObject = objc2::msg_send![NotificationDelegate::class(), new];
            if created.is_null() {
                return;
            }
            DELEGATE.store(created, Ordering::Release);
            delegate = created;
        }
        let Some(cls) = objc2::runtime::AnyClass::get(c"NSUserNotificationCenter") else {
            return;
        };
        let center: *mut NSObject = objc2::msg_send![cls, defaultUserNotificationCenter];
        if center.is_null() {
            return;
        }
        let _: () = objc2::msg_send![center, setDelegate: delegate];
    }
}


/// macOS only: take banners back out of Notification Center. `title` is the chat
/// a banner was about; `None` removes every banner this app delivered. A banner
/// outlives the page's own `close()`, which only runs the page's handlers, so
/// the page asks for this when a chat is read or opened.
#[cfg(target_os = "macos")]
pub fn dismiss_delivered(app: &AppHandle, title: Option<String>) {
    let _ = app.run_on_main_thread(move || {
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::NSString;
        // SAFETY: NSUserNotificationCenter is a process-wide singleton and every
        // object below belongs to it. These calls run on the main thread, which
        // is where AppKit wants them.
        unsafe {
            let Some(cls) = AnyClass::get(c"NSUserNotificationCenter") else {
                return;
            };
            let center: *mut AnyObject = objc2::msg_send![cls, defaultUserNotificationCenter];
            if center.is_null() {
                return;
            }
            let Some(wanted) = title.as_deref().map(NSString::from_str) else {
                let _: () = objc2::msg_send![center, removeAllDeliveredNotifications];
                return;
            };
            let list: *mut AnyObject = objc2::msg_send![center, deliveredNotifications];
            if list.is_null() {
                return;
            }
            let count: usize = objc2::msg_send![list, count];
            for index in 0..count {
                let banner: *mut AnyObject = objc2::msg_send![list, objectAtIndex: index];
                if banner.is_null() {
                    continue;
                }
                let banner_title: *mut AnyObject = objc2::msg_send![banner, title];
                if banner_title.is_null() {
                    continue;
                }
                let same: bool = objc2::msg_send![banner_title, isEqualToString: &*wanted];
                if same {
                    let _: () = objc2::msg_send![center, removeDeliveredNotification: banner];
                }
            }
        }
    });
}

/// Linux and Windows drop a banner themselves once the page is done with it, so
/// there is nothing left to remove there.
#[cfg(not(target_os = "macos"))]
pub fn dismiss_delivered(_app: &AppHandle, _title: Option<String>) {}

/// macOS: send the banner ourselves, through notify-rust, and answer the click
/// from the delegate above. The notification plugin drops the handle, and on
/// macOS dropping the handle is what sends the banner, so nothing was left to
/// answer. Here the banner is built here with our own identifier and a click
/// comes back through the one delegate this process keeps.
#[cfg(target_os = "macos")]
fn os_notify(
    app: &AppHandle,
    label: Option<&str>,
    notif: Option<u32>,
    title: &str,
    body: &str,
    icon: Option<&Path>,
) -> bool {
    use objc2::runtime::{AnyClass, NSObject};
    use objc2_foundation::NSString;

    let identifier = click_id(label, notif);
    notif_log(&format!("send {identifier}"));
    // Ties the banner to whatRust in Notification Center, as the plugin did.
    let _ = notify_rust::set_application(&app.config().identifier);
    let _ = APP.set(app.clone());

    // SAFETY: every object below is created here and only messaged on this
    // thread. NSUserNotification is the class mac-notification-sys used; owning
    // it is what lets the identifier be ours.
    unsafe {
        let Some(cls) = AnyClass::get(c"NSUserNotification") else {
            notif_log("no NSUserNotification class");
            return false;
        };
        let allocated: *mut NSObject = objc2::msg_send![cls, alloc];
        if allocated.is_null() {
            return false;
        }
        let note: *mut NSObject = objc2::msg_send![allocated, init];
        if note.is_null() {
            return false;
        }
        let summary = NSString::from_str(title);
        let text = NSString::from_str(body);
        let name = NSString::from_str(&identifier);
        let _: () = objc2::msg_send![note, setTitle: &*summary];
        let _: () = objc2::msg_send![note, setInformativeText: &*text];
        let _: () = objc2::msg_send![note, setIdentifier: &*name];
        if crate::settings::load(app).notification_sound {
            let sound = NSString::from_str(&chime_sound_name());
            let _: () = objc2::msg_send![note, setSoundName: &*sound];
        }
        if let Some(path) = icon {
            if let Some(image) = ns_image(path) {
                let key = NSString::from_str("_identityImage");
                let _: () = objc2::msg_send![note, setValue: image, forKey: &*key];
            }
        }
        let Some(centre_cls) = AnyClass::get(c"NSUserNotificationCenter") else {
            notif_log("no NSUserNotificationCenter class");
            return false;
        };
        let centre: *mut NSObject = objc2::msg_send![centre_cls, defaultUserNotificationCenter];
        if centre.is_null() {
            return false;
        }
        let _: () = objc2::msg_send![centre, deliverNotification: note];
        let _: () = objc2::msg_send![note, release];
        install_delegate();
    }
    notif_log("send delivered");
    true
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
    account: Option<String>,
    delivery: Option<Delivery>,
    open_updates: bool,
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
    // A sound file of the user's own is played by whatRust, over a silent toast.
    let custom_sound = crate::sound::custom(&settings);
    let silent = !settings.notification_sound || custom_sound.is_some();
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
            let click = app.clone();
            let clicked = delivery.clone();
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    if let Some(d) = &clicked {
                        click.state::<Recent>().lifecycle(&d.id, "activated");
                        if d.native {
                            crate::window::native_report(&click, &d.identity, "clicked");
                        }
                    }
                    if open_updates {
                        crate::update_service::open_updates(&click);
                    } else if let Some(label) = &account {
                        crate::window::show_account(&click, label);
                    } else {
                        crate::window::show_main(&click);
                    }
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
            if let Some(file) = &custom_sound {
                crate::sound::play(file);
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
}

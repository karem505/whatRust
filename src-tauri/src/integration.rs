//! Narrow page adapter API. Never grant account/password management to WhatsApp.
use crate::i18n::tr;
use crate::{accounts, notify};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Webview};
/// Process start, for the "chat list ready" startup timing in the log.
pub static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static FIRST_CHAT_LIST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[derive(Default)]
pub struct Integration(pub Mutex<HashMap<String, Adapter>>);
#[derive(Clone, Default, Serialize)]
pub struct Adapter {
    pub mounted: bool,
    pub detector: bool,
    /// The chat list (`#pane-side`) is on screen: WhatsApp finished loading.
    pub loaded: bool,
    pub theme: Option<String>,
    #[serde(skip)]
    pub last_signal: Option<Instant>,
    #[serde(skip)]
    pub signals: u32,
}
pub fn local_url(u: &tauri::Url) -> bool {
    matches!(
        (u.scheme(), u.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    )
}
pub fn trusted_local(v: &Webview) -> bool {
    (matches!(v.label(), "settings" | "lock") || v.label().starts_with("shell-"))
        && v.url().is_ok_and(|u| local_url(&u))
}
fn local(v: &Webview, app: &AppHandle) -> Result<(), String> {
    if !trusted_local(v) || !v.url().is_ok_and(|u| local_url(&u)) {
        return Err("forbidden".into());
    }
    crate::lock::require_unlocked(app)
}
pub fn remote(v: &Webview) -> Result<(), String> {
    if !v.label().starts_with("wa-")
        || !v
            .url()
            .is_ok_and(|u| u.scheme() == "https" && u.host_str() == Some("web.whatsapp.com"))
    {
        return Err("forbidden".into());
    }
    Ok(())
}
#[derive(Clone, Serialize)]
pub struct DisplayAccount {
    pub id: String,
    pub name: String,
    pub unread: u32,
    pub detached: bool,
    pub is_default: bool,
    /// Identity colour for tabs/cards (issue #180).
    pub color: String,
    /// Effective theme for this account (its override or the global one).
    pub theme: String,
}
pub fn display_accounts(app: &AppHandle) -> Vec<DisplayAccount> {
    let f = accounts::load(app);
    let global_theme = crate::settings::load(app).theme;
    let counts = app.state::<accounts::UnreadMap>().lock().unwrap().clone();
    let startup = accounts::startup_account(&f).map(|a| a.id.clone());
    let mut list = f.accounts.clone();
    list.sort_by_key(|a| a.order);
    list.into_iter()
        .map(|a| {
            // Read every field before moving `name` into the view; touching a
            // partially moved `Account` here was a borrow-check failure.
            let id = a.id.clone();
            let name = a.name.clone();
            let color = accounts::color_for(&a);
            let theme = accounts::theme_for(&a, &global_theme);
            let unread = crate::unread::visible(counts.get(&id).copied().unwrap_or(0));
            let detached = cfg!(windows)
                && app
                    .get_webview(&accounts::window_label(&id))
                    .is_some_and(|v| v.window().label().starts_with("detached-"));
            let is_default = startup.as_deref() == Some(&id);
            DisplayAccount {
                id,
                name,
                unread,
                detached,
                is_default,
                color,
                theme,
            }
        })
        .collect()
}
#[derive(Serialize)]
pub struct BridgeState {
    pub accounts: Vec<DisplayAccount>,
    pub current_id: String,
    pub native_notifications: bool,
    pub notification_epoch: u64,
    pub notifications_locked: bool,
    pub windows: bool,
    /// Single 3-way appearance mode (issue #219): `default`, `topbar` or `tabs`.
    pub header_mode: String,
    /// Compatibility view of `header_mode`: `tabs` shows the account tab bar;
    /// `classic` keeps the button/menu.
    pub switch_style: String,
}
fn bridge_state(app: &AppHandle, label: &str) -> BridgeState {
    let settings = crate::settings::load(app);
    let header_mode = settings.header_mode.clone();
    BridgeState {
        switch_style: crate::settings::sanitize_account_switch(&settings.account_switch),
        header_mode,
        accounts: if crate::lock::is_unlocked(app) {
            display_accounts(app)
        } else {
            vec![]
        },
        current_id: accounts::id_from_label(label).unwrap_or("").into(),
        native_notifications: app.state::<notify::Recent>().native_ready(label),
        notification_epoch: app.state::<notify::Recent>().epoch(),
        notifications_locked: !crate::lock::is_unlocked(app),
        windows: cfg!(windows),
    }
}
#[tauri::command]
pub fn integration_state(window: Webview, app: AppHandle) -> Result<BridgeState, String> {
    remote(&window)?;
    Ok(bridge_state(&app, window.label()))
}
pub fn broadcast(app: &AppHandle) {
    for (label, v) in app.webviews() {
        if label.starts_with("wa-") {
            if let Ok(json) = serde_json::to_string(&bridge_state(app, &label)) {
                let _ = v.eval(format!(
                    "window.__whatrustState && window.__whatrustState({json})"
                ));
            }
        } else if label == "settings" {
            let _ = v.eval("typeof loadAccounts === 'function' && !accountsBusy && loadAccounts()");
        } else if label.starts_with("shell-") {
            let current = crate::sessions::selected(app, v.window().label())
                .and_then(|label| accounts::id_from_label(&label).map(str::to_owned));
            if let Ok(json) = serde_json::to_string(&current) {
                let _ = v.eval(format!("window.refresh && window.refresh({json})"));
            }
        }
    }
}
#[tauri::command(async)]
pub fn report_integration(
    window: Webview,
    app: AppHandle,
    mounted: bool,
    detector: bool,
    loaded: Option<bool>,
    theme: Option<String>,
) -> Result<(), String> {
    let loaded = loaded.unwrap_or(false);
    remote(&window)?;
    app.state::<Integration>()
        .0
        .lock()
        .unwrap()
        .entry(window.label().into())
        .or_default()
        .clone_from(&Adapter {
            mounted,
            detector,
            loaded,
            theme: theme.filter(|t| matches!(t.as_str(), "dark" | "light")),
            last_signal: None,
            signals: 0,
        });
    // Fallback chrome only when the chat list loaded but our controls could not
    // attach; while WhatsApp is still loading the window keeps a single title bar.
    crate::sessions::integration_changed(&app, window.label(), mounted || !loaded);
    crate::dlog::log(&format!(
        "integration: layout completed controls_mounted={mounted} detector={detector}"
    ));
    if loaded && !FIRST_CHAT_LIST.swap(true, std::sync::atomic::Ordering::SeqCst) {
        if let Some(t) = STARTED.get() {
            crate::dlog::log(&format!(
                "startup: first chat list ready after {:.1}s",
                t.elapsed().as_secs_f64()
            ));
        }
    }
    if loaded {
        // The first chat list is on screen: start the staggered accounts.
        let ui = app.clone();
        let _ = app.run_on_main_thread(move || crate::window::open_deferred_accounts(&ui));
    }
    Ok(())
}
#[derive(Deserialize)]
pub struct MessageSignal {
    pub id: String,
    pub active: bool,
    pub muted: Option<bool>,
}
#[tauri::command]
pub fn report_message_signal(
    window: Webview,
    app: AppHandle,
    signal: MessageSignal,
) -> Result<(), String> {
    remote(&window)?;
    if !cfg!(windows) {
        return Ok(());
    }
    if signal.id.is_empty() || signal.id.len() > 180 {
        return Err("invalid signal".into());
    }
    let state = app.state::<Integration>();
    let mut m = state.0.lock().unwrap();
    let a = m.entry(window.label().into()).or_default();
    // Bound abusive/faulty adapters independently of the JavaScript limiter.
    if a.last_signal
        .is_none_or(|t| t.elapsed() > Duration::from_secs(60))
    {
        a.last_signal = Some(Instant::now());
        a.signals = 0;
    }
    if a.signals >= 600 {
        return Ok(());
    }
    a.signals += 1;
    drop(m);
    notify::visual_signal(
        &app,
        window.label(),
        &signal.id,
        signal.active,
        signal.muted,
    );
    Ok(())
}
#[tauri::command]
pub async fn open_app_panel(window: Webview, app: AppHandle) -> Result<(), String> {
    if window.label().starts_with("wa-") {
        remote(&window)?;
    } else {
        local(&window, &app)?;
    }
    if crate::sessions::enabled() {
        crate::sessions::open_panel(&app, Some(window.window().label()))
            .map_err(|e| e.to_string())?;
    } else {
        crate::window::open_settings_window(&app);
    }
    Ok(())
}
#[tauri::command]
pub fn close_app_panel(window: Webview, app: AppHandle) -> Result<(), String> {
    local(&window, &app)?;
    crate::sessions::close_panel(&app);
    Ok(())
}
#[tauri::command]
pub async fn detach_account(window: Webview, app: AppHandle, id: String) -> Result<(), String> {
    local(&window, &app)?;
    let _g = accounts::lock_mutations();
    #[cfg(windows)]
    {
        crate::sessions::detach(&app, &id)?;
        broadcast(&app);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err(tr("Disponível no Windows").into())
    }
}
#[tauri::command]
pub async fn attach_account(window: Webview, app: AppHandle, id: String) -> Result<(), String> {
    local(&window, &app)?;
    let _g = accounts::lock_mutations();
    #[cfg(windows)]
    {
        crate::sessions::attach(&app, &id)?;
        broadcast(&app);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err(tr("Disponível no Windows").into())
    }
}
#[tauri::command]
pub fn reorder_accounts(window: Webview, app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    local(&window, &app)?;
    let _g = accounts::lock_mutations();
    let mut f = accounts::load(&app);
    accounts::reorder(&mut f, &ids)?;
    accounts::save(&app, &f).map_err(|e| e.to_string())?;
    broadcast(&app);
    crate::tray::rebuild_menu(&app);
    Ok(())
}
#[derive(Serialize)]
pub struct Diagnostics {
    pub version: String,
    pub accounts: Vec<DisplayAccount>,
    pub adapters: HashMap<String, Adapter>,
    pub native: HashMap<String, bool>,
    pub recent: Vec<notify::Notice>,
    /// False while the activity log is paused.
    pub recording: bool,
}
/// Pause or resume the "Activity this session" log (issue #99). Local settings
/// window only; paused events are dropped, not queued.
#[tauri::command]
pub fn set_activity_recording(
    window: Webview,
    app: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    local(&window, &app)?;
    app.state::<notify::Recent>().set_recording(enabled);
    Ok(())
}
/// Forget the entries already in the "Activity this session" log.
#[tauri::command]
pub fn clear_activity_log(window: Webview, app: AppHandle) -> Result<(), String> {
    local(&window, &app)?;
    app.state::<notify::Recent>().clear_records();
    Ok(())
}
#[tauri::command]
pub fn notification_diagnostics(window: Webview, app: AppHandle) -> Result<Diagnostics, String> {
    local(&window, &app)?;
    let accounts = display_accounts(&app);
    let native = accounts
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                app.state::<notify::Recent>()
                    .native_ready(&accounts::window_label(&a.id)),
            )
        })
        .collect();
    Ok(Diagnostics {
        version: app.package_info().version.to_string(),
        accounts,
        adapters: app.state::<Integration>().0.lock().unwrap().clone(),
        native,
        recent: app.state::<notify::Recent>().records(),
        recording: app.state::<notify::Recent>().recording(),
    })
}
#[tauri::command]
pub fn test_notification(window: Webview, app: AppHandle) -> Result<String, String> {
    local(&window, &app)?;
    if !crate::settings::load(&app).notifications {
        return Err(tr("Ative as notificações antes do teste.").into());
    }
    let label = app
        .state::<accounts::ActiveAccount>()
        .lock()
        .unwrap()
        .clone();
    notify::from_account(
        &app,
        &label,
        tr("Teste do whatRust").as_ref(),
        tr("Se você está vendo este aviso, o Windows exibiu o teste.").as_ref(),
        None,
        notify::Source::Test,
    );
    Ok(tr("Teste solicitado. Confira o banner e a central do Windows; aceitação não confirma exibição.").into_owned())
}
#[tauri::command]
pub fn open_notification_settings(window: Webview, app: AppHandle) -> Result<(), String> {
    local(&window, &app)?;
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:notifications"),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(tr("Não foi possível abrir as configurações do Windows").into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_origin_allowlist_is_exact() {
        for u in [
            "http://tauri.localhost/index.html",
            "tauri://localhost/index.html",
        ] {
            assert!(local_url(&u.parse().unwrap()));
        }
        for u in [
            "https://web.whatsapp.com",
            "http://localhost:8080",
            "https://tauri.localhost.evil.test",
        ] {
            assert!(!local_url(&u.parse().unwrap()));
        }
    }
}

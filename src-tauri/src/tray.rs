#[derive(Debug, PartialEq, Eq)]
pub enum BadgeState {
    Clear,
    Count(u32),
}

/// Decide what the tray should show for a given unread count.
pub fn badge_state(count: u32) -> BadgeState {
    if count == 0 {
        BadgeState::Clear
    } else {
        BadgeState::Count(count)
    }
}

use crate::accounts::{self, UnreadMap};
use crate::i18n::{tr, trf};
use tauri::{
    image::Image,
    menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager,
};

// macOS menu-bar items are expected to be *template* images: a monochrome
// silhouette that AppKit tints for the current appearance (black on a light menu
// bar, white on a dark one). Our green app mark is the one thing up there that
// doesn't follow the system, so macOS gets its own pair of assets — generated
// from the same app-icon.svg by `scripts/make-tray-template.mjs`. Windows and
// Linux tray areas have no such convention and keep the colour icon.
#[cfg(target_os = "macos")]
const ICON_NORMAL: &[u8] = include_bytes!("../icons/tray-macos-template.png");
#[cfg(target_os = "macos")]
const ICON_UNREAD: &[u8] = include_bytes!("../icons/tray-macos-template-unread.png");
#[cfg(not(target_os = "macos"))]
const ICON_NORMAL: &[u8] = include_bytes!("../icons/tray.png");
#[cfg(not(target_os = "macos"))]
const ICON_UNREAD: &[u8] = include_bytes!("../icons/tray-unread.png");

/// `NSImage.isTemplate` is macOS-only; the flag is ignored elsewhere.
const ICON_IS_TEMPLATE: bool = cfg!(target_os = "macos");

/// Scale factor for converting a tray-event rect into physical px.
#[cfg(target_os = "macos")]
fn app_scale(app: &AppHandle) -> f64 {
    let label = app
        .try_state::<crate::accounts::ActiveAccount>()
        .and_then(|a| a.lock().ok().map(|g| g.clone()));
    if let Some(w) = label.as_deref().and_then(|l| app.get_webview_window(l)) {
        if let Ok(s) = w.scale_factor() {
            return s;
        }
    }
    app.webview_windows()
        .values()
        .next()
        .and_then(|w| w.scale_factor().ok())
        .unwrap_or(1.0)
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    // Linux (issue #226, item 14): remember whether the StatusNotifierWatcher
    // was already on the session bus before the tray item is exported. If it
    // starts later (Launch at Login racing the panel) we re-export the item.
    #[cfg(target_os = "linux")]
    let watcher_was_owned = sni::watcher_owned_now();

    create_tray(app, true)?;

    #[cfg(target_os = "linux")]
    sni::watch(app.clone(), watcher_was_owned);
    Ok(())
}

/// Apply a per-account snooze (or unmute when `mode` is None) from the tray,
/// then refresh open pages, the menu and account views to match.
fn apply_snooze_action(app: &AppHandle, acct_id: &str, mode: Option<accounts::SnoozeMode>) {
    let applied = {
        let _guard = accounts::lock_mutations();
        accounts::apply_snooze(app, acct_id, mode)
    };
    if applied.is_ok() {
        crate::window::apply_notification_sound(
            app,
            crate::settings::load(app).notification_sound,
        );
        rebuild_menu(app);
        crate::integration::broadcast(app);
    }
}

/// Build the `main-tray` icon. `register_menu_listener` is false when the icon
/// is re-created on Linux after a late StatusNotifierWatcher appearance: Tauri
/// stores menu handlers globally, so registering the same closure again would
/// make every menu action fire twice.
fn create_tray(app: &AppHandle, register_menu_listener: bool) -> tauri::Result<()> {
    // Placeholder menu; rebuild_menu fills in the per-account items at startup.
    let menu = MenuBuilder::new(app).build()?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .icon(Image::from_bytes(ICON_NORMAL)?)
        .icon_as_template(ICON_IS_TEMPLATE)
        .tooltip("WhatsApp")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            // Note: Linux does not deliver left-click tray events; use the menu there.
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = &event
            {
                // macOS, menu-bar mode on: the tray icon toggles the
                // panel, anchored under this icon.
                #[cfg(target_os = "macos")]
                if crate::menubar::enabled(tray.app_handle()) {
                    if let TrayIconEvent::Click { rect, .. } = event {
                        // The rect is a logical-or-physical enum; the active
                        // window's scale factor resolves it to physical px.
                        let scale = app_scale(tray.app_handle());
                        let pos = rect.position.to_physical::<f64>(scale);
                        let size = rect.size.to_physical::<f64>(scale);
                        crate::menubar::tray_click(
                            tray.app_handle(),
                            Some((pos.x, pos.y, size.width, size.height)),
                        );
                    }
                    return;
                }
                crate::window::show_active(tray.app_handle());
            }
        });
    if register_menu_listener {
        builder = builder.on_menu_event(|app, event| {
            let id = event.id().as_ref();
            // While locked, every menu action except Quit just (re)shows the lock screen.
            if !crate::lock::is_unlocked(app) && id != "quit" {
                crate::lock::show_lock_window(app);
                return;
            }
            if let Some(acct_id) = id.strip_prefix("acct:") {
                // In menu-bar-only mode show_account opens it as a panel.
                crate::window::show_account(app, &accounts::window_label(acct_id));
                return;
            }
            if let Some(acct_id) = id.strip_prefix("acctopen:") {
                // The per-account submenu's "Abrir conta" action.
                crate::window::show_account(app, &accounts::window_label(acct_id));
                return;
            }
            let mute = id
                .strip_prefix("acctmute1h:")
                .map(|acct_id| (acct_id, accounts::SnoozeMode::OneHour))
                .or_else(|| {
                    id.strip_prefix("acctmute8h:")
                        .map(|acct_id| (acct_id, accounts::SnoozeMode::EightHours))
                })
                .or_else(|| {
                    id.strip_prefix("acctmutel:")
                        .map(|acct_id| (acct_id, accounts::SnoozeMode::UntilUnmuted))
                });
            if let Some((acct_id, mode)) = mute {
                apply_snooze_action(app, acct_id, Some(mode));
                return;
            }
            if let Some(acct_id) = id.strip_prefix("acctunmute:") {
                apply_snooze_action(app, acct_id, None);
                return;
            }
            match id {
                "accounts" | "settings" => crate::window::open_settings_window(app),
                "update" => crate::update_service::open_updates(app),
                "reload" => {
                    if let Some(active) = app.try_state::<crate::accounts::ActiveAccount>() {
                        let label = crate::lock::guard(&active).clone();
                        if let Some(w) = app.get_webview(&label) {
                            let _ = w.eval("window.location.reload()");
                        }
                    }
                }
                "lock" => crate::lock::lock_now(app),
                "quit" => {
                    // Restore panel geometry before window state is saved.
                    #[cfg(target_os = "macos")]
                    crate::menubar::restore_all(app);
                    app.exit(0)
                }
                _ => {}
            }
        });
    }
    builder.build(app)?;
    Ok(())
}

/// Rebuild the tray menu from the current accounts list: one `acct:<id>` item per
/// account showing `name (n)`, then the static `Accounts… / Settings / Reload / [Update to X] / [Lock now] / Quit`.
pub fn rebuild_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main-tray") else {
        return;
    };

    let lock_active = crate::applock::load(app).is_active();

    let f = accounts::load(app);

    // Snapshot per-account unread, then DROP the UnreadMap guard before building the
    // static items (update_badge / other paths may re-lock the map).
    let counts: std::collections::HashMap<String, u32> = {
        let state = app.state::<UnreadMap>();
        let map = crate::lock::guard(&state);
        map.clone()
    };

    let mut accts = f.accounts.clone();
    accts.sort_by_key(|a| a.order);

    let mut builder = MenuBuilder::new(app);
    let now = accounts::unix_now();
    for a in &accts {
        let unread = crate::unread::visible(counts.get(&a.id).copied().unwrap_or(0));
        let label = if unread > 0 {
            format!("{} ({})", a.name, unread)
        } else {
            a.name.clone()
        };
        // Per-account submenu (issue #226, item 16): the account's actions,
        // including the Mute Account (1h / 8h / Until Unmuted) choices.
        let snoozed = accounts::snooze_active_at(&f, &a.id, now);
        let open = match MenuItemBuilder::with_id(format!("acctopen:{}", a.id), tr("Abrir conta"))
            .build(app)
        {
            Ok(i) => i,
            Err(_) => return,
        };
        let mut sub_builder = SubmenuBuilder::new(app, label);
        sub_builder = sub_builder.item(&open);
        if snoozed {
            let unmute = match MenuItemBuilder::with_id(
                format!("acctunmute:{}", a.id),
                tr("Ativar novamente"),
            )
            .build(app)
            {
                Ok(i) => i,
                Err(_) => return,
            };
            sub_builder = sub_builder.item(&unmute);
        } else {
            let mute_1h = match MenuItemBuilder::with_id(
                format!("acctmute1h:{}", a.id),
                tr("Silenciar por 1h"),
            )
            .build(app)
            {
                Ok(i) => i,
                Err(_) => return,
            };
            let mute_8h = match MenuItemBuilder::with_id(
                format!("acctmute8h:{}", a.id),
                tr("Silenciar por 8h"),
            )
            .build(app)
            {
                Ok(i) => i,
                Err(_) => return,
            };
            let mute_until = match MenuItemBuilder::with_id(
                format!("acctmutel:{}", a.id),
                tr("Silenciar até desativar"),
            )
            .build(app)
            {
                Ok(i) => i,
                Err(_) => return,
            };
            sub_builder = sub_builder.item(&mute_1h);
            sub_builder = sub_builder.item(&mute_8h);
            sub_builder = sub_builder.item(&mute_until);
        }
        let sub = match sub_builder.build() {
            Ok(s) => s,
            Err(_) => return,
        };
        builder = builder.item(&sub);
    }

    let Ok(accounts_item) = MenuItemBuilder::with_id("accounts", tr("Contas…")).build(app) else {
        return;
    };
    let Ok(settings) = MenuItemBuilder::with_id("settings", tr("Configurações")).build(app)
    else {
        return;
    };
    let Ok(reload) = MenuItemBuilder::with_id("reload", tr("Recarregar")).build(app) else {
        return;
    };
    let Ok(quit) = MenuItemBuilder::with_id("quit", tr("Sair")).build(app) else {
        return;
    };

    let mut tail = builder
        .separator()
        .item(&accounts_item)
        .item(&settings)
        .item(&reload);
    if let Some(version) = crate::update_service::available_version() {
        let Ok(update_item) =
            MenuItemBuilder::with_id("update", trf("Atualizar para {0}", &[&version])).build(app)
        else {
            return;
        };
        tail = tail.item(&update_item);
    }
    if lock_active {
        let Ok(lock_item) = MenuItemBuilder::with_id("lock", tr("Bloquear agora")).build(app)
        else {
            return;
        };
        tail = tail.item(&lock_item);
    }
    let menu = match tail.item(&quit).build() {
        Ok(m) => m,
        Err(_) => return,
    };

    let _ = tray.set_menu(Some(menu));
}

/// Show or hide the menu-bar icon (macOS, issue #44). Elsewhere the tray icon
/// stays: on Windows and Linux it is the only way back to a hidden window,
/// while macOS always has the Dock icon (see `RunEvent::Reopen` in lib.rs).
#[allow(unused_variables)]
pub fn apply_visibility(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    if let Some(tray) = app.tray_by_id("main-tray") {
        let _ = tray.set_visible(visible);
    }
}

/// Put the right icon on the tray: the user's normalized custom icon when one
/// is active and valid, otherwise the embedded default (or unread) icon.
fn apply_icon(tray: &tauri::tray::TrayIcon, app: &AppHandle, unread: bool) {
    if let Some(icon) = crate::appicon::custom_tray_icon(app) {
        // A user-supplied colour icon must not be tinted as a macOS template.
        let _ = tray.set_icon_with_as_template(Some(icon), false);
        return;
    }
    let bytes = if unread { ICON_UNREAD } else { ICON_NORMAL };
    if let Ok(icon) = Image::from_bytes(bytes) {
        // Set image + template flag atomically: on macOS a set_icon followed
        // by set_icon_as_template renders the icon twice and visibly flickers.
        let _ = tray.set_icon_with_as_template(Some(icon), ICON_IS_TEMPLATE);
    }
}

#[cfg(target_os = "linux")]
mod sni {
    //! Linux StatusNotifierItem host watcher (issue #226, item 14).
    //!
    //! `libayatana-appindicator` exports a StatusNotifierItem and asks the
    //! desktop panel's `org.kde.StatusNotifierWatcher` to display it. With
    //! Launch at Login, whatRust can start before the panel owns that bus name,
    //! leaving the tray icon missing for the whole session. Watch for
    //! `NameOwnerChanged` and re-create the tray item once the watcher appears
    //! (or restarts).

    use super::*;
    use std::sync::OnceLock;
    use std::time::Duration;
    use zbus::{
        blocking::{Connection, MessageIterator},
        message::Type,
        MatchRule,
    };

    const WATCHER_NAMES: [&str; 2] = [
        "org.kde.StatusNotifierWatcher",
        "org.freedesktop.StatusNotifierWatcher",
    ];

    /// A `NameOwnerChanged` signal means a watcher became available whenever
    /// one of its well-known names gained a non-empty owner.
    fn watcher_became_available(name: &str, new_owner: &str) -> bool {
        WATCHER_NAMES.contains(&name) && !new_owner.is_empty()
    }

    fn name_has_owner(conn: &Connection, name: &str) -> zbus::Result<bool> {
        let reply = conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )?;
        reply.body().deserialize::<bool>()
    }

    fn watcher_is_owned(conn: &Connection) -> bool {
        WATCHER_NAMES
            .iter()
            .any(|name| name_has_owner(conn, name).unwrap_or(false))
    }

    /// Query the session bus for the watcher before the tray is built. Bounded
    /// so an unavailable or wedged bus cannot delay startup.
    pub fn watcher_owned_now() -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("sni-watcher-probe".into())
            .spawn(move || {
                let owned = Connection::session()
                    .ok()
                    .map(|conn| watcher_is_owned(&conn))
                    .unwrap_or(false);
                let _ = tx.send(owned);
            });
        if spawned.is_err() {
            return false;
        }
        rx.recv_timeout(Duration::from_millis(150)).unwrap_or(false)
    }

    /// Start the single background D-Bus watcher for this process.
    pub fn watch(app: AppHandle, watcher_was_owned: bool) {
        static STARTED: OnceLock<()> = OnceLock::new();
        if STARTED.set(()).is_err() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("sni-watcher".into())
            .spawn(move || {
                // If we did not see the watcher at launch, re-check after
                // subscribing so an appearance during startup is not missed.
                let mut catch_up = !watcher_was_owned;
                let mut backoff = Duration::from_millis(250);
                loop {
                    if let Err(e) = watch_once(&app, catch_up) {
                        crate::dlog::log(&format!("tray: StatusNotifierWatcher watch failed: {e}"));
                    }
                    // After a reconnect the initial state is unknown, so check
                    // for an owner that appeared while the connection was down.
                    catch_up = true;
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                }
            });
        if let Err(e) = spawned {
            crate::dlog::log(&format!("tray: cannot start SNI watcher: {e}"));
        }
    }

    fn watch_once(app: &AppHandle, catch_up: bool) -> zbus::Result<()> {
        let conn = Connection::session()?;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .build();
        let iter = MessageIterator::for_match_rule(rule, &conn, Some(64))?;
        if catch_up && watcher_is_owned(&conn) {
            reregister(app);
        }
        for msg in iter {
            let msg = msg?;
            let Ok((name, _old_owner, new_owner)) =
                msg.body().deserialize::<(String, String, String)>()
            else {
                continue;
            };
            if watcher_became_available(&name, &new_owner) {
                reregister(app);
            }
        }
        Ok(())
    }

    fn reregister(app: &AppHandle) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if handle.tray_by_id("main-tray").is_none() {
                return;
            }
            // Drop the old StatusNotifierItem first so libappindicator exports
            // a fresh one and calls RegisterStatusNotifierItem on the watcher.
            if let Some(old) = handle.remove_tray_by_id("main-tray") {
                drop(old);
            }
            if let Err(e) = super::create_tray(&handle, false) {
                crate::dlog::log(&format!(
                    "tray: could not re-register after StatusNotifierWatcher appeared: {e}"
                ));
                return;
            }
            super::rebuild_menu(&handle);
            super::sync_icon(&handle);
            crate::dlog::log("tray: re-registered after StatusNotifierWatcher appeared");
        });
    }

    #[cfg(test)]
    mod tests {
        use super::{watcher_became_available, WATCHER_NAMES};

        #[test]
        fn watcher_name_and_owner_are_recognized() {
            for name in WATCHER_NAMES {
                assert!(watcher_became_available(name, ":1.42"));
            }
        }

        #[test]
        fn watcher_loss_and_other_names_do_not_trigger() {
            assert!(!watcher_became_available(
                "org.kde.StatusNotifierWatcher",
                ""
            ));
            assert!(!watcher_became_available(
                "org.kde.StatusNotifierItem-123-1",
                ":1.42"
            ));
        }
    }
}

/// Re-sync the tray icon after the custom app icon changed or was reset.
pub fn sync_icon(app: &AppHandle) {
    let total = app
        .try_state::<crate::accounts::UnreadMap>()
        .map(|m| crate::accounts::aggregate_unread(&crate::lock::guard(&m)))
        .unwrap_or(0);
    update_badge(app, total);
}

/// Update the tray to reflect the current (aggregate) unread count.
pub fn update_badge(app: &AppHandle, count: u32) {
    let count = crate::unread::visible(count);
    crate::badge::set(app, count);
    let Some(tray) = app.tray_by_id("main-tray") else {
        return;
    };
    match badge_state(count) {
        BadgeState::Clear => {
            let _ = tray.set_title(None::<String>);
            let _ = tray.set_tooltip(Some("WhatsApp"));
            apply_icon(&tray, app, false);
        }
        BadgeState::Count(c) => {
            let _ = tray.set_title(Some(c.to_string()));
            let _ = tray.set_tooltip(Some(trf("{0} conversas não lidas — WhatsApp", &[&c])));
            apply_icon(&tray, app, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{badge_state, BadgeState};

    #[test]
    fn zero_is_clear() {
        assert_eq!(badge_state(0), BadgeState::Clear);
    }

    #[test]
    fn positive_is_count() {
        assert_eq!(badge_state(1), BadgeState::Count(1));
        assert_eq!(badge_state(42), BadgeState::Count(42));
    }
}

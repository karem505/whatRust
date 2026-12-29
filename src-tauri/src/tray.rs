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
    menu::{MenuBuilder, MenuItemBuilder},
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

/// Run `f` on the main thread (immediately when already there).
///
/// The tray handle from `tray_by_id` is a non-atomic `Rc` clone, and the status item,
/// its menu and the Dock badge are AppKit objects. Commands marked `async` run on a
/// tokio worker; touching the handle there raced the main thread's refcount and dropped
/// the last clone on the worker, which removed the `NSStatusItem` off the main thread
/// (SIGTRAP in `-[NSStatusBar _removeStatusItem:]`, issue #172). Everything that looks
/// the tray up goes through here, so the lookup and the drop both happen on main.
fn on_main(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || f(&ui));
}

// Tauri sends application and tray menu events to the same listener. Share
// the action so both routes respect the app lock and the current window mode.
const SETTINGS_ID: &str = "settings";

#[cfg(any(target_os = "macos", test))]
fn macos_settings_item(lang: crate::i18n::Lang) -> (&'static str, String, &'static str) {
    let label = crate::i18n::tr_in(lang, "Configurações");
    (SETTINGS_ID, format!("{label}…"), "Cmd+,")
}

#[cfg(target_os = "macos")]
pub fn refresh_app_menu(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItemKind, PredefinedMenuItem};

    let Some(menu) = app.menu() else {
        return Ok(());
    };
    // Tauri's default macOS menu starts with the application submenu. Keep
    // its About, Services and system commands, as well as the other menus.
    let Some(MenuItemKind::Submenu(application)) = menu.items()?.into_iter().next() else {
        return Ok(());
    };
    let (id, label, shortcut) = macos_settings_item(crate::i18n::current());
    if let Some(MenuItemKind::MenuItem(item)) = application.get(id) {
        return item.set_text(label);
    }

    let settings = MenuItemBuilder::with_id(id, label)
        .accelerator(shortcut)
        .build(app)?;
    // After About and its separator, before Services.
    application.insert_items(&[&settings, &PredefinedMenuItem::separator(app)?], 2)
}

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
    // Placeholder menu; rebuild_menu fills in the per-account items at startup.
    let menu = MenuBuilder::new(app).build()?;

    TrayIconBuilder::with_id("main-tray")
        .icon(Image::from_bytes(ICON_NORMAL)?)
        .icon_as_template(ICON_IS_TEMPLATE)
        .tooltip("WhatsApp")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if let Some(acct_id) = id.strip_prefix("acct:") {
                // In menu-bar-only mode show_account opens it as a panel. While locked
                // it shows the lock screen and, in single-window mode, remembers the
                // account so that unlocking lands on the one picked here.
                crate::window::show_account(app, &accounts::window_label(acct_id));
                return;
            }
            // While locked, every other action except Quit just (re)shows the lock screen.
            if !crate::lock::is_unlocked(app) && id != "quit" {
                crate::lock::show_lock_window(app);
                return;
            }
            match id {
                "accounts" | SETTINGS_ID => crate::window::open_settings_window(app),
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
        })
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
        })
        .build(app)?;
    #[cfg(target_os = "macos")]
    // Cosmetic: a menu error must not stop the app from starting.
    let _ = refresh_app_menu(app);
    Ok(())
}

/// Rebuild the tray menu from the current accounts list: one `acct:<id>` item per
/// account showing `name (n)`, then the static `Accounts… / Settings / Reload / [Update to X] / [Lock now] / Quit`.
///
/// Safe from any thread (issue #172): the work hops to the main thread, see [`on_main`].
pub fn rebuild_menu(app: &AppHandle) {
    on_main(app, rebuild_menu_now);
}

fn rebuild_menu_now(app: &AppHandle) {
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
    for a in &accts {
        let unread = crate::unread::visible(counts.get(&a.id).copied().unwrap_or(0));
        let label = if unread > 0 {
            format!("{} ({})", a.name, unread)
        } else {
            a.name.clone()
        };
        let item = match MenuItemBuilder::with_id(format!("acct:{}", a.id), label).build(app) {
            Ok(i) => i,
            Err(_) => return,
        };
        builder = builder.item(&item);
    }

    let Ok(accounts_item) = MenuItemBuilder::with_id("accounts", tr("Contas…")).build(app) else {
        return;
    };
    let Ok(settings) = MenuItemBuilder::with_id(SETTINGS_ID, tr("Configurações")).build(app)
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
pub fn apply_visibility(app: &AppHandle, visible: bool) {
    on_main(app, move |app| apply_visibility_now(app, visible));
}

#[allow(unused_variables)]
fn apply_visibility_now(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    if let Some(tray) = app.tray_by_id("main-tray") {
        let _ = tray.set_visible(visible);
    }
}

/// Update the tray to reflect the current (aggregate) unread count.
/// Safe from any thread (issue #172), see [`on_main`].
pub fn update_badge(app: &AppHandle, count: u32) {
    on_main(app, move |app| update_badge_now(app, count));
}

fn update_badge_now(app: &AppHandle, requested: u32) {
    // Calls from workers are queued behind newer ones from the main thread, so a stale
    // total must not win: show the aggregate as it is when this runs. Every caller
    // passes that same aggregate.
    let total = app
        .try_state::<UnreadMap>()
        .map(|m| accounts::aggregate_unread(&crate::lock::guard(&m)))
        .unwrap_or(requested);
    let count = crate::unread::visible(total);
    crate::badge::set(app, count);
    let Some(tray) = app.tray_by_id("main-tray") else {
        return;
    };
    match badge_state(count) {
        BadgeState::Clear => {
            let _ = tray.set_title(None::<String>);
            let _ = tray.set_tooltip(Some("WhatsApp"));
            if let Ok(icon) = Image::from_bytes(ICON_NORMAL) {
                // Set image + template flag atomically: on macOS a set_icon followed
                // by set_icon_as_template renders the icon twice and visibly flickers.
                let _ = tray.set_icon_with_as_template(Some(icon), ICON_IS_TEMPLATE);
            }
        }
        BadgeState::Count(c) => {
            let _ = tray.set_title(Some(c.to_string()));
            let _ = tray.set_tooltip(Some(trf("{0} conversas não lidas — WhatsApp", &[&c])));
            if let Ok(icon) = Image::from_bytes(ICON_UNREAD) {
                let _ = tray.set_icon_with_as_template(Some(icon), ICON_IS_TEMPLATE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{badge_state, BadgeState};

    /// Issue #172: these three look the tray handle up; called from a tokio worker they
    /// crashed AppKit. Each public entry point must hand its body to `on_main`, and no
    /// other function may call `tray_by_id` (a new caller would reopen the race).
    #[test]
    fn tray_lookups_only_happen_on_the_main_thread() {
        // Windows checks sources out with CRLF.
        let src = include_str!("tray.rs").replace("\r\n", "\n");
        let prod = src.split("#[cfg(test)]").next().unwrap();
        for entry in [
            "pub fn rebuild_menu(app: &AppHandle) {\n    on_main(",
            "pub fn apply_visibility(app: &AppHandle, visible: bool) {\n    on_main(",
            "pub fn update_badge(app: &AppHandle, count: u32) {\n    on_main(",
        ] {
            assert!(prod.contains(entry), "{entry} must hop to the main thread");
        }
        let lookups = prod.matches("tray_by_id(").count();
        // rebuild_menu_now, apply_visibility_now (macOS), update_badge_now.
        assert_eq!(
            lookups, 3,
            "a new tray_by_id caller must go through on_main"
        );
    }

    #[test]
    fn macos_settings_keeps_the_tray_action_and_command_comma_across_languages() {
        use crate::i18n::Lang;

        for (lang, expected) in [(Lang::En, "Settings…"), (Lang::Es, "Configuración…")] {
            let (id, label, shortcut) = super::macos_settings_item(lang);
            assert_eq!(id, "settings");
            assert_eq!(label, expected);
            assert!(crate::settings::same_shortcut(shortcut, "Command+Comma"));
        }
    }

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

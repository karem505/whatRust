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
    Ok(())
}

/// Menu entries exposed in the macOS application menu (`whatRust`) mapped to
/// existing translation keys and shortcuts.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_app_menu_specs() -> [(&'static str, &'static str, Option<&'static str>); 4] {
    [
        (
            "macos.settings",
            "Configurações do whatRust",
            Some("CmdOrCtrl+,"),
        ),
        ("macos.accounts", "Contas", Some("CmdOrCtrl+Shift+A")),
        ("macos.reload", "Recarregar conta", Some("CmdOrCtrl+R")),
        ("macos.lock", "Bloquear", None),
    ]
}

#[cfg(target_os = "macos")]
mod macos_menu {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::menu::{
        AboutMetadata, Menu, MenuItemBuilder, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID,
    };
    use tauri::{AppHandle, Manager, Wry};

    static REGISTERED: AtomicBool = AtomicBool::new(false);

    fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
        let pkg = app.package_info();
        let cfg = app.config();
        let about = AboutMetadata {
            name: Some(pkg.name.clone()),
            version: Some(pkg.version.to_string()),
            copyright: cfg.bundle.copyright.clone(),
            authors: cfg.bundle.publisher.clone().map(|p| vec![p]),
            ..Default::default()
        };

        let specs = super::macos_app_menu_specs();
        let mut custom_items = Vec::with_capacity(specs.len());
        for (id, key, accel) in specs {
            let mut b = MenuItemBuilder::with_id(id, crate::i18n::tr(key));
            if let Some(a) = accel {
                b = b.accelerator(a);
            }
            custom_items.push(b.build(app)?);
        }

        let app_menu = Submenu::with_items(
            app,
            pkg.name.clone(),
            true,
            &[
                &PredefinedMenuItem::about(app, None, Some(about))?,
                &PredefinedMenuItem::separator(app)?,
                &custom_items[0],
                &custom_items[1],
                &custom_items[2],
                &custom_items[3],
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::services(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::hide(app, None)?,
                &PredefinedMenuItem::hide_others(app, None)?,
                &PredefinedMenuItem::show_all(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::quit(app, None)?,
            ],
        )?;

        let edit_menu = Submenu::with_items(
            app,
            "Edit",
            true,
            &[
                &PredefinedMenuItem::undo(app, None)?,
                &PredefinedMenuItem::redo(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::cut(app, None)?,
                &PredefinedMenuItem::copy(app, None)?,
                &PredefinedMenuItem::paste(app, None)?,
                &PredefinedMenuItem::select_all(app, None)?,
            ],
        )?;

        let view_menu = Submenu::with_items(
            app,
            "View",
            true,
            &[&PredefinedMenuItem::fullscreen(app, None)?],
        )?;

        let window_menu = Submenu::with_id_and_items(
            app,
            WINDOW_SUBMENU_ID,
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(app, None)?,
                &PredefinedMenuItem::maximize(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::close_window(app, None)?,
            ],
        )?;

        Menu::with_items(app, &[&app_menu, &edit_menu, &view_menu, &window_menu])
    }

    pub fn setup(app: &AppHandle) -> tauri::Result<()> {
        let menu = build_menu(app)?;
        app.set_menu(menu)?;
        if !REGISTERED.swap(true, Ordering::SeqCst) {
            app.on_menu_event(|app, event| {
                let id = event.id().as_ref().to_string();
                match id.as_str() {
                    "macos.settings" | "macos.accounts" => {
                        if !crate::lock::is_unlocked(app) {
                            crate::lock::show_lock_window(app);
                            return;
                        }
                        crate::window::open_settings_window(app);
                    }
                    "macos.reload" => {
                        if !crate::lock::is_unlocked(app) {
                            crate::lock::show_lock_window(app);
                            return;
                        }
                        if let Some(label) = app
                            .try_state::<crate::accounts::ActiveAccount>()
                            .and_then(|s| s.lock().ok().map(|g| g.clone()))
                        {
                            if crate::sessions::enabled() {
                                if let Some(v) = app.get_webview(&label) {
                                    let _ = v.reload();
                                }
                            } else if let Some(w) = app.get_webview_window(&label) {
                                let _ = w.eval("window.location.reload()");
                            }
                        }
                    }
                    "macos.lock" => {
                        if crate::applock::load(app).is_active() {
                            crate::lock::lock_now(app);
                        }
                    }
                    _ => {}
                }
            });
        }
        Ok(())
    }

    pub fn refresh(app: &AppHandle) -> tauri::Result<()> {
        let menu = build_menu(app)?;
        app.set_menu(menu)?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub fn setup_app_menu(app: &AppHandle) -> tauri::Result<()> {
    macos_menu::setup(app)
}

#[cfg(target_os = "macos")]
pub fn refresh_app_menu(app: &AppHandle) -> tauri::Result<()> {
    macos_menu::refresh(app)
}

#[cfg(test)]
mod macos_menu_tests {
    use super::*;

    #[test]
    fn macos_app_menu_includes_settings_and_translated_labels() {
        let specs = macos_app_menu_specs();
        assert_eq!(
            specs[0],
            (
                "macos.settings",
                "Configurações do whatRust",
                Some("CmdOrCtrl+,")
            )
        );
        for (_, key, _) in specs {
            assert!(!crate::i18n::tr(key).is_empty());
        }
    }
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

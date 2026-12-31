#[cfg(windows)]
mod accent;
mod accountphoto;
mod accounts;
mod appicon;
mod applock;
mod aumid;
mod badge;
mod biometric;
mod clipboard;
mod commands;
mod decorations;
mod dlog;
mod downloads;
#[cfg(target_os = "linux")]
mod gpu;
mod i18n;
mod integration;
mod issues;
mod jsonfile;
#[cfg(target_os = "macos")]
mod keys;
mod links;
mod lock;
mod memory;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod menubar;
mod native_icon;
mod notif_icon;
mod notify;
mod opener;
mod proxy;
mod scrollbars;
mod sessions;
mod settings;
#[cfg(all(windows, debug_assertions))]
mod smoke;
mod sound;
mod theme;
mod tray;
mod ui_health;
mod unread;
mod update_service;
mod updater;
mod window;

// Linux only: the capability files are the same on every OS, and a second
// `generate_context!` clashes with the embedded Info.plist on macOS, while the
// mock-runtime test binary lacks the Common Controls manifest on Windows.
#[cfg(all(test, target_os = "linux"))]
mod ipc_acl_tests;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = integration::STARTED.set(std::time::Instant::now());
    // macOS: force overlay scrollers BEFORE any window/webview is created —
    // AppKit caches NSScroller.preferredScrollerStyle on first use, and
    // WKWebView's page scrollers are native, so web CSS cannot fix them.
    // See scrollbars.rs. No-op on other platforms. The outcome is logged in
    // setup, after dlog::init() (re)creates the log file.
    let scrollers_forced = scrollbars::force_overlay_scrollers();
    #[cfg(not(target_os = "macos"))]
    let _ = scrollers_forced;

    // Linux: expose SharedArrayBuffer in the webview. WhatsApp Web's Chrome
    // codepath (which we present ourselves as — see window::CHROME_UA) runs its
    // wasm media/crypto workers on SharedArrayBuffer, and desktop Chrome exposes
    // SAB unconditionally. Distro WebKitGTK ships it OFF even under full
    // cross-origin isolation (verified: crossOriginIsolated=true, SAB still
    // undefined), so video upload/processing hangs on an endless spinner. JSC
    // reads this option from the environment in every web process it spawns;
    // it must be set before the first webview exists. Verified to give real
    // shared-memory semantics (wasm shared Memory + Atomics across workers).
    // Overridable: an already-set value (e.g. =0) is respected.
    #[cfg(target_os = "linux")]
    if std::env::var_os("JSC_useSharedArrayBuffer").is_none() {
        std::env::set_var("JSC_useSharedArrayBuffer", "1");
    }

    // Linux (issue #51): WebKitGTK's DMA-BUF renderer keeps scrolling smooth
    // but has crashed or rendered blank when NVIDIA's proprietary driver drives
    // the display; turn it off only then (not on hybrid Intel/AMD + NVIDIA
    // laptops). A value the user set is respected. See `gpu`.
    #[cfg(target_os = "linux")]
    gpu::apply_webkit_renderer_env();
    // Linux: hardware-decoded video frames come out black on a canvas in
    // WebKitGTK, which breaks WhatsApp's video thumbnails; decode in software.
    #[cfg(target_os = "linux")]
    gpu::apply_gstreamer_env();

    let smoke_mode =
        cfg!(debug_assertions) && std::env::var("WHATRUST_SMOKE").as_deref() == Ok("1");
    let mut context = tauri::generate_context!();
    if smoke_mode {
        context.config_mut().identifier = "com.karem.whatrust.smoke".into();
    }
    // Linux (issue #87): software rendering on GPUs too old for WebKit's GPU
    // compositor (blank window after login), or when Settings → Rendering asks
    // for it. Needs the identifier to find settings.json; still before any
    // webview exists.
    #[cfg(target_os = "linux")]
    gpu::apply_software_rendering(&context.config().identifier);
    let mut builder = tauri::Builder::default();

    // single-instance MUST be registered first.
    #[cfg(desktop)]
    {
        let single_instance = tauri_plugin_single_instance::Builder::<tauri::Wry>::new().callback(
            |app, args, _cwd| {
                // `whatrust --toggle` (bind it to an OS keyboard shortcut — the reliable
                // global-hotkey path on Wayland, where in-process X11 grabs don't fire)
                // toggles the active window. Otherwise a 2nd launch raises it, except an
                // autostart relaunch carrying --minimized (stay hidden in the tray).
                // Both toggle_active and show_main defer to the lock screen when locked,
                // so neither can bypass the app lock.
                if args.iter().any(|a| a == "--settings") {
                    window::open_settings_window(app);
                } else if args.iter().any(|a| a == "--lock") {
                    if crate::applock::load(app).is_active() {
                        lock::lock_now(app);
                    }
                } else if args.iter().any(|a| a == "--dnd") {
                    let _ = settings::toggle_dnd(app);
                } else if args.iter().any(|a| a == "--blur") {
                    window::toggle_privacy_blur(app);
                } else if args.iter().any(|a| a == "--toggle") {
                    window::toggle_active(app);
                } else if let Some(link) = links::link_from_args(&args) {
                    // A whatsapp:// (or wa.me) link handed to a second launch by
                    // the OS scheme handler (issue #23): open it in the running copy.
                    links::open_from_outside(app, &link);
                } else if !settings::start_hidden(
                    cfg!(windows) && settings::load(app).start_minimized,
                    &args,
                ) {
                    window::show_main(app);
                }
            },
        );

        // Flatpak only permits a sandbox to own D-Bus names under its exported
        // application ID. Native packages keep using the stable Tauri identifier.
        #[cfg(target_os = "linux")]
        let single_instance = {
            let mut single_instance = single_instance;
            if let Some(id) = settings::flatpak_id() {
                single_instance = single_instance.dbus_id(id);
            }
            single_instance
        };

        if !smoke_mode {
            builder = builder.plugin(single_instance.build());
        }
    }

    // The Windows toast service is owned by notify.rs. This plugin injects a
    // replacement window.Notification that bypasses that account/lock-aware
    // service and invokes its own forbidden remote IPC command instead.
    #[cfg(not(windows))]
    {
        builder = builder.plugin(tauri_plugin_notification::init());
    }

    // File/folder pickers for Settings. Only Rust calls them (commands::pick_*);
    // no capability grants the plugin's own commands to any page.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_dialog::init());
    }

    #[cfg(desktop)]
    {
        builder = builder
            .plugin(
                // Restore size/position, but NOT visibility — otherwise the plugin
                // force-shows the window on launch and defeats start-minimized / --minimized.
                // Decorations are never persisted either: windows are always
                // decorated, so a saved value can only be the menu-bar panel's
                // transient borderless state leaking into the next launch.
                tauri_plugin_window_state::Builder::default()
                    .with_state_flags(
                        tauri_plugin_window_state::StateFlags::all()
                            & !tauri_plugin_window_state::StateFlags::VISIBLE
                            & !tauri_plugin_window_state::StateFlags::DECORATIONS,
                    )
                    .build(),
            )
            .plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        // In-process global hotkey (X11 / Windows / macOS). On Wayland
                        // this won't fire — use `whatrust --toggle` via an OS shortcut.
                        if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                            let s = settings::load(app);
                            match settings::global_shortcut_action(&s, shortcut) {
                                Some(settings::GlobalShortcutAction::Toggle) => {
                                    window::toggle_active(app);
                                }
                                Some(settings::GlobalShortcutAction::Blur) => {
                                    window::toggle_privacy_blur(app);
                                }
                                Some(settings::GlobalShortcutAction::Lock) => {
                                    if crate::applock::load(app).is_active() {
                                        lock::lock_now(app);
                                    }
                                }
                                Some(settings::GlobalShortcutAction::Dnd) => {
                                    let _ = settings::toggle_dnd(app);
                                }
                                None => {}
                            }
                        }
                    })
                    .build(),
            )
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                Some(vec![if cfg!(windows) {
                    "--autostart"
                } else {
                    "--minimized"
                }]),
            ));
    }

    let builder = builder.manage(sessions::Sessions::default());

    builder
        .manage(accounts::UnreadMap::default())
        .manage(downloads::Downloads::default())
        .manage(notify::Recent::default())
        .manage(native_icon::Broker::default())
        .manage(integration::Integration::default())
        .manage(accounts::ActiveAccount::new("wa-default".into()))
        .invoke_handler(tauri::generate_handler![
            integration::integration_state,
            integration::report_integration,
            integration::report_message_signal,
            integration::open_app_panel,
            integration::close_app_panel,
            integration::detach_account,
            integration::attach_account,
            integration::reorder_accounts,
            integration::notification_diagnostics,
            integration::test_notification,
            integration::set_activity_recording,
            integration::clear_activity_log,
            integration::open_notification_settings,
            commands::notify,
            commands::notification_icon,
            commands::set_unread,
            commands::dlog,
            commands::open_download,
            commands::reveal_download,
            commands::switcher_accounts,
            commands::switch_account,
            commands::zoom_step,
            commands::shortcut_action,
            clipboard::paste_clipboard,
            commands::get_settings,
            commands::set_settings,
            commands::open_settings,
            commands::pick_download_dir,
            commands::pick_notification_sound,
            commands::choose_app_icon,
            commands::set_account_photo,
            commands::remove_account_photo,
            commands::open_contributor,
            commands::reset_app_icon,
            commands::list_accounts,
            commands::add_account,
            commands::remove_account,
            commands::rename_account,
            commands::set_account_notifications,
            commands::open_account,
            commands::set_default_account,
            commands::get_lock_status,
            commands::set_app_lock_password,
            commands::change_app_lock_password,
            commands::disable_app_lock,
            commands::restart_app,
            commands::export_backup,
            commands::import_backup,
            commands::set_app_lock_options,
            commands::set_biometric_enabled,
            commands::lock_app,
            commands::get_update_status,
            commands::check_for_updates,
            commands::install_update,
            commands::restart_to_update,
            commands::open_release_page,
            commands::get_issues,
            commands::open_issue,
            commands::open_new_issue,
            commands::unlock_password,
            commands::unlock_biometric,
            commands::reset_app_lock,
        ])
        .setup(move |app| {
            // Menu-bar-only on macOS: load settings early (the rest of setup needs them
            // below) so the Dock icon can be dropped before the app starts presenting.
            let mut s = settings::load(app.handle());
            proxy::note_startup(&s);
            #[cfg(target_os = "macos")]
            if s.menubar_only || s.hide_dock_icon {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }

            let handle = app.handle();

            // Start a fresh diagnostic log for this launch (issue #3): the only
            // way to see notification failures on a Windows GUI build with no
            // console. See dlog.rs.
            dlog::init();
            #[cfg(target_os = "linux")]
            dlog::log(&gpu::describe(&gpu::drm_cards(std::path::Path::new(
                "/sys/class/drm",
            ))));
            #[cfg(target_os = "macos")]
            dlog::log(if scrollers_forced {
                "scrollers: forced overlay (AppleShowScrollBars=WhenScrolling in app domain)"
            } else {
                "scrollers: overlay already selected"
            });

            // Windows: register our AppUserModelID so WinRT toast notifications
            // actually render for the installed app (no-op elsewhere). Must run
            // before any account window can fire a notification. See aumid.rs.
            aumid::register(handle);

            // A reset only runs while no WebViews hold the session stores open.
            // Failure aborts startup before reading accounts or creating a view.
            applock::complete_pending_reset(handle).map_err(std::io::Error::other)?;
            i18n::set(i18n::Lang::from_code(&s.language));
            if smoke_mode {
                s.start_minimized = true;
                settings::save(handle, &s)?;
            }
            // Window model for this run (Linux/macOS opt-in; Windows always single).
            sessions::init_mode(&s);
            unread::set_show(s.show_unread_counts);
            let args: Vec<String> = std::env::args().collect();
            let start_hidden = settings::start_hidden(s.start_minimized, &args);
            if !smoke_mode && args.iter().any(|a| a == "--dnd") {
                s.quiet_hours = !s.quiet_hours;
                settings::save(handle, &s)?;
            }

            // Load accounts (seeds a single `default` on first run / corrupt file).
            let mut f = accounts::load(handle);
            dlog::log("startup: account configuration loaded");
            if smoke_mode {
                if f.accounts.len() == 1 {
                    accounts::add(&mut f, "Conta de teste B");
                }
                accounts::save(handle, &f)?;
                applock::save(handle, &applock::AppLockConfig::default())?;
            }

            // Backfill a persisted store_uuid for any non-default account missing one
            // (older state predating multi-account). Save only if something changed.
            let mut changed = false;
            for a in f.accounts.iter_mut() {
                if a.id != "default" && a.store_uuid.is_none() {
                    a.store_uuid = Some(accounts::gen_store_uuid());
                    changed = true;
                }
            }
            if changed {
                let _ = accounts::save(handle, &f);
            }

            // App lock: decide the initial state and whether to start hidden.
            let lock_cfg = applock::load(handle);
            let lock_on_launch = lock_cfg.should_lock_on_launch();
            handle.manage(lock::LockState::new(!lock_on_launch));
            let open_hidden = start_hidden || lock_on_launch;

            // Several accounts: land on the profile picker instead of one chat
            // (Settings → show_profile_picker). Not in the smoke test, which
            // expects the startup account on screen.
            sessions::request_startup_picker(
                !smoke_mode && s.show_profile_picker && f.accounts.len() > 1,
            );
            let startup_label =
                accounts::startup_account(&f).map(|account| accounts::window_label(&account.id));
            if let Some(label) = &startup_label {
                *crate::lock::guard(&handle.state::<accounts::ActiveAccount>()) = label.clone();
            }
            #[cfg(target_os = "macos")]
            {
                // Seed the mode tracker before the settings::apply below, so
                // the launch state does not read as a live toggle.
                menubar::note_mode(s.menubar_only);
                if s.menubar_only {
                    menubar::enter_only(handle);
                }
            }

            // In menu-bar-only mode every account window starts hidden: the
            // inactive-scheduling policy keeps each one connected while hidden,
            // and the tray opens them as panels.
            #[cfg(target_os = "macos")]
            let open_hidden = open_hidden || s.menubar_only;

            // Build windows while Tauri is still on its UI thread. On Windows a
            // WebView2 controller is created lazily for a hidden window, so the
            // preferred account must be the one made visible here. This keeps
            // every other account connected in the background and guarantees the
            // selected startup account is the first usable window.
            // Only the startup account boots now: WhatsApp Web start-up is
            // CPU/disk heavy, and booting every account at once slows the one
            // the user is waiting for. The rest follow once its chat list shows
            // (integration.rs), after a safety timeout, or when switched to.
            if let Some(account) = accounts::startup_account(&f) {
                window::open_account_window(handle, account, open_hidden)?;
            }
            dlog::log("startup: startup account built, others deferred");
            // Idle sleep (Settings → sleep_idle_hours) for single-window mode.
            if cfg!(windows) || sessions::enabled() {
                let sleeper = handle.clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(300));
                    let ui = sleeper.clone();
                    let _ = sleeper.run_on_main_thread(move || sessions::sleep_idle(&ui));
                });
            }
            let deferred = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(window::DEFERRED_ACCOUNTS_TIMEOUT);
                let ui = deferred.clone();
                let _ = deferred.run_on_main_thread(move || window::open_deferred_accounts(&ui));
            });
            // tao's content view must not re-interpret keys the webview left
            // unhandled (issue #73); needs a tao window to exist.
            #[cfg(target_os = "macos")]
            keys::install();
            #[cfg(windows)]
            ui_health::start(handle);
            tray::setup(handle)?;
            update_service::start(handle);
            memory::start(handle);
            // Let setup return before accessing tray/window APIs again. This
            // avoids waiting on the Windows UI loop while it is being created.
            let startup_handle = handle.clone();
            let open_settings = !start_hidden && args.iter().any(|a| a == "--settings");
            let cli_blur = !smoke_mode && args.iter().any(|a| a == "--blur");
            let cli_lock = !smoke_mode && args.iter().any(|a| a == "--lock");
            let cli_lock_active = lock_cfg.is_active();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let ui_handle = startup_handle.clone();
                let _ = startup_handle.run_on_main_thread(move || {
                    tray::rebuild_menu(&ui_handle);
                    let _ = settings::apply(&ui_handle, &s);
                    if cli_blur {
                        window::toggle_privacy_blur(&ui_handle);
                    }
                    if lock_on_launch && !start_hidden {
                        lock::show_lock_window(&ui_handle);
                    } else if open_settings {
                        window::open_settings_window(&ui_handle);
                    } else if cli_lock && cli_lock_active {
                        lock::lock_now(&ui_handle);
                    }
                });
            });

            // Launched by the OS to open a whatsapp:// link (issue #23). The
            // account window is already loading; point it at the chat instead.
            if let Some(link) = links::link_from_args(&args) {
                links::open_from_outside(handle, &link);
            }

            // Idle auto-lock watcher. Always running; no-op unless the lock is active
            // with idle_secs > 0 and the app is currently unlocked.
            #[cfg(desktop)]
            {
                let idle_handle = handle.clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    let c = applock::load(&idle_handle);
                    if !c.is_active() || c.idle_secs == 0 {
                        continue;
                    }
                    if !lock::is_unlocked(&idle_handle) {
                        continue;
                    }
                    let idle_ok = user_idle::UserIdle::get_time()
                        .map(|t| c.should_lock_when_idle(t.as_seconds()))
                        .unwrap_or(false);
                    if idle_ok {
                        let h = idle_handle.clone();
                        let _ = idle_handle.run_on_main_thread(move || lock::lock_now(&h));
                    }
                });
            }

            #[cfg(all(windows, debug_assertions))]
            if smoke_mode {
                smoke::start(handle);
            }
            Ok(())
        })
        .build(context)
        .expect("error while building whatRust")
        .run(|_app_handle, _event| {
            // Release global hotkeys before exit/restart so a relaunched instance
            // never hits "HotKey already registered" on Windows.
            #[cfg(desktop)]
            if let tauri::RunEvent::Exit = &_event {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                let _ = _app_handle.global_shortcut().unregister_all();
            }

            // Give restyled panels their real geometry back before the exit
            // saves window state. The tray Quit path does the same.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::ExitRequested { .. } = &_event {
                menubar::restore_all(_app_handle);
            }

            // macOS delivers scheme links (whatsapp://…, issue #23) as an Apple
            // event rather than a command-line argument, at launch or later.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &_event {
                for url in urls {
                    if url.scheme() == "whatsapp" || links::whatsapp_web_url(url.as_str()).is_some()
                    {
                        links::open_from_outside(_app_handle, url.as_str());
                    }
                }
            }

            // macOS: clicking the dock icon after hide-to-tray re-shows the window
            // (otherwise the app is only reachable via the menu-bar tray icon).
            // A dismissed menu-bar panel is hidden like any other window, so
            // `has_visible_windows` alone decides; `show_main` handles the
            // menu-bar case by revealing the panel.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } = &_event
            {
                if !*has_visible_windows {
                    window::show_main(_app_handle);
                }
            }
        });
}

use crate::accounts::{self, Account, ActiveAccount};
use crate::i18n::{tr, trf};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Recent desktop Chrome UA (Linux, Windows). WhatsApp Web rejects the default
/// WebKitGTK UA. Bump the major version occasionally, and keep it in sync with the
/// client-hints shim in `resources/bridge.js` (brands/fullVersionList/uaFullVersion).
///
/// Per-OS variants: on Windows WebView2 exposes REAL Chromium client hints with
/// platform "Windows", so each OS claims the Chrome build that actually matches
/// its platform token. macOS is different, see [`user_agent`].
///
/// NOTE (Linux): setting this alone is NOT enough — WebKitGTK's site-specific
/// quirks override the embedder UA for web.whatsapp.com with a fake macOS Safari
/// string. `enable_webview_media` turns quirks off so this UA actually reaches
/// the site.
#[cfg(target_os = "linux")]
pub const CHROME_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
#[cfg(target_os = "windows")]
pub const CHROME_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

/// The user agent an account window presents.
///
/// macOS (issue #15): the engine is WKWebView, i.e. Safari's WebKit. Claiming to
/// be Chrome there made WhatsApp pick its Chromium calling path, which WebKit
/// can't run ("Your browser doesn't support calling") even though WebRTC is
/// present — with a Safari UA calls work. Safari is a browser WhatsApp Web
/// supports, and it is what the engine really is, so present the Safari release
/// that ships with the running macOS.
#[cfg(not(target_os = "macos"))]
fn user_agent() -> String {
    CHROME_UA.to_string()
}

#[cfg(target_os = "macos")]
fn user_agent() -> String {
    use objc2_foundation::NSProcessInfo;
    let major = NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion;
    safari_ua(major.max(0) as u64)
}

/// Safari's UA for a macOS major version. Safari freezes the OS token at
/// `10_15_7`; its own version is the OS major + 3 up to macOS 15 (Safari 18), and
/// equal to it from macOS 26 on, when both moved to year-based numbering.
#[cfg(any(target_os = "macos", test))]
fn safari_ua(macos_major: u64) -> String {
    let safari = if macos_major >= 26 {
        macos_major
    } else {
        macos_major.max(11) + 3
    };
    format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{safari}.0 Safari/605.1.15"
    )
}

const BRIDGE_JS: &str = include_str!("../resources/bridge.js");
/// Hides WhatsApp's "get the desktop app" prompts (issue #83, upsell.js).
const UPSELL_JS: &str = include_str!("../resources/upsell.js");
/// Opens (or closes) the privacy blur panel in an account page (privacy.js).
#[cfg(windows)]
pub(crate) const PRIVACY_PANEL_JS: &str =
    "window.__whatrustPrivacy&&window.__whatrustPrivacy.panel()";
/// Linux only: makes attaching a video work on WebKitGTK (see the file header).
const MEDIA_JS: &str = if cfg!(target_os = "linux") {
    include_str!("../resources/media.js")
} else {
    ""
};

/// A rectangle in physical pixels used to check restored window geometry
/// against the monitor layout (issue #226, item 21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }

    fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }

    pub(crate) fn intersects(&self, other: &Self) -> bool {
        self.width > 0
            && self.height > 0
            && other.width > 0
            && other.height > 0
            && (self.x as i64) < other.right()
            && (other.x as i64) < self.right()
            && (self.y as i64) < other.bottom()
            && (other.y as i64) < self.bottom()
    }
}

/// Where a restored window should be placed when its saved position no longer
/// touches any active monitor work area (e.g. the external display was
/// unplugged). `None` means the saved position is still visible and should be
/// kept; `Some((x, y))` centers it on the primary work area instead.
pub(crate) fn recovered_position(
    window: ScreenRect,
    work_areas: &[ScreenRect],
    primary: Option<ScreenRect>,
) -> Option<(i32, i32)> {
    if work_areas.iter().any(|area| window.intersects(area)) {
        return None;
    }
    let area = primary
        .filter(|area| area.width > 0 && area.height > 0)
        .or_else(|| {
            work_areas
                .iter()
                .copied()
                .find(|area| area.width > 0 && area.height > 0)
        })?;
    let offset_x = ((area.width as i64 - window.width as i64).div_euclid(2))
        .clamp(0, area.width.saturating_sub(1) as i64);
    let offset_y = ((area.height as i64 - window.height as i64).div_euclid(2))
        .clamp(0, area.height.saturating_sub(1) as i64);
    Some((
        area.x.saturating_add(offset_x as i32),
        area.y.saturating_add(offset_y as i32),
    ))
}

fn monitor_work_area(monitor: &tauri::Monitor) -> ScreenRect {
    let area = monitor.work_area();
    ScreenRect {
        x: area.position.x,
        y: area.position.y,
        width: area.size.width,
        height: area.size.height,
    }
}

/// After the window-state plugin restores saved geometry, move the window to
/// the center of the primary display if its position falls outside every
/// currently connected monitor's work area.
pub fn validate_window_position<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let Ok(position) = window.outer_position() else {
        return;
    };
    let Ok(size) = window.outer_size() else {
        return;
    };
    if size.width == 0 || size.height == 0 {
        return;
    }
    let Ok(monitors) = window.available_monitors() else {
        return;
    };
    let work_areas: Vec<ScreenRect> = monitors.iter().map(monitor_work_area).collect();
    let primary = window
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor_work_area(&monitor));
    let current = ScreenRect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    if let Some((x, y)) = recovered_position(current, &work_areas, primary) {
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        crate::dlog::log(&format!(
            "window: recovered off-screen geometry to ({x}, {y})"
        ));
    }
}

/// Runs after the window-state plugin's `on_window_ready` hook so saved
/// geometry is validated against the monitors that exist on this launch.
pub fn geometry_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("whatrust-window-geometry")
        .on_window_ready(|window| validate_window_position(&window))
        .build()
}

/// Platform routing keeps the existing non-Windows account-window flow.
pub fn open_account_window(app: &AppHandle, account: &Account, hidden: bool) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        crate::sessions::open_account(app, account, hidden)
    }
    #[cfg(not(windows))]
    {
        if crate::sessions::enabled() {
            crate::sessions::open_account(app, account, hidden)
        } else {
            build_account_window(app, account, hidden).map(|_| ())
        }
    }
}

/// Upper bound on how long background accounts wait for the startup account.
pub const DEFERRED_ACCOUNTS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
static DEFERRED_OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Builds (hidden) every account the staggered startup skipped. Main thread
/// only; runs once, later calls are no-ops.
pub fn open_deferred_accounts(app: &AppHandle) {
    if DEFERRED_OPENED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    for account in &accounts::load(app).accounts {
        if app
            .get_webview(&accounts::window_label(&account.id))
            .is_none()
            && app
                .get_webview_window(&accounts::window_label(&account.id))
                .is_none()
        {
            if let Err(e) = open_account_window(app, account, true) {
                crate::dlog::log(&format!("startup: deferred account failed: {e}"));
            }
        }
    }
    crate::dlog::log("startup: deferred accounts built");
}

// Keep navigation, injection and download hooks identical across platform builders.
macro_rules! account_webview {
    ($builder:expr, $app:ident, $label:ident) => {
        // Proxy (issue #52): every account webview gets the same proxy, so no
        // account bypasses it and WebView2 sees identical browser arguments on
        // every webview that shares an environment.
        (match crate::proxy::webview_url(&crate::settings::load($app)) {
            Some(url) => $builder.proxy_url(url),
            None => $builder,
        })
            // Spellcheck dictionaries (issue #226, item 17): WebView2 reads
            // --spellcheck-languages from AdditionalBrowserArguments; WebKitGTK
            // gets its WebContext dictionary list in enable_webview_media.
            // Native context menus (with spelling suggestions) stay enabled.
            .additional_browser_args(&crate::spellcheck::browser_args(
                &crate::settings::load($app),
            ))
            .user_agent(&user_agent())
            // Keep the page running while hidden or minimized: WebKit suspends an
            // inactive WKWebView, which drops WhatsApp's socket after a few
            // minutes in the tray (and between menu-bar panels). `Throttle`
            // still clamps timers, but the page stays alive. Only macOS 14+
            // honours it; elsewhere it is ignored.
            .background_throttling(BackgroundThrottlingPolicy::Throttle)
            // Zoom is ours (settings + bridge.js shortcuts). Keep WebView2's own
            // Ctrl+wheel / Ctrl+plus zoom and wry's WebKitGTK hotkey script off,
            // so the two never stack or drift apart.
            .zoom_hotkeys_enabled(false)
            .initialization_script(crate::i18n::init_script())
            .initialization_script(if cfg!(windows) {
                format!("window.__WHATRUST_WINDOWS__=true;window.__whatrustNotificationEpoch={};window.__whatrustLocked={};",$app.state::<crate::notify::Recent>().epoch(),!crate::lock::is_unlocked($app))
            } else if crate::sessions::enabled() {
                // Linux/macOS single-window mode: header switcher instead of
                // the legacy in-page one; notifications keep their own path.
                "window.__WHATRUST_SINGLE__=true;".to_string()
            } else {
                String::new()
            })
            .initialization_script(if crate::settings::load($app).page_overlays {
                ""
            } else {
                // Issue #95: keep the page's header untouched.
                "window.__WHATRUST_NO_OVERLAY=true;"
            })
            // bridge.js mutes WhatsApp's own alert tones and reads this before
            // the page's sound modules create their Audio elements.
            .initialization_script(format!(
                "window.__whatrustSound={};",
                sound_on($app, &$label)
            ))
            // Account name for the desktop media controls (issue #226, item 15):
            // injected rather than fetched over IPC so media.js has it before
            // the first voice note or video can set MediaSession metadata.
            .initialization_script(format!(
                "window.__whatrustMediaAccount={};",
                serde_json::to_string(&media_account_name($app, &$label))
                    .unwrap_or_else(|_| "\"WhatsApp\"".to_string())
            ))
            .initialization_script(format!(
                "window.__WHATRUST_REDACT_NOTIFICATIONS_ON_BLUR={};",
                crate::settings::load($app).redact_notifications_on_blur
            ))
            .initialization_script(include_str!("../resources/integration.js"))
            .initialization_script(BRIDGE_JS)
            // Opt-in: block only automatic page chimes, not native OS notifications.
            .initialization_script(if crate::settings::load($app).suppress_web_notification_sounds {
                include_str!("../resources/suppress-web-notification-sounds.js")
            } else {
                ""
            })
            .initialization_script(MEDIA_JS)
            .initialization_script(include_str!("../resources/privacy.js"))
            .initialization_script(if crate::settings::load($app).hide_app_banner {
                UPSELL_JS
            } else {
                ""
            })
            // Drag-and-drop is done by capturing the OS drop in Rust and streaming the file
            // into the page (see `register_drop_handler` + bridge.js `__whatrustDropFeed`).
            // We deliberately KEEP Tauri's drag-drop handler enabled (except on Windows, see
            // below): on Linux/webkit2gtk the
            // native webview never delivers a file drop into the page DOM (broken on Wayland;
            // on X11 the GTK drop is accepted — the "+" cursor shows — but it still never
            // reaches WhatsApp Web), so relying on in-page HTML5 drop simply does not work
            // there. The handler is what hands us the dropped paths via `WindowEvent::DragDrop`.
            // Issue #226, item 18: the strict scheme allowlist runs for
            // top-level navigations too, not only new-window requests. `mailto:`
            // and `tel:` go to the OS opener (which re-checks the allowlist);
            // `file:`, `javascript:`, custom app schemes, and anything else are
            // refused so a link in a chat can never replace the live session or
            // reach an unvalidated OS handler.
            .on_navigation({
                let app = $app.clone();
                move |url| account_navigation(&app, url)
            })
            // Deep links that arrived while the page was still loading (cold
            // start or App Lock unlock): once WhatsApp Web has loaded, hand the
            // queued route to the navigation bridge.
            .on_page_load(|webview, payload| {
                if payload.event() == tauri::webview::PageLoadEvent::Finished {
                    crate::links::flush_pending(webview.app_handle());
                }
            })
            // Links (issue #30). WhatsApp opens every chat link in a new tab
            // (`target="_blank"` / `window.open`). Unanswered, the system webview drops
            // that request (WKWebView, WebKitGTK) or opens nothing useful, so a click
            // did nothing. Answer it: WhatsApp links load in this window, web/mail/phone
            // links go to the system's default handler, and no popup window is created.
            .on_new_window({
                let app = $app.clone();
                let label = $label.clone();
                move |url, features| {
                    // Issue #96: WhatsApp's call "bigger view" button is a
                    // window.open() popup that must exist for the call to
                    // survive. Denying it made WhatsApp hang up. Windows only.
                    #[cfg(windows)]
                    if is_call_popup(
                        &url,
                        features.size().is_some() || features.position().is_some(),
                    ) {
                        match open_call_popup(&app, &label, features) {
                            Ok(window) => {
                                return tauri::webview::NewWindowResponse::Create { window }
                            }
                            Err(e) => crate::dlog::log(&format!("call popup: create failed: {e}")),
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = features;
                    route_new_window(&app, &label, url);
                    tauri::webview::NewWindowResponse::Deny
                }
            })
            // Downloads: with NO handler registered, wry never wires up the platform's
            // download machinery at all — on Linux nobody answers WebKit's
            // `decide-destination` and the engine cancels every download, so WhatsApp's
            // "Download" button (videos, images, documents) silently did nothing.
            // Let the user choose each Windows destination. Other platforms retain
            // their existing Downloads-folder flow.
            .on_download(|webview, event| {
                let app = webview.app_handle();
                let downloads = app.state::<crate::downloads::Downloads>();
                match event {
                    tauri::webview::DownloadEvent::Requested { url, destination } => {
                        #[cfg(windows)]
                        {
                            let suggested = destination
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("download");
                            // Issue #123: `photo.jpg.jpeg` -> `photo.jpg`.
                            let suggested = crate::downloads::drop_alias_extension(suggested);
                            // Issue #122: no dialog inside this callback (from the second
                            // download on it produced no file). Download into a staging
                            // folder; the Save As dialog runs once it has finished.
                            *destination = crate::downloads::stage_destination(suggested);
                        }
                        #[cfg(not(windows))]
                        {
                            // A custom folder (issue #40), if it is still usable; otherwise
                            // the OS Downloads folder, as before.
                            let custom_dir = crate::downloads::configured_dir(
                                crate::settings::load(app).download_dir.as_deref(),
                            );
                            let base = app.path().download_dir().ok();
                            ensure_download_destination(destination, base.clone());
                            // Issue #92: WebKitGTK gives blob: downloads no name.
                            crate::downloads::name_unnamed(
                                destination,
                                &base.unwrap_or_else(std::env::temp_dir),
                                &crate::downloads::timestamp_name(
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0),
                                ),
                            );
                            // Issue #123: `photo.jpg.jpeg` -> `photo.jpg`.
                            crate::downloads::fix_alias_extension(destination);
                            if let Some(dir) = &custom_dir {
                                crate::downloads::place_in(dir, destination);
                            }
                        }
                        #[cfg(windows)]
                        downloads.requested_staged(url.as_str(), destination);
                        #[cfg(not(windows))]
                        downloads.requested(url.as_str(), destination);
                        // Log routing only — never the file name (matches dlog's no-PII rule).
                        crate::dlog::log(&format!(
                            "download: requested scheme={} dest_abs={}",
                            url.scheme(),
                            destination.is_absolute()
                        ));
                    }
                    tauri::webview::DownloadEvent::Finished { url, path, success } => {
                        crate::dlog::log(&format!(
                            "download: finished success={success} path_known={}",
                            path.is_some()
                        ));
                        #[cfg(windows)]
                        {
                            let staged = downloads.take_staged(url.as_str(), path.as_deref());
                            crate::dlog::log(&format!(
                                "download: windows staging resolved={}",
                                staged.is_some()
                            ));
                            if success {
                                if let Some(staged) = staged {
                                    // Issue #122 / #151: ask where to save only now, off the engine's callback.
                                    let (webview, url, owner) = (
                                        webview.clone(),
                                        url.clone(),
                                        webview.window().hwnd().ok().map(|h| h.0 as isize),
                                    );
                                    std::thread::spawn(move || {
                                        let app = webview.app_handle().clone();
                                        let staged = crate::downloads::add_sniffed_extension(staged);
                                        let chosen = save_staged_download(&app, &staged, owner);
                                        if chosen.is_none() {
                                            crate::dlog::log("download: save dialog cancelled");
                                            crate::downloads::discard_staged(&staged);
                                        }
                                        match chosen {
                                            Some(path) => {
                                                finish_download(&webview, &url, true, Some(path), false)
                                            }
                                            None => finish_download(&webview, &url, false, None, true),
                                        }
                                    });
                                    return true;
                                }
                            } else if let Some(staged) = staged {
                                crate::downloads::discard_staged(&staged);
                            }
                        }
                        finish_download(&webview, &url, success, path.clone(), false);
                    }
                    _ => {}
                }
                true
            })
    };
}

/// Toast + system notification after a download ends. `quiet` (the user
/// cancelled the Save As dialog) records the request as failed without telling
/// anyone.
fn finish_download(
    webview: &tauri::Webview,
    url: &tauri::Url,
    success: bool,
    path: Option<std::path::PathBuf>,
    quiet: bool,
) {
    let app = webview.app_handle();
    let downloads = app.state::<crate::downloads::Downloads>();
    if quiet {
        downloads.failed(url.as_str());
        return;
    }
    // Issue #21: confirm in the window itself, with Open / Show in
    // folder, like a browser. macOS reports no path; the
    // destination recorded at request time stands in for it.
    let done = if success {
        downloads.finished(url.as_str(), path)
    } else {
        downloads.failed(url.as_str());
        None
    };
    let shown = webview
        .eval(crate::downloads::toast_js(
            done.as_ref().map(|(id, p)| (*id, p.as_path())),
        ))
        .is_ok();
    // Nobody is looking at the window (hidden to the tray, or in
    // the background): say it with a system notification too.
    #[cfg(windows)]
    let focused = crate::sessions::account_focused(app, webview.label());
    #[cfg(not(windows))]
    let focused = if crate::sessions::enabled() {
        crate::sessions::account_focused(app, webview.label())
    } else {
        webview.window().is_focused().unwrap_or(false)
    };
    if !shown || !focused {
        if success {
            let body = match done.as_ref().and_then(|(_, p)| p.file_name()) {
                Some(n) => trf("{0} — salvo no local escolhido.", &[&n.to_string_lossy()]),
                None => tr("Arquivo salvo no local escolhido.").into_owned(),
            };
            crate::notify::show_for_account(
                app,
                webview.label(),
                tr("Download concluído").as_ref(),
                &body,
            );
        } else {
            crate::notify::show_for_account(
                app,
                webview.label(),
                tr("Falha no download").as_ref(),
                tr("Não foi possível baixar o arquivo. Tente novamente.").as_ref(),
            );
        }
    }
}

/// Windows (issue #122): Save As for a download that finished in the staging
/// folder, then move it there. `None` when the user cancelled (the staged file
/// is the caller's to delete). If the move fails the file stays staged and is
/// returned, so it can still be opened.
#[cfg(windows)]
fn save_staged_download(
    app: &AppHandle,
    staged: &std::path::Path,
    owner: Option<isize>,
) -> Option<std::path::PathBuf> {
    let suggested = staged
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let custom_dir =
        crate::downloads::configured_dir(crate::settings::load(app).download_dir.as_deref());
    let chosen = choose_download_destination(
        suggested,
        custom_dir
            .or_else(|| app.path().download_dir().ok())
            .as_deref(),
        owner.map(|h| windows::Win32::Foundation::HWND(h as *mut core::ffi::c_void)),
    )?;
    match crate::downloads::move_staged(staged, &chosen) {
        Ok(()) => Some(chosen),
        Err(e) => {
            crate::dlog::log(&format!("download: move from staging failed: {e}"));
            Some(staged.to_path_buf())
        }
    }
}

/// Open (or focus, if it already exists) the window for `account`. The label is
/// `wa-<id>`; everything the single-account window carried is preserved (user agent,
/// `bridge.js`, app icon, sizes, close-to-tray), plus per-account session isolation
/// for non-default accounts.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn build_account_window(
    app: &AppHandle,
    account: &Account,
    start_hidden: bool,
) -> tauri::Result<WebviewWindow> {
    let label = accounts::window_label(&account.id);

    // Reuse the existing window if it is already open.
    if let Some(w) = app.get_webview_window(&label) {
        return Ok(w);
    }
    crate::proxy::check_platform(&crate::settings::load(app))?;

    let url = "https://web.whatsapp.com/".parse().expect("valid url");
    let icon = crate::appicon::for_account(app, &account.id);

    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(format!("whatRust — {}", account.name))
        .inner_size(1100.0, 800.0)
        .min_inner_size(560.0, 480.0)
        .decorations(crate::decorations::show(app))
        .icon(icon.clone())?;
    let builder = account_webview!(builder, app, label).visible(!start_hidden);

    // macOS: WKWebView can deliver Finder drops directly to WhatsApp's own drop
    // zone. Tauri's handler consumes them before the page sees a drag event, then
    // our bridge has to locate WhatsApp's changing/localized attachment controls.
    // A QUEUED ack only confirms receipt of bytes; that injection can still fail
    // silently without ever opening the attachment preview. Let WebKit deliver
    // the original drag events and File objects, as it does in Safari.
    //
    // Windows (issue #31): WebView2 is Chromium and delivers OS file drops to the
    // page natively, so WhatsApp's own drop zone works exactly as in Chrome. With
    // Tauri's handler enabled, wry instead turns WebView2's external drops OFF and
    // registers its own IDropTarget on the webview's child windows — enumerated
    // once, at creation. Current WebView2 runtimes create those child windows
    // later, so nothing got registered and every drop was silently swallowed.
    // Let WebView2 handle drops; `register_drop_handler` stays wired but inert
    // here, and the `file://` navigation guard above still applies.
    #[cfg(any(windows, target_os = "macos"))]
    let builder = builder.disable_drag_drop_handler();

    let builder = apply_isolation(builder, account, app);
    let win = builder.build()?;
    crate::appicon::set_taskbar_icon(&win.as_ref().window(), &icon);
    // Issue #73: covers windows created after startup too (no-op once done).
    #[cfg(target_os = "macos")]
    crate::keys::install();
    crate::dlog::log("account window: WebView created");

    // Close-to-tray (reads the live setting so the toggle takes effect without a restart).
    let app_handle = app.clone();
    let label_for_close = label.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if crate::settings::load(&app_handle).close_to_tray {
                let lc = crate::applock::load(&app_handle);
                if lc.should_lock_on_hide() {
                    crate::lock::lock_on_hide(&app_handle);
                } else if let Some(w) = app_handle.get_webview_window(&label_for_close) {
                    let _ = w.hide();
                }
                api.prevent_close();
            }
        }
    });

    apply_zoom(&win, crate::settings::load(app).zoom);
    register_focus_listener(app, &win);
    register_drop_handler(&win);
    enable_webview_media(win.as_ref(), app);
    Ok(win)
}

/// Single-window views are children from birth. Reparenting a WebviewWindow does
/// not change Wry's non-child sizing behavior and can leave stale client bounds.
pub(crate) fn build_account_view(
    app: &AppHandle,
    parent: &tauri::Window,
    account: &Account,
) -> tauri::Result<tauri::Webview> {
    let label = accounts::window_label(&account.id);
    crate::proxy::check_platform(&crate::settings::load(app))?;
    let builder = tauri::WebviewBuilder::new(
        &label,
        WebviewUrl::External("https://web.whatsapp.com/".parse().expect("valid url")),
    );
    let builder = account_webview!(builder, app, label);
    // Windows/macOS let the engine deliver file drops to the page itself. On
    // Linux the page never receives them, so Tauri's handler stays on and
    // `register_view_drop_handler` streams them into the visible account.
    #[cfg(any(windows, target_os = "macos"))]
    let builder = builder.disable_drag_drop_handler();
    #[cfg(windows)]
    let builder = {
        let mut builder = builder;
        if account.id != "default" {
            builder = builder.data_directory(accounts::profile_dir(app, &account.id)?);
        }
        builder
    };
    #[cfg(not(windows))]
    let builder = apply_view_isolation(builder, account, app);
    let view = parent.add_child(
        builder,
        tauri::LogicalPosition::new(0., 0.),
        tauri::LogicalSize::new(1100., 800.),
    )?;
    view.set_auto_resize(false)?;
    crate::sessions::prepare_view(&view);
    let _ = view.set_zoom(crate::settings::sanitize_zoom(
        crate::settings::load(app).zoom,
    ));
    #[cfg(windows)]
    {
        let handle = app.clone();
        let view_label = label.clone();
        view.with_webview(move |platform| enable_media_windows(platform, handle, view_label))?;
    }
    #[cfg(not(windows))]
    {
        enable_webview_media(&view, app);
        #[cfg(target_os = "linux")]
        register_view_drop_handler(app, &view);
    }
    crate::dlog::log("account view: native child created");
    Ok(view)
}

/// Same isolation rules as [`apply_isolation`], for a child webview builder.
#[cfg(not(windows))]
fn apply_view_isolation(
    builder: tauri::webview::WebviewBuilder<tauri::Wry>,
    account: &Account,
    app: &AppHandle,
) -> tauri::webview::WebviewBuilder<tauri::Wry> {
    if account.id == "default" {
        return builder;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(dir) = accounts::profile_dir(app, &account.id) {
            let _ = std::fs::create_dir_all(&dir);
            return builder.data_directory(dir);
        }
        builder
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        let uuid = account.store_uuid.unwrap_or_else(accounts::gen_store_uuid);
        builder.data_store_identifier(uuid)
    }
}

/// Native Windows Save As dialog. Returning `None` means the user cancelled,
/// which the WebView download callback treats as a cancellation.
#[cfg(windows)]
fn choose_download_destination(
    suggested_name: &str,
    initial_dir: Option<&std::path::Path>,
    owner: Option<windows::Win32::Foundation::HWND>,
) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    // Save dialog shell extensions require STA COM on worker threads (same pattern as opener.rs).
    let _com = ComGuard(
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok(),
    );

    let mut buffer = vec![0u16; 32_768];
    let max_units = buffer.len() - 1;
    for (slot, unit) in buffer[..max_units]
        .iter_mut()
        .zip(suggested_name.encode_utf16())
    {
        *slot = unit;
    }
    // Issue #90: our own strings follow the app language (the dialog's buttons
    // follow Windows'). Filter is "<label>\0*.*\0\0"; title is NUL-terminated.
    let filter: Vec<u16> = format!("{}\0*.*\0\0", crate::i18n::tr("Todos os arquivos"))
        .encode_utf16()
        .collect();
    let title: Vec<u16> = format!("{}\0", crate::i18n::tr("Salvar arquivo"))
        .encode_utf16()
        .collect();
    // The dialog opens in the configured download folder (issue #40) or else
    // the user's Downloads folder; without an initial dir Windows falls back to
    // the process folder (System32 when launched from autostart, issue #90).
    let initial: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        initial_dir
            .map(|d| d.as_os_str().encode_wide().chain(Some(0)).collect())
            .unwrap_or_default()
    };
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner.unwrap_or_default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrInitialDir: if initial.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(initial.as_ptr())
        },
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut dialog) }.as_bool() {
        let err = unsafe { CommDlgExtendedError() };
        if err.0 != 0 {
            crate::dlog::log(&format!("download: save dialog error code=0x{:x}", err.0));
        }
        return None;
    }
    let end = buffer.iter().position(|unit| *unit == 0)?;
    Some(std::ffi::OsString::from_wide(&buffer[..end]).into())
}

/// Where a new-window request from an account webview goes.
#[derive(Debug, PartialEq, Eq)]
enum NewWindowRoute {
    /// A WhatsApp link: load the mapped WhatsApp Web page in the same window.
    InApp(tauri::Url),
    /// An ordinary link: the system's default browser / mail / phone handler.
    External(tauri::Url),
    /// Nothing safe to do (`about:blank` popups, `javascript:`, `file:`, …).
    Ignore,
}

fn new_window_route(url: &tauri::Url) -> NewWindowRoute {
    if let Some(target) = crate::links::whatsapp_web_url(url.as_str()) {
        NewWindowRoute::InApp(target)
    } else if crate::opener::is_openable_external(url) {
        NewWindowRoute::External(url.clone())
    } else {
        NewWindowRoute::Ignore
    }
}

/// What a top-level navigation inside an account webview is allowed to do.
#[derive(Debug, PartialEq, Eq)]
enum AccountNavigation {
    /// Stay in WhatsApp Web.
    Allow,
    /// Hand an allowed external scheme to the OS opener.
    External(tauri::Url),
    /// Refuse the navigation without touching the OS.
    Deny,
}

/// Top-level navigations reuse the opener's scheme allowlist (issue #226, item
/// 18): web pages stay in the webview, `mailto:`/`tel:` leave the app, and
/// `file:`, `javascript:`, `data:`, custom app schemes, and unknown schemes are
/// blocked before any OS handler can see them.
fn account_navigation_route(url: &tauri::Url) -> AccountNavigation {
    match url.scheme() {
        "http" | "https" => AccountNavigation::Allow,
        "about" if url.as_str() == "about:blank" => AccountNavigation::Allow,
        _ if crate::opener::is_openable_external(url) => {
            AccountNavigation::External(url.clone())
        }
        _ => AccountNavigation::Deny,
    }
}

fn account_navigation(app: &AppHandle, url: &tauri::Url) -> bool {
    match account_navigation_route(url) {
        AccountNavigation::Allow => true,
        AccountNavigation::External(url) => {
            crate::opener::open_url(app, url);
            false
        }
        AccountNavigation::Deny => {
            crate::dlog::log(&format!(
                "links: blocked navigation scheme {}",
                url.scheme()
            ));
            false
        }
    }
}

/// Whether a `window.open` request is WhatsApp's own call pop-out (issue #96):
/// a blank document the opener fills in, or a same-origin WhatsApp Web page
/// opened with explicit window features (size/position). Everything else keeps
/// going through [`new_window_route`] (system browser / in-app link).
#[cfg(any(windows, test))]
fn is_call_popup(url: &tauri::Url, has_window_features: bool) -> bool {
    match url.scheme() {
        "about" => url.as_str() == "about:blank",
        "https" => has_window_features && crate::media::is_whatsapp_origin(url.as_str()),
        _ => false,
    }
}

/// What a call pop-out may navigate to (issue #96 review): it must never turn
/// into a general browser window with our init scripts.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum PopupNav {
    /// `about:blank` or a WhatsApp page: let it load.
    Allow,
    /// A foreign web/mail/phone link: system handler, popup stays out of it.
    External,
    /// `file:`, `javascript:`, anything else.
    Deny,
}

#[cfg(any(windows, test))]
fn popup_navigation(url: &tauri::Url) -> PopupNav {
    if url.as_str() == "about:blank" || crate::media::is_whatsapp_origin(url.as_str()) {
        PopupNav::Allow
    } else if crate::opener::is_openable_external(url) {
        PopupNav::External
    } else {
        PopupNav::Deny
    }
}

/// Open the call pop-out as a real window that shares the opener's WebView2
/// environment (cookies/session) and gets the same media permissions.
#[cfg(windows)]
fn open_call_popup(
    app: &AppHandle,
    opener_label: &str,
    features: tauri::webview::NewWindowFeatures,
) -> tauri::Result<WebviewWindow> {
    let label = format!("callpopup-{opener_label}");
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.destroy();
    }
    let popup_label = label.clone();
    let builder = WebviewWindowBuilder::new(
        app,
        &label,
        WebviewUrl::External("about:blank".parse().expect("valid url")),
    )
    .window_features(features)
    .title("WhatsApp")
    .min_inner_size(320.0, 240.0)
    .inner_size(960.0, 640.0)
    .disable_drag_drop_handler();
    let builder = account_webview!(builder, app, popup_label);
    // Replaces the macro's `file:` guard, so the decision keeps denying `file:`.
    let reached_whatsapp = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let nav_app = app.clone();
    let nav_label = label.clone();
    let builder = builder.on_navigation(move |url| match popup_navigation(url) {
        PopupNav::Allow => {
            if url.as_str() != "about:blank" {
                reached_whatsapp.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            true
        }
        PopupNav::External => {
            crate::opener::open_url(&nav_app, url.clone());
            if !reached_whatsapp.load(std::sync::atomic::Ordering::SeqCst) {
                let app = nav_app.clone();
                let label = nav_label.clone();
                let _ = nav_app.run_on_main_thread(move || {
                    if let Some(w) = app.get_webview_window(&label) {
                        let _ = w.destroy();
                    }
                });
            }
            false
        }
        PopupNav::Deny => false,
    });
    let win = builder.build()?;
    crate::appicon::set_taskbar_icon(&win.as_ref().window(), &crate::appicon::current(app));
    // Close the pop-out together with the opener's window.
    if let Some(opener) = app.get_webview(opener_label) {
        let app = app.clone();
        let popup = label.clone();
        opener.window().on_window_event(move |event| {
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(w) = app.get_webview_window(&popup) {
                    let _ = w.destroy();
                }
            }
        });
    }
    crate::dlog::log("call popup: window created");
    Ok(win)
}

fn route_new_window(app: &AppHandle, label: &str, url: tauri::Url) {
    match new_window_route(&url) {
        NewWindowRoute::InApp(target) => {
            crate::dlog::log("links: WhatsApp link clicked, opening in-app");
            if let Some(w) = app.get_webview(label) {
                let _ = w.navigate(target);
            }
        }
        NewWindowRoute::External(url) => crate::opener::open_url(app, url),
        NewWindowRoute::Ignore => {
            crate::dlog::log(&format!("links: ignored new window ({})", url.scheme()))
        }
    }
}

/// Set the display zoom on one account webview.
///
/// This is a page zoom rather than a font-size override, because WhatsApp Web
/// sizes nearly everything in px: scaling the page is what moves the chat list
/// and the conversation pane together. Zooming out is also what buys back
/// horizontal space on a high-DPI display, where the chat list otherwise takes a
/// disproportionate share of the window.
fn apply_zoom(win: &WebviewWindow, zoom: f64) {
    // Unsupported below macOS 11; there the window keeps the site's own sizing.
    let _ = win.set_zoom(crate::settings::sanitize_zoom(zoom));
}

/// Re-apply the display zoom to every open account window, so changing the
/// setting takes effect immediately instead of at the next launch.
pub fn apply_zoom_all(app: &AppHandle, zoom: f64) {
    for a in accounts::load(app).accounts {
        if let Some(w) = app.get_webview(&accounts::window_label(&a.id)) {
            let _ = w.set_zoom(crate::settings::sanitize_zoom(zoom));
        }
    }
}

/// Name shown for this webview in the desktop's media controls (issue #226,
/// item 15). GNOME/KDE show whichever account a media player belongs to, so two
/// whatRust windows stay distinguishable while a voice note or video plays.
fn media_account_name(app: &AppHandle, label: &str) -> String {
    accounts::id_from_label(label)
        .and_then(|id| {
            accounts::load(app)
                .accounts
                .into_iter()
                .find(|a| a.id == id)
        })
        .map(|a| a.name)
        .unwrap_or_else(|| "WhatsApp".to_string())
}

/// Whether WhatsApp's alert tones may play in this account's page: the global
/// Notification sound setting and the account's own Notifications switch.
fn sound_on(app: &AppHandle, label: &str) -> bool {
    let f = accounts::load(app);
    let id = accounts::id_from_label(label).unwrap_or(label);
    crate::settings::load(app).notification_sound
        && accounts::notifications_on(&f, label)
        && !accounts::snooze_active_at(&f, id, accounts::unix_now())
}

/// Apply the notification-sound setting to every open account page, so the
/// toggle in Settings takes effect without reloading WhatsApp. Pages that are
/// not open read the same value from their initialization script. An account
/// with notifications off stays silent whatever the global value is.
pub fn apply_notification_sound(app: &AppHandle, global: bool) {
    let f = accounts::load(app);
    let now = accounts::unix_now();
    for a in f.accounts.iter() {
        let on = global && a.notifications && !accounts::snooze_active_at(&f, &a.id, now);
        if let Some(v) = app.get_webview(&accounts::window_label(&a.id)) {
            let _ = v.eval(format!(
                "window.__whatrustSetNotificationSound&&window.__whatrustSetNotificationSound({on});"
            ));
        }
    }
}

/// Largest single dropped file we will inline-inject into the page. The page must
/// hold the decoded bytes to build the `File`, so keep it bounded; larger files are
/// skipped (with a user-visible toast) rather than risking an OOM. Raised now that
/// the page-side decode is asynchronous and doesn't block the UI — the old 100 MB
/// ceiling existed for the synchronous-eval transport.
const MAX_DROP_FILE_BYTES: u64 = 500 * 1024 * 1024; // 500 MB
/// Aggregate raw-byte budget for ONE drop. The page must hold the accepted File data
/// and WhatsApp may copy it again; keeping the batch at one maximum-size file avoids
/// the multi-GiB peak caused by several 500 MB files in one commit.
const MAX_DROP_TOTAL_BYTES: u64 = 500 * 1024 * 1024; // 500 MB
/// Cap how many files one drop can inject, counted over files that actually pass
/// the checks (a folder or an oversized file does not use up a slot).
const MAX_DROP_FILES: usize = 200;
/// Raw bytes per base64 stanza. MUST be a multiple of 3 so every non-final stanza
/// base64-encodes standalone without interior padding (padding mid-stream breaks the
/// parity oracle and corrupts the file). 8 MiB rounded down to a multiple of 3.
const DROP_CHUNK_BYTES: usize = 8 * 1024 * 1024 - ((8 * 1024 * 1024) % 3); // 8_388_606
/// Two ~8 MiB stanzas become ~21.3 MiB of ASCII JS source (~42.7 MiB as UTF-16),
/// keeping each eval well below Chromium/WebView2's 128 MiB IPC ceiling while still
/// cutting cross-process eval round-trips roughly 4x versus the old ~4 MiB transport.
const CHUNKS_PER_EVAL: usize = 2;

/// Capture OS file drops and inject them into WhatsApp Web.
///
/// On Linux the webview never delivers the drop into the page DOM, so Tauri's
/// drag-drop handler (kept enabled in the builder) is our only source of the dropped
/// paths. macOS and Windows disable the handler and let WKWebView/WebView2 deliver
/// drops to the page directly. A dedicated FIFO worker per account window reads and
/// streams drops off the UI thread in OS event order, so a later small drop cannot
/// commit before an earlier large one. Messages reach the page-side
/// `__whatrustDropFeed` (bridge.js) as begin/chunk/end operations keyed by a
/// process-unique drop id, then committed; bridge.js rebuilds the `File`s and hands
/// them to WhatsApp's own attach flow. The commit runs through `eval_with_callback`,
/// so "the page actually executed the handler" is confirmed instead of assumed, and
/// every skipped file is surfaced to the user as a toast (not just a log line).
fn run_drop_queue<F>(rx: std::sync::mpsc::Receiver<(u64, Vec<std::path::PathBuf>)>, mut handle: F)
where
    F: FnMut(u64, &[std::path::PathBuf]),
{
    while let Ok((drop_id, paths)) = rx.recv() {
        handle(drop_id, &paths);
    }
}

/// Process-wide drop id: lets the page key concurrent streams from several
/// windows/drops without guessing by file name or content.
static DROP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

type DropTx = std::sync::mpsc::Sender<(u64, Vec<std::path::PathBuf>)>;

/// One worker per webview is deliberate: independent threads can finish out of
/// order, allowing a later small drop to overtake an earlier large drop. The event
/// callback only enqueues paths, so it stays non-blocking while FIFO order is exact.
fn spawn_drop_worker(view: tauri::Webview) -> DropTx {
    let (drop_tx, drop_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        run_drop_queue(drop_rx, |drop_id, paths| stream_drop(&view, drop_id, paths));
    });
    drop_tx
}

/// Enqueue one OS drop for streaming into `view`.
fn enqueue_drop(
    app: &AppHandle,
    drop_tx: &DropTx,
    paths: &[std::path::PathBuf],
    position: &tauri::PhysicalPosition<f64>,
) {
    let drop_id = DROP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    crate::dlog::log(&format!(
        "dragdrop: drop #{drop_id}: {} path(s) at ({:.0},{:.0})",
        paths.len(),
        position.x,
        position.y
    ));
    if paths.is_empty() {
        // Seen on macOS for promise-only drag sources (e.g. dragging straight out
        // of Photos.app): wry reads only NSFilenamesPboardType, so the drop lands
        // with zero paths. Tell the user instead of silently doing nothing.
        crate::notify::show(
            app,
            tr("Nenhum arquivo foi anexado").as_ref(),
            tr("Não é possível arrastar esse item diretamente. Arraste o arquivo pelo Explorador de Arquivos ou use o botão de anexo (+).").as_ref(),
        );
        return;
    }
    if drop_tx.send((drop_id, paths.to_vec())).is_err() {
        crate::dlog::log(&format!(
            "dragdrop: drop #{drop_id}: per-window worker unavailable"
        ));
        crate::notify::show(
            app,
            tr("Arquivos não anexados").as_ref(),
            tr("Não foi possível processar os arquivos. Tente novamente.").as_ref(),
        );
    }
}

/// Stream files the user copied in a file manager and pasted into `view`
/// (clipboard.rs) exactly as if they had been dropped on it: same caps, MIME
/// routing, composer queue and toasts. Blocks while streaming, so call it off
/// the main thread and off the async workers.
pub(crate) fn stream_pasted_files(view: &tauri::Webview, paths: &[std::path::PathBuf]) {
    let drop_id = DROP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    stream_drop(view, drop_id, paths);
}

/// Per-account windows. Listen on the WEBVIEW, not the window: with tauri's
/// `unstable` feature (needed for child webviews) a WebviewWindow's webview is
/// created as a window child, so wry reports drops as `WebviewEvent::DragDrop`
/// and `WindowEvent::DragDrop` never fires. Listening on the window is what
/// silently broke Linux drag-and-drop in 0.6.9 and 0.6.10.
fn register_drop_handler(win: &WebviewWindow) {
    let drop_tx = spawn_drop_worker(win.as_ref().clone());
    let app = win.app_handle().clone();
    win.on_webview_event(move |event| {
        let tauri::WebviewEvent::DragDrop(tauri::DragDropEvent::Drop { paths, position }) = event
        else {
            return;
        };
        enqueue_drop(&app, &drop_tx, paths, position);
    });
}

/// Single-window mode (Linux): each account's child webview gets its own drop
/// target and worker. A drop is only streamed when this view is the account the
/// user is looking at; a hidden account never receives one.
#[cfg(target_os = "linux")]
fn register_view_drop_handler(app: &AppHandle, view: &tauri::Webview) {
    let drop_tx = spawn_drop_worker(view.clone());
    let app = app.clone();
    let label = view.label().to_string();
    view.on_webview_event(move |event| {
        let tauri::WebviewEvent::DragDrop(tauri::DragDropEvent::Drop { paths, position }) = event
        else {
            return;
        };
        if !crate::sessions::drop_target(&app, &label) {
            crate::dlog::log(&format!(
                "dragdrop: drop ignored, {label} is not the visible account view"
            ));
            return;
        }
        crate::dlog::log(&format!(
            "dragdrop: drop routed to visible account view {label}"
        ));
        enqueue_drop(&app, &drop_tx, paths, position);
    });
}

/// Why a file in a drop was skipped. Counters only — never file names (the summary
/// feeds a toast and the no-PII diagnostic log).
#[derive(Default, Debug, PartialEq, Eq)]
struct DropSkips {
    too_large: usize,
    over_budget: usize,
    over_count: usize,
    not_file: usize,
    unreadable: usize,
    changed: usize,
}

impl DropSkips {
    fn total(&self) -> usize {
        self.too_large
            + self.over_budget
            + self.over_count
            + self.not_file
            + self.unreadable
            + self.changed
    }
}

/// One accepted file of a drop, decided by [`plan_drop`] before any bytes move.
struct PlannedFile {
    path: std::path::PathBuf,
    name: String,
    mime: &'static str,
    len: u64,
}

/// Decide which dropped paths are injectable, applying the per-file cap, the batch
/// byte budget, and the file-count cap — counting only files that actually qualify
/// (30 unreadable paths must not starve a valid 31st). Pure planning: no page I/O.
fn plan_drop(paths: &[std::path::PathBuf]) -> (Vec<PlannedFile>, DropSkips) {
    let mut planned = Vec::new();
    let mut skips = DropSkips::default();
    let mut budget = MAX_DROP_TOTAL_BYTES;
    for (idx, p) in paths.iter().enumerate() {
        if planned.len() == MAX_DROP_FILES {
            skips.over_count += 1;
            continue;
        }
        let meta = match std::fs::metadata(p) {
            Ok(m) => m,
            Err(e) => {
                crate::dlog::log(&format!("dragdrop: file {idx}: stat failed: {e}"));
                skips.unreadable += 1;
                continue;
            }
        };
        if !meta.is_file() {
            crate::dlog::log(&format!("dragdrop: file {idx}: skip, not a regular file"));
            skips.not_file += 1;
            continue;
        }
        let len = meta.len();
        if len > MAX_DROP_FILE_BYTES {
            crate::dlog::log(&format!(
                "dragdrop: file {idx}: skip, {len} bytes over the {MAX_DROP_FILE_BYTES} cap"
            ));
            skips.too_large += 1;
            continue;
        }
        if len > budget {
            crate::dlog::log(&format!(
                "dragdrop: file {idx}: skip, {len} bytes over the remaining batch budget"
            ));
            skips.over_budget += 1;
            continue;
        }
        budget -= len;
        // to_string_lossy (not to_str+"file"): a name with invalid Unicode keeps its
        // (usually ASCII) extension, so MIME routing still works.
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let mime = mime_for(&name);
        planned.push(PlannedFile {
            path: p.clone(),
            name,
            mime,
            len,
        });
    }
    (planned, skips)
}

/// Human summary of skipped files for the toast. Counts and reasons only — no names.
fn summarize_skips(s: &DropSkips) -> String {
    let mut parts: Vec<String> = Vec::new();
    let plural = |n: usize| {
        if n == 1 {
            tr("arquivo")
        } else {
            tr("arquivos")
        }
    };
    if s.too_large > 0 {
        parts.push(trf(
            "{0} {1} acima do limite de 500 MB",
            &[&s.too_large, &plural(s.too_large)],
        ));
    }
    if s.over_budget > 0 {
        parts.push(trf(
            "{0} {1} acima do total de 500 MB por envio",
            &[&s.over_budget, &plural(s.over_budget)],
        ));
    }
    if s.over_count > 0 {
        parts.push(trf(
            "{0} {1} acima do limite de 200 arquivos",
            &[&s.over_count, &plural(s.over_count)],
        ));
    }
    if s.not_file > 0 {
        parts.push(trf("pastas ou arquivos especiais: {0}", &[&s.not_file]));
    }
    if s.unreadable > 0 {
        parts.push(trf(
            "{0} {1} sem permissão de leitura",
            &[&s.unreadable, &plural(s.unreadable)],
        ));
    }
    if s.changed > 0 {
        parts.push(trf(
            "{0} {1} alterados durante a leitura",
            &[&s.changed, &plural(s.changed)],
        ));
    }
    trf("Não anexados: {0}.", &[&parts.join(", ")])
}

/// Why streaming one file to the page stopped.
enum StreamAbort {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file's size changed between planning and reading (TOCTOU guard) — a
    /// truncated or overgrown snapshot would inject a corrupt file, so it is dropped.
    Changed,
    /// `eval` into the webview failed; the whole drop is abandoned.
    Eval(tauri::Error),
}

// --- page-message builders (pure, unit-tested) ---

fn drop_msg_begin(drop_id: u64, idx: usize, name: &str, mime: &str, len: u64) -> String {
    let name_json = serde_json::to_string(name).unwrap_or_else(|_| "\"file\"".into());
    format!(
        "window.__whatrustDropFeed&&window.__whatrustDropFeed({{op:\"begin\",drop:{drop_id},file:{idx},name:{name_json},type:\"{mime}\",size:{len}}});"
    )
}

fn drop_msg_chunk_prefix_parts(drop_id: u64, idx: usize) -> String {
    format!("window.__whatrustDropFeed&&window.__whatrustDropFeed({{op:\"chunk\",drop:{drop_id},file:{idx},parts:[")
}

const DROP_MSG_CHUNK_SUFFIX_PARTS: &str = "]});";

fn drop_msg_end(drop_id: u64, idx: usize) -> String {
    format!(
        "window.__whatrustDropFeed&&window.__whatrustDropFeed({{op:\"end\",drop:{drop_id},file:{idx}}});"
    )
}

fn drop_msg_abort(drop_id: u64, idx: usize) -> String {
    format!(
        "window.__whatrustDropFeed&&window.__whatrustDropFeed({{op:\"abort\",drop:{drop_id},file:{idx}}});"
    )
}

fn drop_msg_commit(drop_id: u64, files: usize) -> String {
    // Ternary (not &&) so a missing handler yields a distinguishable "NOHANDLER"
    // ack through eval_with_callback instead of silently evaluating to undefined.
    format!(
        "window.__whatrustDropFeed?window.__whatrustDropFeed({{op:\"commit\",drop:{drop_id},files:{files}}}):\"NOHANDLER\""
    )
}

fn drop_ack_failed(ack: &str) -> bool {
    ["NOHANDLER", "EMPTY", "ERR"]
        .iter()
        .any(|marker| ack.contains(marker))
}

/// Read exactly `expected` bytes from `r`, emitting batches of base64 stanzas. Each
/// stanza is [`DROP_CHUNK_BYTES`] raw bytes (final one shorter, padded), so each
/// base64-encodes standalone; the callback receives a Vec of stanzas so the caller
/// can join them into one eval. Returns [`StreamAbort::Changed`] if the stream ends
/// early or still has data past `expected` — the size was validated at plan time, so
/// a mismatch means the file was modified in between and its snapshot cannot be trusted.
fn stream_chunks<R: std::io::Read>(
    r: &mut R,
    expected: u64,
    mut emit: impl FnMut(Vec<String>) -> Result<(), StreamAbort>,
) -> Result<(), StreamAbort> {
    let mut buf = [0u8; 48 * 1024];
    let mut chunk: Vec<u8> = Vec::with_capacity(DROP_CHUNK_BYTES.min(expected as usize + 2));
    let mut b64 = String::new();
    let mut batch: Vec<String> = Vec::with_capacity(CHUNKS_PER_EVAL);
    let mut total: u64 = 0;
    loop {
        let want = std::cmp::min(buf.len() as u64, expected - total) as usize;
        if want == 0 {
            break;
        }
        let n = r.read(&mut buf[..want]).map_err(StreamAbort::Io)?;
        if n == 0 {
            return Err(StreamAbort::Changed); // shrank below the planned size
        }
        total += n as u64;
        chunk.extend_from_slice(&buf[..n]);
        while chunk.len() > DROP_CHUNK_BYTES {
            b64.clear();
            base64_encode_into(&mut b64, &chunk[..DROP_CHUNK_BYTES]);
            batch.push(std::mem::take(&mut b64));
            chunk.drain(..DROP_CHUNK_BYTES);
            if batch.len() == CHUNKS_PER_EVAL {
                emit(std::mem::take(&mut batch))?;
            }
        }
    }
    // One extra read probes for growth past the planned size.
    if r.read(&mut buf[..1]).map_err(StreamAbort::Io)? != 0 {
        return Err(StreamAbort::Changed);
    }
    // Flush a trailing partial stanza (< DROP_CHUNK_BYTES) only if the last stanza
    // wasn't exactly at a boundary; an exact-boundary remainder would be a 1-byte
    // (or empty) padded stanza that breaks the parity oracle and sends a corrupt file.
    if !chunk.is_empty() {
        b64.clear();
        base64_encode_into(&mut b64, &chunk);
        batch.push(std::mem::take(&mut b64));
    } else if expected == 0 {
        // Zero-length file: emit one empty stanza so the page still gets an end marker.
        batch.push(String::new());
    }
    if !batch.is_empty() {
        emit(batch)?;
    }
    Ok(())
}

/// Stream one planned file to the page as begin + chunk(s) + end.
fn stream_one_file(
    w: &tauri::Webview,
    drop_id: u64,
    idx: usize,
    f: &PlannedFile,
) -> Result<(), StreamAbort> {
    let mut file = std::fs::File::open(&f.path).map_err(StreamAbort::Io)?;
    // fstat on the open handle: the authoritative size for the bytes we will read
    // (the plan-time stat raced against renames/writes).
    let len = file.metadata().map_err(StreamAbort::Io)?.len();
    if len != f.len || len > MAX_DROP_FILE_BYTES {
        return Err(StreamAbort::Changed);
    }
    w.eval(drop_msg_begin(drop_id, idx, &f.name, f.mime, len))
        .map_err(StreamAbort::Eval)?;
    let prefix = drop_msg_chunk_prefix_parts(drop_id, idx);
    let result = stream_chunks(&mut file, len, |stanzas| {
        // Build one JS source string per batch: the parts array as quoted base64 stanzas.
        let mut js = String::with_capacity(
            prefix.len()
                + stanzas.iter().map(|s| s.len() + 3).sum::<usize>()
                + DROP_MSG_CHUNK_SUFFIX_PARTS.len(),
        );
        js.push_str(&prefix);
        for (i, s) in stanzas.iter().enumerate() {
            if i > 0 {
                js.push(',');
            }
            js.push('"');
            js.push_str(s); // base64 alphabet needs no JS-string escaping
            js.push('"');
        }
        js.push_str(DROP_MSG_CHUNK_SUFFIX_PARTS);
        w.eval(js).map_err(StreamAbort::Eval)
    });
    match result {
        Ok(()) => w
            .eval(drop_msg_end(drop_id, idx))
            .map_err(StreamAbort::Eval),
        Err(e) => {
            // Best-effort: tell the page to discard the partial file.
            if !matches!(e, StreamAbort::Eval(_)) {
                let _ = w.eval(drop_msg_abort(drop_id, idx));
            }
            Err(e)
        }
    }
}

/// Plan, stream, and commit one OS drop, then surface the outcome to the user.
fn stream_drop(w: &tauri::Webview, drop_id: u64, paths: &[std::path::PathBuf]) {
    let (planned, mut skips) = plan_drop(paths);
    let planned_total: u64 = planned.iter().map(|f| f.len).sum();
    // For big drops (which now legitimately happen with the raised caps) the old silent
    // multi-second transfer is indistinguishable from a hang. Tell the user up front so a
    // 500 MB video reads as "in progress" rather than "dead window". The skip-summary toast
    // at the end already covers partial failures.
    if planned_total > 32 * 1024 * 1024 {
        let (count, mb) = (planned.len(), planned_total as f64 / (1024.0 * 1024.0));
        crate::notify::show(
            w.app_handle(),
            "Attaching files",
            &format!("Streaming {count} file(s), {mb:.0} MB — large videos take a moment. The window stays usable."),
        );
    }
    let mut streamed = 0usize;
    for (idx, f) in planned.iter().enumerate() {
        match stream_one_file(w, drop_id, idx, f) {
            Ok(()) => {
                crate::dlog::log(&format!(
                    "dragdrop: drop #{drop_id} file {idx}: streamed {} bytes ({})",
                    f.len, f.mime
                ));
                streamed += 1;
            }
            Err(StreamAbort::Io(e)) => {
                crate::dlog::log(&format!(
                    "dragdrop: drop #{drop_id} file {idx}: read failed: {e}"
                ));
                skips.unreadable += 1;
            }
            Err(StreamAbort::Changed) => {
                crate::dlog::log(&format!(
                    "dragdrop: drop #{drop_id} file {idx}: skip, changed while reading"
                ));
                skips.changed += 1;
            }
            Err(StreamAbort::Eval(e)) => {
                crate::dlog::log(&format!(
                    "dragdrop: drop #{drop_id}: eval failed, abandoning drop: {e}"
                ));
                crate::notify::show(
                    w.app_handle(),
                    tr("Arquivos não anexados").as_ref(),
                    tr("Não foi possível enviar os arquivos ao WhatsApp. Tente novamente.")
                        .as_ref(),
                );
                return;
            }
        }
    }
    if streamed > 0 {
        // eval_with_callback: the ack proves the page-side handler actually ran —
        // a plain eval() Ok only means "queued", which used to be logged as success
        // even when injection never happened.
        let app = w.app_handle().clone();
        let commit = drop_msg_commit(drop_id, streamed);
        let res = w.eval_with_callback(commit, move |ack| {
            let ack = ack.trim().to_string();
            crate::dlog::log(&format!("dragdrop: drop #{drop_id} commit ack: {ack}"));
            // NOHANDLER: bridge.js isn't loaded (page mid-navigation). EMPTY: the
            // page received no complete file (chunks lost). ERR: incremental decode
            // failed before attachment. Every case means nothing attached.
            if drop_ack_failed(&ack) {
                crate::notify::show(
                    &app,
                    tr("Arquivos não anexados").as_ref(),
                    tr("O WhatsApp ainda não estava pronto para receber os arquivos. Tente novamente.").as_ref(),
                );
            }
        });
        match res {
            Ok(()) => crate::dlog::log(&format!(
                "dragdrop: drop #{drop_id}: committed {streamed} file(s), awaiting ack"
            )),
            Err(e) => crate::dlog::log(&format!(
                "dragdrop: drop #{drop_id}: commit eval failed: {e}"
            )),
        }
    }
    if skips.total() > 0 {
        crate::notify::show(
            w.app_handle(),
            tr("Alguns arquivos não foram anexados").as_ref(),
            &summarize_skips(&skips),
        );
    }
}

/// Best-effort MIME from the file extension, so WhatsApp routes images/videos/docs to
/// the right composer. Unknown types fall back to a generic binary type (still sends).
///
/// Why the image list matters: bridge.js routes anything whose MIME starts with `image/`
/// to the Photos & Videos composer (a photo); anything else goes to the Document composer.
/// A modern phone photo (AVIF, HEIF/HEIC) that fell through to `application/octet-stream`
/// was therefore attached as a *file* instead of a *photo* — covering those extensions
/// fixes the routing. We deliberately do NOT route niche raster formats (TIFF, ICO, APNG)
/// as images: WhatsApp's photo composer may reject them, which would be worse than the
/// current behaviour of sending them as a document — so they stay documents. Non-native
/// video containers also still go as a document (only mp4/3gpp/quicktime are accepted by
/// the media input), but get a correct label rather than a generic one.
fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        // Images (image/* -> routed to the Photos & Videos composer by bridge.js). Limited to
        // formats WhatsApp's photo composer accepts, so nothing regresses to "not supported".
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "heif" | "hif" => "image/heif",
        // Video. Only mp4/3gpp/quicktime are accepted by WhatsApp's media input (bridge.js
        // NATIVE_VIDEO); the rest still send, as a document, but with a correct label.
        "mp4" | "m4v" => "video/mp4",
        "mov" | "qt" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "3gp" | "3gpp" => "video/3gpp",
        "3g2" | "3gp2" | "3gpp2" => "video/3gpp2",
        "avi" => "video/x-msvideo",
        "mpeg" | "mpg" => "video/mpeg",
        "mts" | "m2ts" => "video/mp2t",
        "ogv" => "video/ogg",
        "flv" => "video/x-flv",
        // Audio (sent as a document; correct labels help WhatsApp render an audio preview).
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "weba" => "audio/webm",
        "amr" => "audio/amr",
        "mid" | "midi" => "audio/midi",
        // Documents / archives / text.
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "rtf" => "application/rtf",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "epub" => "application/epub+zip",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "tar" => "application/x-tar",
        "gz" => "application/gzip",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}

/// Append the standard base64 (RFC 4648, with `=` padding) of `data` to `out`. Hand-rolled
/// to avoid pulling a crate into this otherwise lean dependency tree.
///
/// Encodes per 3-byte group, padding only a final partial group. Callers that feed data
/// across multiple calls (streaming) MUST pass whole 3-byte groups on every call except the
/// last — otherwise an interior partial group would be padded mid-stream. [`stream_chunks`]
/// upholds that contract by emitting whole [`DROP_CHUNK_BYTES`] (multiple-of-3) chunks.
pub(crate) fn base64_encode_into(out: &mut String, data: &[u8]) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
}

/// Standard base64 of `data` as an owned `String`. Thin wrapper over [`base64_encode_into`].
/// Only the chunked [`stream_chunks`] is used in production now, so this whole-buffer
/// form is exercised by the tests (as the parity oracle) — hence `cfg(test)`.
#[cfg(test)]
fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    base64_encode_into(&mut out, data);
    out
}

/// Make sure a platform-suggested download `destination` is usable: keep an
/// absolute path with a file name as-is; otherwise rebuild it as
/// `<download_dir>/<file name>` (file name defaulting to "download", directory
/// defaulting to the temp dir if the platform can't name a Downloads folder).
#[cfg(any(not(windows), test))]
fn ensure_download_destination(
    destination: &mut std::path::PathBuf,
    download_dir: Option<std::path::PathBuf>,
) {
    if destination.is_absolute() && destination.file_name().is_some() {
        return;
    }
    let name = destination
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "download".into());
    let mut dir = download_dir.unwrap_or_else(std::env::temp_dir);
    dir.push(name);
    *destination = dir;
}

/// Track the last-focused account window in `ActiveAccount`. Registered once per
/// window inside `open_account_window`, so startup *and* dynamically-added windows
/// get it exactly once.
fn register_focus_listener(app: &AppHandle, win: &WebviewWindow) {
    let app_handle = app.clone();
    let label = win.label().to_string();
    win.on_window_event(move |event| match event {
        tauri::WindowEvent::Focused(true) => {
            if let Some(active) = app_handle.try_state::<ActiveAccount>() {
                *crate::lock::guard(&active) = label.clone();
            }
            #[cfg(windows)]
            if let Some(w) = app_handle.get_webview_window(&label) {
                focus_webview_windows(&w);
            }
        }
        // Menu-bar mode: losing focus dismisses a presented panel; the
        // webview keeps running while hidden (see `background_throttling`).
        #[cfg(target_os = "macos")]
        tauri::WindowEvent::Focused(false) => {
            crate::menubar::on_focus_lost(&app_handle, &label);
        }
        _ => {}
    });
}

/// Windows (issue #85): activating the window with Alt+Tab focuses the
/// top-level window but not WebView2's child window, so the composer shows a
/// caret yet keys go nowhere until a click. Hand keyboard focus to the webview;
/// WebView2 then restores focus to the element that had it in the page.
#[cfg(windows)]
fn focus_webview_windows(win: &WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    let _ = win.with_webview(|webview| {
        // SAFETY: with_webview runs on the UI thread that owns the controller.
        let _ = unsafe {
            webview
                .controller()
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        };
    });
}

/// Apply per-account session isolation to a window builder.
///
/// The `default` account uses the default webview store (no override) so the
/// pre-multi-account login is preserved. Additional accounts get an isolated store:
/// `data_directory` on Linux/Windows, `data_store_identifier` (the persisted v4 UUID)
/// on macOS. `data_directory`/`data_store_identifier` compile on every platform in
/// tauri; only *which* one is called is cfg-gated, with a `compile_error!()` catch-all
/// so a future platform can't silently skip isolation.
fn apply_isolation<'a>(
    builder: WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle<tauri::Wry>>,
    account: &Account,
    app: &AppHandle,
) -> WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle<tauri::Wry>> {
    // The default account always uses the shared default store.
    if account.id == "default" {
        return builder;
    }

    #[cfg(any(target_os = "linux", windows))]
    {
        let _ = app;
        if let Ok(dir) = accounts::profile_dir(app, &account.id) {
            let _ = std::fs::create_dir_all(&dir);
            return builder.data_directory(dir);
        }
        builder
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        // Non-default accounts carry a persisted, non-nil v4 UUID. Fall back to a
        // freshly generated non-nil UUID rather than risk the nil-UUID exception.
        let uuid = account.store_uuid.unwrap_or_else(accounts::gen_store_uuid);
        builder.data_store_identifier(uuid)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (builder, account, app);
        compile_error!("per-account session isolation is not implemented for this platform");
    }
}

/// Whether the platform can isolate additional accounts. macOS needs >= 14 for
/// `data_store_identifier`. Linux/Windows always can. Returns an `Err` message
/// suitable for surfacing in the Accounts UI.
pub fn ensure_isolation_supported() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};
        // data_store_identifier requires macOS >= 14.
        let required = NSOperatingSystemVersion {
            majorVersion: 14,
            minorVersion: 0,
            patchVersion: 0,
        };
        let ok = NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(required);
        if ok {
            Ok(())
        } else {
            Err("Multiple accounts require macOS 14 or newer.".into())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

/// Grant microphone/camera media settings to WhatsApp Web, and make sure the
/// site actually sees our Chrome UA. The system webview denies getUserMedia by
/// default, which blocks voice messages (the "Allow microphone" prompt). We
/// enable the media settings here; the permission request itself is answered
/// centrally by [`crate::media::on_request`] (issue #226, item 12).
///
/// Reality check (verified against webkit2gtk 2.52.3 on this distro): the
/// library is built WITHOUT a WebRTC backend — `RTCPeerConnection` stays
/// undefined even with `enable-webrtc` on (the setting is kept as a harmless
/// forward-compat no-op). Voice/video CALLS therefore cannot work in the Linux
/// system webview no matter what we spoof; WhatsApp's "your browser doesn't
/// support calling" is, on Linux, literally true. Calls can work on Windows
/// (WebView2 is Chromium and ships WebRTC).
fn enable_webview_media(win: &tauri::Webview, app: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::glib::prelude::ObjectExt;
        use webkit2gtk::{WebContextExt, WebViewExt};
        let spell_languages = crate::spellcheck::webkit_languages(
            &crate::settings::load(app).spellcheck_languages,
        );
        let _ = win.with_webview(move |webview| {
            let wv = webview.inner();
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_property("enable-media-stream", true);
                settings.set_property("enable-mediasource", true);
                settings.set_property("enable-webrtc", true);
                settings.set_property("enable-encrypted-media", true);
                // CRITICAL: WebKitGTK hardcodes per-site UA quirks, and
                // web.whatsapp.com is on the list — with quirks enabled (the
                // default) the engine REPLACES our Chrome UA with a fake macOS
                // Safari string ("... Version/60.5 Safari/605.1.15"), which
                // WhatsApp reads as an ancient Safari and answers by disabling
                // video sending and calling ("please update your browser").
                // Turning quirks off lets CHROME_UA through unmodified.
                settings.set_property("enable-site-specific-quirks", false);
                // Opt-in inspector for live diagnosis: run `WHATRUST_DEVTOOLS=1
                // whatrust` and right-click > Inspect Element.
                if std::env::var_os("WHATRUST_DEVTOOLS").is_some() {
                    settings.set_property("enable-developer-extras", true);
                }
            }
            // Spell checking (issue #226, item 17): enable it on this view's
            // context and apply the configured dictionaries. The native
            // WebKit context menu then offers spelling suggestions.
            if let Some(context) = wv.context() {
                context.set_spell_checking_enabled(true);
                if !spell_languages.is_empty() {
                    let refs: Vec<&str> = spell_languages.iter().map(String::as_str).collect();
                    context.set_spell_checking_languages(&refs);
                }
            }
            // The initial navigation was issued before this callback ran, i.e.
            // with the quirked UA still active. Reload once so the session is
            // consistently Chrome from the very first request WhatsApp sees.
            wv.reload();
            crate::dlog::log(
                "webview: media settings applied, site-specific quirks OFF, reloaded with Chrome UA",
            );
        });
    }
    #[cfg(target_os = "windows")]
    {
        let (app, label) = (app.clone(), win.label().to_string());
        let _ = win.with_webview(move |webview| enable_media_windows(webview, app, label));
    }
    #[cfg(target_os = "macos")]
    {
        // wry's WKUIDelegate asks the app-level handler (crate::media::on_request)
        // before granting requestMediaCapturePermission; mic/camera are also gated
        // by the Info.plist usage-description keys (see src-tauri/Info.plist).
        // WKWebView's native context menu keeps its spelling suggestions; the
        // system dictionaries follow the macOS preferred languages.
        let _ = (win, app);
    }
}

#[cfg(windows)]
struct NativeNotification {
    notification: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Notification,
    shown: bool,
    clicked: bool,
    closed: bool,
}
#[cfg(windows)]
thread_local! { static NATIVE_NOTIFICATIONS: std::cell::RefCell<std::collections::HashMap<String, NativeNotification>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
#[cfg(windows)]
pub fn native_report(app: &AppHandle, id: &str, action: &str) {
    let id = id.to_string();
    let action = action.to_string();
    let handle = app.clone();
    // Never reenter a WebView2 notification callback, and never keep the
    // RefCell borrowed while invoking COM (which can dispatch page events).
    tauri::async_runtime::spawn_blocking(move || {
        let _ = handle.run_on_main_thread(move || {
            let _health = crate::ui_health::enter("notification lifecycle");
            let item = NATIVE_NOTIFICATIONS.with(|items| items.borrow_mut().remove(&id));
            let Some(mut n) = item else {
                return;
            };
            if action == "discard" {
                return;
            }
            unsafe {
                if action == "shown" && !n.shown && n.notification.ReportShown().is_ok() {
                    n.shown = true;
                }
                if action == "clicked" {
                    n.clicked = true;
                }
                if action == "closed" {
                    n.closed = true;
                }
                if n.shown && n.clicked {
                    let _ = n.notification.ReportClicked();
                    n.clicked = false;
                }
                if n.shown && n.closed {
                    let _ = n.notification.ReportClosed();
                    return;
                }
            }
            NATIVE_NOTIFICATIONS.with(|items| items.borrow_mut().insert(id, n));
        });
    });
}

/// Windows (WebView2): install the account-specific notification and keyboard
/// hooks. Microphone/camera/notification permissions are answered centrally by
/// [`crate::media::on_request`] for every webview (issue #226, item 12).
///
/// Notifications (issue #3): take over every notification WebView2 receives
/// from the page. bridge.js only sees notifications raised in the page itself;
/// one raised from a worker never reached it, so a v0.6.4 tester got a toast for
/// WhatsApp's test notification but none for real messages. WebView2's
/// `NotificationReceived` sees those too: it is turned into a whatRust toast
/// (lock-aware, de-duplicated) instead of WebView2's own popup.
#[cfg(target_os = "windows")]
fn enable_media_windows(webview: tauri::webview::PlatformWebview, app: AppHandle, label: String) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2NotificationReceivedEventArgs, ICoreWebView2_24,
    };
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    };
    use webview2_com::NotificationReceivedEventHandler;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    use windows_core::Interface;

    // SAFETY: with_webview runs on the UI thread where the WebView2 controller lives;
    // these are standard WebView2 COM calls.
    unsafe {
        let controller = webview.controller();
        let core: ICoreWebView2 = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(_) => return,
        };

        // Issue #80: Ctrl+Shift+P is a WebView2 browser accelerator ("print with
        // the system dialog"). WebView2 handles it before the page, so the
        // privacy panel's own keydown listener never saw it on Windows and the
        // print dialog opened instead. Claim the combination here and open the
        // panel ourselves; every other accelerator keeps its normal behaviour.
        let keys_app = app.clone();
        let keys_label = label.clone();
        let keys = webview2_com::AcceleratorKeyPressedEventHandler::create(Box::new(
            move |_controller, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let held = |k: u16| GetKeyState(k as i32) < 0;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && held(VK_CONTROL.0)
                    && held(VK_SHIFT.0)
                    && !held(VK_MENU.0)
                    && (vk == u32::from(b'P') || vk == u32::from(b'R'))
                {
                    args.SetHandled(true)?;
                    let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                    args.PhysicalKeyStatus(&mut status)?;
                    // A held key repeats; toggle once per press.
                    if !status.WasKeyDown.as_bool() {
                        if let Some(v) = keys_app.get_webview(&keys_label) {
                            if vk == u32::from(b'P') {
                                let _ = v.eval(PRIVACY_PANEL_JS);
                            } else {
                                // Issue #226, item 13: Reload Webview (Keep Session).
                                let _ = v.reload();
                            }
                        }
                    }
                }
                Ok(())
            },
        ));
        let mut keys_token: i64 = 0;
        let _ = controller.add_AcceleratorKeyPressed(&keys, &mut keys_token);

        // NotificationReceived needs ICoreWebView2_24 (WebView2 runtime 1.0.2895+).
        let Ok(core24) = core.cast::<ICoreWebView2_24>() else {
            crate::dlog::log("webview2: NotificationReceived unavailable (runtime too old)");
            return;
        };
        let native_label = label.clone();
        let native_app = app.clone();
        let handler = NotificationReceivedEventHandler::create(Box::new(
            move |_wv: Option<ICoreWebView2>,
                  args: Option<ICoreWebView2NotificationReceivedEventArgs>|
                  -> windows_core::Result<()> {
                let Some(args) = args else { return Ok(()) };
                let notification = args.Notification()?;
                let mut title = windows_core::PWSTR::null();
                let mut body = windows_core::PWSTR::null();
                notification.Title(&mut title)?;
                notification.Body(&mut body)?;
                let (title, body) = (
                    webview2_com::take_pwstr(title),
                    webview2_com::take_pwstr(body),
                );
                // The sender's picture: a PNG data URI is read here; blob:/https:
                // ones need the page (notification_icon), see native_icon.rs.
                let mut icon_uri = windows_core::PWSTR::null();
                let icon_uri = match notification.IconUri(&mut icon_uri) {
                    Ok(()) => webview2_com::take_pwstr(icon_uri),
                    Err(_) => String::new(),
                };
                let icon_uri = crate::native_icon::classify(&icon_uri);
                // Ours to show: WebView2 draws nothing itself.
                args.SetHandled(true)?;
                let identity = crate::notify::event_id();
                let close_app = app.clone();
                let close_identity = identity.clone();
                let close = webview2_com::NotificationCloseRequestedEventHandler::create(Box::new(
                    move |_, _| {
                        crate::notify::cancel_native(&close_app, &close_identity);
                        Ok(())
                    },
                ));
                let mut close_token = 0;
                let _ = notification.add_CloseRequested(&close, &mut close_token);
                NATIVE_NOTIFICATIONS.with(|items| {
                    let mut items = items.borrow_mut();
                    if items.len() >= 256 {
                        if let Some(key) = items.keys().next().cloned() {
                            items.remove(&key);
                        }
                    }
                    items.insert(
                        identity.clone(),
                        NativeNotification {
                            notification,
                            shown: false,
                            clicked: false,
                            closed: false,
                        },
                    );
                });
                let icon = match icon_uri {
                    crate::native_icon::IconUri::NeedsPage => {
                        crate::notify::native_hold(
                            &app,
                            crate::native_icon::Held {
                                label: native_label.clone(),
                                title,
                                body,
                                identity,
                            },
                        );
                        return Ok(());
                    }
                    crate::native_icon::IconUri::Png(png) => Some(png),
                    crate::native_icon::IconUri::None => None,
                };
                crate::notify::from_event(
                    &app,
                    &native_label,
                    &title,
                    &body,
                    icon.as_deref(),
                    crate::notify::Source::WebView2,
                    &identity,
                    false,
                    None,
                );
                Ok(())
            },
        ));
        let mut token: i64 = 0;
        match core24.add_NotificationReceived(&handler, &mut token) {
            Ok(()) => {
                native_app
                    .state::<crate::notify::Recent>()
                    .set_native(&label, true);
                crate::dlog::log("webview2: NotificationReceived handler installed");
            }
            Err(e) => crate::dlog::log(&format!("webview2: NotificationReceived failed: {e}")),
        }
    }
}

/// Show + unminimize + focus an account window by its `wa-<id>` label.
/// On macOS a restyled window first gets its standard presentation back, and in
/// menu-bar-only mode it opens as a panel.
pub fn show_account(app: &AppHandle, label: &str) {
    #[cfg(windows)]
    {
        crate::sessions::activate(app, label);
    }
    #[cfg(not(windows))]
    {
        if crate::sessions::enabled() {
            crate::sessions::activate(app, label);
        } else {
            show_account_legacy(app, label);
        }
    }
}

/// Bring the account that produced a notification to the front.
///
/// A notification click is bound to the *originating account id*, not to
/// whichever window happens to be focused. In single-window mode the shared
/// window is usually already up, so raising it alone would leave whatever tab
/// was last active on screen. Switching the active view (which publishes the
/// switcher state in `main_active`/`ActiveAccount`) and raising/focusing the
/// window are one operation (issue #226, item 1).
pub fn reveal_notification_account(app: &AppHandle, account_id: Option<&str>) {
    let Some(label) = notification_target_label(account_id) else {
        show_main(app);
        return;
    };
    if crate::sessions::enabled() {
        crate::sessions::activate(app, &label);
    } else {
        show_account(app, &label);
    }
}

/// The label a notification click targets, or `None` when the click carries no
/// account (an update/app notice, which only raises the window).
pub fn notification_target_label(account_id: Option<&str>) -> Option<String> {
    account_id
        .filter(|id| !id.is_empty())
        .map(accounts::window_label)
}

#[cfg(not(windows))]
fn show_account_legacy(app: &AppHandle, label: &str) {
    if !crate::lock::is_unlocked(app) {
        crate::lock::show_lock_window(app);
        return;
    }
    if app.get_webview_window(label).is_none() {
        // Not built yet by the staggered startup: build it (hidden) now.
        let account = accounts::id_from_label(label).and_then(|id| {
            accounts::load(app)
                .accounts
                .into_iter()
                .find(|a| a.id == id)
        });
        if let Some(account) = account {
            let _ = build_account_window(app, &account, true);
        }
    }
    #[cfg(target_os = "macos")]
    if crate::menubar::enabled(app) {
        crate::menubar::reveal(app, Some(label), None);
        return;
    }
    #[cfg(target_os = "macos")]
    crate::menubar::restore_window(app, label);
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Show the active (last-focused) account window. Falls back to the first existing
/// account window, then the settings window.
pub fn show_active(app: &AppHandle) {
    // If the app is locked, any "reveal" request shows the lock screen, never an
    // account window. Covers tray click, global shortcut, single-instance, macOS Reopen.
    if !crate::lock::is_unlocked(app) {
        crate::lock::show_lock_window(app);
        return;
    }
    // Menu-bar mode: the panel is the app.
    #[cfg(target_os = "macos")]
    if crate::menubar::enabled(app) {
        crate::menubar::reveal(app, None, None);
        return;
    }
    // Startup profile picker (issue #226): after App Lock resolves, the picker
    // is the first surface. A reveal request must not jump past it into the
    // startup account.
    if crate::lock::wants_startup_picker(app) {
        crate::sessions::show_startup_picker(app);
        return;
    }
    if let Some(active) = app.try_state::<ActiveAccount>() {
        let label = crate::lock::guard(&active).clone();
        if app.get_webview(&label).is_some() {
            show_account(app, &label);
            return;
        }
    }
    // Fall back to any account window.
    if let Some(label) = app
        .webviews()
        .keys()
        .find(|l| l.starts_with("wa-"))
        .cloned()
    {
        show_account(app, &label);
        return;
    }
    // Last resort: the settings window.
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Backwards-compatible shim: single-instance + macOS Reopen call this; it now
/// targets the active account.
pub fn show_main(app: &AppHandle) {
    show_active(app);
}

/// What a toggle should do given the active window's visibility.
#[cfg(any(not(windows), test))]
#[derive(Debug, PartialEq, Eq)]
pub enum ToggleAct {
    Hide,
    Show,
}

/// Pure toggle decision: a visible active window is hidden; anything else (a hidden
/// window, or no active window at all → `None`) is shown.
#[cfg(any(not(windows), test))]
pub fn toggle_decision(active_visible: Option<bool>) -> ToggleAct {
    match active_visible {
        Some(true) => ToggleAct::Hide,
        _ => ToggleAct::Show,
    }
}

/// Flip the privacy blur in every account webview (not settings/lock).
pub fn toggle_privacy_blur(app: &AppHandle) {
    for (label, view) in app.webviews() {
        if crate::accounts::id_from_label(&label).is_some() {
            let _ = view.eval("window.__whatrustPrivacy&&window.__whatrustPrivacy.toggle()");
        }
    }
}

/// Push the "Redact notifications while Privacy Blur is active" setting to
/// open account pages so their page-side notification shim uses the same rule
/// as Rust's native redaction.
pub fn apply_notification_redaction(app: &AppHandle, on: bool) {
    let flag = if on { "true" } else { "false" };
    for (label, view) in app.webviews() {
        if crate::accounts::id_from_label(&label).is_some() {
            let _ = view.eval(format!(
                "window.__WHATRUST_REDACT_NOTIFICATIONS_ON_BLUR={flag};"
            ));
        }
    }
}

/// Toggle the active account window: hide it if visible, otherwise show + focus it.
/// The "show" path goes through `show_active`, which defers to the lock screen when
/// the app is locked — so a toggle (e.g. an OS-bound `whatrust --toggle` on Wayland,
/// where in-process global hotkeys can't fire) can NEVER reveal an account window
/// while locked. The "hide" path only triggers when an account window is visible,
/// which cannot happen while locked.
pub fn toggle_active(app: &AppHandle) {
    #[cfg(windows)]
    {
        crate::sessions::toggle(app);
    }
    #[cfg(not(windows))]
    {
        if crate::sessions::enabled() {
            crate::sessions::toggle(app);
        } else {
            toggle_active_legacy(app);
        }
    }
}

#[cfg(not(windows))]
fn toggle_active_legacy(app: &AppHandle) {
    // Menu-bar mode: the shortcut toggles the panel.
    #[cfg(target_os = "macos")]
    if crate::menubar::enabled(app) {
        crate::menubar::toggle(app);
        return;
    }
    let label = app
        .try_state::<ActiveAccount>()
        .map(|a| crate::lock::guard(&a).clone());
    let visible = label
        .as_ref()
        .and_then(|l| app.get_webview_window(l))
        .map(|w| w.is_visible().unwrap_or(false));
    match toggle_decision(visible) {
        ToggleAct::Hide => {
            if let Some(l) = label {
                if let Some(w) = app.get_webview_window(&l) {
                    let _ = w.hide();
                }
            }
        }
        ToggleAct::Show => show_active(app),
    }
}

/// Opens (or focuses) the local settings window.
pub fn open_settings_window(app: &AppHandle) {
    // Tray/menu callbacks can also deadlock WebView2 when they construct a
    // window synchronously. Serialize creation on a blocking worker instead.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = CREATE.lock().unwrap_or_else(|e| e.into_inner());
        open_settings_window_inner(&app);
    });
}

fn open_settings_window_inner(app: &AppHandle) {
    #[cfg(windows)]
    {
        if let Err(e) = crate::sessions::open_panel(app, None) {
            crate::dlog::log(&format!("panel: {e}"));
        }
    }
    #[cfg(not(windows))]
    {
        if crate::sessions::enabled() {
            if let Err(e) = crate::sessions::open_panel(app, None) {
                crate::dlog::log(&format!("panel: {e}"));
            }
        } else {
            open_settings_legacy(app);
        }
    }
}

#[cfg(not(windows))]
fn open_settings_legacy(app: &AppHandle) {
    if !crate::lock::is_unlocked(app) {
        crate::lock::show_lock_window(app);
        return;
    }
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    match WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html".into()))
        .initialization_script(crate::i18n::init_script())
        .title(tr("whatRust — Configurações"))
        .inner_size(440.0, 680.0)
        .min_inner_size(440.0, 520.0)
        .decorations(crate::decorations::show(app))
        .resizable(true)
        .visible(false)
        .build()
        .inspect(|w| {
            crate::appicon::set_taskbar_icon(&w.as_ref().window(), &crate::appicon::current(app))
        }) {
        Ok(w) if crate::lock::is_unlocked(app) => {
            let _ = w.show();
            let _ = w.set_focus();
        }
        Ok(_) => crate::lock::show_lock_window(app),
        Err(e) => crate::dlog::log(&format!("settings window creation failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        base64_encode, drop_ack_failed, drop_msg_begin, drop_msg_chunk_prefix_parts,
        drop_msg_commit, drop_msg_end, ensure_download_destination, mime_for,
        notification_target_label, plan_drop, run_drop_queue, safari_ua, stream_chunks,
        summarize_skips, toggle_decision, DropSkips, StreamAbort, ToggleAct, CHUNKS_PER_EVAL,
        DROP_CHUNK_BYTES, DROP_MSG_CHUNK_SUFFIX_PARTS, MAX_DROP_FILES,
    };

    #[test]
    fn notification_click_targets_the_account_that_sent_it() {
        assert_eq!(
            notification_target_label(Some("acct-2")).as_deref(),
            Some("wa-acct-2")
        );
        assert_eq!(
            notification_target_label(Some("default")).as_deref(),
            Some("wa-default")
        );
        // An app-level notice has no account: it only raises the active window.
        assert_eq!(notification_target_label(None), None);
        assert_eq!(notification_target_label(Some("")), None);
    }

    #[test]
    fn per_window_drop_worker_preserves_os_event_order() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send((41, vec![std::path::PathBuf::from("first-large.mp4")]))
            .unwrap();
        tx.send((42, vec![std::path::PathBuf::from("second-small.mp4")]))
            .unwrap();
        drop(tx);

        let mut seen = Vec::new();
        run_drop_queue(rx, |drop_id, paths| {
            seen.push((drop_id, paths[0].clone()));
        });

        assert_eq!(
            seen,
            vec![
                (41, std::path::PathBuf::from("first-large.mp4")),
                (42, std::path::PathBuf::from("second-small.mp4")),
            ]
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn chrome_ua_and_bridge_client_hints_agree_on_the_version() {
        // The UA header (Rust) and the client-hints shim (bridge.js) must present the
        // same Chrome major version, or WhatsApp sees an inconsistent browser.
        let major = super::CHROME_UA
            .split("Chrome/")
            .nth(1)
            .and_then(|s| s.split('.').next())
            .expect("CHROME_UA carries a Chrome/<major> token");
        let bridge = include_str!("../resources/bridge.js");
        assert!(
            bridge.contains(&format!("version: \"{major}\"")),
            "bridge.js client hints must advertise Chrome {major}"
        );
        assert!(
            bridge.contains(&format!("uaFullVersion: \"{major}.0.0.0\"")),
            "bridge.js uaFullVersion must advertise Chrome {major}"
        );
    }

    #[test]
    fn macos_presents_the_safari_that_ships_with_it() {
        assert!(safari_ua(15).contains("Version/18.0 Safari/605.1.15"));
        assert!(safari_ua(14).contains("Version/17.0 "));
        assert!(safari_ua(26).contains("Version/26.0 "));
        assert!(safari_ua(27).contains("Version/27.0 "));
        // A Safari UA carries no Chrome token, so bridge.js leaves the Chrome-only
        // shims (client hints, window.chrome) out and the fingerprint stays Safari.
        assert!(!safari_ua(26).contains("Chrome/"));
        assert!(safari_ua(26).starts_with("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"));
    }

    #[test]
    fn absolute_download_destination_is_kept() {
        // A Unix "/..." path is NOT absolute on Windows (no drive letter), so give
        // each platform a path that is genuinely absolute there.
        #[cfg(windows)]
        let abs = "C:\\Users\\user\\Downloads\\video.mp4";
        #[cfg(not(windows))]
        let abs = "/home/user/Downloads/video.mp4";
        let mut d = std::path::PathBuf::from(abs);
        ensure_download_destination(&mut d, Some(std::path::PathBuf::from("/elsewhere")));
        assert_eq!(d, std::path::PathBuf::from(abs));
    }

    #[test]
    fn empty_download_destination_falls_back_to_download_dir() {
        let mut d = std::path::PathBuf::new();
        ensure_download_destination(&mut d, Some(std::path::PathBuf::from("/dl")));
        assert_eq!(d, std::path::PathBuf::from("/dl/download"));
    }

    #[test]
    fn relative_download_destination_moves_into_download_dir() {
        let mut d = std::path::PathBuf::from("clip.mp4");
        ensure_download_destination(&mut d, Some(std::path::PathBuf::from("/dl")));
        assert_eq!(d, std::path::PathBuf::from("/dl/clip.mp4"));
    }

    #[test]
    fn missing_download_dir_falls_back_to_temp() {
        let mut d = std::path::PathBuf::from("clip.mp4");
        ensure_download_destination(&mut d, None);
        assert_eq!(d, std::env::temp_dir().join("clip.mp4"));
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        // The canonical RFC 4648 test vectors, including every padding case.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_handles_high_bytes() {
        assert_eq!(base64_encode(&[0xff, 0xff, 0xff]), "////");
        assert_eq!(base64_encode(&[0x00]), "AA==");
    }

    // Write `bytes` to a unique temp file and return its path. Caller removes it.
    fn write_temp(tag: &str, bytes: &[u8]) -> std::path::PathBuf {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!(
            "whatrust_test_{}_{}_{tag}",
            std::process::id(),
            bytes.len()
        ));
        std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    #[test]
    fn stream_chunks_matches_oneshot_encoding() {
        // Sizes covering: below one stanza (every length-mod-3 case), exactly one
        // stanza, just past a stanza boundary, and spanning several batches — stanza
        // concatenation (batches flattened) must equal the one-shot base64 of the whole
        // input (non-final stanzas are unpadded because DROP_CHUNK_BYTES is a multiple of 3).
        for len in [
            0usize,
            1,
            2,
            3,
            48 * 1024 + 1,
            DROP_CHUNK_BYTES - 1,
            DROP_CHUNK_BYTES,
            DROP_CHUNK_BYTES + 1,
            DROP_CHUNK_BYTES + 2,
            2 * DROP_CHUNK_BYTES + 1,
            4 * DROP_CHUNK_BYTES - 1,
            4 * DROP_CHUNK_BYTES,
            4 * DROP_CHUNK_BYTES + 1,
            5 * DROP_CHUNK_BYTES + 2,
        ] {
            let data: Vec<u8> = (0..len)
                .map(|i| (i.wrapping_mul(31).wrapping_add(7)) as u8)
                .collect();
            let mut got = String::new();
            stream_chunks(&mut &data[..], len as u64, |stanzas| {
                for s in &stanzas {
                    got.push_str(s);
                }
                Ok(())
            })
            .unwrap_or_else(|_| panic!("stream failed at len={len}"));
            assert_eq!(got, base64_encode(&data), "mismatch at len={len}");
        }
    }

    #[test]
    fn stream_chunks_rejects_shrunk_and_grown_files() {
        // The reader enforces the planned size: fewer bytes than promised (file
        // truncated mid-read) or extra bytes past it (file grew) must abort with
        // Changed — the old code silently read to EOF, bypassing the size cap.
        let data = [7u8; 100];
        let shrunk = stream_chunks(&mut &data[..], 200, |_| Ok(()));
        assert!(matches!(shrunk, Err(StreamAbort::Changed)), "shrunk file");
        let grown = stream_chunks(&mut &data[..], 50, |_| Ok(()));
        assert!(matches!(grown, Err(StreamAbort::Changed)), "grown file");
    }

    #[test]
    fn plan_drop_applies_per_file_and_total_caps_with_feedback() {
        let small = write_temp("ok.mp4", &[1u8; 32]);
        let dir = std::env::temp_dir();
        let missing = std::path::PathBuf::from("/nonexistent/whatrust/gone.bin");
        let (planned, skips) = plan_drop(&[small.clone(), dir, missing]);
        let _ = std::fs::remove_file(&small);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].mime, "video/mp4");
        assert_eq!(planned[0].len, 32);
        assert_eq!(skips.not_file, 1);
        assert_eq!(skips.unreadable, 1);
        assert_eq!(skips.total(), 2);
        // The toast summary names both reasons, never file names.
        let s = summarize_skips(&skips);
        assert!(s.contains("pastas"), "{s}");
        assert!(s.contains("sem permissão de leitura"), "{s}");
        assert!(!s.contains("ok.mp4"), "{s}");
    }

    #[test]
    fn plan_drop_counts_only_valid_files_toward_the_cap() {
        // 30 invalid paths followed by one valid file: the valid file must still be
        // planned (the old `take(30)` burned slots on the invalid entries).
        let valid = write_temp("late.png", &[9u8; 8]);
        let mut paths: Vec<std::path::PathBuf> = (0..MAX_DROP_FILES)
            .map(|i| std::path::PathBuf::from(format!("/nonexistent/whatrust/{i}.bin")))
            .collect();
        paths.push(valid.clone());
        let (planned, skips) = plan_drop(&paths);
        let _ = std::fs::remove_file(&valid);
        assert_eq!(planned.len(), 1, "valid 31st file must survive");
        assert_eq!(skips.unreadable, MAX_DROP_FILES);
        assert_eq!(skips.over_count, 0);
    }

    #[test]
    fn plan_drop_enforces_the_aggregate_budget() {
        use std::io::Write;
        // Three sparse 200 MB files cross the 500 MB batch budget: the first two
        // fit (400 MB total), while the third is skipped. Use a real-data directory
        // where possible — some tmpfs setups report set_len'd sparse metadata oddly.
        let dir = std::env::var("CARGO_TARGET_TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = Vec::new();
        for i in 0..3 {
            let p = dir.join(format!(
                "whatrust_test_{}_budget_{i}.bin",
                std::process::id()
            ));
            let f = std::fs::File::create(&p).unwrap();
            f.set_len(200 * 1024 * 1024).unwrap();
            drop(f);
            std::fs::OpenOptions::new()
                .append(true)
                .open(&p)
                .unwrap()
                .flush()
                .unwrap();
            paths.push(p);
        }
        let (planned, skips) = plan_drop(&paths);
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        assert_eq!(planned.len(), 2, "two 200 MB files fit the 500 MB budget");
        assert_eq!(
            skips.over_budget, 1,
            "the third file exceeds the batch budget"
        );
    }

    #[test]
    fn drop_messages_are_well_formed_and_guarded() {
        let begin = drop_msg_begin(7, 0, "a \"quoted\" name.mp4", "video/mp4", 42);
        assert!(begin.starts_with("window.__whatrustDropFeed&&"));
        assert!(
            begin.contains("\\\"quoted\\\""),
            "name must be JSON-escaped"
        );
        assert!(begin.contains("size:42"));
        let prefix = drop_msg_chunk_prefix_parts(7, 0);
        assert!(prefix.ends_with("parts:["));
        assert!(DROP_MSG_CHUNK_SUFFIX_PARTS.starts_with(']'));
        assert!(drop_msg_end(7, 0).contains("\"end\""));
        // Commit uses a ternary so a missing handler acks "NOHANDLER" instead of
        // silently evaluating to undefined.
        let commit = drop_msg_commit(7, 3);
        assert!(commit.contains("?window.__whatrustDropFeed("));
        assert!(commit.ends_with(":\"NOHANDLER\""));
    }

    #[test]
    fn commit_ack_failures_include_page_decode_errors() {
        for ack in ["\"NOHANDLER\"", "\"EMPTY\"", "\"ERR\""] {
            assert!(drop_ack_failed(ack), "{ack}");
        }
        assert!(!drop_ack_failed("\"QUEUED:2\""));
    }

    #[test]
    fn eval_batches_keep_a_cross_platform_ipc_safety_margin() {
        assert_eq!(
            DROP_CHUNK_BYTES % 3,
            0,
            "non-final base64 stanzas must not pad"
        );
        let stanza_b64_chars = DROP_CHUNK_BYTES.div_ceil(3) * 4;
        let batch_utf16_bytes = stanza_b64_chars * CHUNKS_PER_EVAL * 2;
        assert!(
            batch_utf16_bytes < 64 * 1024 * 1024,
            "eval payload should stay under half WebView2's 128 MiB IPC ceiling"
        );
    }

    #[test]
    fn skip_summary_reads_naturally_for_single_reasons() {
        let s = summarize_skips(&DropSkips {
            too_large: 1,
            ..Default::default()
        });
        assert_eq!(s, "Não anexados: 1 arquivo acima do limite de 500 MB.");
    }

    #[test]
    fn mime_is_extension_and_case_insensitive() {
        assert_eq!(mime_for("Photo.JPG"), "image/jpeg");
        assert_eq!(mime_for("clip.mp4"), "video/mp4");
        assert_eq!(mime_for("doc.pdf"), "application/pdf");
        assert_eq!(mime_for("noext"), "application/octet-stream");
        assert_eq!(mime_for("archive.unknownext"), "application/octet-stream");
    }

    #[test]
    fn modern_image_types_resolve_to_image_so_they_route_as_photos() {
        // The routing fix: bridge.js sends anything `image/*` to the Photos composer. These
        // used to fall through to octet-stream and were mis-attached as documents.
        for n in ["pic.avif", "IMG_1.HEIF", "shot.heic"] {
            assert!(
                mime_for(n).starts_with("image/"),
                "{n} should resolve to an image/* type, got {}",
                mime_for(n)
            );
        }
        // Niche raster formats are deliberately NOT routed as photos (WhatsApp's photo
        // composer may reject them) — they stay documents, which always sends.
        for n in ["scan.tiff", "icon.ico", "frames.apng"] {
            assert_eq!(
                mime_for(n),
                "application/octet-stream",
                "{n} should stay a document"
            );
        }
    }

    #[test]
    fn new_av_and_doc_types_have_specific_labels() {
        assert_eq!(mime_for("song.flac"), "audio/flac");
        assert_eq!(mime_for("clip.aac"), "audio/aac");
        assert_eq!(mime_for("movie.mpeg"), "video/mpeg");
        assert_eq!(mime_for("notes.md"), "text/markdown");
        assert_eq!(mime_for("data.json"), "application/json");
        assert_eq!(mime_for("Archive.7Z"), "application/x-7z-compressed");
        assert_eq!(mime_for("book.epub"), "application/epub+zip");
        // Unknown extensions still fall back so the file always sends.
        assert_eq!(mime_for("mystery.qwerty"), "application/octet-stream");
    }

    #[test]
    fn standard_extension_aliases_route_like_their_canonical_forms() {
        // Aliases straight out of the freedesktop MIME database; these used to fall
        // through to octet-stream and mis-route photos/videos as documents.
        assert_eq!(mime_for("shot.jpe"), "image/jpeg");
        assert_eq!(mime_for("clip.3gpp"), "video/3gpp");
        assert_eq!(mime_for("movie.qt"), "video/quicktime");
        assert_eq!(mime_for("pic.hif"), "image/heif");
        assert_eq!(mime_for("clip.3gp2"), "video/3gpp2");
    }

    #[test]
    fn new_windows_route_whatsapp_links_in_app_and_web_links_out() {
        use super::{new_window_route, NewWindowRoute};
        let route = |u: &str| new_window_route(&u.parse().unwrap());
        assert_eq!(
            route("https://github.com/karem505/whatRust"),
            NewWindowRoute::External("https://github.com/karem505/whatRust".parse().unwrap())
        );
        assert!(matches!(route("mailto:a@b.c"), NewWindowRoute::External(_)));
        assert_eq!(
            route("https://wa.me/15551234567"),
            NewWindowRoute::InApp(
                "https://web.whatsapp.com/send?phone=15551234567"
                    .parse()
                    .unwrap()
            )
        );
        assert_eq!(route("about:blank"), NewWindowRoute::Ignore);
        // Issue #96 review: popup navigation guard.
        let nav = |u: &str| super::popup_navigation(&u.parse().unwrap());
        assert_eq!(nav("about:blank"), super::PopupNav::Allow);
        assert_eq!(nav("https://web.whatsapp.com/call"), super::PopupNav::Allow);
        assert_eq!(nav("https://example.com/"), super::PopupNav::External);
        assert_eq!(
            nav("https://web.whatsapp.com.evil.com/"),
            super::PopupNav::External
        );
        assert_eq!(nav("file:///etc/passwd"), super::PopupNav::Deny);
        assert_eq!(nav("javascript:alert(1)"), super::PopupNav::Deny);
        // Issue #96: the call pop-out classifier.
        let popup = |u: &str, f: bool| super::is_call_popup(&u.parse().unwrap(), f);
        assert!(popup("about:blank", false));
        assert!(popup("about:blank", true));
        assert!(popup("https://web.whatsapp.com/call?x=1", true));
        assert!(!popup("https://web.whatsapp.com/call?x=1", false));
        assert!(!popup("https://example.com/", true));
        assert!(!popup("https://web.whatsapp.com.evil.com/", true));
        assert!(!popup("about:srcdoc", true));
        assert!(!popup("javascript:alert(1)", true));
        assert_eq!(route("file:///etc/passwd"), NewWindowRoute::Ignore);
        assert_eq!(route("javascript:alert(1)"), NewWindowRoute::Ignore);
        // Issue #226, item 18: top-level navigation uses the same allowlist.
        let nav_route = |u: &str| super::account_navigation_route(&u.parse().unwrap());
        assert_eq!(
            nav_route("https://web.whatsapp.com/send?phone=1"),
            super::AccountNavigation::Allow
        );
        assert_eq!(
            nav_route("about:blank"),
            super::AccountNavigation::Allow
        );
        assert_eq!(
            nav_route("tel:+123456"),
            super::AccountNavigation::External("tel:+123456".parse().unwrap())
        );
        assert_eq!(
            nav_route("mailto:a@b.c"),
            super::AccountNavigation::External("mailto:a@b.c".parse().unwrap())
        );
        for blocked in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "blob:https://web.whatsapp.com/1",
            "custom-app://open",
            "about:srcdoc",
        ] {
            assert_eq!(
                nav_route(blocked),
                super::AccountNavigation::Deny,
                "{blocked}"
            );
        }
    }

    #[test]
    fn off_screen_restored_geometry_centers_on_the_primary_work_area() {
        let primary = super::ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let external = super::ScreenRect {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1400,
        };
        let window = super::ScreenRect {
            x: 2500,
            y: 200,
            width: 1100,
            height: 800,
        };
        // Still on the connected external display: keep the saved position.
        assert_eq!(
            super::recovered_position(window, &[primary, external], Some(primary)),
            None
        );
        // External display unplugged: saved coordinates are off-screen.
        assert_eq!(
            super::recovered_position(window, &[primary], Some(primary)),
            Some((410, 120))
        );
        // Coordinates left of every monitor are also recovered.
        let negative = super::ScreenRect {
            x: -3000,
            y: -900,
            width: 1100,
            height: 800,
        };
        assert_eq!(
            super::recovered_position(negative, &[primary], Some(primary)),
            Some((410, 120))
        );
    }

    #[test]
    fn window_recovery_handles_missing_primary_and_oversized_windows() {
        let area = super::ScreenRect {
            x: 100,
            y: 50,
            width: 800,
            height: 600,
        };
        let offscreen = super::ScreenRect {
            x: 9000,
            y: 9000,
            width: 400,
            height: 300,
        };
        // No primary reported: fall back to the first usable work area.
        assert_eq!(
            super::recovered_position(offscreen, &[area], None),
            Some((300, 200))
        );
        // Oversized window anchors at the work area's top-left.
        let oversized = super::ScreenRect {
            x: 9000,
            y: 9000,
            width: 1200,
            height: 900,
        };
        assert_eq!(
            super::recovered_position(oversized, &[area], Some(area)),
            Some((100, 50))
        );
        // No monitor information: never move the window blindly.
        assert_eq!(super::recovered_position(offscreen, &[], None), None);
    }

    #[test]
    fn visible_active_window_is_hidden() {
        assert_eq!(toggle_decision(Some(true)), ToggleAct::Hide);
    }

    #[test]
    fn hidden_active_window_is_shown() {
        assert_eq!(toggle_decision(Some(false)), ToggleAct::Show);
    }

    #[test]
    fn no_active_window_is_shown() {
        assert_eq!(toggle_decision(None), ToggleAct::Show);
    }

    #[test]
    fn permissions_are_granted_to_whatsapp_origin_only() {
        assert!(crate::media::is_whatsapp_origin(
            "https://web.whatsapp.com/"
        ));
        assert!(crate::media::is_whatsapp_origin("https://web.whatsapp.com"));
        assert!(!crate::media::is_whatsapp_origin(
            "https://web.whatsapp.com.evil.test/"
        ));
        assert!(!crate::media::is_whatsapp_origin(
            "http://web.whatsapp.com/"
        ));
        assert!(!crate::media::is_whatsapp_origin(
            "https://evil.test/https://web.whatsapp.com/"
        ));
    }
}

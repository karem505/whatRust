//! Linux Wayland global shortcuts through the XDG desktop portal
//! (`org.freedesktop.portal.GlobalShortcuts`).
//!
//! On Wayland an application cannot install its own X11 key grabs, so the
//! tauri-plugin-global-shortcut registrations silently never fire. Instead the
//! app asks xdg-desktop-portal to bind the show/hide and privacy-blur
//! shortcuts for it, then listens for the portal's `Activated` signal and
//! dispatches the same actions as the native plugin handler. X11 sessions keep
//! using the native plugin; if the portal is missing or fails, the native
//! registration is still attempted as a logged fallback.

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::future::{select, Either};
use futures_util::{pin_mut, StreamExt};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

use crate::settings::Settings;

pub const SHOW_HIDE_ID: &str = "show-hide";
pub const PRIVACY_BLUR_ID: &str = "privacy-blur";

const STALE_POLL: Duration = Duration::from_millis(250);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Decide whether the current session is Wayland.
///
/// `XDG_SESSION_TYPE` is authoritative when set; `WAYLAND_DISPLAY` is the
/// fallback for environments that omit it.
pub fn detect_wayland(session_type: Option<&str>, wayland_display: Option<&str>) -> bool {
    if let Some(kind) = session_type.map(str::trim).filter(|s| !s.is_empty()) {
        if kind.eq_ignore_ascii_case("wayland") {
            return true;
        }
        if kind.eq_ignore_ascii_case("x11") {
            return false;
        }
    }
    wayland_display.is_some_and(|d| !d.trim().is_empty())
}

pub fn is_wayland_session() -> bool {
    detect_wayland(
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
    )
}

pub fn is_wayland() -> bool {
    is_wayland_session()
}

/// A shortcut to bind in the portal session. `preferred_trigger` uses the
/// XDG Shortcuts Specification format (`CTRL+SHIFT+w`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub id: &'static str,
    pub description: String,
    pub preferred_trigger: Option<String>,
}

/// Parse a Tauri accelerator string into an XDG shortcut trigger.
pub fn preferred_trigger(accelerator: &str) -> Option<String> {
    let shortcut: Shortcut = accelerator.trim().parse().ok()?;
    let mut parts: Vec<String> = Vec::new();
    if shortcut.mods.contains(Modifiers::CONTROL) {
        parts.push("CTRL".into());
    }
    if shortcut.mods.contains(Modifiers::ALT) {
        parts.push("ALT".into());
    }
    if shortcut.mods.contains(Modifiers::SHIFT) {
        parts.push("SHIFT".into());
    }
    if shortcut.mods.contains(Modifiers::SUPER) || shortcut.mods.contains(Modifiers::META) {
        parts.push("LOGO".into());
    }
    parts.push(keysym(shortcut.key)?);
    Some(parts.join("+"))
}

/// XKB keysym name (without the `XKB_KEY_` prefix) for a key code.
fn keysym(code: Code) -> Option<String> {
    let name = code.to_string();
    if let Some(letter) = name.strip_prefix("Key") {
        if letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase() {
            return Some(letter.to_ascii_lowercase());
        }
    }
    if let Some(digit) = name.strip_prefix("Digit") {
        if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
            return Some(digit.to_string());
        }
    }
    let mapped = match name.as_str() {
        "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7" | "F8" | "F9" | "F10" | "F11"
        | "F12" | "F13" | "F14" | "F15" | "F16" | "F17" | "F18" | "F19" | "F20" | "F21"
        | "F22" | "F23" | "F24" => return Some(name),
        "Minus" => "minus",
        "Equal" => "equal",
        "BracketLeft" => "bracketleft",
        "BracketRight" => "bracketright",
        "Backslash" => "backslash",
        "Semicolon" => "semicolon",
        "Quote" => "apostrophe",
        "Comma" => "comma",
        "Period" => "period",
        "Slash" => "slash",
        "Backquote" => "grave",
        "Space" => "space",
        "Enter" => "Return",
        "Tab" => "Tab",
        "Backspace" => "BackSpace",
        "Escape" => "Escape",
        "Delete" => "Delete",
        "Insert" => "Insert",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "Prior",
        "PageDown" => "Next",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Numpad0" => "KP_0",
        "Numpad1" => "KP_1",
        "Numpad2" => "KP_2",
        "Numpad3" => "KP_3",
        "Numpad4" => "KP_4",
        "Numpad5" => "KP_5",
        "Numpad6" => "KP_6",
        "Numpad7" => "KP_7",
        "Numpad8" => "KP_8",
        "Numpad9" => "KP_9",
        "NumpadAdd" => "KP_Add",
        "NumpadSubtract" => "KP_Subtract",
        "NumpadMultiply" => "KP_Multiply",
        "NumpadDivide" => "KP_Divide",
        "NumpadDecimal" => "KP_Decimal",
        "NumpadEnter" => "KP_Enter",
        _ => return None,
    };
    Some(mapped.into())
}

/// Resolve the settings into the shortcuts the portal should bind. Disabled,
/// malformed and duplicate entries are skipped; `settings::apply` reports
/// those separately as user-visible warnings.
pub fn desired_shortcuts(s: &Settings) -> Vec<ShortcutSpec> {
    let mut out = Vec::new();
    if s.hotkey_enabled
        && !s.hotkey.trim().is_empty()
        && s.hotkey.trim().parse::<Shortcut>().is_ok()
    {
        out.push(ShortcutSpec {
            id: SHOW_HIDE_ID,
            description: crate::i18n::tr("Mostrar ou ocultar o whatRust").into_owned(),
            preferred_trigger: preferred_trigger(&s.hotkey),
        });
    }
    if s.blur_hotkey_enabled
        && !s.blur_hotkey.trim().is_empty()
        && !crate::settings::same_shortcut(&s.blur_hotkey, &s.hotkey)
        && s.blur_hotkey.trim().parse::<Shortcut>().is_ok()
    {
        out.push(ShortcutSpec {
            id: PRIVACY_BLUR_ID,
            description: crate::i18n::tr("Desfoque de privacidade").into_owned(),
            preferred_trigger: preferred_trigger(&s.blur_hotkey),
        });
    }
    out
}

/// Schedule portal shortcut registration when running under Wayland.
/// Returns `true` when the portal path owns registration (including its async
/// fallback), `false` when the caller should keep the native plugin path.
pub fn apply(app: &AppHandle, s: &Settings) -> bool {
    if !is_wayland() {
        return false;
    }
    let shortcuts = desired_shortcuts(s);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if shortcuts.is_empty() {
        // The previous worker closes its portal session when it sees the new
        // generation; there is nothing to bind for the new settings.
        return true;
    }
    let app = app.clone();
    let settings = s.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = run_portal(&app, shortcuts, generation).await {
            crate::dlog::log(&format!(
                "wayland-shortcuts: GlobalShortcuts portal failed: {e}; falling back to native registration"
            ));
            if GENERATION.load(Ordering::SeqCst) == generation {
                let warnings = crate::settings::register_legacy_shortcuts(&app, &settings);
                for warning in warnings {
                    crate::dlog::log(&format!("wayland-shortcuts: {warning}"));
                }
            }
        }
    });
    true
}

async fn register_host_app(app: &AppHandle) {
    let app_id = crate::settings::flatpak_id().unwrap_or_else(|| app.config().identifier.clone());
    match ashpd::AppID::try_from(app_id) {
        Ok(app_id) => {
            if let Err(e) = ashpd::register_host_app(app_id).await {
                // Older portal versions may not expose the host registry; the
                // GlobalShortcuts call below is still the source of truth.
                crate::dlog::log(&format!("wayland-shortcuts: host registry: {e}"));
            }
        }
        Err(e) => crate::dlog::log(&format!("wayland-shortcuts: invalid app id: {e}")),
    }
}

fn new_shortcut(spec: &ShortcutSpec) -> NewShortcut {
    let mut shortcut = NewShortcut::new(spec.id, spec.description.as_str());
    if let Some(trigger) = spec.preferred_trigger.as_deref() {
        shortcut = shortcut.preferred_trigger(trigger);
    }
    shortcut
}

async fn run_portal(
    app: &AppHandle,
    shortcuts: Vec<ShortcutSpec>,
    generation: u64,
) -> Result<(), ashpd::Error> {
    register_host_app(app).await;
    let portal = GlobalShortcuts::new().await?;
    let mut activated = portal.receive_activated().await?;
    let session = portal.create_session().await?;
    let new_shortcuts: Vec<NewShortcut> = shortcuts.iter().map(new_shortcut).collect();
    let request = portal
        .bind_shortcuts(&session, &new_shortcuts, None)
        .await?;
    let bound = request.response()?;
    crate::dlog::log(&format!(
        "wayland-shortcuts: portal bound {} shortcut(s)",
        bound.shortcuts().len()
    ));

    loop {
        if is_stale(generation) {
            let _ = session.close().await;
            return Ok(());
        }
        let next = activated.next();
        let stale = wait_until_stale(generation);
        pin_mut!(next);
        pin_mut!(stale);
        match select(next, stale).await {
            Either::Left((Some(event), _)) => {
                if !is_stale(generation) {
                    dispatch(app, event.shortcut_id());
                }
            }
            Either::Left((None, _)) => {
                let _ = session.close().await;
                return Ok(());
            }
            Either::Right((_, _)) => {
                let _ = session.close().await;
                return Ok(());
            }
        }
    }
}

fn is_stale(generation: u64) -> bool {
    GENERATION.load(Ordering::SeqCst) != generation
}

async fn wait_until_stale(generation: u64) {
    loop {
        tokio::time::sleep(STALE_POLL).await;
        if is_stale(generation) {
            return;
        }
    }
}

fn dispatch(app: &AppHandle, shortcut_id: &str) {
    let action = match shortcut_id {
        SHOW_HIDE_ID => 1,
        PRIVACY_BLUR_ID => 2,
        _ => return,
    };
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || match action {
        1 => crate::window::toggle_active(&ui),
        2 => crate::window::toggle_privacy_blur(&ui),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::{desired_shortcuts, detect_wayland, preferred_trigger, Settings};
    use super::{PRIVACY_BLUR_ID, SHOW_HIDE_ID};

    #[test]
    fn detects_wayland_from_session_type_or_display() {
        assert!(detect_wayland(Some("wayland"), None));
        assert!(detect_wayland(Some("WAYLAND"), None));
        assert!(detect_wayland(None, Some("wayland-0")));
        assert!(detect_wayland(Some(""), Some("wayland-0")));
        assert!(!detect_wayland(Some("x11"), Some("wayland-0")));
        assert!(!detect_wayland(None, None));
        assert!(!detect_wayland(Some("tty"), None));
    }

    #[test]
    fn converts_accelerators_to_portal_triggers() {
        assert_eq!(
            preferred_trigger("CmdOrCtrl+Shift+W").as_deref(),
            Some("CTRL+SHIFT+w")
        );
        assert_eq!(
            preferred_trigger("Ctrl+Alt+Enter").as_deref(),
            Some("CTRL+ALT+Return")
        );
        assert_eq!(preferred_trigger("Ctrl+Shift+1").as_deref(), Some("CTRL+SHIFT+1"));
        assert_eq!(preferred_trigger("not a key"), None);
    }

    #[test]
    fn desired_shortcuts_respects_settings() {
        let mut s = Settings::default();
        let list = desired_shortcuts(&s);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, SHOW_HIDE_ID);
        assert_eq!(list[0].preferred_trigger.as_deref(), Some("CTRL+SHIFT+w"));

        s.hotkey_enabled = false;
        s.blur_hotkey_enabled = true;
        let list = desired_shortcuts(&s);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, PRIVACY_BLUR_ID);
        assert_eq!(list[0].preferred_trigger.as_deref(), Some("CTRL+SHIFT+b"));

        s.blur_hotkey = s.hotkey.clone();
        s.hotkey_enabled = true;
        let list = desired_shortcuts(&s);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, SHOW_HIDE_ID);

        s.hotkey = "not a key".into();
        s.blur_hotkey = "not a key".into();
        assert!(desired_shortcuts(&s).is_empty());
    }
}

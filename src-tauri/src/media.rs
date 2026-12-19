//! Camera & microphone permission policy shared by every account webview
//! (issue #226, item 12).
//!
//! Each account runs in its own `WebviewWindow` with its own profile, so the
//! engine keeps a separate origin permission record per account: a microphone
//! grant made in Account 1 never reached Account 2. Worse, WebKitGTK denies
//! `UserMediaPermissionRequest` unless the embedder answers the
//! `permission-request` signal, and that was only wired up per platform.
//!
//! The app-level Tauri handler (`Builder::on_permission_request`) now routes
//! every request through [`response`], and [`MediaPermissions`] records grants
//! per account. Because the user granted the device once, the grant is shared
//! with every isolated account (and the call pop-out), so voice notes and calls
//! keep working when switching accounts.

use std::collections::HashMap;
use std::sync::Mutex;
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::Manager;

/// A device WhatsApp Web may request for voice notes and calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Microphone,
    Camera,
}

/// Device grants recorded for one account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceGrants {
    pub microphone: bool,
    pub camera: bool,
}

impl DeviceGrants {
    pub fn allows(&self, device: Device) -> bool {
        match device {
            Device::Microphone => self.microphone,
            Device::Camera => self.camera,
        }
    }

    fn set(&mut self, device: Device) {
        match device {
            Device::Microphone => self.microphone = true,
            Device::Camera => self.camera = true,
        }
    }
}

/// Per-account media permission state, keyed by webview label (`wa-<id>`).
#[derive(Default)]
pub struct MediaPermissions {
    accounts: Mutex<HashMap<String, DeviceGrants>>,
}

impl MediaPermissions {
    /// Record that `account` allowed `device`.
    pub fn grant(&self, account: &str, device: Device) {
        crate::lock::guard(&self.accounts)
            .entry(account.to_string())
            .or_default()
            .set(device);
    }

    /// Grants recorded for one account.
    pub fn grants(&self, account: &str) -> DeviceGrants {
        crate::lock::guard(&self.accounts)
            .get(account)
            .copied()
            .unwrap_or_default()
    }

    /// Whether any account has allowed `device`. Grants are intentionally
    /// shared: the device belongs to the user, not to one isolated profile.
    pub fn device_allowed(&self, device: Device) -> bool {
        crate::lock::guard(&self.accounts)
            .values()
            .any(|grants| grants.allows(device))
    }
}

/// Only WhatsApp's own origin may receive a grant.
pub fn is_whatsapp_origin(uri: &str) -> bool {
    uri == "https://web.whatsapp.com" || uri.starts_with("https://web.whatsapp.com/")
}

/// Decide a permission request. WhatsApp gets microphone, camera and
/// notification access; every other origin is denied. Other permission kinds
/// keep the platform default.
pub fn response(
    state: &MediaPermissions,
    account: &str,
    kind: PermissionKind,
    whatsapp_origin: bool,
) -> PermissionResponse {
    if !whatsapp_origin {
        return PermissionResponse::Deny;
    }
    let device = match kind {
        PermissionKind::Microphone => Some(Device::Microphone),
        PermissionKind::Camera => Some(Device::Camera),
        PermissionKind::Notifications => return PermissionResponse::Allow,
        _ => return PermissionResponse::Default,
    };
    if let Some(device) = device {
        if state.device_allowed(device) && !state.grants(account).allows(device) {
            crate::dlog::log(&format!(
                "media: {device:?} grant from another account is shared with {account}"
            ));
        }
        state.grant(account, device);
    }
    PermissionResponse::Allow
}

/// App-level Tauri permission handler: resolve the requesting webview's origin
/// and account label, then apply [`response`].
pub fn on_request(webview: tauri::Webview, kind: PermissionKind) -> PermissionResponse {
    let app = webview.app_handle();
    let whatsapp_origin = webview
        .url()
        .ok()
        .is_some_and(|url| is_whatsapp_origin(url.as_str()));
    response(
        &app.state::<MediaPermissions>(),
        webview.label(),
        kind,
        whatsapp_origin,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_recorded_per_account_and_shared_with_the_others() {
        let state = MediaPermissions::default();
        assert!(!state.device_allowed(Device::Microphone));
        state.grant("wa-a", Device::Microphone);
        assert!(state.grants("wa-a").microphone);
        assert!(!state.grants("wa-b").microphone);
        assert!(state.device_allowed(Device::Microphone));
        assert!(!state.device_allowed(Device::Camera));
    }

    #[test]
    fn whatsapp_media_and_notifications_are_allowed_but_other_origins_denied() {
        let state = MediaPermissions::default();
        assert_eq!(
            response(&state, "wa-a", PermissionKind::Microphone, true),
            PermissionResponse::Allow
        );
        assert_eq!(
            response(&state, "wa-b", PermissionKind::Camera, true),
            PermissionResponse::Allow
        );
        assert_eq!(
            response(&state, "wa-b", PermissionKind::Notifications, true),
            PermissionResponse::Allow
        );
        assert_eq!(
            response(&state, "wa-b", PermissionKind::Microphone, false),
            PermissionResponse::Deny
        );
        assert!(state.device_allowed(Device::Microphone));
        assert!(state.device_allowed(Device::Camera));
    }

    #[test]
    fn whatsapp_origin_is_matched_exactly() {
        assert!(is_whatsapp_origin("https://web.whatsapp.com/"));
        assert!(is_whatsapp_origin("https://web.whatsapp.com"));
        assert!(!is_whatsapp_origin("https://web.whatsapp.com.evil.test/"));
        assert!(!is_whatsapp_origin("http://web.whatsapp.com/"));
        assert!(!is_whatsapp_origin(
            "https://evil.test/https://web.whatsapp.com/"
        ));
    }
}

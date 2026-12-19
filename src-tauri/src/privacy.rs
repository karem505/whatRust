//! Privacy Blur notification redaction (issue #226, item 9).
//!
//! Privacy Blur lives in the page (privacy.js), but OS toasts are raised by
//! Rust, including notifications WebView2 delivers directly from a worker
//! without passing through bridge.js. Each account page reports whether its
//! blur is on through `set_privacy_blur`; while the user enabled redaction,
//! every message toast for that account is replaced with a generic title,
//! body and no sender picture.

use std::collections::HashSet;
use std::sync::Mutex;

/// Generic title shown while Privacy Blur redaction is active.
pub const REDACTED_TITLE: &str = "WhatsApp";

/// Per-account Privacy Blur state, keyed by webview label (`wa-<id>`).
#[derive(Default)]
pub struct PrivacyBlur {
    active: Mutex<HashSet<String>>,
}

impl PrivacyBlur {
    pub fn set(&self, label: &str, active: bool) {
        let mut set = crate::lock::guard(&self.active);
        if active {
            set.insert(label.to_string());
        } else {
            set.remove(label);
        }
    }

    pub fn is_active(&self, label: &str) -> bool {
        crate::lock::guard(&self.active).contains(label)
    }
}

/// Body used in place of the sender/message preview while blur is active.
pub fn redacted_body() -> String {
    crate::i18n::tr("Nova mensagem (Desfoque de privacidade ativo)").into_owned()
}

/// Whether a notification must be redacted: option on, blur on for the
/// originating account, and not an explicit Settings test toast.
pub fn should_redact(setting_on: bool, blur_active: bool, source: crate::notify::Source) -> bool {
    setting_on && blur_active && source != crate::notify::Source::Test
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::Source;

    #[test]
    fn blur_state_is_per_account_and_can_be_cleared() {
        let state = PrivacyBlur::default();
        state.set("wa-a", true);
        assert!(state.is_active("wa-a"));
        assert!(!state.is_active("wa-b"));
        state.set("wa-a", false);
        assert!(!state.is_active("wa-a"));
    }

    #[test]
    fn redaction_needs_the_option_blur_and_a_message_source() {
        assert!(should_redact(true, true, Source::Page));
        assert!(should_redact(true, true, Source::WebView2));
        assert!(!should_redact(false, true, Source::Page));
        assert!(!should_redact(true, false, Source::Page));
        assert!(!should_redact(true, true, Source::Test));
    }
}

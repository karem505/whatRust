//! Spellcheck dictionary selection (issue #226, item 17).
//!
//! The system webviews default to the OS primary locale: WebView2 takes
//! Chromium's `--spellcheck-languages` switch through `AdditionalBrowserArguments`,
//! WebKitGTK accepts a language list on its `WebContext`, and macOS keeps its
//! native WKWebView context menu and system dictionaries. This module validates
//! and canonicalises the user's comma-separated language codes once so every
//! engine receives the format it expects, while native spelling suggestions in
//! the context menu stay enabled.

use crate::settings::Settings;

/// Keep the flag line bounded even if settings.json is hand-edited.
const MAX_LANGUAGES: usize = 8;
/// Longest BCP 47 tag we accept (RFC 5646 permits up to 35).
const MAX_TAG_LEN: usize = 35;

/// Canonicalise one BCP 47-like language tag (`pt_br`, `EN-us` -> `pt-BR`).
fn canonical_tag(raw: &str) -> Option<String> {
    let tag = raw.trim().replace('_', "-");
    if tag.is_empty() || tag.len() > MAX_TAG_LEN {
        return None;
    }
    let mut parts = tag.split('-');
    let first = parts.next()?;
    if !(2..=3).contains(&first.len()) || !first.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = first.to_ascii_lowercase();
    for part in parts {
        if part.is_empty()
            || part.len() > 8
            || !part.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return None;
        }
        out.push('-');
        if part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            out.push_str(&part.to_ascii_uppercase());
        } else if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut chars = part.chars();
            if let Some(c) = chars.next() {
                out.push(c.to_ascii_uppercase());
                out.push_str(&chars.as_str().to_ascii_lowercase());
            }
        } else {
            out.push_str(&part.to_ascii_lowercase());
        }
    }
    Some(out)
}

/// Parse and canonicalise the comma/space-separated language codes.
pub fn language_list(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        if out.len() >= MAX_LANGUAGES {
            break;
        }
        if let Some(tag) = canonical_tag(token) {
            if !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&tag))
            {
                out.push(tag);
            }
        }
    }
    out
}

/// Stored form: valid tags joined by ", ". Empty means the OS default locale.
pub fn sanitize(raw: &str) -> String {
    language_list(raw).join(", ")
}

/// WebKitGTK expects `lang_COUNTRY` locale names (e.g. `pt_BR`, `en_US`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn webkit_languages(raw: &str) -> Vec<String> {
    language_list(raw)
        .into_iter()
        .map(|tag| tag.replace('-', "_"))
        .collect()
}

/// Browser arguments for WebView2. When additional arguments are supplied wry
/// replaces its defaults, so keep its context-menu-disabling defaults, autoplay
/// policy and proxy switch, then add the spellcheck dictionary list. Native
/// WebView2 context menus (and their spelling suggestions) remain enabled.
pub fn browser_args(s: &Settings) -> String {
    let mut args = String::from(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
         --autoplay-policy=no-user-gesture-required",
    );
    if let Some(url) = crate::proxy::webview_url(s) {
        let host = url.host_str().unwrap_or_default();
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        if let Some(port) = url.port() {
            args.push_str(&format!(
                " --proxy-server={}://{host}:{port}",
                url.scheme()
            ));
        }
    }
    let langs = language_list(&s.spellcheck_languages);
    if !langs.is_empty() {
        args.push_str(" --spellcheck-languages=");
        args.push_str(&langs.join(","));
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_canonicalises_language_codes() {
        assert_eq!(sanitize(" en-us ; pt_br , EN-US, !!! "), "en-US, pt-BR");
        assert_eq!(sanitize("es-419, zh-hans-cn"), "es-419, zh-Hans-CN");
        assert_eq!(sanitize(""), "");
        assert_eq!(sanitize("1234 !!! x"), "");
    }

    #[test]
    fn webkit_uses_underscore_locale_names() {
        assert_eq!(webkit_languages("pt-BR, en-us"), vec!["pt_BR", "en_US"]);
    }

    #[test]
    fn webview2_arguments_keep_defaults_proxy_and_add_spellcheck() {
        let mut s = Settings::default();
        s.spellcheck_languages = "pt_br, en-US".into();
        s.proxy_mode = crate::proxy::MODE_SOCKS5.into();
        s.proxy_host = "127.0.0.1".into();
        s.proxy_port = 1080;
        let args = browser_args(&s);
        assert!(args.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        assert!(args.contains("--autoplay-policy=no-user-gesture-required"));
        assert!(args.contains("--proxy-server=socks5://127.0.0.1:1080"));
        assert!(args.contains("--spellcheck-languages=pt-BR,en-US"));

        let off = Settings::default();
        let args = browser_args(&off);
        assert!(!args.contains("--proxy-server="));
        assert!(!args.contains("--spellcheck-languages="));
    }
}

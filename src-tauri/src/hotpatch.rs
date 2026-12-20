//! Remote selector and CSS hot-patching (issue #224).
//!
//! WhatsApp Web changes its DOM without notice. Privacy blur selectors and
//! structural page hooks are injected as JavaScript, so without hot-patching a
//! DOM change only gets fixed after a new binary release. At startup this module
//! loads a signed selector/CSS manifest (Ed25519), preferring the last verified
//! copy cached in the app config directory and falling back to the manifest
//! embedded in the binary (`resources/hotpatch-manifest.json`). A background
//! fetch from the repository replaces it when a newer signed revision is
//! available and pushes the update into any open account webviews.
//!
//! The envelope is `{"payload": "<JSON string>", "signature": "<hex>"}`; the
//! signature covers the exact UTF-8 bytes of `payload`, and `payload` parses as
//! a [`Manifest`]. Signing the payload string avoids any JSON canonicalisation
//! ambiguity. `WHATRUST_HOTPATCH_URL` overrides the manifest source with a URL
//! or local path for tests and local runs.

use crate::jsonfile;
use ring::signature::{self, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub const REPO: &str = "karem505/whatRust";
pub const MANIFEST_URL_ENV: &str = "WHATRUST_HOTPATCH_URL";
pub const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/karem505/whatRust/master/src-tauri/resources/hotpatch-manifest.json";
const MANIFEST_URL_PREFIX: &str = "https://raw.githubusercontent.com/karem505/whatRust/";
const CACHE_FILE: &str = "hotpatch-manifest.json";
const FALLBACK_ENVELOPE: &str = include_str!("../resources/hotpatch-manifest.json");

/// Ed25519 public key for the signed hot-patch manifest (raw 32 bytes, hex).
const PUBLIC_KEY_HEX: &str = "d7ba26929e94791ee6b3d6f767a8cf0f475f580f53a382ecbcd92d5d93494bac";

const MAX_ENVELOPE_BYTES: usize = 256 * 1024;
const MAX_CSS_BYTES: usize = 128 * 1024;
const MAX_SELECTOR_GROUPS: usize = 128;
const MAX_SELECTORS_PER_GROUP: usize = 64;
const MAX_KEY_BYTES: usize = 64;
const MAX_SELECTOR_BYTES: usize = 1024;

fn default_schema() -> u32 {
    1
}

/// The signed payload: selector groups consumed by `privacy.js` / `bridge.js`
/// and optional page CSS applied by `hotpatch.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub selectors: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub css: String,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            schema: default_schema(),
            revision: 0,
            selectors: BTreeMap::new(),
            css: String::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for i in (0..b.len()).step_by(2) {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if m.schema != 1 {
        return Err(format!("unsupported manifest schema {}", m.schema));
    }
    if m.css.len() > MAX_CSS_BYTES {
        return Err("manifest CSS exceeds the size limit".into());
    }
    let css_lower = m.css.to_ascii_lowercase();
    if m.css.contains('\0') || css_lower.contains("</style") {
        return Err("manifest CSS contains a forbidden sequence".into());
    }
    if m.selectors.len() > MAX_SELECTOR_GROUPS {
        return Err("manifest has too many selector groups".into());
    }
    for (key, list) in &m.selectors {
        if key.is_empty()
            || key.len() > MAX_KEY_BYTES
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!("invalid selector group key: {key:?}"));
        }
        if list.len() > MAX_SELECTORS_PER_GROUP {
            return Err(format!("selector group {key} has too many entries"));
        }
        for selector in list {
            if selector.is_empty()
                || selector.len() > MAX_SELECTOR_BYTES
                || selector.contains('\0')
                || selector.chars().any(|c| c.is_control())
                || selector.contains(['{', '}', ';'])
                || selector.contains("/*")
                || selector.contains("*/")
            {
                return Err(format!("invalid selector in group {key}"));
            }
        }
    }
    Ok(())
}

/// Verify and parse a signed manifest envelope with an explicit Ed25519 key.
pub fn verify_envelope_with_key(
    public_key: &[u8],
    envelope_json: &str,
) -> Result<Manifest, String> {
    if public_key.len() != 32 {
        return Err("invalid Ed25519 public key length".into());
    }
    if envelope_json.len() > MAX_ENVELOPE_BYTES {
        return Err("manifest envelope exceeds the size limit".into());
    }
    let envelope: Envelope = serde_json::from_str(envelope_json)
        .map_err(|e| format!("invalid manifest envelope: {e}"))?;
    if envelope.payload.len() > MAX_ENVELOPE_BYTES {
        return Err("manifest payload exceeds the size limit".into());
    }
    let signature = decode_hex(envelope.signature.trim())
        .ok_or_else(|| "manifest signature is not valid hex".to_string())?;
    if signature.len() != 64 {
        return Err("manifest signature has the wrong length".into());
    }
    UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(envelope.payload.as_bytes(), &signature)
        .map_err(|_| "manifest signature verification failed".to_string())?;
    let manifest: Manifest = serde_json::from_str(&envelope.payload)
        .map_err(|e| format!("invalid manifest payload: {e}"))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Verify and parse an envelope with the key compiled into the binary.
pub fn verify_envelope(envelope_json: &str) -> Result<Manifest, String> {
    let key = decode_hex(PUBLIC_KEY_HEX)
        .ok_or_else(|| "embedded hot-patch public key is invalid".to_string())?;
    verify_envelope_with_key(&key, envelope_json)
}

/// The manifest shipped inside the binary, used when no newer cached or remote
/// manifest is available.
pub fn fallback_manifest() -> Manifest {
    static FALLBACK: OnceLock<Manifest> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            verify_envelope(FALLBACK_ENVELOPE).expect("embedded hot-patch manifest must verify")
        })
        .clone()
}

static ACTIVE: Mutex<Option<Manifest>> = Mutex::new(None);

fn lock_active() -> std::sync::MutexGuard<'static, Option<Manifest>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The manifest currently in effect for newly created webviews.
pub fn active_manifest() -> Manifest {
    lock_active().clone().unwrap_or_else(fallback_manifest)
}

fn set_active(manifest: Manifest) {
    *lock_active() = Some(manifest);
}

/// JSON literal safe to embed in a JavaScript initialization script.
fn js_json(manifest: &Manifest) -> String {
    let raw = serde_json::to_string(manifest).unwrap_or_else(|_| "{}".into());
    raw.replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Initialization script that exposes `window.__WR_HOTPATCH__` before
/// `hotpatch.js` and the page hooks run.
pub fn init_script() -> String {
    script_for(&active_manifest())
}

/// Same as [`init_script`] for an explicit manifest (tests and live updates).
pub fn script_for(manifest: &Manifest) -> String {
    format!("window.__WR_HOTPATCH__={};", js_json(manifest))
}

fn manifest_url() -> (String, bool) {
    match std::env::var(MANIFEST_URL_ENV)
        .ok()
        .filter(|s| !s.is_empty())
    {
        Some(url) => (url, true),
        None => (MANIFEST_URL.to_string(), false),
    }
}

/// Only this repository's raw GitHub host is accepted unless the explicit test
/// override is set. The signature still has to verify either way.
pub fn url_allowed(url: &str, overridden: bool) -> bool {
    overridden || url.starts_with(MANIFEST_URL_PREFIX)
}

fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(path) = url.strip_prefix("file://") {
        Some(PathBuf::from(path))
    } else if !url.contains("://") {
        Some(PathBuf::from(url))
    } else {
        None
    }
}

fn choose_initial(fallback: Manifest, cached: Option<Manifest>) -> Manifest {
    match cached {
        Some(cached) if cached.revision >= fallback.revision => cached,
        _ => fallback,
    }
}

fn read_envelope_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_ENVELOPE_BYTES as u64 {
        return Err(format!("{}: manifest is too large", path.display()));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn load_cached(path: &Path) -> Option<Manifest> {
    let raw = read_envelope_file(path).ok()?;
    match verify_envelope(&raw) {
        Ok(m) => Some(m),
        Err(e) => {
            crate::dlog::log(&format!("hotpatch: ignoring cached manifest: {e}"));
            None
        }
    }
}

fn fetch_envelope(app: &AppHandle) -> Result<String, String> {
    let (url, overridden) = manifest_url();
    if !url_allowed(&url, overridden) {
        return Err(format!("manifest URL is not allowed: {url}"));
    }
    if let Some(path) = local_path(&url) {
        return read_envelope_file(&path);
    }
    let settings = crate::settings::load(app);
    let proxy = crate::proxy::url_for(&settings)?;
    let mut config = ureq::Agent::config_builder()
        .user_agent(format!(
            "whatRust/{} (+https://github.com/{REPO})",
            env!("CARGO_PKG_VERSION")
        ))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(30)));
    if let Some(proxy) = proxy {
        let proxy = ureq::Proxy::new(proxy.as_str())
            .map_err(|e| format!("invalid proxy for manifest fetch: {e}"))?;
        config = config.proxy(Some(proxy));
    }
    let agent: ureq::Agent = config.build().into();
    let mut response = agent
        .get(&url)
        .call()
        .map_err(|e| format!("manifest fetch failed: {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_ENVELOPE_BYTES as u64)
        .read_to_string()
        .map_err(|e| format!("manifest body read failed: {e}"))
}

fn apply_to_windows(app: &AppHandle, manifest: &Manifest) {
    set_active(manifest.clone());
    let script = format!(
        "window.__whatrustHotpatchApply&&window.__whatrustHotpatchApply({});",
        js_json(manifest)
    );
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        for (label, view) in handle.webviews() {
            if label.starts_with("wa-") {
                let _ = view.eval(script.clone());
            }
        }
    });
}

/// Load the cached/fallback manifest and refresh it from GitHub in the
/// background. Must be called once during setup before account webviews open.
pub fn start(app: &AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let fallback = fallback_manifest();
    let cache_path = app
        .path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(CACHE_FILE));
    let cached = cache_path.as_deref().and_then(load_cached);
    let initial = choose_initial(fallback, cached);
    crate::dlog::log(&format!(
        "hotpatch: active revision {} ({} selector groups, {} CSS bytes)",
        initial.revision,
        initial.selectors.len(),
        initial.css.len()
    ));
    set_active(initial);

    let handle = app.clone();
    std::thread::spawn(move || match fetch_envelope(&handle) {
        Ok(raw) => match verify_envelope(&raw) {
            Ok(fetched) => {
                let current = active_manifest();
                if fetched.revision < current.revision {
                    crate::dlog::log(&format!(
                        "hotpatch: ignoring revision {} older than active {}",
                        fetched.revision, current.revision
                    ));
                    return;
                }
                if fetched == current {
                    crate::dlog::log(&format!(
                        "hotpatch: remote revision {} is current",
                        fetched.revision
                    ));
                    return;
                }
                if let Some(path) = cache_path {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if let Err(e) = jsonfile::write_atomic(&path, raw.as_bytes()) {
                        crate::dlog::log(&format!("hotpatch: cache write failed: {e}"));
                    }
                }
                crate::dlog::log(&format!(
                    "hotpatch: applied remote revision {} ({} selector groups, {} CSS bytes)",
                    fetched.revision,
                    fetched.selectors.len(),
                    fetched.css.len()
                ));
                apply_to_windows(&handle, &fetched);
            }
            Err(e) => crate::dlog::log(&format!(
                "hotpatch: remote manifest rejected, keeping local fallback: {e}"
            )),
        },
        Err(e) => crate::dlog::log(&format!(
            "hotpatch: fetch failed, keeping local fallback: {e}"
        )),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_fallback_verifies_and_carries_baseline_selectors() {
        let m = fallback_manifest();
        assert_eq!(m.schema, 1);
        assert!(m.selectors.contains_key("privacy.chat"));
        assert!(m.selectors.contains_key("attach.button"));
        assert!(m
            .selectors
            .get("privacy.chat")
            .is_some_and(|s| s.iter().any(|x| x == "#main [data-id]")));
    }

    #[test]
    fn tampered_envelope_is_rejected() {
        let tampered = FALLBACK_ENVELOPE.replace("#main [data-id]", "#main [data-evil]");
        assert!(verify_envelope(&tampered).is_err());
        let bad_sig = FALLBACK_ENVELOPE.replace("\"signature\": \"d8", "\"signature\": \"000");
        assert!(verify_envelope(&bad_sig).is_err());
    }

    #[test]
    fn envelope_signed_with_another_key_is_rejected() {
        assert!(verify_envelope_with_key(&[0u8; 32], FALLBACK_ENVELOPE).is_err());
        assert!(verify_envelope_with_key(&[0u8; 31], FALLBACK_ENVELOPE).is_err());
    }

    #[test]
    fn manifest_validation_blocks_dangerous_values() {
        let mut m = Manifest::default();
        m.selectors
            .insert("privacy.chat".into(), vec!["#main [data-id]".into()]);
        assert!(validate_manifest(&m).is_ok());

        let mut bad_key = m.clone();
        bad_key
            .selectors
            .insert("bad key{}".into(), vec!["div".into()]);
        assert!(validate_manifest(&bad_key).is_err());

        let mut bad_selector = m.clone();
        bad_selector
            .selectors
            .insert("privacy.chat".into(), vec!["div} body{display:none".into()]);
        assert!(validate_manifest(&bad_selector).is_err());

        let mut bad_css = m.clone();
        bad_css.css = "</style><script>".into();
        assert!(validate_manifest(&bad_css).is_err());

        let mut bad_schema = m;
        bad_schema.schema = 2;
        assert!(validate_manifest(&bad_schema).is_err());
    }

    #[test]
    fn init_script_escapes_html_and_line_separators() {
        let m = Manifest {
            css: "</style>\u{2028}".into(),
            ..Default::default()
        };
        let script = script_for(&m);
        assert!(script.starts_with("window.__WR_HOTPATCH__="));
        assert!(!script.contains("</style>"));
        assert!(!script.contains('\u{2028}'));
        assert!(script.contains("\\u003c/style\\u003e"));
    }

    #[test]
    fn newer_cache_wins_but_old_cache_does_not_shadow_fallback() {
        let fallback = Manifest {
            revision: 3,
            ..Default::default()
        };
        let older = Manifest {
            revision: 2,
            ..Default::default()
        };
        let newer = Manifest {
            revision: 4,
            ..Default::default()
        };
        assert_eq!(choose_initial(fallback.clone(), Some(older)).revision, 3);
        assert_eq!(choose_initial(fallback, Some(newer)).revision, 4);
        assert_eq!(choose_initial(Manifest::default(), None).revision, 0);
    }

    #[test]
    fn only_repository_raw_urls_are_allowed_without_override() {
        assert!(url_allowed(MANIFEST_URL, false));
        assert!(!url_allowed(
            "https://raw.githubusercontent.com/attacker/whatRust/master/x.json",
            false
        ));
        assert!(url_allowed("http://127.0.0.1:8080/manifest.json", true));
    }

    #[test]
    fn local_file_and_file_url_resolve_to_paths() {
        assert_eq!(
            local_path("/tmp/manifest.json"),
            Some(PathBuf::from("/tmp/manifest.json"))
        );
        assert_eq!(
            local_path("file:///tmp/manifest.json"),
            Some(PathBuf::from("/tmp/manifest.json"))
        );
        assert_eq!(local_path("https://example.com/m.json"), None);
    }
}

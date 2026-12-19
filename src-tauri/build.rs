use std::path::{Path, PathBuf};

fn main() {
    audit_offline_assets();
    // An app permission manifest: every whatRust command gets `allow-<command>` /
    // `deny-<command>` permissions, and the files in `capabilities/` grant each
    // window exactly the commands it uses. Without it no capability could grant
    // a command to the remote WhatsApp page, and Tauri rejects every custom
    // command from a remote origin — which silently killed notifications and
    // the unread badge (issues #3, #32). See src/ipc_acl_tests.rs.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            // WhatsApp page (bridge.js)
            "integration_state",
            "report_integration",
            "report_message_signal",
            "open_app_panel",
            "close_app_panel",
            "detach_account",
            "attach_account",
            "reorder_accounts",
            "notification_diagnostics",
            "test_notification",
            "set_activity_recording",
            "clear_activity_log",
            "open_notification_settings",
            "notify",
            "notification_icon",
            "set_unread",
            "set_connection",
            "set_privacy_blur",
            "dlog",
            "open_download",
            "reveal_download",
            "switcher_accounts",
            "switch_account",
            "zoom_step",
            "paste_clipboard",
            // settings window
            "get_settings",
            "set_settings",
            "clear_web_cache",
            "restart_app",
            "export_backup",
            "import_backup",
            "open_settings",
            "pick_download_dir",
            "pick_notification_sound",
            "choose_app_icon",
            "reset_app_icon",
            "set_account_photo",
            "remove_account_photo",
            "open_contributor",
            "list_accounts",
            "add_account",
            "remove_account",
            "rename_account",
            "set_account_notifications",
            "set_account_snooze",
            "unmute_account",
            "open_account",
            "set_default_account",
            "set_app_lock_password",
            "change_app_lock_password",
            "disable_app_lock",
            "set_app_lock_options",
            "set_biometric_enabled",
            "lock_app",
            "get_update_status",
            "check_for_updates",
            "install_update",
            "restart_to_update",
            "open_release_page",
            // settings window and lock screen
            "get_lock_status",
            // lock screen
            "unlock_password",
            "unlock_biometric",
            "reset_app_lock",
        ]),
    ))
    .expect("failed to run tauri-build");
}

/// Issue #226, item 22: fail the build if the local `settings-ui` ever starts
/// loading a stylesheet, script, font or icon from the network (or references a
/// local asset that is not bundled). `settings-ui` is embedded in the binary and
/// must render identically on air-gapped networks and behind strict firewalls.
fn audit_offline_assets() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../settings-ui");
    let dir = dir
        .canonicalize()
        .expect("settings-ui directory must exist for the offline asset audit");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files = Vec::new();
    collect_ui_files(&dir, &mut files);
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let source = std::fs::read_to_string(&file).expect("read settings-ui asset");
        let result = match ext {
            "html" => audit_html(&file, &source),
            "css" => audit_css(&file, &source),
            _ => Ok(()),
        };
        if let Err(message) = result {
            panic!("offline UI asset audit failed: {message}");
        }
    }
}

fn collect_ui_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read settings-ui directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_ui_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn blank_comments(source: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        rest = &rest[start + open.len()..];
        if let Some(end) = rest.find(close) {
            out.push_str(&" ".repeat(end + close.len()));
            rest = &rest[end + close.len()..];
        } else {
            break;
        }
    }
    out.push_str(rest);
    out
}

fn find_tag_end(source: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, ch) in source[from..].char_indices() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '>' => return Some(from + offset),
            _ => {}
        }
    }
    None
}

fn tag_attrs(mut rest: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start().trim_start_matches('/').trim_start();
        if rest.is_empty() {
            break;
        }
        let Some(eq) = rest.find('=') else {
            break;
        };
        let name = rest[..eq]
            .split_whitespace()
            .last()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut value_rest = rest[eq + 1..].trim_start();
        let value;
        if let Some(quote) = value_rest
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
        {
            value_rest = &value_rest[quote.len_utf8()..];
            let end = value_rest.find(quote).unwrap_or(value_rest.len());
            value = value_rest[..end].to_string();
            value_rest = if end < value_rest.len() {
                &value_rest[end + quote.len_utf8()..]
            } else {
                ""
            };
        } else {
            let end = value_rest
                .find(char::is_whitespace)
                .unwrap_or(value_rest.len());
            value = value_rest[..end].trim_end_matches('/').to_string();
            value_rest = &value_rest[end..];
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
        rest = value_rest;
    }
    attrs
}

fn check_asset_ref(file: &Path, raw: &str) -> Result<(), String> {
    let value = raw.trim();
    if value.is_empty() || value.starts_with('#') || value.starts_with("data:") {
        return Ok(());
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
        || lower.contains("://")
    {
        return Err(format!(
            "external reference {value:?} in {}",
            file.display()
        ));
    }
    if let Some(colon) = value.find(':') {
        let scheme = &value[..colon];
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        {
            return Err(format!(
                "non-bundled URI scheme {value:?} in {}",
                file.display()
            ));
        }
    }
    let clean = value.split(['?', '#']).next().unwrap_or_default();
    let base = file.parent().unwrap_or_else(|| Path::new("."));
    let target = base.join(clean);
    if !target.is_file() {
        return Err(format!(
            "missing local asset {clean:?} referenced by {}",
            file.display()
        ));
    }
    Ok(())
}

fn audit_css(file: &Path, source: &str) -> Result<(), String> {
    let source = blank_comments(source, "/*", "*/");
    let lower = source.to_ascii_lowercase();

    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].find("@import") {
        let start = cursor + offset + "@import".len();
        let rest = source[start..].trim_start();
        if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let value_rest = &rest[quote.len_utf8()..];
            let end = value_rest.find(quote).unwrap_or(value_rest.len());
            check_asset_ref(file, &value_rest[..end])?;
        } else if !rest.to_ascii_lowercase().starts_with("url(") {
            let end = rest
                .find([';', ' ', '\n', '\r', '\t'])
                .unwrap_or(rest.len());
            check_asset_ref(file, &rest[..end])?;
        }
        cursor = start;
    }

    cursor = 0;
    while let Some(offset) = lower[cursor..].find("url(") {
        let open = cursor + offset + "url(".len();
        let rest = &source[open..];
        let mut quote = None;
        let mut end = rest.len();
        for (offset, ch) in rest.char_indices() {
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => {}
                None if ch == '"' || ch == '\'' => quote = Some(ch),
                None if ch == ')' => {
                    end = offset;
                    break;
                }
                _ => {}
            }
        }
        let mut value = rest[..end].trim();
        if let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let inner = &value[quote.len_utf8()..];
            value = inner.strip_suffix(quote).unwrap_or(inner);
        }
        check_asset_ref(file, value)?;
        cursor = open + end;
    }
    Ok(())
}

fn audit_html(file: &Path, source: &str) -> Result<(), String> {
    let source = blank_comments(source, "<!--", "-->");
    let lower = source.to_ascii_lowercase();

    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].find("<style") {
        let start = cursor + offset;
        let Some(gt) = source[start..].find('>') else {
            break;
        };
        let content_start = start + gt + 1;
        let Some(end) = lower[content_start..].find("</style") else {
            break;
        };
        audit_css(file, &source[content_start..content_start + end])?;
        cursor = content_start + end;
    }

    cursor = 0;
    while let Some(offset) = source[cursor..].find('<') {
        let tag_start = cursor + offset;
        let Some(tag_end) = find_tag_end(&source, tag_start + 1) else {
            break;
        };
        let tag = source[tag_start + 1..tag_end].trim_start();
        cursor = tag_end + 1;
        if tag.starts_with('/') || tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        let name_end = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        for (attr, value) in tag_attrs(&tag[name_end..]) {
            let is_resource = matches!(
                (name.as_str(), attr.as_str()),
                ("link", "href")
                    | ("script", "src")
                    | ("img", "src")
                    | ("img", "srcset")
                    | ("source", "src")
                    | ("source", "srcset")
                    | ("video", "src")
                    | ("video", "poster")
                    | ("audio", "src")
                    | ("iframe", "src")
                    | ("embed", "src")
                    | ("object", "data")
                    | ("track", "src")
                    | ("input", "src")
            );
            if !is_resource {
                continue;
            }
            if attr == "srcset" {
                for candidate in value.split(',') {
                    if let Some(url) = candidate.split_whitespace().next() {
                        check_asset_ref(file, url)?;
                    }
                }
            } else {
                check_asset_ref(file, &value)?;
            }
        }
    }
    Ok(())
}

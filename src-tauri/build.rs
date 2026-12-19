use std::fs;
use std::path::{Path, PathBuf};

fn uninitialized_submodules(repo_root: &Path) -> Vec<PathBuf> {
    let gitmodules = repo_root.join(".gitmodules");
    let Ok(contents) = fs::read_to_string(&gitmodules) else {
        return Vec::new();
    };
    println!("cargo:rerun-if-changed={}", gitmodules.display());

    let mut uninitialized = Vec::new();
    for line in contents.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "path" {
            continue;
        }
        let submodule = value.trim().trim_matches('"');
        if submodule.is_empty() {
            continue;
        }
        let dir = repo_root.join(submodule);
        println!("cargo:rerun-if-changed={}", dir.display());
        let initialized = fs::read_dir(&dir)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false);
        if !initialized {
            uninitialized.push(PathBuf::from(submodule));
        }
    }
    uninitialized
}

fn check_submodules() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(repo_root) = manifest_dir.parent() else {
        return;
    };
    for submodule in uninitialized_submodules(repo_root) {
        println!(
            "cargo:warning=Git submodule `{}` is uninitialized or missing. \
             GitHub auto-generated source archives omit submodules; run \
             `git submodule update --init --recursive` from the repository root \
             (or use the full-source archive attached to GitHub Releases).",
            submodule.display()
        );
    }
}

fn main() {
    check_submodules();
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

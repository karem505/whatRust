//! Fixture-based migration tests for the config files users carry across
//! upgrades (issue #227, sub-item 14).
//!
//! The fixtures are anonymized snapshots of the `v0.6.x` and `v0.7.0` on-disk
//! formats. Each test loads them through the same `serde` deserializer the app
//! uses, then checks the migration guarantees:
//!
//! * fields added after `v0.6.x` fall back to their documented defaults,
//! * existing values (including the Argon2id PHC string) survive unchanged,
//! * a save/load cycle is lossless, and
//! * old backups still merge into the current account list.

use crate::accounts::{self, AccountsFile};
use crate::applock::{self, AppLockConfig};
use crate::commands::{merge_backup, Backup, BACKUP_APP};
use crate::settings::Settings;

const V06_ACCOUNTS: &str = include_str!("../tests/fixtures/v0.6.x/accounts.json");
const V06_APP_LOCK: &str = include_str!("../tests/fixtures/v0.6.x/app-lock.json");
const V06_SETTINGS: &str = include_str!("../tests/fixtures/v0.6.x/settings.json");
const V06_BACKUP: &str = include_str!("../tests/fixtures/v0.6.x/whatrust-backup.json");

const V07_ACCOUNTS: &str = include_str!("../tests/fixtures/v0.7.0/accounts.json");
const V07_APP_LOCK: &str = include_str!("../tests/fixtures/v0.7.0/app-lock.json");
const V07_SETTINGS: &str = include_str!("../tests/fixtures/v0.7.0/settings.json");
const V07_BACKUP: &str = include_str!("../tests/fixtures/v0.7.0/whatrust-backup.json");

/// `Argon2id` PHC string for the password `password` with salt `somesalt`.
/// Used by both app-lock fixtures so the tests can prove the hash is not
/// rewritten (or downgraded to Argon2i/Argon2d) during a migration.
const FIXTURE_PASSWORD: &str = "password";

fn roundtrip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
}

#[test]
fn v06_accounts_upgrade_with_defaults_and_roundtrip_losslessly() {
    let file: AccountsFile = serde_json::from_str(V06_ACCOUNTS).unwrap();

    assert_eq!(file.next_seq, 3);
    assert_eq!(file.accounts.len(), 3);
    assert!(file.startup_account.is_none());

    // Fields introduced after v0.6.x must read as the documented defaults.
    let default = &file.accounts[0];
    assert_eq!(default.id, "default");
    assert_eq!(default.store_uuid, None);
    assert!(default.notifications);
    assert_eq!(accounts::startup_account(&file).unwrap().id, "default");

    assert_eq!(file.accounts[1].id, "acct-1");
    assert_eq!(file.accounts[1].name, "Work");
    assert_eq!(file.accounts[1].store_uuid, None);
    assert!(file.accounts[1].notifications);

    assert_eq!(roundtrip(&file), file);
}

#[test]
fn v06_app_lock_keeps_argon2id_hash_and_fills_new_switches() {
    let lock: AppLockConfig = serde_json::from_str(V06_APP_LOCK).unwrap();

    assert!(lock.enabled);
    let phc = lock.password_phc.as_deref().expect("v0.6 lock has a hash");
    assert!(phc.starts_with("$argon2id$v=19$"), "hash must stay Argon2id");
    assert!(applock::verify_password(FIXTURE_PASSWORD, phc));
    assert!(!applock::verify_password("not-the-password", phc));

    // Switches added after v0.6.x fall back to their safe defaults.
    assert!(!lock.biometric_enabled);
    assert!(lock.lock_on_launch);
    assert!(!lock.lock_on_hide);
    assert_eq!(lock.idle_secs, 0);
    assert!(lock.is_active());

    assert_eq!(roundtrip(&lock), lock);
}

#[test]
fn v06_settings_keep_old_values_and_default_new_ones() {
    let settings: Settings = serde_json::from_str(V06_SETTINGS).unwrap();

    assert!(!settings.close_to_tray);
    assert!(settings.start_minimized);
    assert!(settings.autostart);
    assert!(!settings.notifications);
    assert_eq!(settings.zoom, 1.25);
    assert_eq!(settings.language, "pt-BR");
    assert_eq!(settings.download_dir.as_deref(), Some("/home/ana/Downloads"));

    // Preferences added in v0.7.x default without changing the old file.
    assert!(settings.notification_sound);
    assert!(!settings.blur_hotkey_enabled);
    assert_eq!(settings.theme, "system");
    assert_eq!(settings.title_bar, "auto");
    assert_eq!(settings.rendering, "auto");
    assert!(settings.show_unread_counts);
    assert_eq!(settings.sleep_idle_hours, 0);
    assert!(!settings.quiet_hours);
    assert_eq!(settings.quiet_start, "22:00");
    assert_eq!(settings.quiet_end, "08:00");

    let sanitized = settings.clone().sanitized();
    assert_eq!(sanitized, settings);
    assert_eq!(roundtrip(&settings), settings);
}

#[test]
fn v06_backup_merges_into_current_accounts() {
    let backup: Backup = serde_json::from_str(V06_BACKUP).unwrap();
    assert_eq!(backup.app, BACKUP_APP);
    assert_eq!(backup.format, 1);
    assert_eq!(backup.accounts.len(), 2);
    assert_eq!(roundtrip(&backup), backup);

    let stored = Settings {
        download_dir: Some("/local/downloads".into()),
        custom_icon: true,
        notification_sound_file: Some("/local/sound.wav".into()),
        ..Settings::default()
    };
    let mut accounts = AccountsFile::default();

    let (settings, added) = merge_backup(backup, &stored, &mut accounts).unwrap();

    // The v0.6 backup only knew the default account and one extra profile.
    assert_eq!(added, 1);
    assert_eq!(accounts.accounts.len(), 2);
    let mut list = accounts.accounts.clone();
    list.sort_by_key(|a| a.order);
    assert_eq!(
        list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["WhatsApp", "Trabalho"]
    );
    assert_eq!(accounts.startup_account.as_deref(), Some("acct-1"));

    // Preferences come from the backup, machine-specific paths stay local.
    assert_eq!(settings.zoom, 0.85);
    assert_eq!(settings.download_dir.as_deref(), Some("/local/downloads"));
    assert!(settings.custom_icon);
    assert_eq!(
        settings.notification_sound_file.as_deref(),
        Some("/local/sound.wav")
    );
}

#[test]
fn v07_accounts_roundtrip_losslessly() {
    let file: AccountsFile = serde_json::from_str(V07_ACCOUNTS).unwrap();

    assert_eq!(file.next_seq, 3);
    assert_eq!(file.startup_account.as_deref(), Some("acct-1"));
    assert_eq!(file.accounts[0].store_uuid, None);
    assert!(file.accounts[0].notifications);
    assert_eq!(file.accounts[1].store_uuid.unwrap()[6] & 0xF0, 0x40);
    assert!(!file.accounts[1].notifications);
    assert_eq!(file.accounts[2].store_uuid.unwrap()[8] & 0xC0, 0x80);
    assert!(file.accounts[2].notifications);

    assert_eq!(roundtrip(&file), file);
}

#[test]
fn v07_app_lock_roundtrips_losslessly() {
    let lock: AppLockConfig = serde_json::from_str(V07_APP_LOCK).unwrap();

    assert!(lock.is_active());
    assert!(lock.biometric_enabled);
    assert!(lock.lock_on_launch);
    assert!(lock.lock_on_hide);
    assert_eq!(lock.idle_secs, 300);
    assert!(lock.should_lock_when_idle(300));
    assert!(!lock.should_lock_when_idle(299));
    let phc = lock.password_phc.as_deref().unwrap();
    assert!(applock::verify_password(FIXTURE_PASSWORD, phc));

    assert_eq!(roundtrip(&lock), lock);
}

#[test]
fn v07_settings_roundtrip_losslessly() {
    let settings: Settings = serde_json::from_str(V07_SETTINGS).unwrap();

    assert_eq!(settings.zoom, 1.15);
    assert_eq!(settings.language, "pt-BR");
    assert_eq!(settings.theme, "dark");
    assert_eq!(settings.title_bar, "show");
    assert_eq!(settings.rendering, "software");
    assert_eq!(settings.proxy_mode, "socks5");
    assert_eq!(settings.proxy_port, 1080);
    assert_eq!(settings.sleep_idle_hours, 48);
    assert!(settings.quiet_hours);
    assert_eq!(settings.quiet_start, "23:30");
    assert_eq!(settings.quiet_end, "07:15");

    // Every value is already valid, so loading must not rewrite the file.
    let sanitized = settings.clone().sanitized();
    assert_eq!(sanitized, settings);
    assert_eq!(roundtrip(&settings), settings);
}

#[test]
fn v07_backup_roundtrips_and_merges_without_losing_accounts() {
    let backup: Backup = serde_json::from_str(V07_BACKUP).unwrap();
    assert_eq!(backup.app, BACKUP_APP);
    assert_eq!(backup.format, 1);
    assert_eq!(backup.accounts.len(), 3);
    assert_eq!(backup.startup_account.as_deref(), Some("acct-2"));
    assert_eq!(roundtrip(&backup), backup);

    let mut accounts = AccountsFile::default();
    let (settings, added) = merge_backup(backup, &Settings::default(), &mut accounts).unwrap();

    assert_eq!(added, 2);
    assert_eq!(accounts.accounts.len(), 3);
    assert_eq!(accounts.startup_account.as_deref(), Some("acct-2"));
    assert_eq!(settings.zoom, 1.15);
    assert_eq!(settings.language, "pt-BR");
    // Machine-specific paths are intentionally not taken from the backup.
    assert!(settings.download_dir.is_none());
    assert!(!settings.custom_icon);
    assert!(settings.notification_sound_file.is_none());

    assert_eq!(roundtrip(&accounts), accounts);
}

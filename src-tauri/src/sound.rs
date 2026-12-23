//! The sound of a Windows toast: the user's own file, and the volume.
//!
//! The toast XML of an app without package identity can only name one of
//! Windows' `ms-winsoundevent:` sounds, not a file, so a custom sound is played
//! here and the toast goes silent. `MediaPlayer` plays what Windows' media stack
//! can decode (WAV, MP3, M4A/AAC, WMA…), in whatRust's own audio session, so the
//! volume mixer controls it with the app.
//!
//! A toast has no volume either, so below 100% Windows' own notification sound
//! is played here in the same way.

use std::path::Path;

/// Extensions offered by the picker and accepted when saving.
pub const EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "aac", "wma", "flac", "ogg"];

/// Whether `path` is a file the setting can hold.
pub fn usable(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The file to play for a toast: the one in Settings, while sounds are on and
/// it still exists. `None` leaves the sound to Windows.
#[cfg(windows)]
pub fn custom(settings: &crate::settings::Settings) -> Option<String> {
    if !settings.notification_sound {
        return None;
    }
    settings
        .notification_sound_file
        .clone()
        .filter(|f| usable(Path::new(f)))
}

/// Who makes the sound of a toast.
#[cfg(windows)]
#[derive(Debug, PartialEq)]
pub enum ToastSound {
    /// Windows, with its own sound at its own volume.
    Windows,
    /// Nobody.
    Silent,
    /// whatRust, from this file at the volume in Settings.
    File(String),
}

#[cfg(windows)]
pub fn for_toast(settings: &crate::settings::Settings) -> ToastSound {
    toast_sound(settings, imp::do_not_disturb, imp::windows_sound)
}

/// `windows_sound` is the file behind Windows' notification sound: empty when
/// the user chose "(None)" for it, `None` when it cannot be read.
#[cfg(windows)]
fn toast_sound(
    settings: &crate::settings::Settings,
    do_not_disturb: impl Fn() -> bool,
    windows_sound: impl Fn() -> Option<String>,
) -> ToastSound {
    if !settings.notification_sound || settings.notification_volume == 0 {
        return ToastSound::Silent;
    }
    if let Some(file) = custom(settings) {
        return ToastSound::File(file);
    }
    // Windows keeps its toast quiet during Do Not Disturb; a file played here
    // would not be.
    if settings.notification_volume >= 100 || do_not_disturb() {
        return ToastSound::Windows;
    }
    match windows_sound() {
        Some(file) if file.is_empty() => ToastSound::Silent,
        Some(file) if usable(Path::new(&file)) => ToastSound::File(file),
        _ => ToastSound::Windows,
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use windows::{
        core::{w, HSTRING, PWSTR},
        Foundation::Uri,
        Media::{Core::MediaSource, Playback::MediaPlayer},
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ},
        UI::Notifications::{ToastNotificationManager, ToastNotificationMode},
    };

    /// Whether Windows' Do Not Disturb / Focus Assist may be on. `true` where
    /// Windows cannot tell (`NotificationMode` is Windows 11 only): then Windows
    /// keeps making the sound, at its own volume, rather than whatRust playing
    /// one over a toast that Windows may be holding back.
    pub fn do_not_disturb() -> bool {
        match ToastNotificationManager::GetDefault().and_then(|m| m.NotificationMode()) {
            Ok(mode) => mode != ToastNotificationMode::Unrestricted,
            Err(_) => true,
        }
    }

    /// The file set for "Notification" in Windows' Sound control panel.
    pub fn windows_sound() -> Option<String> {
        let mut data = [0u16; 1024];
        let mut size = std::mem::size_of_val(&data) as u32;
        // RRF_RT_REG_SZ also takes a REG_EXPAND_SZ, with its variables expanded.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("AppEvents\\Schemes\\Apps\\.Default\\Notification.Default\\.Current"),
                None,
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
            PWSTR(data.as_mut_ptr()).to_string().ok()
        }
    }

    /// The player of the sound playing now: kept alive until the next one, which
    /// cuts it off, so that a burst of messages does not pile up sounds.
    static PLAYER: Mutex<Option<MediaPlayer>> = Mutex::new(None);

    pub fn play(path: &str, volume: u32) {
        let path = path.to_string();
        // A thread of its own: MediaPlayer wants a WinRT apartment, and the
        // caller may be the UI thread.
        std::thread::spawn(move || {
            let _ = unsafe {
                windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                )
            };
            let started = (|| -> windows::core::Result<MediaPlayer> {
                let url = tauri::Url::from_file_path(&path).map_err(|_| {
                    windows::core::Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32))
                })?;
                let player = MediaPlayer::new()?;
                // Not a media session: no entry in Windows' media controls.
                player.CommandManager()?.SetIsEnabled(false)?;
                player.SetVolume(f64::from(volume.min(100)) / 100.0)?;
                player.SetSource(&MediaSource::CreateFromUri(&Uri::CreateUri(
                    &HSTRING::from(url.as_str()),
                )?)?)?;
                player.Play()?;
                Ok(player)
            })();
            match started {
                Ok(player) => {
                    let previous = crate::lock::guard(&PLAYER).replace(player);
                    if let Some(p) = previous {
                        let _ = p.Close();
                    }
                }
                Err(e) => crate::dlog::log(&format!("notification sound: {e}")),
            }
        });
    }
}

#[cfg(windows)]
pub use imp::play;

#[cfg(not(windows))]
pub fn play(_path: &str, _volume: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("whatrust-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, b"").unwrap();
        path
    }

    #[test]
    fn usable_takes_audio_files_only() {
        assert!(usable(&file("alert.wav")));
        assert!(usable(&file("alert.M4A")));
        assert!(!usable(&file("alert.txt")));
        assert!(!usable(&file("alert")));
        assert!(!usable(Path::new("Z:/does/not/exist.wav")));
        // A folder named like a sound file is not one.
        let dir =
            std::env::temp_dir().join(format!("whatrust-sound-dir-{}.mp3", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!usable(&dir));
    }

    #[cfg(windows)]
    #[test]
    fn custom_needs_sounds_on_and_the_file_present() {
        let wav = file("custom.wav").to_string_lossy().into_owned();
        let mut s = crate::settings::Settings::default();
        assert_eq!(custom(&s), None);
        s.notification_sound_file = Some(wav.clone());
        assert_eq!(custom(&s), Some(wav.clone()));
        s.notification_sound = false;
        assert_eq!(custom(&s), None);
        s.notification_sound = true;
        s.notification_sound_file = Some("Z:/gone/away.wav".into());
        assert_eq!(custom(&s), None);
    }

    #[cfg(windows)]
    #[test]
    fn toast_sound_follows_the_switch_and_the_volume() {
        let wav = file("windows.wav").to_string_lossy().into_owned();
        let with = |s: &crate::settings::Settings, dnd: bool, sound: Option<&str>| {
            toast_sound(s, || dnd, || sound.map(str::to_string))
        };
        let mut s = crate::settings::Settings::default();
        assert_eq!(with(&s, false, Some(&wav)), ToastSound::Windows);

        s.notification_volume = 30;
        assert_eq!(with(&s, false, Some(&wav)), ToastSound::File(wav.clone()));
        assert_eq!(with(&s, true, Some(&wav)), ToastSound::Windows);
        assert_eq!(with(&s, false, Some("")), ToastSound::Silent);
        assert_eq!(with(&s, false, None), ToastSound::Windows);
        assert_eq!(with(&s, false, Some("Z:/gone.wav")), ToastSound::Windows);

        let own = file("own.wav").to_string_lossy().into_owned();
        s.notification_sound_file = Some(own.clone());
        assert_eq!(with(&s, false, Some(&wav)), ToastSound::File(own));

        s.notification_volume = 0;
        assert_eq!(with(&s, false, Some(&wav)), ToastSound::Silent);
        s.notification_volume = 30;
        s.notification_sound = false;
        assert_eq!(with(&s, false, Some(&wav)), ToastSound::Silent);
    }
}

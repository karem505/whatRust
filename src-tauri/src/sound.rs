//! A notification sound of the user's own (Windows).
//!
//! The toast XML of an app without package identity can only name one of
//! Windows' `ms-winsoundevent:` sounds, not a file, so a custom sound is played
//! here and the toast goes silent. `MediaPlayer` plays what Windows' media stack
//! can decode (WAV, MP3, M4A/AAC, WMA…), in whatRust's own audio session, so the
//! volume mixer controls it with the app.

use std::io::Read;
use std::path::Path;

/// Extensions offered by the picker and accepted when saving.
pub const EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "aac", "wma", "flac", "ogg"];

/// Whether `path` is a file the setting can hold: it exists, has one of the
/// supported extensions, and (when non-empty) contains audio data.
pub fn usable(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        && has_audio_data(path)
}

/// Whether the file holds audio data. A file with no content is accepted
/// (nothing to disprove); a file with content that is not a recognized
/// audio format is not one.
fn has_audio_data(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    let Ok(n) = file.read(&mut head) else {
        return false;
    };
    looks_like_audio(&head[..n])
}

/// The audio signatures the supported containers start with: RIFF/WAVE and
/// RIFF/AVI (WAV, WMA), fLaC (FLAC), OggS (OGG), ID3 or an MP3/ADTS sync
/// frame (MP3, AAC), and `ftyp` (M4A and other MP4-family files).
fn looks_like_audio(head: &[u8]) -> bool {
    if head.is_empty() {
        return true;
    }
    if head.len() >= 4 {
        if &head[..4] == b"RIFF" {
            return head.len() >= 12 && (&head[8..12] == b"WAVE" || &head[8..12] == b"AVI ");
        }
        if &head[..4] == b"fLaC" || &head[..4] == b"OggS" || &head[..4] == b"ID3" {
            return true;
        }
        if head.len() >= 8 && &head[4..8] == b"ftyp" {
            return true;
        }
    }
    match (head.first().copied(), head.get(1).copied()) {
        (Some(0xFF), Some(b)) => (b & 0xE0) == 0xE0 || (b & 0xF0) == 0xF0,
        _ => false,
    }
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

#[cfg(windows)]
mod imp {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use windows::{
        core::HSTRING,
        Foundation::{TypedEventHandler, Uri},
        Media::{
            Core::MediaSource,
            Playback::{MediaPlayer, MediaPlayerFailedEventArgs},
        },
        Win32::{
            System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_ICONASTERISK,
        },
    };

    /// The player of the sound playing now: kept alive until the next one, which
    /// cuts it off, so that a burst of messages does not pile up sounds.
    static PLAYER: Mutex<Option<MediaPlayer>> = Mutex::new(None);

    fn fallback(reason: &str) {
        crate::dlog::log(&format!(
            "notification sound: {reason}; using the system notification chime"
        ));
        let _ = unsafe { MessageBeep(MB_ICONASTERISK) };
    }

    pub fn play(path: &str) {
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
            let failed = Arc::new(AtomicBool::new(false));
            let started = (|| -> windows::core::Result<MediaPlayer> {
                let url = tauri::Url::from_file_path(&path).map_err(|_| {
                    windows::core::Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32))
                })?;
                let player = MediaPlayer::new()?;
                // Not a media session: no entry in Windows' media controls.
                player.CommandManager()?.SetIsEnabled(false)?;
                // A corrupt or undecodable file may fail after Play returns, so
                // listen for that too and fall back to Windows' own chime.
                let failed_event = failed.clone();
                player.MediaFailed(
                    &TypedEventHandler::<MediaPlayer, MediaPlayerFailedEventArgs>::new(
                        move |_, _| {
                            if !failed_event.swap(true, Ordering::SeqCst) {
                                fallback("the chosen file could not be decoded");
                            }
                            Ok(())
                        },
                    ),
                )?;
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
                Err(e) => {
                    if !failed.swap(true, Ordering::SeqCst) {
                        fallback(&e.to_string());
                    }
                }
            }
        });
    }
}

#[cfg(windows)]
pub use imp::play;

#[cfg(not(windows))]
pub fn play(_path: &str) {}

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

    fn content_file(name: &str, data: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("whatrust-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    #[test]
    fn usable_rejects_files_that_are_not_audio() {
        // A file with a supported extension but no audio data is not one.
        assert!(!usable(&content_file("fake.wav", b"definitely not audio")));
        // Real headers are accepted, whatever the extension list says.
        assert!(usable(&content_file(
            "real.wav",
            b"RIFF\x24\x00\x00\x00WAVEfmt "
        )));
        assert!(usable(&content_file("real.mp3", b"\xff\xfb\x90")));
        assert!(usable(&content_file("real.ogg", b"OggS")));
        assert!(usable(&content_file("real.flac", b"fLaC")));
        assert!(usable(&content_file(
            "real.m4a",
            b"\x00\x00\x00\x20ftypmp42"
        )));
        assert!(usable(&content_file(
            "real.wma",
            b"RIFF\x24\x00\x00\x00AVI "
        )));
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
}

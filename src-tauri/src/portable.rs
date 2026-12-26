//! Windows portable packages opt in with a marker beside the executable.
#[cfg(windows)]
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[cfg(windows)]
static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn active() -> bool {
    #[cfg(windows)]
    {
        DATA.get().is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
pub fn root() -> Option<&'static Path> {
    DATA.get().map(PathBuf::as_path)
}

#[cfg(windows)]
fn check_entry(path: &Path, directory: bool) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    // Reject junctions as well as symlinks before writing or resetting a store.
    const REPARSE_POINT: u32 = 0x400;
    let valid = if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    };
    if meta.file_attributes() & REPARSE_POINT != 0 || !valid {
        return Err(io::Error::other(format!(
            "Invalid entry: {}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(windows)]
pub fn check_optional_dir(path: &Path) -> io::Result<()> {
    match check_entry(path, true) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
fn prepare(exe: &Path) -> io::Result<Option<PathBuf>> {
    match check_entry(&exe.with_file_name("portable.flag"), false) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    }
    let data = exe.with_file_name("Data");
    for name in [
        "",
        "Config",
        "Logs",
        "WebView2",
        "Cache",
        "WebView2/profiles",
        "WebView2/management",
    ] {
        let dir = if name.is_empty() {
            data.clone()
        } else {
            data.join(name)
        };
        match fs::create_dir(&dir) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            result => result?,
        }
        check_entry(&dir, true)?;
        let probe = dir.join(format!(".write-test-{}", std::process::id()));
        drop(
            fs::File::create_new(&probe)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?,
        );
        fs::remove_file(probe)?;
    }
    for subdir in [
        "Cache/whatrust-downloads",
        "Cache/notification-icons",
        "Config/account-photos",
    ] {
        check_optional_dir(&data.join(subdir))?;
    }
    Ok(Some(data))
}

// Set before the single-instance plugin, the window-state plugin or any webview.
// Keep the reset target (data) separate from settings, logs and the executable.
#[cfg(windows)]
fn configure(config: &mut tauri::Config, data: &Path) -> io::Result<()> {
    use sha2::{Digest, Sha256};
    use std::os::windows::ffi::OsStrExt;
    use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};

    let mut hash = Sha256::new();
    for unit in data.canonicalize()?.as_os_str().encode_wide() {
        hash.update(unit.to_le_bytes());
    }
    config
        .identifier
        .push_str(&format!(".portable.{:x}", hash.finalize()));
    let web = data.join("WebView2");
    config.app.app_directories_override =
        Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
            config: Some(data.join("Config")),
            data: Some(web.clone()),
            local_data: Some(web.join("management")),
            cache: Some(data.join("Cache")),
            log: Some(data.join("Logs")),
        }));
    Ok(())
}

#[cfg(windows)]
pub fn init(config: &mut tauri::Config) -> io::Result<()> {
    if let Some(data) = prepare(&std::env::current_exe()?)? {
        // A process-wide WebView2 override would merge every account into one store.
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some_and(|s| !s.is_empty()) {
            return Err(io::Error::other("WEBVIEW2_USER_DATA_FOLDER"));
        }
        configure(config, &data)?;
        DATA.set(data).expect("portable mode initialized twice");
    }
    Ok(())
}

#[cfg(windows)]
pub fn startup_error(error: io::Error) -> ! {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let message = crate::i18n::tr("Não foi possível iniciar o whatRust portátil. Verifique a pasta Data e as permissões de gravação.");
    let text = HSTRING::from(format!("{message}\n\n{error}"));
    // No Tauri window here: even the error path must not open the installed profile.
    unsafe {
        let _ = MessageBoxW(None, &text, w!("whatRust"), MB_ICONERROR | MB_OK);
    }
    std::process::exit(1)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn portable_follows_exe_and_never_falls_back_on_error() {
        let dir = std::env::temp_dir().join(format!("wr portable 测试 {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("whatRust.exe");
        let flag = dir.join("portable.flag");
        let data = dir.join("Data");
        assert_eq!(prepare(&exe).unwrap(), None);
        assert!(!data.exists());
        fs::write(&flag, b"").unwrap();
        assert_eq!(prepare(&exe).unwrap().as_ref(), Some(&data));
        let mut config = tauri::Config::default();
        configure(&mut config, &data).unwrap();
        let original_id = config.identifier;
        let tauri::utils::config::AppDirectoriesOverride::Directories(paths) =
            config.app.app_directories_override.unwrap()
        else {
            panic!("expected separate directories")
        };
        assert_eq!(paths.config, Some(data.join("Config")));
        assert_eq!(paths.data, Some(data.join("WebView2")));
        assert_eq!(paths.local_data, Some(data.join("WebView2/management")));
        assert_eq!(paths.cache, Some(data.join("Cache")));
        assert_eq!(paths.log, Some(data.join("Logs")));
        for name in ["Config", "Logs", "WebView2", "Cache"] {
            assert!(data.join(name).is_dir());
        }
        fs::write(data.join("Config/settings.json"), b"{}").unwrap();
        let moved = dir.with_extension("moved");
        fs::rename(&dir, &moved).unwrap();
        let data = prepare(&moved.join("whatRust.exe")).unwrap().unwrap();
        assert_eq!(data, moved.join("Data"));
        let mut config = tauri::Config::default();
        configure(&mut config, &data).unwrap();
        assert_ne!(config.identifier, original_id);
        assert_eq!(fs::read(data.join("Config/settings.json")).unwrap(), b"{}");
        let staging = data.join("Cache/whatrust-downloads");
        fs::write(&staging, b"not a staging directory").unwrap();
        assert!(prepare(&moved.join("whatRust.exe")).is_err());
        assert_eq!(fs::read(&staging).unwrap(), b"not a staging directory");
        fs::remove_dir_all(&data).unwrap();
        fs::write(&data, b"not a directory").unwrap();
        assert!(prepare(&moved.join("whatRust.exe")).is_err());
        assert_eq!(fs::read(&data).unwrap(), b"not a directory");
        fs::remove_file(moved.join("portable.flag")).unwrap();
        fs::create_dir(moved.join("portable.flag")).unwrap();
        assert!(prepare(&moved.join("whatRust.exe")).is_err());
        fs::remove_dir_all(moved).unwrap();
    }
}

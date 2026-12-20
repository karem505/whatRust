//! Encrypted-at-rest profile data for App Lock.
//!
//! The password/biometric lock is only a UI gate; without this, the IndexedDB
//! and session files under Tauri's app-data directory stay readable on disk.
//! When App Lock is enabled a random 256-bit key is kept in the OS native
//! keyring (Secret Service / Credential Manager / Keychain via `keyring-rs`),
//! and every file in the app-data directory is sealed with AES-256-GCM in
//! bounded chunks (so large WebView caches do not need to fit in RAM at once)
//! whenever the app exits. On the next launch the data is unsealed before any
//! WebView opens, using the key from the keyring.
//!
//! File format: the 8-byte magic header `WRVLT001`, followed by repeated
//! `u32` little-endian ciphertext lengths and AES-256-GCM ciphertexts (which
//! include the 16-byte tag). The chunk counter is the nonce. A per-file magic
//! check makes sealing/unsealing idempotent and lets a partially sealed profile
//! still be recovered; a directory-level marker records that the tree is
//! sealed and must be unsealed before the app opens it.

use crate::i18n::tr;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

const KEY_USER: &str = "at-rest-profile-key";
const MAGIC: &[u8; 8] = b"WRVLT001";
const CHUNK: usize = 1024 * 1024;
const TAG_LEN: usize = 16;
const MARKER: &str = ".whatrust-at-rest";
const TMP_SUFFIX: &str = ".atrest.tmp";

/// Last key read/created in this process. Lets exit sealing still work if the
/// desktop keyring service has already gone away during shutdown.
static KEY_CACHE: Mutex<Option<([u8; 32], String)>> = Mutex::new(None);

fn cached_key(service: &str) -> Option<[u8; 32]> {
    crate::lock::guard(&KEY_CACHE)
        .as_ref()
        .filter(|(_, svc)| svc == service)
        .map(|(key, _)| *key)
}

fn cache_key(service: &str, key: [u8; 32]) {
    *crate::lock::guard(&KEY_CACHE) = Some((key, service.to_string()));
}

fn clear_cached_key() {
    *crate::lock::guard(&KEY_CACHE) = None;
}

fn keyring_entry(service: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, KEY_USER).map_err(|e| {
        crate::dlog::log(&format!("atrest: keyring entry failed: {e}"));
        tr("Não foi possível acessar o chaveiro do sistema para proteger os dados locais.")
            .into_owned()
    })
}

fn load_keyring_key(service: &str) -> Result<Option<[u8; 32]>, String> {
    let entry = keyring_entry(service)?;
    match entry.get_secret() {
        Ok(bytes) => {
            let key: [u8; 32] = bytes.try_into().map_err(|_| {
                tr("Não foi possível acessar o chaveiro do sistema para proteger os dados locais.")
                    .into_owned()
            })?;
            cache_key(service, key);
            Ok(Some(key))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => {
            crate::dlog::log(&format!("atrest: keyring read failed: {e}"));
            Err(
                tr("Não foi possível acessar o chaveiro do sistema para proteger os dados locais.")
                    .into_owned(),
            )
        }
    }
}

fn random_key() -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    SystemRandom::new().fill(&mut key).map_err(|_| {
        tr("Não foi possível acessar o chaveiro do sistema para proteger os dados locais.")
            .into_owned()
    })?;
    Ok(key)
}

fn ensure_key(service: &str) -> Result<[u8; 32], String> {
    if let Some(key) = cached_key(service) {
        return Ok(key);
    }
    if let Some(key) = load_keyring_key(service)? {
        return Ok(key);
    }
    let key = random_key()?;
    let entry = keyring_entry(service)?;
    entry.set_secret(&key).map_err(|e| {
        crate::dlog::log(&format!("atrest: keyring write failed: {e}"));
        tr("Não foi possível acessar o chaveiro do sistema para proteger os dados locais.")
            .into_owned()
    })?;
    cache_key(service, key);
    Ok(key)
}

fn service(app: &tauri::AppHandle) -> String {
    app.config().identifier.clone()
}

/// Prepare at-rest encryption when App Lock is enabled: ensure the random data
/// key exists in the OS keyring (creating and storing it on first use).
pub fn enable_for_app(app: &tauri::AppHandle) -> Result<(), String> {
    ensure_key(&service(app)).map(|_| ())
}

/// Turn at-rest encryption off once App Lock is disabled. If a sealed tree is
/// still present, unseal it before dropping the key so no data is stranded.
pub fn disable_for_app(app: &tauri::AppHandle) -> Result<(), String> {
    let svc = service(app);
    if let Ok(root) = app.path().app_data_dir() {
        if is_sealed(&root) {
            let key = load_keyring_key(&svc)?.ok_or_else(|| {
                tr("A chave de criptografia dos dados locais não foi encontrada no chaveiro do sistema.")
                    .into_owned()
            })?;
            unseal_dir(&root, &key).map_err(|e| {
                crate::dlog::log(&format!("atrest: unseal on disable failed: {e}"));
                tr("Não foi possível descriptografar os dados locais.").into_owned()
            })?;
        }
    }
    forget_key(&svc);
    Ok(())
}

/// Drop the key from the OS keyring and process memory (factory reset / lock
/// disabled). Missing entries are fine.
pub fn forget_key(service: &str) {
    if let Ok(entry) = keyring::Entry::new(service, KEY_USER) {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => crate::dlog::log(&format!("atrest: keyring delete failed: {e}")),
        }
    }
    clear_cached_key();
}

/// Remove the key for an app handle (factory reset paths).
pub fn forget_for_app(app: &tauri::AppHandle) {
    forget_key(&service(app));
}

/// Seal the app-data directory on exit when App Lock is active. Best effort:
/// any failure is logged and plaintext is left in place rather than corrupting
/// or deleting user data.
pub fn seal_on_exit(app: &tauri::AppHandle) {
    if !crate::applock::load(app).is_active() {
        return;
    }
    let Ok(root) = app.path().app_data_dir() else {
        return;
    };
    let svc = service(app);
    match ensure_key(&svc) {
        Ok(key) => match seal_dir(&root, &key) {
            Ok(n) => crate::dlog::log(&format!("atrest: sealed {n} data files")),
            Err(e) => crate::dlog::log(&format!("atrest: seal failed: {e}")),
        },
        Err(e) => crate::dlog::log(&format!("atrest: no key to seal on exit: {e}")),
    }
}

/// Unseal the app-data directory at startup, before any WebView opens. If the
/// tree is sealed but the key cannot be read, startup fails rather than letting
/// the app run against a half-encrypted profile.
pub fn unseal_on_startup(app: &tauri::AppHandle) -> Result<(), String> {
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?;
    if !is_sealed(&root) {
        if crate::applock::load(app).is_active() {
            // Older installs enabled App Lock before at-rest encryption existed:
            // create the key now so the next exit can seal their data.
            if let Err(e) = ensure_key(&service(app)) {
                crate::dlog::log(&format!("atrest: key setup skipped: {e}"));
            }
        }
        return Ok(());
    }
    let svc = service(app);
    let key = load_keyring_key(&svc)?.ok_or_else(|| {
        tr("A chave de criptografia dos dados locais não foi encontrada no chaveiro do sistema.")
            .into_owned()
    })?;
    let n = unseal_dir(&root, &key).map_err(|e| {
        crate::dlog::log(&format!("atrest: unseal failed: {e}"));
        tr("Não foi possível descriptografar os dados locais.").into_owned()
    })?;
    crate::dlog::log(&format!("atrest: unsealed {n} data files"));
    Ok(())
}

fn marker_path(root: &Path) -> PathBuf {
    root.join(MARKER)
}

pub fn is_sealed(root: &Path) -> bool {
    marker_path(root).is_file()
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.file_name().unwrap_or_default().to_owned();
    name.push(TMP_SUFFIX);
    path.with_file_name(name)
}

fn is_internal_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == MARKER || n.ends_with(TMP_SUFFIX))
}

fn make_key(key: &[u8; 32]) -> io::Result<LessSafeKey> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid data key"))
}

fn chunk_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..8].copy_from_slice(&counter.to_le_bytes());
    nonce
}

fn write_atomic(tmp: &Path, target: &Path, perms: fs::Permissions) -> io::Result<()> {
    fs::set_permissions(tmp, perms)?;
    fs::rename(tmp, target)
}

fn encrypt_file(path: &Path, key: &LessSafeKey) -> io::Result<bool> {
    let meta = fs::metadata(path)?;
    let mut reader = BufReader::new(File::open(path)?);
    let mut head = [0u8; 8];
    let mut got = 0;
    while got < head.len() {
        match reader.read(&mut head[got..])? {
            0 => break,
            n => got += n,
        }
    }
    if got == head.len() && &head == MAGIC {
        return Ok(false);
    }
    reader.seek(SeekFrom::Start(0))?;

    let tmp = temp_path(path);
    let result = (|| {
        let mut writer = BufWriter::new(File::create(&tmp)?);
        writer.write_all(MAGIC)?;
        let mut buf = vec![0u8; CHUNK];
        let mut counter = 0u64;
        loop {
            let mut filled = 0;
            while filled < buf.len() {
                match reader.read(&mut buf[filled..])? {
                    0 => break,
                    n => filled += n,
                }
            }
            if filled == 0 {
                break;
            }
            let mut in_out = buf[..filled].to_vec();
            key.seal_in_place_append_tag(
                Nonce::assume_unique_for_key(chunk_nonce(counter)),
                Aad::from(&MAGIC[..]),
                &mut in_out,
            )
            .map_err(|_| io::Error::other("encryption failed"))?;
            let len = u32::try_from(in_out.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "chunk too large"))?;
            writer.write_all(&len.to_le_bytes())?;
            writer.write_all(&in_out)?;
            counter += 1;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        write_atomic(&tmp, path, meta.permissions())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|_| true)
}

fn decrypt_file(path: &Path, key: &LessSafeKey) -> io::Result<bool> {
    let meta = fs::metadata(path)?;
    let mut reader = BufReader::new(File::open(path)?);
    let mut head = [0u8; 8];
    if reader.read_exact(&mut head).is_err() || &head != MAGIC {
        return Ok(false);
    }

    let tmp = temp_path(path);
    let result = (|| {
        let mut writer = BufWriter::new(File::create(&tmp)?);
        let mut counter = 0u64;
        loop {
            let mut len_bytes = [0u8; 4];
            match reader.read(&mut len_bytes[..1])? {
                0 => break,
                _ => reader.read_exact(&mut len_bytes[1..])?,
            }
            let len = u32::from_le_bytes(len_bytes) as usize;
            if !(TAG_LEN + 1..=CHUNK + TAG_LEN).contains(&len) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid encrypted chunk length",
                ));
            }
            let mut buf = vec![0u8; len];
            reader.read_exact(&mut buf)?;
            let plain = key
                .open_in_place(
                    Nonce::assume_unique_for_key(chunk_nonce(counter)),
                    Aad::from(&MAGIC[..]),
                    &mut buf,
                )
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "decryption failed"))?;
            writer.write_all(plain)?;
            counter += 1;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        write_atomic(&tmp, path, meta.permissions())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|_| true)
}

fn walk(root: &Path, visit: &mut impl FnMut(&Path) -> io::Result<bool>) -> io::Result<usize> {
    let mut changed = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if is_internal_file(&path) {
                continue;
            }
            let ty = entry.file_type()?;
            if ty.is_dir() {
                stack.push(path);
            } else if ty.is_file() && visit(&path)? {
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// Encrypt every regular file under `root` in place (AES-256-GCM, chunked).
/// Already-sealed files are skipped, so retrying after an interruption is safe.
pub fn seal_dir(root: &Path, key: &[u8; 32]) -> io::Result<usize> {
    if !root.is_dir() {
        return Ok(0);
    }
    // Mark before touching files: a crash mid-way still triggers unsealing on
    // the next start (unseal skips plaintext files and handles the mix).
    fs::write(marker_path(root), b"1\n")?;
    let key = make_key(key)?;
    walk(root, &mut |path| encrypt_file(path, &key))
}

/// Decrypt every sealed file under `root` and remove the sealed marker.
/// Plaintext files (and files from an older app) are left untouched.
pub fn unseal_dir(root: &Path, key: &[u8; 32]) -> io::Result<usize> {
    if !root.is_dir() {
        return Ok(0);
    }
    let key = make_key(key)?;
    let changed = walk(root, &mut |path| decrypt_file(path, &key))?;
    match fs::remove_file(marker_path(root)) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whatrust-atrest-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_key(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[test]
    fn roundtrip_nested_files_and_empty_file() {
        let root = scratch("roundtrip");
        fs::create_dir_all(root.join("profiles/acct-1/IndexedDB")).unwrap();
        let empty = root.join("empty");
        let nested = root.join("profiles/acct-1/IndexedDB/data.ldb");
        fs::write(&empty, b"").unwrap();
        fs::write(&nested, vec![7u8; CHUNK + 123]).unwrap();

        let key = test_key(0x42);
        let sealed = seal_dir(&root, &key).unwrap();
        assert_eq!(sealed, 2);
        assert!(is_sealed(&root));
        assert_ne!(&fs::read(&nested).unwrap()[..8], b"");
        assert_eq!(&fs::read(&nested).unwrap()[..8], MAGIC);
        assert_eq!(seal_dir(&root, &key).unwrap(), 0, "sealing is idempotent");

        assert_eq!(unseal_dir(&root, &key).unwrap(), 2);
        assert!(!is_sealed(&root));
        assert_eq!(fs::read(&empty).unwrap(), b"");
        assert_eq!(fs::read(&nested).unwrap(), vec![7u8; CHUNK + 123]);
        assert_eq!(unseal_dir(&root, &key).unwrap(), 0);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn wrong_key_cannot_decrypt() {
        let root = scratch("wrong-key");
        let file = root.join("session");
        fs::write(&file, b"secret session bytes").unwrap();
        seal_dir(&root, &test_key(1)).unwrap();
        assert!(unseal_dir(&root, &test_key(2)).is_err());
        // The original sealed file is still intact after a failed attempt.
        assert_eq!(&fs::read(&file).unwrap()[..8], MAGIC);
        assert!(is_sealed(&root));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn mixed_tree_recovers_after_partial_seal() {
        let root = scratch("partial");
        fs::write(root.join("a"), b"alpha").unwrap();
        fs::write(root.join("b"), b"beta").unwrap();
        let key = test_key(9);
        seal_dir(&root, &key).unwrap();
        // Simulate a file that was never sealed (or added afterwards).
        fs::write(root.join("c"), b"plain").unwrap();
        assert_eq!(unseal_dir(&root, &key).unwrap(), 2);
        assert_eq!(fs::read(root.join("a")).unwrap(), b"alpha");
        assert_eq!(fs::read(root.join("b")).unwrap(), b"beta");
        assert_eq!(fs::read(root.join("c")).unwrap(), b"plain");
        fs::remove_dir_all(&root).unwrap();
    }
}

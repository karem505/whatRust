//! Download feedback (issue #21): when a download finishes, the WhatsApp window
//! shows a small toast with the file name and **Open** / **Show in folder**
//! buttons — the browser pattern — or says that the download failed.
//!
//! The page never learns where a file was saved. Each finished download gets a
//! session-local id; the toast's buttons send that id back (`open_download` /
//! `reveal_download`), and only paths recorded here can be opened. A file type
//! that runs code when opened (installers, scripts, executables) is never
//! opened, only shown in its folder: the page could press "Open" by itself, and a
//! file someone sent in a chat must not be one call away from running.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub struct Downloads(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    next_id: u64,
    finished: HashMap<u64, PathBuf>,
    /// Destination chosen at request time, by URL. macOS reports no path when a
    /// download finishes, so the toast needs the one we picked.
    requested: HashMap<String, PathBuf>,
    /// Windows staged destination by URL (issue #151): avoids relying solely on
    /// engine-reported path string matching when a download finishes.
    #[cfg(any(windows, test))]
    staged: HashMap<String, PathBuf>,
}

/// How many finished downloads stay openable from their toast.
const KEEP: usize = 200;

impl Downloads {
    #[cfg(any(not(windows), test))]
    pub fn requested(&self, url: &str, destination: &Path) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.requested.len() >= KEEP {
            inner.requested.clear();
        }
        inner
            .requested
            .insert(url.to_string(), destination.to_path_buf());
    }

    #[cfg(any(windows, test))]
    pub fn requested_staged(&self, url: &str, destination: &Path) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.requested.len() >= KEEP {
            inner.requested.clear();
        }
        if inner.staged.len() >= KEEP {
            inner.staged.clear();
        }
        inner
            .requested
            .insert(url.to_string(), destination.to_path_buf());
        inner
            .staged
            .insert(url.to_string(), destination.to_path_buf());
    }

    /// Resolve a staged Windows download when `Finished` fires: accepts either an
    /// engine-reported path inside [`staging_dir`] or the destination recorded by
    /// [`requested_staged`] for `url` (so short/long path or case differences from
    /// WebView2 never bypass the Save As dialog).
    #[cfg(any(windows, test))]
    pub fn take_staged(&self, url: &str, reported: Option<&Path>) -> Option<PathBuf> {
        let tracked = {
            let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
            inner.staged.remove(url)
        };
        if let Some(p) = reported.filter(|p| is_staged(p)) {
            return Some(p.to_path_buf());
        }
        if let Some(tracked) = tracked {
            if let Some(p) = reported.filter(|p| p.exists()) {
                return Some(p.to_path_buf());
            }
            return Some(tracked);
        }
        None
    }

    /// The destination recorded when the download was requested, if it has not
    /// finished yet. macOS reports no path on finish, so this is the only way to
    /// find the file for auto-extraction (issue #160).
    pub fn requested_path(&self, url: &str) -> Option<PathBuf> {
        let inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.requested.get(url).cloned()
    }

    /// Record a finished download and return its id. `path` is what the engine
    /// reported; without it, the destination chosen at request time is used.
    pub fn finished(&self, url: &str, path: Option<PathBuf>) -> Option<(u64, PathBuf)> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let requested = inner.requested.remove(url);
        let path = path.or(requested)?;
        let path = add_sniffed_extension(path);
        inner.next_id += 1;
        let id = inner.next_id;
        if inner.finished.len() >= KEEP {
            if let Some(oldest) = inner.finished.keys().min().copied() {
                inner.finished.remove(&oldest);
            }
        }
        inner.finished.insert(id, path.clone());
        Some((id, path))
    }

    pub fn failed(&self, url: &str) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.requested.remove(url);
        #[cfg(any(windows, test))]
        inner.staged.remove(url);
    }

    pub fn path(&self, id: u64) -> Option<PathBuf> {
        let inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.finished.get(&id).cloned()
    }
}

/// Extensions that are opened directly. Anything else (programs, scripts,
/// macro-enabled Office files, HTML/SVG, shortcuts, disk images, unknown types)
/// is shown in its folder instead, where the user can still choose to run it.
/// An allowlist, so a type nobody thought of fails safe.
const SAFE_TO_OPEN: &[&str] = &[
    // documents
    "pdf", "txt", "md", "csv", "rtf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods",
    "odp", "vcf", // images
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tif", "tiff",
    // audio
    "mp3", "m4a", "aac", "ogg", "oga", "opus", "wav", "flac", "amr", // video
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "3gp", // archives
    "zip", "7z", "rar", "gz", "tar",
];

/// Whether "Open" must be replaced by "Show in folder" for this file.
pub fn is_risky(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return true;
    };
    let ext = ext.to_ascii_lowercase();
    !SAFE_TO_OPEN.contains(&ext.as_str())
}

/// Whether this download is a `.zip` archive (issue #160).
pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// The page call that shows the toast. Only the file *name* goes to the page.
pub fn toast_js(done: Option<(u64, &Path)>) -> String {
    let payload = match done {
        Some((id, path)) => serde_json::json!({
            "ok": true,
            "id": id,
            "name": path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "download".into()),
            "canOpen": !is_risky(path),
        }),
        None => serde_json::json!({ "ok": false }),
    };
    format!("window.__whatrustDownloadDone&&window.__whatrustDownloadDone({payload});")
}

/// Check a folder offered as the download destination: it must exist, be a
/// directory and accept a new file. The probe file is removed again.
pub fn validate_dir(dir: &Path) -> Result<(), String> {
    use crate::i18n::tr;
    if !dir.is_dir() {
        return Err(tr("A pasta não existe.").into_owned());
    }
    let probe = dir.join(format!(".whatrust-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(_) => Err(tr("Não é possível gravar nessa pasta.").into_owned()),
    }
}

/// The configured download folder if it is still usable. If it has vanished or
/// stopped being writable the caller falls back to the default Downloads
/// folder; that is logged (no path: dlog keeps personal data out).
pub fn configured_dir(configured: Option<&str>) -> Option<PathBuf> {
    let dir = PathBuf::from(configured?);
    match validate_dir(&dir) {
        Ok(()) => Some(dir),
        Err(_) => {
            crate::dlog::log(
                "download: custom folder unusable, using the default Downloads folder",
            );
            None
        }
    }
}

/// Move a destination chosen by the engine (which names files against the
/// default folder) into `dir`, keeping the file name and the engine's
/// `name (1).ext` scheme so nothing already there is overwritten.
#[cfg(any(not(windows), test))]
pub fn place_in(dir: &Path, destination: &mut PathBuf) {
    let full = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".into());
    let (base, ext) = full
        .split_once('.')
        .map(|(b, e)| (b.to_string(), format!(".{e}")))
        .unwrap_or((full.clone(), String::new()));
    let mut candidate = dir.join(&full);
    let mut counter = 1;
    while candidate.exists() {
        candidate = dir.join(format!("{base} ({counter}){ext}"));
        counter += 1;
    }
    *destination = candidate;
}

/// Whether the name the engine picked is no name at all (issue #92): WebKitGTK
/// gives `blob:` downloads an empty suggested name, so wry ends up with the
/// download folder itself, or with `" (1)"` after its de-dup step replaced the
/// folder's own name one level up.
#[cfg(any(not(windows), test))]
fn is_unnamed(destination: &Path) -> bool {
    let Some(name) = destination.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let t = name.trim();
    let counter_only = t
        .strip_prefix('(')
        .and_then(|r| r.strip_suffix(')'))
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    t.is_empty() || counter_only || destination.is_dir()
}

/// `yyyymmdd-hhmmss` (UTC) for a Unix time, for generated file names.
#[cfg(any(not(windows), test))]
pub fn timestamp_name(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// Issue #92: if `destination` carries no usable file name, replace it with
/// `<download_dir>/whatsapp-<stamp>` (never overwriting an existing file). The
/// extension is added later from the file's content (`add_sniffed_extension`),
/// as the engine reports no MIME type here.
#[cfg(any(not(windows), test))]
pub fn name_unnamed(destination: &mut PathBuf, download_dir: &Path, stamp: &str) {
    if !is_unnamed(destination) {
        return;
    }
    let mut candidate = download_dir.join(format!("whatsapp-{stamp}"));
    let mut counter = 1;
    while candidate.exists() {
        candidate = download_dir.join(format!("whatsapp-{stamp} ({counter})"));
        counter += 1;
    }
    *destination = candidate;
}

/// File extension for well-known content, from its first bytes.
pub fn sniff_extension(head: &[u8]) -> Option<&'static str> {
    let starts = |m: &[u8]| head.starts_with(m);
    if starts(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some("gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("webp")
    } else if starts(b"%PDF-") {
        Some("pdf")
    } else if head.len() >= 12 && &head[4..8] == b"ftyp" {
        Some("mp4")
    } else if starts(b"OggS") {
        Some("ogg")
    } else if starts(b"ID3") {
        Some("mp3")
    } else if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("webm")
    } else {
        None
    }
}

/// Spellings of one file type's extension. A name that already ends in one of
/// them can get the MIME type's own subtype appended on its way through the
/// page or the engine: `photo.jpg.jpeg`, `song.mp3.mpeg` (issue #123).
const EXTENSION_ALIASES: &[&[&str]] = &[
    &["jpg", "jpeg", "jpe", "jfif"],
    &["mp3", "mpeg", "mpga"],
    &["mpg", "mpeg"],
    &["tif", "tiff"],
    &["htm", "html"],
    &["m4a", "mp4"],
    &["m4v", "mp4"],
    &["mov", "quicktime"],
    &["3gp", "3gpp"],
    &["oga", "ogg"],
    &["txt", "plain"],
];

/// `name` without a trailing extension that only repeats the one before it in
/// another spelling (`IMG_1.jpg.jpeg` -> `IMG_1.jpg`, `a.MP3.mpeg` ->
/// `a.MP3`). Anything else, including two different types (`notes.txt.pdf`) or
/// a name that is only extensions, is returned unchanged.
pub fn drop_alias_extension(name: &str) -> &str {
    let Some((rest, last)) = name.rsplit_once('.') else {
        return name;
    };
    let Some((stem, previous)) = rest.rsplit_once('.') else {
        return name;
    };
    if stem.trim().is_empty() || previous.is_empty() || last.is_empty() {
        return name;
    }
    let (previous, last) = (previous.to_ascii_lowercase(), last.to_ascii_lowercase());
    let same_type = previous != last
        && EXTENSION_ALIASES
            .iter()
            .any(|group| group.contains(&previous.as_str()) && group.contains(&last.as_str()));
    if same_type {
        rest
    } else {
        name
    }
}

/// Apply [`drop_alias_extension`] to the file name of a download destination,
/// without taking the name of a file already there.
#[cfg(any(not(windows), test))]
pub fn fix_alias_extension(destination: &mut PathBuf) {
    let Some(name) = destination.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let fixed = drop_alias_extension(name);
    if fixed.len() == name.len() {
        return;
    }
    let fixed = fixed.to_string();
    destination.set_file_name(fixed);
    if destination.exists() {
        if let Some(dir) = destination.parent().map(Path::to_path_buf) {
            place_in(&dir, destination);
        }
    }
}

/// A finished download saved without any extension (a `blob:` download) gets
/// the one its content implies. Anything unrecognised, or any rename that
/// would overwrite a file, leaves the path alone.
pub fn add_sniffed_extension(path: PathBuf) -> PathBuf {
    use std::io::Read;
    if path.extension().is_some() {
        return path;
    }
    let mut head = [0u8; 16];
    let n = match std::fs::File::open(&path).and_then(|mut f| f.read(&mut head)) {
        Ok(n) => n,
        Err(_) => return path,
    };
    let Some(ext) = sniff_extension(&head[..n]) else {
        return path;
    };
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{ext}"));
    let renamed = PathBuf::from(name);
    if renamed.exists() || std::fs::rename(&path, &renamed).is_err() {
        return path;
    }
    renamed
}

/// A path inside `root` for one ZIP entry name, or `None` when the entry could
/// escape it (`../`, an absolute path, a drive letter). Backslashes are treated
/// as separators so an archive built on Windows cannot sneak past the check.
fn safe_entry_path(root: &Path, name: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    let mut any = false;
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') || part.ends_with(['.', ' ']) {
            return None;
        }
        // Windows device names (`NUL.txt`, `COM1.jpg`) are not files there.
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit());
        if device {
            return None;
        }
        out.push(part);
        any = true;
    }
    any.then_some(out)
}

/// A path that does not overwrite an existing file, using the same
/// `name (1).ext` scheme as [`place_in`].
fn unique_file(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (base, ext) = name
        .split_once('.')
        .map(|(b, e)| (b.to_string(), format!(".{e}")))
        .unwrap_or((name.clone(), String::new()));
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut counter = 1;
    loop {
        let candidate = parent.join(format!("{base} ({counter}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Copy `reader` to `writer`, returning the byte count and the CRC-32 of it.
fn copy_with_crc(reader: &mut impl Read, writer: &mut impl Write) -> std::io::Result<(u64, u32)> {
    let mut crc = flate2::Crc::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok((total, crc.sum()));
        }
        crc.update(&buf[..n]);
        writer.write_all(&buf[..n])?;
        total += n as u64;
    }
}

/// Create a new file at `path`, or at `name (1).ext` and so on when it exists;
/// `create_new`, so a file that appears meanwhile is never truncated.
fn create_unique(path: PathBuf) -> Result<(std::fs::File, PathBuf), String> {
    let mut candidate = path;
    for _ in 0..10_000 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => return Ok((f, candidate)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = unique_file(candidate);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("sem nome livre".into())
}

fn read_at(file: &mut std::fs::File, at: u64, buf: &mut [u8]) -> Result<(), String> {
    file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
    file.read_exact(buf).map_err(|e| e.to_string())
}

fn le16(b: &[u8]) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(..2)?.try_into().ok()?))
}

fn le32(b: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?))
}

/// Limits for [`extract_zip`]: a media bundle from a chat is a few hundred files
/// at most, so anything far beyond that is refused rather than written to disk.
const ZIP_MAX_ENTRIES: usize = 10_000;
const ZIP_MAX_TOTAL_BYTES: u64 = 8 << 30;

/// One validated entry of a ZIP's central directory.
struct ZipEntry {
    dest: PathBuf,
    dir: bool,
    method: u16,
    compressed: u64,
    size: u64,
    crc: u32,
    local_offset: u64,
}

/// Issue #160: extract a finished `.zip` download into `dir` and delete the
/// archive. Returns how many files were written.
///
/// Every entry is checked before anything is written, so an archive is either
/// unpacked completely or left exactly as it was (the caller keeps it on `Err`):
/// an entry that would leave `dir` (`../`, absolute paths, drive letters), a
/// file type the download toast would not open (programs, scripts, HTML...;
/// see [`is_risky`]), an encrypted entry, ZIP64, an unknown compression method,
/// or more than [`ZIP_MAX_ENTRIES`] / [`ZIP_MAX_TOTAL_BYTES`] aborts it. Nothing
/// is read past an entry's declared size. Existing files are never overwritten.
pub fn extract_zip(zip: &Path, dir: &Path) -> Result<usize, String> {
    const EOCD: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    const CENTRAL: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
    const LOCAL: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

    let mut file = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    // The end-of-central-directory record is 22 bytes plus an optional comment
    // of up to 65,535 bytes.
    let tail_len = std::cmp::min(len, 22 + 65_535) as usize;
    if tail_len < 22 {
        return Err("ZIP vazio ou truncado".into());
    }
    let mut tail = vec![0u8; tail_len];
    read_at(&mut file, len - tail_len as u64, &mut tail)?;
    let eocd = (0..=tail.len() - 22)
        .rev()
        .find(|&i| tail[i..i + 4] == EOCD)
        .ok_or_else(|| "fim do diretório ZIP não encontrado".to_string())?;
    // The record must end the file: a `PK\5\6` planted in the comment is not one.
    let comment_len = le16(&tail[eocd + 20..]).unwrap_or(0) as usize;
    if eocd + 22 + comment_len != tail.len() {
        return Err("fim do diretório ZIP inválido".into());
    }
    let entries = le16(&tail[eocd + 10..]).unwrap_or(0) as usize;
    let cd_size = le32(&tail[eocd + 12..]).unwrap_or(0) as u64;
    let cd_offset = le32(&tail[eocd + 16..]).unwrap_or(0) as u64;
    if cd_offset == u32::MAX as u64 || cd_size == u32::MAX as u64 || entries == u16::MAX as usize {
        return Err("ZIP64 não é suportado".into());
    }
    if cd_offset + cd_size > len {
        return Err("diretório ZIP corrompido".into());
    }
    if entries > ZIP_MAX_ENTRIES {
        return Err("ZIP com arquivos demais".into());
    }

    // Pass 1: read and validate the whole central directory.
    let mut plan: Vec<ZipEntry> = Vec::with_capacity(entries);
    let mut total = 0u64;
    let mut pos = cd_offset;
    for _ in 0..entries {
        let mut header = [0u8; 46];
        read_at(&mut file, pos, &mut header)?;
        if header[..4] != CENTRAL {
            return Err("entrada ZIP inválida".into());
        }
        let flags = le16(&header[8..]).unwrap_or(0);
        let method = le16(&header[10..]).unwrap_or(0);
        let crc = le32(&header[16..]).unwrap_or(0);
        let compressed = le32(&header[20..]).unwrap_or(0) as u64;
        let size = le32(&header[24..]).unwrap_or(0) as u64;
        let name_len = le16(&header[28..]).unwrap_or(0) as u64;
        let extra_len = le16(&header[30..]).unwrap_or(0) as u64;
        let comment_len = le16(&header[32..]).unwrap_or(0) as u64;
        let local_offset = le32(&header[42..]).unwrap_or(0) as u64;
        if compressed == u32::MAX as u64
            || size == u32::MAX as u64
            || local_offset == u32::MAX as u64
        {
            return Err("ZIP64 não é suportado".into());
        }
        let mut raw_name = vec![0u8; name_len as usize];
        read_at(&mut file, pos + 46, &mut raw_name)?;
        let name = String::from_utf8_lossy(&raw_name).into_owned();
        pos += 46 + name_len + extra_len + comment_len;

        if flags & 0x1 != 0 {
            return Err("ZIP protegido por senha não é suportado".into());
        }
        let Some(dest) = safe_entry_path(dir, &name) else {
            return Err("ZIP com um arquivo fora da pasta".into());
        };
        let is_dir = name.ends_with('/') || name.ends_with('\\');
        if !is_dir {
            if is_risky(&dest) {
                return Err("ZIP com um tipo de arquivo que não é extraído".into());
            }
            if method != 0 && method != 8 {
                return Err(format!("método de compressão ZIP {method} não suportado"));
            }
            total = total.saturating_add(size);
            if total > ZIP_MAX_TOTAL_BYTES {
                return Err("ZIP grande demais".into());
            }
        }
        plan.push(ZipEntry {
            dest,
            dir: is_dir,
            method,
            compressed,
            size,
            crc,
            local_offset,
        });
    }
    // The directory must be exactly what the record says it is, and a ZIP that
    // lists no file is not one to delete after "extracting" nothing.
    if pos != cd_offset + cd_size || plan.iter().all(|e| e.dir) {
        return Err("diretório ZIP inconsistente".into());
    }

    // Pass 2: write. A failure removes what this run created.
    let mut created: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<usize, String> {
        let mut written = 0usize;
        for e in &plan {
            if e.dir {
                std::fs::create_dir_all(&e.dest).map_err(|e| e.to_string())?;
                continue;
            }
            let mut local = [0u8; 30];
            read_at(&mut file, e.local_offset, &mut local)?;
            if local[..4] != LOCAL {
                return Err("cabeçalho ZIP inválido".into());
            }
            let local_name_len = le16(&local[26..]).unwrap_or(0) as u64;
            let local_extra_len = le16(&local[28..]).unwrap_or(0) as u64;
            let data_start = e.local_offset + 30 + local_name_len + local_extra_len;

            let Some(parent) = e.dest.parent() else {
                continue;
            };
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            let (mut out, dest) = create_unique(e.dest.clone())?;
            created.push(dest);
            let mut input =
                std::io::BufReader::new(std::fs::File::open(zip).map_err(|e| e.to_string())?);
            input
                .seek(SeekFrom::Start(data_start))
                .map_err(|e| e.to_string())?;
            let input = input.take(e.compressed);
            // One byte more than declared, to notice an entry that lies.
            let (copied, crc) = if e.method == 0 {
                copy_with_crc(&mut input.take(e.size + 1), &mut out)
            } else {
                let decoder = flate2::read::DeflateDecoder::new(input);
                copy_with_crc(&mut decoder.take(e.size + 1), &mut out)
            }
            .map_err(|e| e.to_string())?;
            if copied != e.size || crc != e.crc {
                return Err("conteúdo do arquivo no ZIP não confere".into());
            }
            out.flush().map_err(|e| e.to_string())?;
            written += 1;
        }
        Ok(written)
    })();
    match result {
        Ok(written) => {
            std::fs::remove_file(zip).map_err(|e| e.to_string())?;
            Ok(written)
        }
        Err(e) => {
            for f in created {
                let _ = std::fs::remove_file(f);
            }
            Err(e)
        }
    }
}

#[cfg(any(windows, test))]
fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.as_os_str().to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Canonicalize `path` (or its nearest existing ancestor) and drop Windows'
/// `\\?\` verbatim prefix so 8.3 short paths (`HYPEAM~1`) and long paths
/// compare equal without pulling in an external crate.
#[cfg(any(windows, test))]
fn normalize_existing_or_parent(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return strip_verbatim(&canon);
    }
    let mut cur = path;
    let mut tail = Vec::new();
    while let (Some(name), Some(parent)) = (cur.file_name(), cur.parent()) {
        tail.push(name.to_os_string());
        if let Ok(canon) = std::fs::canonicalize(parent) {
            let mut out = strip_verbatim(&canon);
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        cur = parent;
    }
    strip_verbatim(path)
}

#[cfg(any(windows, test))]
fn sanitize_stage_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(any(windows, test))]
fn path_starts_with(path: &Path, base: &Path) -> bool {
    let cand = normalize_existing_or_parent(path);
    let base = normalize_existing_or_parent(base);
    #[cfg(windows)]
    {
        let mut base_it = base.components();
        let mut cand_it = cand.components();
        loop {
            match (base_it.next(), cand_it.next()) {
                (None, _) => return true,
                (Some(_), None) => return false,
                (Some(b), Some(c)) => {
                    if !b
                        .as_os_str()
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&c.as_os_str().to_string_lossy())
                    {
                        return false;
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        cand.starts_with(&base)
    }
}

/// Windows (issue #122): the Save As dialog used to run inside WebView2's
/// download-starting callback, and from the second download of a session on it
/// never produced a file. Downloads now land in a private staging folder first
/// and the dialog runs afterwards, off that callback, when the file is complete.
#[cfg(any(windows, test))]
pub fn staging_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(data) = crate::portable::root() {
        return normalize_existing_or_parent(&data.join("Cache/whatrust-downloads"));
    }
    normalize_existing_or_parent(&std::env::temp_dir().join("whatrust-downloads"))
}

/// A fresh, empty folder under [`staging_dir`] for one download, with the
/// suggested file name inside it.
#[cfg(any(windows, test))]
pub fn stage_destination(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = staging_dir().join(format!("{}-{nanos}-{n}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        crate::dlog::log(&format!("download: staging dir create failed: {e}"));
    }
    let dir = normalize_existing_or_parent(&dir);
    dir.join(sanitize_stage_filename(name))
}

#[cfg(any(windows, test))]
pub fn is_staged(path: &Path) -> bool {
    path_starts_with(path, &staging_dir())
}

/// Move a finished file to where the user chose (rename, or copy + delete across
/// drives), then drop its staging folder.
#[cfg(any(windows, test))]
pub fn move_staged(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_err() {
        std::fs::copy(from, to)?;
        let _ = std::fs::remove_file(from);
    }
    discard_staged(from);
    Ok(())
}

/// Delete a staged file and its (now empty) staging folder.
#[cfg(any(windows, test))]
pub fn discard_staged(path: &Path) {
    let _ = std::fs::remove_file(path);
    if let Some(dir) = path.parent() {
        let root = staging_dir();
        if path_starts_with(dir, &root) && !path_starts_with(&root, dir) {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_alias_extension_is_dropped() {
        assert_eq!(
            drop_alias_extension("IMG_20261124_164441.jpg.jpeg"),
            "IMG_20261124_164441.jpg"
        );
        assert_eq!(drop_alias_extension("Bodies.mp3.mpeg"), "Bodies.mp3");
        assert_eq!(drop_alias_extension("scan.TIF.tiff"), "scan.TIF");
        assert_eq!(drop_alias_extension("page.htm.HTML"), "page.htm");
        assert_eq!(drop_alias_extension("voice.m4a.mp4"), "voice.m4a");
        assert_eq!(drop_alias_extension("a.b.jpeg.jpg"), "a.b.jpeg");
    }

    #[test]
    fn other_names_are_left_alone() {
        for name in [
            "photo.jpg",
            "photo.jpeg",
            "photo",
            "notes.txt.pdf",
            "archive.tar.gz",
            "same.pdf.pdf",
            ".jpg.jpeg",
            "x..jpeg",
            "trailing.jpg.",
            "Report v1.2.mp3",
        ] {
            assert_eq!(drop_alias_extension(name), name, "{name}");
        }
    }

    #[test]
    fn a_destination_loses_only_the_repeated_extension() {
        let mut p = PathBuf::from("/tmp/dl/IMG_1.jpg.jpeg");
        fix_alias_extension(&mut p);
        assert_eq!(p, PathBuf::from("/tmp/dl/IMG_1.jpg"));
        let mut q = PathBuf::from("/tmp/dl/clip.mp4");
        fix_alias_extension(&mut q);
        assert_eq!(q, PathBuf::from("/tmp/dl/clip.mp4"));
        // Never the name of a file that is already there.
        let d = scratch("alias");
        std::fs::write(d.join("IMG_2.jpg"), b"x").unwrap();
        let mut r = d.join("IMG_2.jpg.jpeg");
        fix_alias_extension(&mut r);
        assert_eq!(r, d.join("IMG_2 (1).jpg"));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("whatrust-dl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn validate_dir_accepts_a_writable_folder_and_leaves_nothing_behind() {
        let d = scratch("ok");
        assert!(validate_dir(&d).is_ok());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn validate_dir_rejects_missing_and_file_paths() {
        let d = scratch("bad");
        assert!(validate_dir(&d.join("nope")).is_err());
        let f = d.join("file.txt");
        std::fs::write(&f, b"x").unwrap();
        assert!(validate_dir(&f).is_err());
        assert_eq!(configured_dir(Some(f.to_str().unwrap())), None);
        assert_eq!(configured_dir(None), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn validate_dir_rejects_a_read_only_folder() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch("ro");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o555)).unwrap();
        // root ignores permission bits; only assert when they are enforced.
        if std::fs::write(d.join("t"), b"").is_err() {
            assert!(validate_dir(&d).is_err());
        }
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn place_in_keeps_the_name_and_never_overwrites() {
        let d = scratch("place");
        let mut dest = PathBuf::from("/home/u/Downloads/report.final.pdf");
        place_in(&d, &mut dest);
        assert_eq!(dest, d.join("report.final.pdf"));
        std::fs::write(&dest, b"1").unwrap();
        let mut again = PathBuf::from("/home/u/Downloads/report.final.pdf");
        place_in(&d, &mut again);
        assert_eq!(again, d.join("report (1).final.pdf"));
        let mut bare = PathBuf::from("/x/notes");
        place_in(&d, &mut bare);
        assert_eq!(bare, d.join("notes"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn finished_downloads_are_found_by_id_and_nothing_else() {
        let d = Downloads::default();
        let (a, pa) = d.finished("u1", Some("/dl/a.pdf".into())).unwrap();
        let (b, _) = d.finished("u2", Some("/dl/b.jpg".into())).unwrap();
        assert_ne!(a, b);
        assert_eq!(pa, PathBuf::from("/dl/a.pdf"));
        assert_eq!(d.path(a), Some("/dl/a.pdf".into()));
        assert_eq!(d.path(b), Some("/dl/b.jpg".into()));
        assert_eq!(d.path(999), None);
    }

    #[test]
    fn a_download_without_a_reported_path_uses_the_requested_destination() {
        let d = Downloads::default();
        d.requested("https://x/1", Path::new("/dl/video.mp4"));
        let (id, path) = d.finished("https://x/1", None).unwrap();
        assert_eq!(path, PathBuf::from("/dl/video.mp4"));
        assert_eq!(d.path(id), Some(path));
        // Unknown and failed downloads give nothing to open.
        assert!(d.finished("https://x/unknown", None).is_none());
        d.requested("https://x/2", Path::new("/dl/2.bin"));
        d.failed("https://x/2");
        assert!(d.finished("https://x/2", None).is_none());
    }

    #[test]
    fn the_requested_destination_is_visible_until_the_download_finishes() {
        let d = Downloads::default();
        d.requested("https://x/zip", Path::new("/dl/media.zip"));
        assert_eq!(
            d.requested_path("https://x/zip"),
            Some(PathBuf::from("/dl/media.zip"))
        );
        d.failed("https://x/zip");
        assert_eq!(d.requested_path("https://x/zip"), None);
    }

    #[test]
    fn the_record_is_bounded() {
        let d = Downloads::default();
        let (first, _) = d.finished("u", Some("/dl/0".into())).unwrap();
        for i in 1..=KEEP {
            d.finished("u", Some(format!("/dl/{i}").into())).unwrap();
        }
        assert_eq!(d.path(first), None, "the oldest entry is dropped");
        assert_eq!(d.0.lock().unwrap().finished.len(), KEEP);
    }

    #[test]
    fn programs_and_installers_are_never_opened() {
        for risky in [
            "setup.exe",
            "Invoice.PDF.exe",
            "tool.msi",
            "run.bat",
            "x.ps1",
            "a.js",
            "a.lnk",
            "app.AppImage",
            "install.sh",
            "pkg.deb",
            "x.desktop",
            "App.app",
            "Disk.dmg",
            "a.command",
            "a.jar",
            "macro.docm",
            "macro.xlsm",
            "page.html",
            "image.svg",
            "help.chm",
            "noextension",
            "weird.zzz",
        ] {
            assert!(is_risky(Path::new(risky)), "{risky}");
        }
        for fine in [
            "photo.jpg",
            "report.pdf",
            "song.mp3",
            "sheet.xlsx",
            "notes.txt",
            "a.zip",
        ] {
            assert!(!is_risky(Path::new(fine)), "{fine}");
        }
    }

    #[test]
    fn the_toast_gets_the_name_never_the_path() {
        let js = toast_js(Some((7, Path::new("/home/ada/Downloads/a \"b\".pdf"))));
        assert!(js.starts_with("window.__whatrustDownloadDone&&"));
        assert!(js.contains("\"id\":7"));
        assert!(js.contains(r#""name":"a \"b\".pdf""#), "{js}");
        assert!(js.contains("\"canOpen\":true"));
        assert!(!js.contains("/home/ada"), "{js}");
        assert!(toast_js(Some((8, Path::new("/dl/setup.exe")))).contains("\"canOpen\":false"));
        assert!(toast_js(None).contains("\"ok\":false"));
    }

    #[test]
    fn unnamed_destinations_get_a_generated_name_inside_the_folder() {
        let d = scratch("unnamed");
        // wry: push("") onto the folder, then set_file_name(" (1)").
        for bad in [d.clone(), d.parent().unwrap().join(" (1)"), d.join("(2)")] {
            let mut dest = bad;
            name_unnamed(&mut dest, &d, "20261120-061700");
            assert_eq!(dest, d.join("whatsapp-20261120-061700"));
        }
        std::fs::write(d.join("whatsapp-20261120-061700"), b"x").unwrap();
        let mut dest = d.clone();
        name_unnamed(&mut dest, &d, "20261120-061700");
        assert_eq!(dest, d.join("whatsapp-20261120-061700 (1)"));
        // A real name is untouched.
        let mut real = d.join("photo.jpg");
        name_unnamed(&mut real, &d, "x");
        assert_eq!(real, d.join("photo.jpg"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn timestamps_are_utc_civil_time() {
        assert_eq!(timestamp_name(0), "19700101-000000");
        assert_eq!(timestamp_name(1_700_000_000), "20231114-221320");
        assert_eq!(timestamp_name(951_782_400 + 86_399), "20000229-235959");
    }

    #[test]
    fn extension_follows_the_content() {
        assert_eq!(sniff_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(sniff_extension(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(sniff_extension(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_extension(b"\0\0\0\x18ftypmp42"), Some("mp4"));
        assert_eq!(sniff_extension(b"hello"), None);
        assert_eq!(sniff_extension(b""), None);
        let d = scratch("sniff");
        let f = d.join("whatsapp-1");
        std::fs::write(&f, b"GIF89a....").unwrap();
        assert_eq!(add_sniffed_extension(f), d.join("whatsapp-1.gif"));
        let unknown = d.join("blob");
        std::fs::write(&unknown, b"plain").unwrap();
        assert_eq!(add_sniffed_extension(unknown.clone()), unknown);
        let named = d.join("a.bin");
        std::fs::write(&named, b"GIF89a").unwrap();
        assert_eq!(add_sniffed_extension(named.clone()), named);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn staged_downloads_are_unique_and_move_out() {
        let a = stage_destination("report.pdf");
        let b = stage_destination("report.pdf");
        assert_ne!(a, b, "two downloads never share a staging folder");
        assert!(is_staged(&a));
        assert_eq!(a.file_name().unwrap(), "report.pdf");
        // A name from the page cannot climb out of the staging folder.
        let c = stage_destination("../../evil.txt");
        assert!(is_staged(&c));
        assert_eq!(c.file_name().unwrap(), "evil.txt");

        std::fs::write(&a, b"%PDF-1").unwrap();
        let d = scratch("move");
        let target = d.join("saved.pdf");
        move_staged(&a, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"%PDF-1");
        assert!(!a.exists());
        assert!(!a.parent().unwrap().exists(), "staging folder is removed");
        discard_staged(&b);
        discard_staged(&c);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stage_destination_sanitizes_invalid_windows_chars_and_avoids_verbatim_prefix() {
        let p = stage_destination("bad<name>:test|?.pdf");
        let s = p.to_string_lossy();
        assert!(!s.starts_with(r"\\?\"), "unexpected verbatim prefix: {s}");
        let name = p.file_name().unwrap().to_string_lossy();
        assert!(
            !name.contains(['<', '>', ':', '"', '|', '?', '*']),
            "invalid Windows filename char left in: {name}"
        );
        assert!(name.ends_with(".pdf"), "{name}");
        discard_staged(&p);

        let empty = stage_destination("<>:?*.");
        assert_eq!(empty.file_name().unwrap(), "download");
        discard_staged(&empty);
    }

    #[test]
    fn is_staged_matches_canonical_long_and_case_variants_but_not_siblings() {
        let p = stage_destination("check.bin");
        assert!(is_staged(&p));

        // Differing ASCII case (Windows paths are case-insensitive).
        #[cfg(windows)]
        {
            let upper = PathBuf::from(p.to_string_lossy().to_ascii_uppercase());
            assert!(is_staged(&upper), "case variant should match: {upper:?}");

            // Canonical long path vs 8.3 short path form of TEMP.
            if let Ok(canon) = std::fs::canonicalize(p.parent().unwrap()) {
                let long = canon.to_string_lossy();
                let long =
                    PathBuf::from(long.strip_prefix(r"\\?\").unwrap_or(&long)).join("check.bin");
                assert!(
                    is_staged(&long),
                    "canonical long path should match: {long:?}"
                );
            }

            // Raw std::env::temp_dir() (which may be an 8.3 short path like HYPEAM~1).
            let raw_short = std::env::temp_dir()
                .join("whatrust-downloads")
                .join(p.parent().unwrap().file_name().unwrap())
                .join("check.bin");
            assert!(
                is_staged(&raw_short),
                "short temp_dir path should match: {raw_short:?}"
            );
        }

        // Sibling directory with same prefix must never match.
        let mut sibling_dir = staging_dir();
        let dir_name = sibling_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        sibling_dir.set_file_name(format!("{dir_name}-other"));
        assert!(!is_staged(&sibling_dir.join("check.bin")));

        discard_staged(&p);
    }

    #[test]
    fn staged_tracking_resolves_reported_missing_and_redirected_urls() {
        let d = Downloads::default();
        let staged_a = stage_destination("a.pdf");
        std::fs::write(&staged_a, b"%PDF-1").unwrap();
        d.requested_staged("blob:https://web.whatsapp.com/1", &staged_a);

        // Reported path matches even when passed without waiting for string equality, or with None.
        assert_eq!(
            d.take_staged("blob:https://web.whatsapp.com/1", None),
            Some(staged_a.clone())
        );
        // Consumed once.
        assert_eq!(d.take_staged("blob:https://web.whatsapp.com/1", None), None);

        // Failed download clears staged tracking.
        let staged_b = stage_destination("b.pdf");
        d.requested_staged("blob:https://web.whatsapp.com/2", &staged_b);
        d.failed("blob:https://web.whatsapp.com/2");
        assert_eq!(d.take_staged("blob:https://web.whatsapp.com/2", None), None);

        // Redirected URL (unknown to tracked map) still resolves when reported path is staged.
        assert_eq!(
            d.take_staged("https://cdn.example/redirected", Some(&staged_a)),
            Some(staged_a.clone())
        );

        // Non-staged request is never treated as staged.
        d.requested("https://example.com/plain", Path::new("/dl/plain.txt"));
        assert_eq!(
            d.take_staged(
                "https://example.com/plain",
                Some(Path::new("/dl/plain.txt"))
            ),
            None
        );

        discard_staged(&staged_a);
        discard_staged(&staged_b);
    }

    /// Build a small ZIP archive. `deflate` chooses method 8 over stored (0), so
    /// both extraction paths are covered without a zip-writing dependency.
    fn make_zip(path: &Path, entries: &[(&str, &[u8], bool)]) {
        use flate2::write::DeflateEncoder;
        use flate2::Compression;

        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in entries {
            let payload = if *deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                enc.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let crc = {
                let mut c = flate2::Crc::new();
                c.update(data);
                c.sum()
            };
            let offset = out.len() as u32;
            let name = name.as_bytes();
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&payload);

            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn zips_extract_into_the_folder_and_the_archive_is_removed() {
        let d = scratch("unzip");
        let zip = d.join("media.zip");
        make_zip(
            &zip,
            &[
                ("chat/photo.jpg", b"JPEG", false),
                ("chat/clip.mp4", b"MP4DATA", true),
            ],
        );
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert_eq!(extract_zip(&zip, &dest).unwrap(), 2);
        assert!(!zip.exists());
        assert_eq!(std::fs::read(dest.join("chat/photo.jpg")).unwrap(), b"JPEG");
        assert_eq!(
            std::fs::read(dest.join("chat/clip.mp4")).unwrap(),
            b"MP4DATA"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_zip_with_an_entry_outside_the_folder_is_refused_whole() {
        let d = scratch("unzip-slip");
        let zip = d.join("media.zip");
        make_zip(
            &zip,
            &[
                ("photo.jpg", b"JPEG", false),
                ("../escape.txt", b"no", false),
            ],
        );
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&zip, &dest).is_err());
        assert!(zip.exists(), "the archive is kept");
        assert!(!d.join("escape.txt").exists(), "zip slip wrote outside");
        assert!(
            !dest.join("photo.jpg").exists(),
            "nothing is half-extracted"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_zip_with_a_program_inside_is_refused_whole() {
        let d = scratch("unzip-risky");
        let zip = d.join("media.zip");
        make_zip(
            &zip,
            &[("photo.jpg", b"JPEG", false), ("setup.exe", b"MZ", false)],
        );
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&zip, &dest).is_err());
        assert!(zip.exists());
        assert!(!dest.join("photo.jpg").exists());
        assert!(!dest.join("setup.exe").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_entry_larger_than_it_declares_is_refused_and_cleaned_up() {
        let d = scratch("unzip-bomb");
        let zip = d.join("media.zip");
        make_zip(&zip, &[("a.jpg", &[7u8; 4096], true)]);
        // Lower the declared size in the central directory: 4096 -> 16.
        let mut bytes = std::fs::read(&zip).unwrap();
        let at = bytes
            .windows(4)
            .rposition(|w| w == [0x50, 0x4b, 0x01, 0x02])
            .unwrap();
        bytes[at + 24..at + 28].copy_from_slice(&16u32.to_le_bytes());
        std::fs::write(&zip, bytes).unwrap();
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&zip, &dest).is_err());
        assert!(zip.exists());
        assert!(!dest.join("a.jpg").exists(), "the partial file is removed");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn zips_never_overwrite_existing_files() {
        let d = scratch("unzip-unique");
        std::fs::write(d.join("photo.jpg"), b"old").unwrap();
        let zip = d.join("media.zip");
        make_zip(&zip, &[("photo.jpg", b"new", false)]);
        assert_eq!(extract_zip(&zip, &d).unwrap(), 1);
        assert!(!zip.exists());
        assert_eq!(std::fs::read(d.join("photo.jpg")).unwrap(), b"old");
        assert_eq!(std::fs::read(d.join("photo (1).jpg")).unwrap(), b"new");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_entry_whose_content_does_not_match_its_checksum_is_refused() {
        let d = scratch("unzip-crc");
        let zip = d.join("media.zip");
        make_zip(&zip, &[("a.jpg", b"JPEG", false)]);
        let mut bytes = std::fs::read(&zip).unwrap();
        let at = bytes.windows(4).position(|w| w == b"JPEG").unwrap();
        bytes[at] = b'X'; // same length, different content
        std::fs::write(&zip, bytes).unwrap();
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&zip, &dest).is_err());
        assert!(zip.exists());
        assert!(!dest.join("a.jpg").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn names_windows_would_rewrite_are_refused() {
        let root = Path::new("/dl");
        for bad in [
            "NUL.txt",
            "com1.jpg",
            "a/LPT9",
            "photo.jpg.",
            "photo.jpg ",
            "C:evil.jpg",
        ] {
            assert_eq!(safe_entry_path(root, bad), None, "{bad}");
        }
        assert!(safe_entry_path(root, "chat/IMG 1.jpg").is_some());
        assert!(safe_entry_path(root, "console.png").is_some());
    }

    #[test]
    fn a_zip_that_lists_no_file_is_kept() {
        let d = scratch("unzip-empty");
        let zip = d.join("media.zip");
        make_zip(&zip, &[]);
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&zip, &dest).is_err());
        assert!(zip.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn zip_detection_ignores_case_and_other_extensions() {
        assert!(is_zip(Path::new("/dl/media.ZIP")));
        assert!(is_zip(Path::new("/dl/media.zip")));
        assert!(!is_zip(Path::new("/dl/media.7z")));
        assert!(!is_zip(Path::new("/dl/zip")));
    }
}

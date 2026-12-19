//! A custom app icon (issue #54; normalized formats and tray sync in issue #226,
//! item 11): one PNG, ICO or ICNS for the whole app, chosen in Settings.
//!
//! The chosen file is decoded and validated, then a normalized square RGBA PNG
//! is *copied* into the config dir, so the user's original can move or vanish.
//! From the normalized image we generate standard RGBA pixel buffers for every
//! window and tray handle, which avoids distorting non-square art and satisfies
//! Windows' (`CreateIcon` 32bpp BGRA) and Linux's (RGBA) buffer requirements.
//! The icon is applied at startup, when a window is built, and at once when the
//! setting changes:
//! - macOS: the Dock icon (`NSApplication.applicationIconImage`). The Dock
//!   unread badge (`badge.rs`) is the dock *tile's* badge label, drawn over
//!   whatever icon is shown, so both keep working together.
//! - Windows: the icon of every whatRust window, which is what the taskbar and
//!   Alt-Tab show. The taskbar overlay badge is a separate per-window overlay.
//! - Linux: the window icon. Wayland compositors ignore it and show the
//!   `.desktop` file's icon instead, so there only X11 sessions change.
//!
//! The system tray / menu-bar icon follows the same custom image (normalized
//! to [`TRAY_ICON_SIZE`]) and falls back to the embedded default on reset or
//! on any decode error. Per-account icons are out of scope.

use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbaImage};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::{AppHandle, Manager};

const DEFAULT_ICON: &[u8] = include_bytes!("../icons/128x128.png");
const FILE_NAME: &str = "app-icon.png";
const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
const ICO_SIG: &[u8] = b"\x00\x00\x01\x00";
const ICNS_SIG: &[u8] = b"icns";
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_PIXELS: u32 = 1024;
pub const MIN_PIXELS: u32 = 32;

/// Sizes generated for the standardized multi-size RGBA icon set.
#[allow(dead_code)]
pub const ICON_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256, 512];
pub const WINDOW_ICON_SIZE: u32 = 256;
pub const TRAY_ICON_SIZE: u32 = 32;
#[allow(dead_code)]
pub const DOCK_ICON_SIZE: u32 = 512;

/// What was last applied: `Some(custom)`. Lets settings saves that do not touch
/// the icon (zoom, language…) skip re-decoding the PNG.
static APPLIED: Mutex<Option<bool>> = Mutex::new(None);

fn custom_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join(FILE_NAME))
}

/// PNG width and height from the IHDR chunk, read before any decoding so a huge
/// image is refused without being inflated.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

/// Check the decode size constraints before/after inflating pixels.
fn check_dimensions(w: u32, h: u32) -> Result<(), String> {
    use crate::i18n::{tr, trf};
    if w == 0 || h == 0 || w != h {
        return Err(tr("A imagem precisa ser quadrada.").into_owned());
    }
    if w > MAX_PIXELS {
        return Err(trf(
            "A imagem é grande demais (máximo {0} px).",
            &[&MAX_PIXELS],
        ));
    }
    if w < MIN_PIXELS {
        return Err(trf(
            "A imagem é pequena demais (mínimo {0} px).",
            &[&MIN_PIXELS],
        ));
    }
    Ok(())
}

/// Pull the largest embedded PNG from an ICNS container. Modern ICNS files
/// store their icons as PNG chunks (`ic07`…`ic14`, `icp4`…`icp6`); decoding the
/// largest one gives us a usable RGBA source without an extra crate.
fn icns_png(bytes: &[u8]) -> Result<&[u8], String> {
    use crate::i18n::tr;
    if bytes.len() < 8 || &bytes[..4] != ICNS_SIG {
        return Err(tr("O arquivo não é uma imagem PNG, ICO ou ICNS.").into_owned());
    }
    let declared = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if declared < 8 || declared > bytes.len() {
        return Err(tr("A imagem ICNS não contém um PNG utilizável.").into_owned());
    }
    let mut best: Option<(u32, &[u8])> = None;
    let mut i = 8usize;
    while i < declared {
        if i + 8 > declared {
            return Err(tr("A imagem ICNS não contém um PNG utilizável.").into_owned());
        }
        let len = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        let Some(end) = i.checked_add(len) else {
            return Err(tr("A imagem ICNS não contém um PNG utilizável.").into_owned());
        };
        if len < 8 || end > declared {
            return Err(tr("A imagem ICNS não contém um PNG utilizável.").into_owned());
        }
        let data = &bytes[i + 8..end];
        if data.starts_with(PNG_SIG) {
            if let Some((w, h)) = png_size(data) {
                let score = w.max(h);
                if best.is_none_or(|(s, _)| score > s) {
                    best = Some((score, data));
                }
            }
        }
        i = end;
    }
    best.map(|(_, data)| data)
        .ok_or_else(|| tr("A imagem ICNS não contém um PNG utilizável.").into_owned())
}

/// Decode PNG, ICO or PNG-backed ICNS through the `image` crate.
fn decode_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    use crate::i18n::tr;
    if bytes.len() > MAX_BYTES {
        return Err(tr("A imagem tem mais de 5 MB.").into_owned());
    }
    if bytes.is_empty() {
        return Err(tr("O arquivo não é uma imagem PNG, ICO ou ICNS.").into_owned());
    }
    if bytes.starts_with(PNG_SIG) {
        let (w, h) =
            png_size(bytes).ok_or_else(|| tr("O arquivo não é uma imagem PNG.").into_owned())?;
        check_dimensions(w, h)?;
        image::load_from_memory_with_format(bytes, ImageFormat::Png)
            .map_err(|_| tr("Não foi possível ler a imagem PNG.").into_owned())
    } else if bytes.len() >= 6 && &bytes[..4] == ICO_SIG {
        image::load_from_memory_with_format(bytes, ImageFormat::Ico)
            .map_err(|_| tr("Não foi possível ler a imagem.").into_owned())
    } else if bytes.starts_with(ICNS_SIG) {
        let png = icns_png(bytes)?;
        let (w, h) = png_size(png)
            .ok_or_else(|| tr("A imagem ICNS não contém um PNG utilizável.").into_owned())?;
        check_dimensions(w, h)?;
        image::load_from_memory_with_format(png, ImageFormat::Png)
            .map_err(|_| tr("Não foi possível ler a imagem.").into_owned())
    } else {
        Err(tr("O arquivo não é uma imagem PNG, ICO ou ICNS.").into_owned())
    }
}

/// Fully decode and validate an app icon regardless of source format.
fn decode_icon(bytes: &[u8]) -> Result<RgbaImage, String> {
    let image = decode_image(bytes)?;
    check_dimensions(image.width(), image.height())?;
    Ok(image.into_rgba8())
}

/// Validate an app icon: PNG, ICO or PNG-backed ICNS, square, 32–1024 px and
/// at most 5 MB, and actually decodable.
#[allow(dead_code)]
pub fn validate(bytes: &[u8]) -> Result<(), String> {
    decode_icon(bytes).map(|_| ())
}

/// Validate a PNG specifically (per-account photos stay PNG-only).
pub fn validate_png(bytes: &[u8]) -> Result<(), String> {
    use crate::i18n::tr;
    if bytes.len() > MAX_BYTES {
        return Err(tr("A imagem tem mais de 5 MB.").into_owned());
    }
    if !bytes.starts_with(PNG_SIG) {
        return Err(tr("O arquivo não é uma imagem PNG.").into_owned());
    }
    let (w, h) = png_size(bytes).ok_or_else(|| tr("O arquivo não é uma imagem PNG.").into_owned())?;
    check_dimensions(w, h)?;
    image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .map_err(|_| tr("Não foi possível ler a imagem PNG.").into_owned())?;
    Ok(())
}

fn encode_png(icon: &RgbaImage) -> Result<Vec<u8>, String> {
    use crate::i18n::tr;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            icon.as_raw(),
            icon.width(),
            icon.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|_| tr("Não foi possível ler a imagem.").into_owned())?;
    Ok(out)
}

fn resize_rgba(icon: &RgbaImage, size: u32) -> Vec<u8> {
    if icon.width() == size && icon.height() == size {
        return icon.as_raw().clone();
    }
    image::imageops::resize(icon, size, size, image::imageops::FilterType::Lanczos3).into_raw()
}

/// A decoded icon rendered as an RGBA `Image` at exactly `size`×`size`.
#[allow(dead_code)]
pub fn image_for_size(bytes: &[u8], size: u32) -> Result<Image<'static>, String> {
    let icon = decode_icon(bytes)?;
    let size = size.clamp(1, MAX_PIXELS);
    Ok(Image::new_owned(
        resize_rgba(&icon, size),
        size,
        size,
    ))
}

/// Standardized multi-size RGBA buffers (size, pixel bytes) for one icon.
#[allow(dead_code)]
pub fn icon_buffers(bytes: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let icon = decode_icon(bytes)?;
    Ok(ICON_SIZES
        .iter()
        .map(|&size| (size, resize_rgba(&icon, size)))
        .collect())
}

/// Decode any supported icon file and re-encode it as a normalized square PNG.
pub fn normalized_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let icon = decode_icon(bytes)?;
    encode_png(&icon)
}

fn render_image(icon: &RgbaImage, size: u32) -> Image<'static> {
    Image::new_owned(resize_rgba(icon, size), size, size)
}

fn default_icon() -> RgbaImage {
    decode_icon(DEFAULT_ICON).expect("the bundled icon decodes")
}

fn default_image(size: u32) -> Image<'static> {
    render_image(&default_icon(), size)
}

/// The stored custom icon decoded to RGBA, if it is still there and valid.
fn custom_icon(app: &AppHandle) -> Option<RgbaImage> {
    let bytes = std::fs::read(custom_path(app)?).ok()?;
    match decode_icon(&bytes) {
        Ok(icon) => Some(icon),
        Err(e) => {
            crate::dlog::log(&format!(
                "app icon: stored custom icon is invalid ({e}), using the default"
            ));
            None
        }
    }
}

fn wanted_icon(app: &AppHandle, custom: bool) -> RgbaImage {
    if custom {
        if let Some(icon) = custom_icon(app) {
            return icon;
        }
    }
    default_icon()
}

/// The icon a newly built window should carry.
pub fn current(app: &AppHandle) -> Image<'static> {
    let custom = crate::settings::load(app).custom_icon;
    render_image(&wanted_icon(app, custom), WINDOW_ICON_SIZE)
}

/// The custom icon for the tray as a standardized RGBA buffer, or `None` to
/// let the tray keep its embedded default/unread variants.
pub fn custom_tray_icon(app: &AppHandle) -> Option<Image<'static>> {
    if !crate::settings::load(app).custom_icon {
        return None;
    }
    let icon = custom_icon(app)?;
    Some(render_image(&icon, TRAY_ICON_SIZE))
}

/// The icon of one account's own window (issue #54): the account's profile
/// photo when it has one, so its taskbar entry and Alt+Tab tile tell accounts
/// apart; otherwise the app icon. macOS has no per-window icons (the Dock icon
/// is app-wide), so there it is always the app icon.
pub fn for_account(app: &AppHandle, id: &str) -> Image<'static> {
    if cfg!(target_os = "macos") {
        return current(app);
    }
    crate::accountphoto::image(app, id).unwrap_or_else(|| current(app))
}

/// `window.set_icon`, plus the Windows taskbar icon (see [`set_taskbar_icon`]).
pub fn set_window_icon(window: &tauri::Window, image: &Image<'_>) {
    let _ = window.set_icon(image.clone());
    set_taskbar_icon(window, image);
}

/// Windows (issue #117): the taskbar button shows a window's ICON_BIG, but
/// tauri's `icon()` / `set_icon()` go to tao's `set_window_icon`, which sets
/// ICON_SMALL only. With no big icon and no class icon the taskbar falls back
/// to the shell's blank-window icon. Put the same image on as the big icon.
/// Call it after building a window and whenever its icon changes; elsewhere
/// it does nothing.
pub fn set_taskbar_icon(window: &tauri::Window, image: &Image<'_>) {
    #[cfg(windows)]
    {
        let (w, h) = (image.width(), image.height());
        let owned = Image::new_owned(image.rgba().to_vec(), w, h);
        let target = window.clone();
        let _ = window.run_on_main_thread(move || big_icon::set(&target, &owned));
    }
    #[cfg(not(windows))]
    let _ = (window, image);
}

/// The ICON_BIG half of [`set_taskbar_icon`].
#[cfg(windows)]
mod big_icon {
    use std::sync::Mutex;
    use tauri::image::Image;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, SendMessageW, HICON, ICON_BIG, WM_SETICON,
    };

    /// The big icon we last gave each window (HWND, HICON), freed once
    /// replaced. A few entries: one per window that ever had an icon set.
    static OURS: Mutex<Vec<(isize, isize)>> = Mutex::new(Vec::new());

    /// Main thread only.
    pub fn set(window: &tauri::Window, image: &Image<'_>) {
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let Some((and_mask, bgra)) =
            super::icon_planes(image.rgba(), image.width(), image.height())
        else {
            return;
        };
        // SAFETY: both buffers cover width x height pixels, laid out the way
        // tao builds its ICON_SMALL (32-bit BGRA plus a mask).
        let Ok(icon) = (unsafe {
            CreateIcon(
                None,
                image.width() as i32,
                image.height() as i32,
                1,
                32,
                and_mask.as_ptr(),
                bgra.as_ptr(),
            )
        }) else {
            return;
        };
        // SAFETY: a live top-level window of this process, on its own thread.
        unsafe {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
        let key = hwnd.0 as isize;
        let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
        match ours.iter_mut().find(|(h, _)| *h == key) {
            Some(slot) => {
                let old = std::mem::replace(&mut slot.1, icon.0 as isize);
                // SAFETY: an icon we created and the window no longer uses.
                unsafe {
                    let _ = DestroyIcon(HICON(old as _));
                }
            }
            None => ours.push((key, icon.0 as isize)),
        }
    }
}

/// RGBA pixels as the two planes `CreateIcon` takes for a 32-bit icon: the
/// AND mask (one byte per pixel, the inverted alpha, as tao does) and the
/// colour plane in BGRA order. `None` when the buffer does not match the size.
#[cfg_attr(not(windows), allow(dead_code))]
fn icon_planes(rgba: &[u8], width: u32, height: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if pixels == 0 || rgba.len() != pixels.checked_mul(4)? {
        return None;
    }
    let mut bgra = rgba.to_vec();
    let mut and_mask = Vec::with_capacity(pixels);
    for px in bgra.as_chunks_mut::<4>().0 {
        and_mask.push(px[3].wrapping_sub(u8::MAX));
        px.swap(0, 2);
    }
    Some((and_mask, bgra))
}

/// Re-apply one account's window icon (after its photo changed). Covers the
/// per-account window and a window detached from the single window.
pub fn apply_account(app: &AppHandle, id: &str) {
    if cfg!(target_os = "macos") {
        return;
    }
    let icon = for_account(app, id);
    for label in [crate::accounts::window_label(id), format!("detached-{id}")] {
        if let Some(window) = app.get_window(&label) {
            set_window_icon(&window, &icon);
        }
    }
}

/// Put the wanted icon on every window, the tray (and the Dock on macOS). `force`
/// redoes it even when the custom/default choice has not changed (a new image).
pub fn apply(app: &AppHandle, custom: bool, force: bool) {
    {
        let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
        if !force && *applied == Some(custom) {
            return;
        }
        *applied = Some(custom);
    }
    let source = if custom { custom_icon(app) } else { None };
    let image = source
        .as_ref()
        .map(|icon| render_image(icon, WINDOW_ICON_SIZE))
        .unwrap_or_else(|| default_image(WINDOW_ICON_SIZE));
    for window in app.windows().into_values() {
        set_window_icon(&window, &image);
    }
    // Accounts with a photo keep it on their own window.
    for account in crate::accounts::load(app).accounts {
        apply_account(app, &account.id);
    }
    #[cfg(target_os = "macos")]
    {
        let dock_png = if custom {
            Some(
                source
                    .as_ref()
                    .map(|icon| resize_rgba(icon, DOCK_ICON_SIZE))
                    .and_then(|rgba| {
                        RgbaImage::from_raw(DOCK_ICON_SIZE, DOCK_ICON_SIZE, rgba)
                            .ok_or_else(|| "bad icon buffer".to_string())
                    })
                    .and_then(|icon| encode_png(&icon))
                    .or_else(|| Some(DEFAULT_ICON.to_vec()))
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        set_dock_icon(app, dock_png);
    }
    crate::tray::sync_icon(app);
}

/// Dock icon from PNG bytes; `None` restores the bundle's own icon.
#[cfg(target_os = "macos")]
fn set_dock_icon(app: &AppHandle, png: Option<Vec<u8>>) {
    use objc2::runtime::{AnyClass, AnyObject};
    let _ = app.run_on_main_thread(move || unsafe {
        let ns_app: *mut AnyObject = objc2::msg_send![
            AnyClass::get(c"NSApplication").expect("NSApplication class"),
            sharedApplication
        ];
        let image: *mut AnyObject = match &png {
            Some(bytes) if !bytes.is_empty() => {
                let data: *mut AnyObject = objc2::msg_send![
                    AnyClass::get(c"NSData").expect("NSData class"),
                    dataWithBytes: bytes.as_ptr().cast::<std::ffi::c_void>(),
                    length: bytes.len()
                ];
                let alloc: *mut AnyObject =
                    objc2::msg_send![AnyClass::get(c"NSImage").expect("NSImage class"), alloc];
                objc2::msg_send![alloc, initWithData: data]
            }
            _ => std::ptr::null_mut(),
        };
        let _: () = objc2::msg_send![ns_app, setApplicationIconImage: image];
        if !image.is_null() {
            // The app keeps its own reference.
            let _: () = objc2::msg_send![image, release];
        }
    });
}

/// Store a validated PNG/ICO/ICNS as a normalized PNG app icon and apply it.
pub fn set_custom(app: &AppHandle, bytes: &[u8]) -> Result<(), String> {
    let png = normalized_png(bytes)?;
    let path = custom_path(app).ok_or("no config dir")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("png.tmp");
    std::fs::write(&tmp, &png).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Delete the stored copy.
pub fn clear_custom(app: &AppHandle) {
    if let Some(path) = custom_path(app) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON_ICO: &[u8] = include_bytes!("../icons/icon.ico");
    const ICON_ICNS: &[u8] = include_bytes!("../icons/icon.icns");

    fn header(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    #[test]
    fn the_bundled_icon_is_valid() {
        assert_eq!(validate(DEFAULT_ICON), Ok(()));
        assert_eq!(validate(ICON_ICO), Ok(()));
        assert_eq!(validate(ICON_ICNS), Ok(()));
    }

    #[test]
    fn taskbar_icon_planes_are_bgra_with_an_inverted_alpha_mask() {
        // Two pixels: opaque red, transparent blue.
        let rgba = [255, 0, 0, 255, 0, 0, 255, 0];
        let (mask, bgra) = icon_planes(&rgba, 2, 1).unwrap();
        assert_eq!(bgra, [0, 0, 255, 255, 255, 0, 0, 0]);
        assert_eq!(mask, [0, 1]);
        // The bundled icon converts at its real size.
        let image = Image::from_bytes(DEFAULT_ICON).unwrap();
        let (mask, bgra) = icon_planes(image.rgba(), image.width(), image.height()).unwrap();
        assert_eq!(mask.len() as u32, image.width() * image.height());
        assert_eq!(bgra.len(), image.rgba().len());
    }

    #[test]
    fn taskbar_icon_planes_refuse_a_size_mismatch() {
        assert!(icon_planes(&[0; 8], 2, 2).is_none());
        assert!(icon_planes(&[], 0, 0).is_none());
    }

    #[test]
    fn rejects_non_png_oversize_nonsquare_and_extreme_sizes() {
        assert!(validate(b"GIF89a....................").is_err());
        assert!(validate(b"").is_err());
        assert!(validate(&vec![0u8; MAX_BYTES + 1]).is_err());
        assert!(validate(&header(64, 32)).is_err(), "not square");
        assert!(validate(&header(2048, 2048)).is_err(), "too large");
        assert!(validate(&header(16, 16)).is_err(), "too small");
    }

    #[test]
    fn a_truncated_png_with_a_sane_header_does_not_decode() {
        assert!(validate(&header(256, 256)).is_err());
    }

    #[test]
    fn corrupted_ico_and_icns_are_rejected() {
        assert!(validate(b"\x00\x00\x01\x00\x01\x00").is_err());
        assert!(validate(b"icns\x00\x00\x00\x08").is_err());
        assert!(validate(b"icns\x00\x00\x00\x10nope").is_err());
    }

    #[test]
    fn reads_the_size_from_the_header() {
        assert_eq!(png_size(&header(300, 200)), Some((300, 200)));
        assert_eq!(png_size(DEFAULT_ICON), Some((128, 128)));
    }

    #[test]
    fn buffers_are_standardized_square_rgba_for_every_format() {
        for bytes in [DEFAULT_ICON, ICON_ICO, ICON_ICNS] {
            let frames = icon_buffers(bytes).unwrap();
            assert_eq!(frames.len(), ICON_SIZES.len());
            for ((size, rgba), expected) in frames.iter().zip(ICON_SIZES) {
                assert_eq!(size, expected);
                assert_eq!(rgba.len(), (*size as usize) * (*size as usize) * 4);
            }
            let png = normalized_png(bytes).unwrap();
            assert!(png.starts_with(PNG_SIG));
            assert!(validate(&png).is_ok());
        }
    }
}

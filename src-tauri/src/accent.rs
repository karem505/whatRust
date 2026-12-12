//! Windows 11: tint the window border with the shown account's colour, so with
//! several accounts it is clear at a glance which one is open. With a single
//! account the system border is kept. Older Windows ignores the attribute.

use crate::accounts;
use tauri::{AppHandle, Window};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR};

/// DWMWA_COLOR_DEFAULT: hand the border back to the system.
const SYSTEM: u32 = 0xFFFF_FFFF;

/// Turn the shown account's `#RRGGBB` identity colour into a COLORREF
/// (0x00BBGGRR). The value comes from `accounts::color_for`, so a custom colour
/// and a stable automatic one both reach the border; invalid input falls back
/// to the first palette colour instead of colouring the border black.
fn colour(hex: Option<&str>, count: usize) -> u32 {
    let Some(hex) = hex else { return SYSTEM };
    if count <= 1 || !hex.starts_with('#') {
        return SYSTEM;
    }
    let rgb = u32::from_str_radix(&hex[1..], 16).unwrap_or(0x1DAA61);
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    (b << 16) | (g << 8) | r
}

pub fn apply(app: &AppHandle, window: &Window, label: &str) {
    let mut list = accounts::load(app).accounts;
    list.sort_by_key(|a| a.order);
    let shown = accounts::id_from_label(label);
    let account = list.iter().find(|a| Some(a.id.as_str()) == shown);
    let identity = account.map(accounts::color_for);
    let value = colour(identity.as_deref(), list.len());
    let Ok(hwnd) = window.hwnd() else { return };
    // SAFETY: a valid top-level HWND and a u32 COLORREF of the size passed.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&value as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_account_keeps_the_system_border() {
        assert_eq!(colour(None, 1), SYSTEM);
        assert_eq!(colour(Some("#1DAA61"), 1), SYSTEM);
    }

    #[test]
    fn accounts_get_distinct_colours_and_wrap() {
        assert_eq!(colour(Some("#1DAA61"), 2), 0x0061AA1D);
        assert_ne!(colour(Some("#1DAA61"), 2), colour(Some("#3B82F6"), 2));
        assert_eq!(colour(Some("#1DAA61"), 7), colour(Some("#1DAA61"), 2));
    }
}

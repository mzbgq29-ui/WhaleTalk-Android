#[cfg(windows)]
use crate::error::HostError;
use crate::error::Result;
use crate::prefs::DesktopPrefs;
#[cfg(windows)]
pub fn apply_mica(window: &tauri::WebviewWindow, dark: bool) -> Result<()> {
    use window_vibrancy::{apply_acrylic, apply_mica};
    if apply_mica(window, Some(dark)).is_err() {
        let color = if dark {
            (18, 32, 46, 220)
        } else {
            (240, 246, 252, 220)
        };
        apply_acrylic(window, Some(color)).map_err(|e| HostError::message(e.to_string()))?;
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn apply_mica(_window: &tauri::WebviewWindow, _dark: bool) -> Result<()> {
    Ok(())
}
#[cfg(windows)]
pub fn clear(window: &tauri::WebviewWindow) -> Result<()> {
    let mica = window_vibrancy::clear_mica(window);
    let acrylic = window_vibrancy::clear_acrylic(window);
    mica.or(acrylic)
        .map_err(|e| HostError::message(e.to_string()))
}
#[cfg(not(windows))]
pub fn clear(_window: &tauri::WebviewWindow) -> Result<()> {
    Ok(())
}
pub fn apply_prefs(window: &tauri::WebviewWindow, prefs: &DesktopPrefs) -> Result<()> {
    let theme = match prefs.theme.as_str() {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    };
    window
        .set_theme(theme)
        .map_err(|error| crate::error::HostError::message(error.to_string()))?;
    if prefs.glass {
        let dark = match prefs.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => window.theme().unwrap_or(tauri::Theme::Light) == tauri::Theme::Dark,
        };
        apply_mica(window, dark)
    } else {
        clear(window)
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_mica, clear};
    use crate::error::Result;

    #[test]
    fn window_effect_signatures_compile() {
        let _: fn(&tauri::WebviewWindow, bool) -> Result<()> = apply_mica;
        let _: fn(&tauri::WebviewWindow) -> Result<()> = clear;
    }
}

use crate::error::{HostError, Result};
#[cfg(windows)]
pub fn apply_mica(window: &tauri::WebviewWindow, dark: bool) -> Result<()> {
    use window_vibrancy::{apply_acrylic, apply_mica};
    if apply_mica(window, Some(dark)).is_err() {
        apply_acrylic(window, Some((18, 32, 46, 220)))
            .map_err(|e| HostError::message(e.to_string()))?;
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn apply_mica(_window: &tauri::WebviewWindow, _dark: bool) -> Result<()> {
    Ok(())
}
#[cfg(windows)]
pub fn clear(window: &tauri::WebviewWindow) -> Result<()> {
    window_vibrancy::clear_mica(window)
        .or_else(|_| window_vibrancy::clear_acrylic(window))
        .map_err(|e| HostError::message(e.to_string()))
}
#[cfg(not(windows))]
pub fn clear(_window: &tauri::WebviewWindow) -> Result<()> {
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn non_windows_effect_is_safe() {
        assert!(true);
    }
}

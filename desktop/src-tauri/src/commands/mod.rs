//! Tauri IPC commands exposed to the Phase 3 client.
//!
//! Commands are intentionally thin: validation and format handling stay in the
//! platform-independent core crate, while this layer owns desktop paths and
//! serializable request/response contracts.

pub mod backup;
pub mod chat;
pub mod config;
pub mod diagnostics;
pub mod runtime;
pub mod studio;
pub mod system;

pub use backup::*;
pub use chat::*;
pub use config::*;
pub use diagnostics::*;
pub use runtime::*;
pub use studio::*;
pub use system::*;

pub(crate) fn safe_error(error: impl std::fmt::Display) -> String {
    whaletalk_core::redactor::redact(&error.to_string())
}

pub(crate) fn validate_identifier(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 128
        || value.contains(['/', '\\', '\0'])
        || value == "."
        || value == ".."
        || value.chars().any(|character| character.is_control())
    {
        return Err(format!("{label} 格式无效"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_identifier;

    #[test]
    fn identifiers_reject_path_traversal_and_controls() {
        assert!(validate_identifier("astrbot", "服务").is_ok());
        for value in ["", ".", "..", "a/b", "a\\b", "a\0b", "a\n"] {
            assert!(validate_identifier(value, "服务").is_err());
        }
    }
}

pub(crate) fn open_managed_path<R: tauri::Runtime>(
    _app: tauri::AppHandle<R>,
    path: std::path::PathBuf,
) -> Result<(), String> {
    crate::paths::validate_absolute(&path).map_err(safe_error)?;
    if !path.is_dir() {
        return Err("数据目录不存在".into());
    }
    Ok(())
}

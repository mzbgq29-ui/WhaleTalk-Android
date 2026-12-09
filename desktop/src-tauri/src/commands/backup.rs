use super::safe_error;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::State;
use whaletalk_core::backup::{self, BackupKind, BackupManifest, BackupVersions};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRequest {
    pub archive: String,
    pub destination: String,
    pub kind: String,
}

fn kind(value: &str) -> Result<BackupKind, String> {
    match value {
        "portable" => Ok(BackupKind::Portable),
        "shared" => Ok(BackupKind::Shared),
        _ => Err("备份类型无效".into()),
    }
}
fn versions() -> BackupVersions {
    BackupVersions {
        components: std::collections::BTreeMap::new(),
        compatibility_key: "windows-1.9.7".into(),
        legacy_compatibility_keys: Default::default(),
    }
}

#[tauri::command]
pub fn backup_preview(
    request: BackupRequest,
    _state: State<'_, AppState>,
) -> Result<BackupManifest, String> {
    let _ = kind(&request.kind)?;
    backup::peek_manifest(Path::new(&request.archive), &versions()).map_err(safe_error)
}

#[tauri::command]
pub fn backup_import(
    request: BackupRequest,
    _state: State<'_, AppState>,
) -> Result<BackupManifest, String> {
    let _ = kind(&request.kind)?;
    backup::read(
        Path::new(&request.archive),
        Path::new(&request.destination),
        &versions(),
    )
    .map_err(safe_error)
}

#[tauri::command]
pub fn backup_verify(path: String, _state: State<'_, AppState>) -> Result<bool, String> {
    Ok(Path::new(&path).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_kind_is_explicit() {
        assert!(kind("portable").is_ok());
        assert!(kind("qq-home").is_err());
    }
}

use super::safe_error;
use crate::error::{HostError, Result as HostResult};
use crate::paths::{validate_absolute, AppPaths};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::State;
use whaletalk_core::backup::{self, BackupKind, BackupManifest, BackupVersions};
use whaletalk_core::files::{self, StagingDirectory};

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
        components: std::collections::BTreeMap::from([
            ("AstrBot".into(), "4.29.3".into()),
            ("SnowLuma".into(), "2.4.2".into()),
            ("WhaleTalk".into(), env!("CARGO_PKG_VERSION").into()),
        ]),
        compatibility_key: "windows-1.9.7".into(),
        legacy_compatibility_keys: Default::default(),
    }
}

#[tauri::command]
pub fn backup_preview(
    request: BackupRequest,
    _state: State<'_, AppState>,
) -> Result<BackupManifest, String> {
    let expected = kind(&request.kind)?;
    validate_absolute(Path::new(&request.archive)).map_err(safe_error)?;
    let manifest =
        backup::peek_manifest(Path::new(&request.archive), &versions()).map_err(safe_error)?;
    if manifest.kind().map_err(safe_error)? != expected {
        return Err("备份实际类型与所选类型不符".into());
    }
    Ok(manifest)
}

#[tauri::command]
pub async fn backup_import(
    request: BackupRequest,
    state: State<'_, AppState>,
) -> Result<BackupManifest, String> {
    let _guard = state.mutations.lock().await;
    let _stopped = state.supervisor.stopped_guard().await.map_err(safe_error)?;
    let expected = kind(&request.kind)?;
    let archive = PathBuf::from(request.archive);
    let destination = PathBuf::from(request.destination);
    validate_absolute(&archive).map_err(safe_error)?;
    validate_absolute(&destination).map_err(safe_error)?;
    tokio::task::spawn_blocking(move || {
        let manifest = backup::peek_manifest(&archive, &versions())?;
        if manifest.kind()? != expected {
            return Err(HostError::message("备份实际类型与所选类型不符"));
        }
        Ok(backup::read(&archive, &destination, &versions())?)
    })
    .await
    .map_err(safe_error)?
    .map_err(safe_error)
}

#[tauri::command]
pub async fn backup_verify(path: String, state: State<'_, AppState>) -> Result<bool, String> {
    let archive = PathBuf::from(path);
    validate_absolute(&archive).map_err(safe_error)?;
    let manager = state.paths.manager();
    tokio::task::spawn_blocking(move || {
        let stage = StagingDirectory::new_for(&manager.join("backup-verification"))?;
        backup::read(&archive, &stage.path().join("verified"), &versions())?;
        Ok::<_, HostError>(true)
    })
    .await
    .map_err(safe_error)?
    .map_err(safe_error)
}

#[tauri::command]
pub async fn backup_export(
    kind: String,
    destination: String,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    let backup_kind = self::kind(&kind)?;
    let destination = PathBuf::from(destination);
    validate_absolute(&destination).map_err(safe_error)?;
    let _guard = state.mutations.lock().await;
    let _stopped = state.supervisor.stopped_guard().await.map_err(safe_error)?;
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || export(&paths, &destination, backup_kind, false))
        .await
        .map_err(safe_error)?
        .map_err(safe_error)
}

fn export(
    paths: &AppPaths,
    destination: &Path,
    kind: BackupKind,
    automatic: bool,
) -> HostResult<Value> {
    validate_absolute(destination)?;
    let source = paths.root.join("persistent");
    validate_absolute(&source)?;
    let parent = destination
        .parent()
        .ok_or_else(|| HostError::message("备份目标目录无效"))?;
    files::ensure_real_directory(parent)?;
    if parent.canonicalize()?.starts_with(source.canonicalize()?) {
        return Err(HostError::message("备份文件必须保存在业务数据目录之外"));
    }
    let manifest = if kind == BackupKind::Shared {
        let stage = StagingDirectory::new_for(&paths.manager().join("backup-source"))?;
        let mut budget = backup::MAX_UNPACKED_BYTES;
        for component in ["astrbot", "snowluma"] {
            copy_tree(
                &source.join(component),
                &stage.path().join(component),
                component,
                &mut budget,
            )?;
        }
        // Export the isolated Windows QQ profile into the canonical transfer scope.
        // Imports keep this scope separate until the user explicitly activates it.
        let qq = source.join("qq-home");
        if qq.try_exists()? {
            copy_tree(
                &qq,
                &stage.path().join("home/.config/QQ"),
                "home/.config/QQ",
                &mut budget,
            )?;
        }
        backup::write(stage.path(), destination, kind, &versions(), automatic)?
    } else {
        backup::write(&source, destination, kind, &versions(), automatic)?
    };
    Ok(json!({
        "path": destination.display().to_string(),
        "bytes": fs::metadata(destination)?.len(),
        "manifest": manifest
    }))
}

fn copy_tree(source: &Path, target: &Path, scope: &str, budget: &mut u64) -> HostResult<()> {
    validate_absolute(source)?;
    files::ensure_real_directory(target)?;
    if !source.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        validate_absolute(&path)?;
        let target = target.join(entry.file_name());
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| HostError::message("备份文件名不是 UTF-8"))?;
        let relative = format!("{scope}/{name}");
        if !backup::shared_retain(&relative) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &target, &relative, budget)?;
        } else {
            let mut input = files::open_regular(&path)?;
            let size = input.metadata()?.len();
            if size > backup::MAX_FILE_BYTES || size > *budget {
                return Err(HostError::message("备份数据超过大小限制"));
            }
            *budget -= size;
            files::atomic_write_with(&target, |output| {
                files::hash_copy(
                    &mut input,
                    output,
                    Some(size),
                    &mut vec![0; files::BUFFER_SIZE],
                )?;
                output.flush()?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn backup_list_snapshots(state: State<'_, AppState>) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    snapshots(&state.paths).map_err(safe_error)
}

fn snapshots(paths: &AppPaths) -> HostResult<Value> {
    let directory = paths.backups().join("snapshots");
    validate_absolute(&directory)?;
    let mut items = Vec::new();
    let mut rejected = Vec::new();
    if directory.try_exists()? {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("zip") {
                continue;
            }
            let manifest = validate_absolute(&path).and_then(|()| {
                backup::peek_manifest(&path, &versions()).map_err(HostError::from)
            });
            match manifest {
                Ok(manifest) => items.push(json!({
                    "path": path.display().to_string(), "id": manifest.id,
                    "createdAt": manifest.created_at, "bytes": fs::metadata(&path)?.len(),
                    "automatic": manifest.automatic.unwrap_or(false), "manifest": manifest
                })),
                Err(error) => rejected.push(json!({
                    "path": path.display().to_string(), "error": safe_error(error)
                })),
            }
        }
    }
    items.sort_by_key(|item| std::cmp::Reverse(item["createdAt"].as_u64().unwrap_or(0)));
    Ok(json!({"items": items, "rejected": rejected, "retention": 5}))
}

#[tauri::command]
pub async fn backup_create_snapshot(state: State<'_, AppState>) -> Result<Value, String> {
    let _guard = state.mutations.lock().await;
    let _stopped = state.supervisor.stopped_guard().await.map_err(safe_error)?;
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        let destination = paths
            .backups()
            .join("snapshots")
            .join(format!("{}.zip", uuid::Uuid::new_v4()));
        let parent = destination
            .parent()
            .ok_or_else(|| HostError::message("快照目录无效"))?;
        files::ensure_real_directory(parent)?;
        let result = export(&paths, &destination, BackupKind::Shared, true)?;
        let list = snapshots(&paths)?;
        for item in list["items"].as_array().into_iter().flatten().skip(5) {
            let path = item["path"]
                .as_str()
                .ok_or_else(|| HostError::message("快照路径无效"))?;
            validate_absolute(Path::new(path))?;
            fs::remove_file(path)?;
        }
        Ok::<_, HostError>(result)
    })
    .await
    .map_err(safe_error)?
    .map_err(safe_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_kind_is_explicit() {
        assert!(kind("portable").is_ok());
        assert!(kind("qq-home").is_err());
    }

    #[test]
    fn invalid_snapshots_are_reported_without_hiding_the_listing() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let snapshot_dir = paths.backups().join("snapshots");
        fs::create_dir(&snapshot_dir).unwrap();
        fs::write(snapshot_dir.join("broken.zip"), b"not a zip").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("broken.zip", snapshot_dir.join("linked.zip")).unwrap();
        let value = snapshots(&paths).unwrap();
        assert!(value["items"].as_array().unwrap().is_empty());
        let expected = if cfg!(unix) { 2 } else { 1 };
        assert_eq!(value["rejected"].as_array().unwrap().len(), expected);
    }

    #[test]
    fn shared_export_maps_real_qq_profile_and_verifies_payload() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(root.path().to_path_buf());
        paths.initialize().unwrap();
        fs::write(
            paths.persistent("astrbot").join("data/account.json"),
            b"{}",
        )
        .unwrap();
        fs::write(paths.persistent("qq-home").join("session"), b"actual-session").unwrap();
        let destination = paths.backups().join("test.zip");
        export(&paths, &destination, BackupKind::Shared, false).unwrap();
        let target = paths.manager().join("verified");
        backup::read(&destination, &target, &versions()).unwrap();
        assert_eq!(
            fs::read(target.join("home/.config/QQ/session")).unwrap(),
            b"actual-session"
        );
        assert!(!target.join("qq-home").exists());
    }
}

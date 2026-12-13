//! Portable/installed layout and path validation shared by all host entry points.
use crate::error::{HostError, Result};
use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use whaletalk_core::files::{ensure_real_directory, is_link, scan_directory, sha256_file};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
    /// Immutable payload produced by build_windows_runtime.py.
    pub resources: PathBuf,
    pub portable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub root: String,
    pub portable: bool,
    pub runtime_bytes: u64,
    pub persistent_bytes: u64,
    pub log_bytes: u64,
    pub backup_bytes: u64,
    pub total_bytes: u64,
    pub files: u64,
}

impl AppPaths {
    pub fn detect(executable: &Path, resources: PathBuf) -> Result<Self> {
        Self::resolve(
            executable,
            resources,
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        )
    }

    pub fn resolve(
        executable: &Path,
        resources: PathBuf,
        local_app_data: Option<PathBuf>,
    ) -> Result<Self> {
        let directory = executable
            .parent()
            .filter(|path| path.is_absolute())
            .ok_or_else(|| HostError::InvalidPath(executable.to_path_buf()))?;
        let portable = directory.join("portable.flag").is_file() || directory.join("data").is_dir();
        let root = if portable {
            directory.join("data")
        } else {
            local_app_data
                .filter(|path| path.is_absolute())
                .ok_or_else(|| {
                    HostError::message(
                        "LOCALAPPDATA is unavailable; create portable.flag beside the executable",
                    )
                })?
                .join("WhaleTalk")
        };
        Ok(Self {
            root,
            resources,
            portable,
        })
    }

    pub fn for_testing(root: PathBuf) -> Self {
        Self {
            resources: root.join("payload"),
            root,
            portable: true,
        }
    }

    pub fn initialize(&self) -> Result<()> {
        for relative in [
            "runtime/python",
            "runtime/astrbot",
            "runtime/snowluma",
            "runtime/qq",
            "persistent/astrbot/data",
            "persistent/snowluma/config",
            "persistent/qq-home",
            "manager",
            "logs",
            "backups",
        ] {
            ensure_real_directory(&self.root.join(relative))?;
        }
        Ok(())
    }

    pub fn runtime(&self, component: &str) -> Result<PathBuf> {
        if !matches!(component, "python" | "astrbot" | "snowluma" | "qq") {
            return Err(HostError::message("unknown runtime component"));
        }
        Ok(self.root.join("runtime").join(component))
    }

    // Only fixed, internal component names are passed here; IPC never joins raw input.
    pub fn persistent(&self, component: &str) -> PathBuf {
        self.root.join("persistent").join(component)
    }
    pub fn manager(&self) -> PathBuf {
        self.root.join("manager")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn storage(&self) -> Result<StorageStats> {
        let mut sizes = [0; 4];
        for (size, name) in sizes
            .iter_mut()
            .zip(["runtime", "persistent", "logs", "backups"])
        {
            let path = self.root.join(name);
            if path.exists() {
                *size = scan_directory(&path)?.bytes;
            }
        }
        let total = scan_directory(&self.root)?;
        Ok(StorageStats {
            root: self.root.display().to_string(),
            portable: self.portable,
            runtime_bytes: sizes[0],
            persistent_bytes: sizes[1],
            log_bytes: sizes[2],
            backup_bytes: sizes[3],
            total_bytes: total.bytes,
            files: total.files,
        })
    }

    /// Verifies the complete immutable payload before publishing any executable.
    /// Pending bootstrap sources are deliberately not executable runtimes.
    pub fn prepare_runtime(&self) -> Result<()> {
        self.prepare_components(true)
    }

    pub fn prepare_components(&self, include_qq: bool) -> Result<()> {
        self.prepare_selected(true, include_qq)
    }

    pub(crate) fn prepare_selected(&self, engine: bool, include_qq: bool) -> Result<()> {
        let manifest: serde_json::Value = serde_json::from_slice(&read_bounded(
            &self.resources.join("manifest.json"),
            16 * 1024 * 1024,
        )?)?;
        if manifest["schemaVersion"] != 1
            || manifest["platform"] != "windows-x86_64"
            || manifest["runtimeReady"] != true
            || manifest["version"] != env!("CARGO_PKG_VERSION")
            || manifest["astrbotVersion"] != "4.29.3"
        {
            return Err(HostError::NotReady(
                "运行层是 bootstrap 包；需先提供已校验的完整 Windows 运行层".into(),
            ));
        }
        let entries = manifest["files"]
            .as_array()
            .ok_or_else(|| HostError::message("runtime manifest has no files"))?;
        let mut files = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        for entry in entries {
            let name = entry["path"]
                .as_str()
                .ok_or_else(|| HostError::message("invalid runtime entry"))?;
            let relative = whaletalk_core::archive::validate_relative_path(name)?;
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(HostError::message("duplicate runtime entry"));
            }
            let qq = name.starts_with("runtime/qq/") || name.starts_with("runtime/snowluma/");
            if (qq && !include_qq) || (!qq && !engine) {
                continue;
            }
            let source = safe_existing(&self.resources, &self.resources.join(&relative))?;
            let bytes = entry["bytes"]
                .as_u64()
                .ok_or_else(|| HostError::message("invalid runtime size"))?;
            let digest = entry["sha256"]
                .as_str()
                .ok_or_else(|| HostError::message("invalid runtime digest"))?;
            if fs::metadata(&source)?.len() != bytes || sha256_file(&source)? != digest {
                return Err(HostError::Integrity(format!(
                    "runtime payload mismatch: {name}"
                )));
            }
            if name.starts_with("runtime/") {
                let target = self.root.join(relative);
                validate_absolute(&target)?;
                if target.is_file()
                    && fs::metadata(&target)?.len() == bytes
                    && sha256_file(&target)? == digest
                {
                    continue;
                }
                files.push((source, target, bytes, digest.to_owned()));
            }
        }
        // Only the replaceable runtime cache is touched here. No services start until all hashes match.
        let needed = files
            .iter()
            .fold(0u64, |sum, (_, _, bytes, _)| sum.saturating_add(*bytes));
        self.require_space(needed)?;
        self.initialize()?;
        for (source, target, bytes, digest) in files {
            whaletalk_core::files::atomic_write_with(&target, |out| {
                let mut input = whaletalk_core::files::open_regular(&source)?;
                let (_, actual) = whaletalk_core::files::hash_copy(
                    &mut input,
                    out,
                    Some(bytes),
                    &mut vec![0; 128 * 1024],
                )?;
                if actual != digest {
                    return Err(whaletalk_core::CoreError::Integrity(
                        "runtime changed during copy".into(),
                    ));
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

fn space_check(available: u64, payload: u64) -> Result<()> {
    if available.saturating_sub(64 * 1024 * 1024) < payload || available < 64 * 1024 * 1024 {
        return Err(HostError::message(
            "空间不足，已保留原有文件。请先腾出空间再试",
        ));
    }
    Ok(())
}

impl AppPaths {
    pub(crate) fn require_space(&self, payload: u64) -> Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
            let parent = self
                .root
                .ancestors()
                .find(|dir| dir.is_dir())
                .ok_or_else(|| HostError::InvalidPath(self.root.clone()))?;
            let mut path: Vec<u16> = parent.as_os_str().encode_wide().collect();
            path.push(0);
            let mut available = 0;
            // SAFETY: path is an existing NUL-terminated directory. The optional outputs may be null.
            if unsafe {
                GetDiskFreeSpaceExW(
                    path.as_ptr(),
                    &mut available,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            space_check(available, payload)
        }
        #[cfg(not(windows))]
        space_check(u64::MAX, payload)
    }
}

pub fn validate_absolute(path: &Path) -> Result<()> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(HostError::InvalidPath(path.to_path_buf()));
    }
    let mut current = PathBuf::new();
    for part in path.components() {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if is_link(&metadata) => return Err(HostError::InvalidPath(current)),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub fn safe_existing(root: &Path, path: &Path) -> Result<PathBuf> {
    validate_absolute(path)?;
    let candidate = path.canonicalize()?;
    if !candidate.starts_with(root.canonicalize()?) {
        return Err(HostError::InvalidPath(path.to_path_buf()));
    }
    Ok(candidate)
}

pub fn read_bounded(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    validate_absolute(path)?;
    let file = whaletalk_core::files::open_regular(path)?;
    let mut bytes = Vec::new();
    file.take(maximum + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > maximum {
        return Err(HostError::message("file exceeds size limit"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_markers_override_installed_location() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("WhaleTalk.exe");
        let local = dir.path().join("local");
        let resolve = || AppPaths::resolve(&exe, dir.path().into(), Some(local.clone())).unwrap();
        assert_eq!(resolve().root, local.join("WhaleTalk"));
        fs::write(dir.path().join("portable.flag"), []).unwrap();
        assert_eq!(resolve().root, dir.path().join("data"));
        fs::remove_file(dir.path().join("portable.flag")).unwrap();
        fs::create_dir(dir.path().join("data")).unwrap();
        assert!(resolve().portable);
    }
    #[test]
    fn installed_mode_requires_an_absolute_local_app_data() {
        let dir = tempfile::tempdir().unwrap();
        assert!(AppPaths::resolve(&dir.path().join("w.exe"), dir.path().into(), None).is_err());
    }
    #[test]
    fn layout_statistics_and_safe_paths() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(dir.path().into());
        paths.initialize().unwrap();
        fs::write(paths.logs().join("manager.log"), b"abc").unwrap();
        assert_eq!(paths.storage().unwrap().log_bytes, 3);
        assert!(paths.runtime("../outside").is_err());
        assert!(safe_existing(&paths.root, dir.path().parent().unwrap()).is_err());
        assert!(validate_absolute(&paths.root.join("../escape")).is_err());
        assert!(read_bounded(&paths.logs().join("manager.log"), 2).is_err());
    }
    #[test]
    fn space_is_checked_before_activation() {
        assert!(space_check(64 * 1024 * 1024, 1).is_err());
        assert!(space_check(0, 0).is_err());
        assert!(space_check(u64::MAX, u64::MAX).is_err());
        assert!(space_check(64 * 1024 * 1024 + 1, 1).is_ok());
    }
    #[test]
    fn bootstrap_runtime_never_becomes_executable() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(dir.path().into());
        fs::create_dir(&paths.resources).unwrap();
        fs::write(
            paths.resources.join("manifest.json"),
            br#"{"schemaVersion":1,"runtimeReady":false}"#,
        )
        .unwrap();
        assert!(paths.prepare_runtime().is_err());
    }
    #[cfg(unix)]
    #[test]
    fn linked_ancestors_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("link")).unwrap();
        assert!(validate_absolute(&dir.path().join("link/new")).is_err());
    }
}

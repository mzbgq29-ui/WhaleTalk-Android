//! Streaming file operations. Callers must serialize changes to a managed tree.

use crate::{CoreError, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BUFFER_SIZE: usize = 128 * 1024;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Windows junctions, like symbolic links, must never become writable parents.
pub fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Creates missing ancestors without traversing a symlink or Windows reparse point.
pub fn ensure_real_directory(path: &Path) -> Result<()> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut current = PathBuf::new();
    for component in absolute.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(CoreError::Invalid(
                "parent components are not allowed".into(),
            ));
        }
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.is_dir() && !is_link(&metadata) => {}
            Ok(_) => {
                return Err(CoreError::Invalid(format!(
                    "directory is linked or not a directory: {}",
                    current.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub fn open_regular(path: &Path) -> Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(CoreError::Invalid(
            "path must be a real regular file".into(),
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || is_link(&opened) {
        return Err(CoreError::Invalid(
            "opened path is not a regular file".into(),
        ));
    }
    Ok(file)
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Copy and hash using a caller-owned reusable buffer. An expected size is exact.
pub fn hash_copy<R: Read, W: Write>(
    input: &mut R,
    output: &mut W,
    expected: Option<u64>,
    buffer: &mut [u8],
) -> Result<(u64, String)> {
    if buffer.is_empty() {
        return Err(CoreError::Invalid("copy buffer cannot be empty".into()));
    }
    let mut digest = Sha256::new();
    let mut total = 0_u64;
    loop {
        let count = match input.read(buffer) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            value => value?,
        };
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| CoreError::Invalid("file length overflow".into()))?;
        if expected.is_some_and(|expected| total > expected) {
            return Err(CoreError::Integrity(
                "file grew or exceeds declared size".into(),
            ));
        }
        output.write_all(&buffer[..count])?;
        digest.update(&buffer[..count]);
    }
    if expected.is_some_and(|expected| total != expected) {
        return Err(CoreError::Integrity("file is missing or truncated".into()));
    }
    Ok((total, format!("{:x}", digest.finalize())))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut input = open_regular(path)?;
    let expected = input.metadata()?.len();
    let mut buffer = vec![0; BUFFER_SIZE];
    Ok(hash_copy(
        &mut input,
        &mut std::io::sink(),
        Some(expected),
        &mut buffer,
    )?
    .1)
}

fn unused_sibling(path: &Path, label: &str) -> Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| CoreError::Invalid("destination has no filename".into()))?;
    let mut temporary = name.to_os_string();
    temporary.push(format!(
        ".{label}-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(parent(path).join(temporary))
}

pub(crate) fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn replace_file(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let destination: Vec<u16> = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        // Both buffers are NUL terminated and remain alive for this synchronous call.
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    fs::rename(source, destination)?;
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_with(path, |file| {
        file.write_all(bytes)?;
        Ok(())
    })
}

/// Publishes only after a successful write and sync; failures retain the old file.
pub fn atomic_write_with(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    ensure_real_directory(parent(path))?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() || is_link(&metadata) => {
            return Err(CoreError::Invalid(
                "cannot replace linked or special file".into(),
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let temporary = unused_sibling(path, "tmp")?;
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path)?;
        sync_directory(parent(path))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Uses same-directory renames with rollback. Managers must exclude concurrent readers
/// during activation: portable filesystems cannot atomically exchange nonempty trees.
pub fn replace_directory(staging: &Path, target: &Path) -> Result<()> {
    ensure_real_directory(parent(target))?;
    let source_metadata = fs::symlink_metadata(staging)?;
    if !source_metadata.is_dir() || is_link(&source_metadata) {
        return Err(CoreError::Invalid(
            "staging must be a real directory".into(),
        ));
    }
    if parent(staging).canonicalize()? != parent(target).canonicalize()? || staging == target {
        return Err(CoreError::Invalid(
            "directory activation requires sibling paths".into(),
        ));
    }
    let backup = unused_sibling(target, "previous")?;
    let had_target = match fs::symlink_metadata(target) {
        Ok(metadata) if metadata.is_dir() && !is_link(&metadata) => true,
        Ok(_) => return Err(CoreError::Invalid("target must be a real directory".into())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if had_target {
        fs::rename(target, &backup)?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if had_target {
            fs::rename(&backup, target).map_err(|rollback| {
                CoreError::Integrity(format!(
                    "activation failed: {error}; rollback failed: {rollback}"
                ))
            })?;
        }
        return Err(error.into());
    }
    sync_directory(parent(target))?;
    if had_target {
        fs::remove_dir_all(backup)?;
        sync_directory(parent(target))?;
    }
    Ok(())
}

pub struct StagingDirectory {
    path: PathBuf,
}

impl StagingDirectory {
    pub fn new_for(target: &Path) -> Result<Self> {
        ensure_real_directory(parent(target))?;
        let path = unused_sibling(target, "staging")?;
        fs::create_dir(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn commit(self, target: &Path) -> Result<()> {
        replace_directory(&self.path, target)
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DirectoryStats {
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    pub bytes: u64,
}

/// Counts links without following them. The root itself is not counted.
pub fn scan_directory(root: &Path) -> Result<DirectoryStats> {
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err(CoreError::Invalid(
            "scan root must be a real directory".into(),
        ));
    }
    let mut result = DirectoryStats::default();
    let mut pending = vec![fs::read_dir(root)?];
    while let Some(mut children) = pending.pop() {
        let Some(child) = children.next() else {
            continue;
        };
        pending.push(children);
        let path = child?.path();
        let metadata = fs::symlink_metadata(&path)?;
        if is_link(&metadata) {
            result.symlinks += 1;
        } else if metadata.is_dir() {
            result.directories += 1;
            pending.push(fs::read_dir(path)?);
        } else if metadata.is_file() {
            result.files += 1;
            result.bytes = result
                .bytes
                .checked_add(metadata.len())
                .ok_or_else(|| CoreError::Invalid("directory size overflow".into()))?;
        } else {
            return Err(CoreError::Invalid(
                "directory contains a special file".into(),
            ));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn streaming_hash_spans_multiple_buffers_and_requires_exact_size() {
        let bytes = vec![0x97; BUFFER_SIZE * 3 + 7];
        let mut buffer = vec![0; BUFFER_SIZE];
        let mut output = Vec::new();
        let (count, digest) = hash_copy(
            &mut Cursor::new(&bytes),
            &mut output,
            Some(bytes.len() as u64),
            &mut buffer,
        )
        .unwrap();
        assert_eq!(count, bytes.len() as u64);
        assert_eq!(digest, sha256_bytes(&bytes));
        assert_eq!(output, bytes);
        assert!(hash_copy(
            &mut Cursor::new(b"long"),
            &mut std::io::sink(),
            Some(3),
            &mut buffer
        )
        .is_err());
        assert!(hash_copy(
            &mut Cursor::new(b"short"),
            &mut std::io::sink(),
            Some(6),
            &mut buffer
        )
        .is_err());
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn atomic_file_replacement_and_failed_writer_preserve_previous_data() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("中文/settings.json");
        atomic_write(&path, b"before").unwrap();
        let failure = atomic_write_with(&path, |file| {
            file.write_all(b"partial")?;
            Err(CoreError::Invalid("injected failure".into()))
        });
        assert!(failure.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"before");
        atomic_write(&path, b"after").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"after");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn staging_activation_replaces_tree_and_cleans_abandoned_work() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("runtime");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("old"), b"old").unwrap();
        let stage = StagingDirectory::new_for(&target).unwrap();
        fs::write(stage.path().join("new"), b"new").unwrap();
        stage.commit(&target).unwrap();
        assert!(!target.join("old").exists());
        assert_eq!(fs::read(target.join("new")).unwrap(), b"new");
        let abandoned = StagingDirectory::new_for(&target).unwrap();
        let path = abandoned.path().to_path_buf();
        drop(abandoned);
        assert!(!path.exists());
    }

    #[test]
    fn directory_statistics_and_regular_file_hash_match_contents() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("directory")).unwrap();
        fs::write(root.path().join("directory/empty"), []).unwrap();
        fs::write(root.path().join("data"), b"abc").unwrap();
        assert_eq!(
            scan_directory(root.path()).unwrap(),
            DirectoryStats {
                files: 2,
                directories: 1,
                symlinks: 0,
                bytes: 3
            }
        );
        assert_eq!(
            sha256_file(&root.path().join("data")).unwrap(),
            sha256_bytes(b"abc")
        );
        assert!(open_regular(root.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed_for_writes_hashes_or_scanning() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("secret"), b"keep").unwrap();
        let linked = root.path().join("linked");
        symlink(&real, &linked).unwrap();
        assert!(atomic_write(&linked.join("secret"), b"replace").is_err());
        assert!(sha256_file(&linked).is_err());
        assert_eq!(scan_directory(root.path()).unwrap().symlinks, 1);
        symlink(real.join("secret"), root.path().join("file-link")).unwrap();
        assert!(atomic_write(&root.path().join("file-link"), b"replace").is_err());
        assert_eq!(fs::read(real.join("secret")).unwrap(), b"keep");
    }
}

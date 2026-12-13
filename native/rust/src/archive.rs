// SPDX-License-Identifier: MIT
//! Bounded APK-region gzip/tar extraction. Links are deferred until regular
//! files are complete, and every parent remains confined to the staging tree.
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::MultiGzDecoder;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;
use sha2::{Digest, Sha256};

const BUFFER_BYTES: usize = 128 * 1024;
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_HARD_LINK_BYTES: u64 = 256 * 1024 * 1024;
const SIZE_ALLOWANCE: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
struct ExtractLimits {
    expected_bytes: u64,
    max_hard_link_bytes: u64,
}

fn default_hard_link_budget(expected_bytes: u64) -> u64 {
    (expected_bytes / 4)
        .saturating_add(SIZE_ALLOWANCE)
        .min(MAX_HARD_LINK_BYTES)
}

struct RegionReader {
    file: File,
    offset: u64,
    length: u64,
    position: u64,
}

impl RegionReader {
    fn duplicate(descriptor: i32, offset: i64, length: i64) -> Result<Self, String> {
        if descriptor < 0 || offset < 0 || length <= 0 || offset.checked_add(length).is_none() {
            return Err("Invalid archive descriptor region".into());
        }
        // fcntl transfers ownership only of this duplicate. Positional reads do
        // not change the AssetManager/ParcelFileDescriptor's shared cursor.
        let duplicated = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, 0) };
        if duplicated < 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        let file = unsafe { File::from_raw_fd(duplicated) };
        let end = (offset as u64) + (length as u64);
        if file.metadata().map_err(|error| error.to_string())?.len() < end {
            return Err("Archive descriptor region exceeds the source file".into());
        }
        Ok(Self {
            file,
            offset: offset as u64,
            length: length as u64,
            position: 0,
        })
    }
}

impl Read for RegionReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.position == self.length {
            return Ok(0);
        }
        let count = output.len().min((self.length - self.position) as usize);
        loop {
            match self
                .file
                .read_at(&mut output[..count], self.offset + self.position)
            {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Archive source was truncated",
                    ))
                }
                Ok(read) => {
                    self.position += read as u64;
                    return Ok(read);
                }
                Err(error) => return Err(error),
            }
        }
    }
}

struct CancelReader<'a, R> {
    source: R,
    cancellation: &'a AtomicBool,
}

impl<R: Read> Read for CancelReader<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        crate::check_cancelled(self.cancellation).map_err(io::Error::other)?;
        self.source.read(output)
    }
}

struct HashingReader<R> {
    inner: R,
    digest: Sha256,
    bytes_read: u64,
}

impl<R: Read> HashingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            digest: Sha256::new(),
            bytes_read: 0,
        }
    }

    fn finish(mut self, cancel: &AtomicBool) -> Result<(u64, String), String> {
        let mut sink = [0_u8; 64 * 1024];
        loop {
            crate::check_cancelled(cancel)?;
            let count = self.read(&mut sink).map_err(|error| error.to_string())?;
            if count == 0 {
                break;
            }
        }
        Ok((self.bytes_read, format!("{:x}", self.digest.finalize())))
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(output)?;
        if count > 0 {
            self.digest.update(&output[..count]);
            self.bytes_read = self.bytes_read.saturating_add(count as u64);
        }
        Ok(count)
    }
}

fn valid_text(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == 0 {
            return false;
        }
        if bytes[index] == b'\\' {
            if index + 3 >= bytes.len()
                || bytes[index + 1] != b'x'
                || !bytes[index + 2].is_ascii_hexdigit()
                || !bytes[index + 3].is_ascii_hexdigit()
            {
                return false;
            }
            index += 4;
        } else {
            index += 1;
        }
    }
    true
}

fn resolve_components<'a>(mut parts: Vec<&'a str>, value: &'a str) -> Result<PathBuf, String> {
    for part in value.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!("Invalid archive path: {value}"));
                }
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.iter().collect())
}

fn entry_path(name: &str) -> Result<PathBuf, String> {
    if name.starts_with('/') || !valid_text(name) {
        return Err(format!("Invalid archive path: {name}"));
    }
    resolve_components(Vec::new(), name)
}

fn link_target(entry: &Path, target: &str) -> Result<PathBuf, String> {
    if target.is_empty() || !valid_text(target) {
        return Err(format!("Invalid archive path in link target: {target}"));
    }
    let parent = entry.parent().unwrap_or_else(|| Path::new(""));
    let base = if target.starts_with('/') {
        Vec::new()
    } else {
        parent
            .components()
            .map(|part| part.as_os_str().to_str().expect("validated UTF-8 path"))
            .collect()
    };
    let resolved = resolve_components(base, target)?;
    let from: Vec<_> = parent.components().collect();
    let to: Vec<_> = resolved.components().collect();
    let common = from
        .iter()
        .zip(to.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let mut relative = PathBuf::new();
    for _ in common..from.len() {
        relative.push("..");
    }
    for part in &to[common..] {
        relative.push(part.as_os_str());
    }
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    Ok(relative)
}

/// Existing guest symlinks are permitted only when they point to a directory
/// inside this root. Newly extracted links are not installed until the end.
fn ensure_directory(
    root: &Path,
    relative: &Path,
    mut verified: Option<&mut HashSet<PathBuf>>,
) -> Result<(), String> {
    if verified
        .as_ref()
        .is_some_and(|cache| cache.contains(relative))
    {
        return Ok(());
    }
    // Deferred links may alter existing parents, so those calls always recheck
    // their complete canonical parent. Normally it was made during extraction.
    if verified.is_none() {
        if let Ok(canonical) = fs::canonicalize(root.join(relative)) {
            if !canonical.starts_with(root) || !canonical.is_dir() {
                return Err(
                    "Archive parent is outside the staging tree or is not a directory".into(),
                );
            }
            return Ok(());
        }
    }
    let mut current = root.to_path_buf();
    let mut current_relative = PathBuf::new();
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err("Invalid archive directory path".into());
        }
        current.push(component);
        current_relative.push(component);
        if verified
            .as_ref()
            .is_some_and(|cache| cache.contains(&current_relative))
        {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(_) => {
                let canonical = fs::canonicalize(&current).map_err(|error| error.to_string())?;
                if !canonical.starts_with(root) || !canonical.is_dir() {
                    return Err(
                        "Archive parent is outside the staging tree or is not a directory".into(),
                    );
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|error| error.to_string())?;
            }
            Err(error) => return Err(error.to_string()),
        }
        if let Some(cache) = verified.as_mut() {
            cache.insert(current_relative.clone());
        }
    }
    Ok(())
}

fn destination_file(
    root: &Path,
    relative: &Path,
    replace: bool,
    require_new: bool,
    verified: Option<&mut HashSet<PathBuf>>,
) -> Result<File, String> {
    ensure_directory(
        root,
        relative.parent().unwrap_or_else(|| Path::new("")),
        verified,
    )?;
    let path = root.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() && replace => {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Ok(metadata) if metadata.file_type().is_symlink() || metadata.is_dir() => {
            return Err("Archive file destination is a link or directory".into());
        }
        Ok(_) if require_new => return Err("Archive hard-link destination already exists".into()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut options = OpenOptions::new();
    options
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    if require_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    options.open(path).map_err(|error| error.to_string())
}

fn modified_time<R: Read>(entry: &mut tar::Entry<'_, R>) -> Result<SystemTime, String> {
    if let Some(extensions) = entry.pax_extensions().map_err(|error| error.to_string())? {
        for extension in extensions {
            let extension = extension.map_err(|error| error.to_string())?;
            if extension.key().map_err(|error| error.to_string())? == "mtime" {
                let text = extension.value().map_err(|error| error.to_string())?;
                let negative = text.starts_with('-');
                let unsigned = text.trim_start_matches('-');
                let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
                if whole.is_empty()
                    || !whole.bytes().all(|byte| byte.is_ascii_digit())
                    || !fraction.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err("Invalid archive modification time".into());
                }
                let seconds = whole.parse::<u64>().map_err(|error| error.to_string())?;
                let digits: String = fraction.chars().take(9).collect();
                let nanos = if digits.is_empty() {
                    0
                } else {
                    digits.parse::<u32>().map_err(|error| error.to_string())?
                        * 10_u32.pow(9 - digits.len() as u32)
                };
                let duration = Duration::new(seconds, nanos);
                return (if negative {
                    UNIX_EPOCH.checked_sub(duration)
                } else {
                    UNIX_EPOCH.checked_add(duration)
                })
                .ok_or_else(|| "Archive modification time is out of range".into());
            }
        }
    }
    UNIX_EPOCH
        .checked_add(Duration::from_secs(
            entry.header().mtime().map_err(|error| error.to_string())?,
        ))
        .ok_or_else(|| "Archive modification time is out of range".into())
}

struct DeferredLink {
    path: PathBuf,
    target: String,
    hard: bool,
}

fn copy_checked<R: Read>(
    source: &mut R,
    destination: &mut File,
    expected: u64,
    buffer: &mut [u8],
    cancellation: &AtomicBool,
) -> Result<(), String> {
    let mut written = 0_u64;
    loop {
        crate::check_cancelled(cancellation)?;
        let count = source.read(buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        written = written
            .checked_add(count as u64)
            .ok_or("Archive file size overflow")?;
        if written > expected {
            return Err("Archive file exceeds its declared size".into());
        }
        destination
            .write_all(&buffer[..count])
            .map_err(|error| error.to_string())?;
    }
    if written != expected {
        return Err("Archive file is missing or truncated".into());
    }
    Ok(())
}

fn extract_reader<R: Read, F: FnMut(i32, i32) -> Result<(), String>>(
    source: R,
    destination: &Path,
    expected_bytes: u64,
    replace: bool,
    cancellation: &AtomicBool,
    progress: F,
) -> Result<(), String> {
    extract_reader_with_limits(
        source,
        destination,
        ExtractLimits {
            expected_bytes,
            max_hard_link_bytes: default_hard_link_budget(expected_bytes),
        },
        replace,
        cancellation,
        progress,
    )
}

fn extract_reader_with_limits<R: Read, F: FnMut(i32, i32) -> Result<(), String>>(
    source: R,
    destination: &Path,
    limits: ExtractLimits,
    replace: bool,
    cancellation: &AtomicBool,
    mut progress: F,
) -> Result<(), String> {
    crate::check_cancelled(cancellation)?;
    let metadata = fs::symlink_metadata(destination).map_err(|error| error.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Archive staging root must be a real directory".into());
    }
    let root = fs::canonicalize(destination).map_err(|error| error.to_string())?;
    let expected_bytes = limits.expected_bytes;
    let maximum = expected_bytes
        .checked_add(SIZE_ALLOWANCE)
        .ok_or("Archive size limit overflow")?;
    let source = CancelReader {
        source,
        cancellation,
    };
    let decoder = MultiGzDecoder::new(BufReader::with_capacity(BUFFER_BYTES, source));
    let mut archive = tar::Archive::new(decoder);
    let mut links = Vec::new();
    let mut entries = 0_i32;
    let mut total = 0_u64;
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    // Regular files/directories never install a symlink, so verified parents
    // stay confined throughout this phase. Recheck again for deferred links.
    let mut verified_parents = HashSet::new();
    for entry in archive.entries().map_err(|error| error.to_string())? {
        crate::check_cancelled(cancellation)?;
        let mut entry = entry.map_err(|error| error.to_string())?;
        entries = entries.checked_add(1).ok_or("Too many archive entries")?;
        if entries % 500 == 0 {
            progress(entries, -1)?;
        }
        let path = entry.path().map_err(|error| error.to_string())?;
        let name = path.to_str().ok_or("Invalid archive path encoding")?;
        let relative = entry_path(name)?;
        let kind = entry.header().entry_type();
        if relative.as_os_str().is_empty() {
            if !kind.is_dir() {
                return Err("Invalid archive path: root entry must be a directory".into());
            }
            continue;
        }
        if kind.is_symlink() || kind.is_hard_link() {
            let target = entry
                .link_name()
                .map_err(|error| error.to_string())?
                .ok_or("Archive link is missing its target")?;
            let target = target
                .to_str()
                .ok_or("Invalid archive path encoding in link")?
                .to_owned();
            // Validate now, create later. Absolute guest symbolic links are
            // rewritten relative; hard-link names remain root-relative.
            if kind.is_hard_link() {
                entry_path(&target)?;
            } else {
                link_target(&relative, &target)?;
            }
            links.push(DeferredLink {
                path: relative,
                target,
                hard: kind.is_hard_link(),
            });
        } else if kind.is_dir() {
            ensure_directory(&root, &relative, Some(&mut verified_parents))?;
        } else if kind.is_file() || kind.is_gnu_sparse() || kind.as_byte() == b'7' {
            let size = entry.size();
            if size > MAX_FILE_BYTES {
                return Err("Invalid resource file size: maximum is 1 GiB".into());
            }
            total = total
                .checked_add(size)
                .ok_or("Archive extracted size overflow")?;
            if total > maximum {
                return Err("Invalid extracted resource size".into());
            }
            let mode = entry.header().mode().map_err(|error| error.to_string())? & 0o777;
            let modified = modified_time(&mut entry)?;
            let mut output = destination_file(
                &root,
                &relative,
                replace,
                false,
                Some(&mut verified_parents),
            )?;
            copy_checked(&mut entry, &mut output, size, &mut buffer, cancellation)?;
            output
                .set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|error| error.to_string())?;
            output
                .set_modified(modified)
                .map_err(|error| error.to_string())?;
        }
        // Devices, FIFOs and other special entries are deliberately not made;
        // Android /dev is supplied by the unchanged PRoot launch bindings.
    }
    // Reading through the gzip footer verifies checksum/truncation even when
    // the tar parser already encountered its end-of-archive zero blocks.
    let mut decoder = archive.into_inner();
    loop {
        crate::check_cancelled(cancellation)?;
        if decoder
            .read(&mut buffer)
            .map_err(|error| error.to_string())?
            == 0
        {
            break;
        }
    }
    progress(
        entries,
        i32::try_from(links.len()).map_err(|error| error.to_string())?,
    )?;
    let mut hard_link_total = 0_u64;
    for link in links.iter().filter(|link| link.hard) {
        crate::check_cancelled(cancellation)?;
        let source = root.join(entry_path(&link.target)?);
        let source = fs::canonicalize(source).map_err(|error| error.to_string())?;
        if !source.starts_with(&root) || !source.is_file() {
            return Err("Archive hard link points outside staging or to a non-file".into());
        }
        let path = root.join(&link.path);
        let replaceable_link = replace
            && fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink());
        if !replaceable_link && fs::canonicalize(&path).is_ok_and(|path| path == source) {
            return Err("Archive hard link would overwrite its own source".into());
        }
        let mut input = File::open(&source).map_err(|error| error.to_string())?;
        let metadata = input.metadata().map_err(|error| error.to_string())?;
        if metadata.len() > MAX_FILE_BYTES {
            return Err("Archive hard-link source exceeds the file size limit".into());
        }
        hard_link_total = hard_link_total
            .checked_add(metadata.len())
            .ok_or("Archive hard-link size overflow")?;
        if hard_link_total > limits.max_hard_link_bytes {
            return Err("Invalid extracted hard-link size".into());
        }
        let mut output = destination_file(&root, &link.path, replace, !replace, None)?;
        copy_checked(
            &mut input,
            &mut output,
            metadata.len(),
            &mut buffer,
            cancellation,
        )?;
        output
            .set_permissions(fs::Permissions::from_mode(
                metadata.permissions().mode() & 0o777,
            ))
            .map_err(|error| error.to_string())?;
    }
    for link in links.iter().filter(|link| !link.hard) {
        crate::check_cancelled(cancellation)?;
        let parent_relative = link.path.parent().unwrap_or_else(|| Path::new(""));
        ensure_directory(&root, parent_relative, None)?;
        let canonical_parent =
            fs::canonicalize(root.join(parent_relative)).map_err(|error| error.to_string())?;
        if !canonical_parent.starts_with(&root) || !canonical_parent.is_dir() {
            return Err("Archive parent is outside the staging tree or is not a directory".into());
        }
        let Some(file_name) = link.path.file_name() else {
            return Err("Invalid archive path: link has no file name".into());
        };
        let canonical_relative = canonical_parent
            .strip_prefix(&root)
            .map_err(|_| "Archive parent is outside the staging tree")?
            .join(file_name);
        if canonical_relative.to_str().is_none() {
            return Err("Invalid archive path encoding".into());
        }
        let rewritten = link_target(&canonical_relative, &link.target)?;
        let path = canonical_parent.join(file_name);
        if replace {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    fs::remove_dir(&path).map_err(|error| error.to_string())?
                }
                Ok(_) => fs::remove_file(&path).map_err(|error| error.to_string())?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        std::os::unix::fs::symlink(rewritten, path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn extract_verified_reader<R: Read, F: FnMut(i32, i32) -> Result<(), String>>(
    source: R,
    expected_sha256: &str,
    destination: &Path,
    expected_bytes: u64,
    replace: bool,
    cancellation: &AtomicBool,
    progress: F,
) -> Result<(), String> {
    if expected_sha256.len() != 64 || !expected_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid expected archive SHA-256".into());
    }
    let mut hashing = HashingReader::new(source);
    extract_reader(
        &mut hashing,
        destination,
        expected_bytes,
        replace,
        cancellation,
        progress,
    )?;
    let (_bytes, actual_sha256) = hashing.finish(cancellation)?;
    if !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "Archive SHA-256 mismatch: expected {expected_sha256}, actual {actual_sha256}"
        ));
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct ManifestFileSpec {
    bytes: u64,
    sha256: String,
}

fn file_sha256(
    path: &Path,
    expected_len: u64,
    buffer: &mut [u8],
    cancel: &AtomicBool,
) -> Result<Option<String>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !meta.is_file() || std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err("Manifest destination must be an unlinked regular file".into());
    }
    if meta.len() != expected_len {
        return Ok(None);
    }
    let mut input = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut digest = Sha256::new();
    let mut seen = 0_u64;
    loop {
        crate::check_cancelled(cancel)?;
        let n = input.read(buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        seen = seen.saturating_add(n as u64);
        if seen > expected_len {
            return Ok(None);
        }
        digest.update(&buffer[..n]);
    }
    if seen != expected_len {
        return Ok(None);
    }
    Ok(Some(format!("{:x}", digest.finalize())))
}

/// Single-pass SnowLuma manifest tar.gz extractor: hashes the whole archive while
/// streaming decompression, verifies every file's exact size & SHA-256, and skips
/// already-verified resumed files in staging.
#[allow(clippy::too_many_arguments)]
fn extract_manifest_tar_reader<R: Read, F: FnMut(&str, u64, u64) -> Result<(), String>>(
    source: R,
    expected_archive_sha256: &str,
    manifest_files_json: &str,
    destination: &Path,
    expected_unpacked_bytes: u64,
    cancellation: &AtomicBool,
    mut progress: F,
) -> Result<(), String> {
    const MAX_MANIFEST_ENTRY_BYTES: u64 = 160 * 1024 * 1024;
    crate::check_cancelled(cancellation)?;
    if expected_archive_sha256.len() != 64
        || !expected_archive_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid expected archive SHA-256".into());
    }
    let specs: HashMap<String, ManifestFileSpec> =
        serde_json::from_str(manifest_files_json).map_err(|e| format!("Invalid manifest: {e}"))?;
    let metadata = fs::symlink_metadata(destination).map_err(|e| e.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Archive staging root must be a real directory".into());
    }
    let root = fs::canonicalize(destination).map_err(|e| e.to_string())?;

    // A previous APK may have left an interrupted staging tree. Reject unlisted files and
    // aliases before updating any resumed files. The caller removes invalid staging data.
    let mut pending = vec![root.clone()];
    while let Some(parent) = pending.pop() {
        for item in fs::read_dir(parent).map_err(|e| e.to_string())? {
            crate::check_cancelled(cancellation)?;
            let path = item.map_err(|e| e.to_string())?.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(&root)
                    .ok()
                    .and_then(Path::to_str)
                    .ok_or("Invalid staging path")?;
                if !meta.is_file()
                    || std::os::unix::fs::MetadataExt::nlink(&meta) != 1
                    || !specs.contains_key(name)
                {
                    return Err("Unexpected file in manifest staging directory".into());
                }
            }
        }
    }
    let mut hashing = HashingReader::new(source);
    let cancel_reader = CancelReader {
        source: &mut hashing,
        cancellation,
    };
    let decoder = MultiGzDecoder::new(BufReader::with_capacity(BUFFER_BYTES, cancel_reader));
    let mut archive = tar::Archive::new(decoder);
    let mut seen = HashSet::with_capacity(specs.len());
    let mut verified_parents = HashSet::new();
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    let mut total = 0_u64;

    for entry in archive.entries().map_err(|e| e.to_string())? {
        crate::check_cancelled(cancellation)?;
        let mut entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.header().entry_type();
        if !kind.is_file() || kind.is_symlink() || kind.is_hard_link() {
            return Err("Manifest archive contains non-regular entry".into());
        }
        let raw_name = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_str()
            .ok_or("Invalid archive path encoding")?
            .to_owned();
        let relative = entry_path(&raw_name)?;
        let Some(spec) = specs.get(&raw_name) else {
            return Err(format!("Unexpected manifest archive entry: {raw_name}"));
        };
        if !seen.insert(raw_name.clone()) {
            return Err(format!("Duplicate manifest archive entry: {raw_name}"));
        }
        let size = entry.size();
        if size != spec.bytes || size > MAX_MANIFEST_ENTRY_BYTES {
            return Err(format!("Invalid manifest entry size: {raw_name}"));
        }
        ensure_directory(
            &root,
            relative.parent().unwrap_or_else(|| Path::new("")),
            Some(&mut verified_parents),
        )?;
        let target = root.join(&relative);
        let already_valid = file_sha256(&target, size, &mut buffer, cancellation)?
            .is_some_and(|digest| digest.eq_ignore_ascii_case(&spec.sha256));
        let mode = if matches!(raw_name.as_str(), "node" | "launcher.sh") {
            0o700
        } else {
            0o600
        };
        if already_valid {
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&target)
                .and_then(|f| f.set_permissions(fs::Permissions::from_mode(mode)))
                .map_err(|e| e.to_string())?;
            let mut skipped = 0_u64;
            while skipped < size {
                crate::check_cancelled(cancellation)?;
                let want = (size - skipped).min(buffer.len() as u64) as usize;
                let n = entry.read(&mut buffer[..want]).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("Archive entry truncated while skipping".into());
                }
                skipped += n as u64;
            }
            total = total
                .checked_add(size)
                .ok_or("Archive extracted size overflow")?;
        } else {
            let mut output =
                destination_file(&root, &relative, false, false, Some(&mut verified_parents))?;
            let mut file_hash = Sha256::new();
            let mut written = 0_u64;
            loop {
                crate::check_cancelled(cancellation)?;
                let n = entry.read(&mut buffer).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                written = written
                    .checked_add(n as u64)
                    .ok_or("Archive file size overflow")?;
                total = total
                    .checked_add(n as u64)
                    .ok_or("Archive extracted size overflow")?;
                if written > size || total > expected_unpacked_bytes {
                    return Err("Manifest archive exceeded declared size".into());
                }
                output.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
                file_hash.update(&buffer[..n]);
            }
            if written != size {
                return Err("Manifest archive file truncated".into());
            }
            let actual_file_hash = format!("{:x}", file_hash.finalize());
            if !actual_file_hash.eq_ignore_ascii_case(&spec.sha256) {
                return Err(format!("Manifest file SHA-256 mismatch: {raw_name}"));
            }
            output
                .set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|e| e.to_string())?;
        }
        progress(&raw_name, total, expected_unpacked_bytes)?;
    }

    if seen.len() != specs.len() || total != expected_unpacked_bytes {
        return Err("Manifest archive incomplete".into());
    }
    let mut decoder = archive.into_inner();
    loop {
        crate::check_cancelled(cancellation)?;
        if decoder.read(&mut buffer).map_err(|e| e.to_string())? == 0 {
            break;
        }
    }
    drop(decoder);
    let (_bytes, actual_archive_sha) = hashing.finish(cancellation)?;
    if !actual_archive_sha.eq_ignore_ascii_case(expected_archive_sha256) {
        return Err("Manifest archive SHA-256 mismatch".into());
    }
    Ok(())
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_astrbot_android_core_NativeArchive_extractNative(
    mut env: JNIEnv,
    _class: JClass,
    descriptor: jint,
    offset: jlong,
    length: jlong,
    destination: JString,
    expected_bytes: jlong,
    replace: jboolean,
    progress: JObject,
    cancellation: jlong,
) {
    crate::jni_call(&mut env, |env| {
        if expected_bytes < 0 || progress.is_null() {
            return Err("Invalid native archive arguments".into());
        }
        let destination: String = env
            .get_string(&destination)
            .map_err(|error| error.to_string())?
            .into();
        let token = crate::cancellation(cancellation)?;
        let source = RegionReader::duplicate(descriptor, offset, length)?;
        let result = extract_reader(
            source,
            Path::new(&destination),
            expected_bytes as u64,
            replace != 0,
            &token,
            |entries, links| {
                env.call_method(
                    &progress,
                    "onProgress",
                    "(II)V",
                    &[JValue::Int(entries), JValue::Int(links)],
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
            },
        );
        if let Err(message) = &result {
            if message.starts_with("Invalid archive path") && !env.exception_check().unwrap_or(true)
            {
                let _ = env.throw_new("java/lang/IllegalArgumentException", message);
            }
        }
        result
    });
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_astrbot_android_core_NativeArchive_extractVerifiedNative(
    mut env: JNIEnv,
    _class: JClass,
    descriptor: jint,
    offset: jlong,
    length: jlong,
    expected_sha256: JString,
    destination: JString,
    expected_bytes: jlong,
    replace: jboolean,
    progress: JObject,
    cancellation: jlong,
) {
    crate::jni_call(&mut env, |env| {
        if expected_bytes < 0 || progress.is_null() {
            return Err("Invalid native archive arguments".into());
        }
        let expected_sha256: String = env
            .get_string(&expected_sha256)
            .map_err(|error| error.to_string())?
            .into();
        let destination: String = env
            .get_string(&destination)
            .map_err(|error| error.to_string())?
            .into();
        let token = crate::cancellation(cancellation)?;
        let source = RegionReader::duplicate(descriptor, offset, length)?;
        let result = extract_verified_reader(
            source,
            &expected_sha256,
            Path::new(&destination),
            expected_bytes as u64,
            replace != 0,
            &token,
            |entries, links| {
                env.call_method(
                    &progress,
                    "onProgress",
                    "(II)V",
                    &[JValue::Int(entries), JValue::Int(links)],
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
            },
        );
        if let Err(message) = &result {
            if message.starts_with("Invalid archive path") && !env.exception_check().unwrap_or(true)
            {
                let _ = env.throw_new("java/lang/IllegalArgumentException", message);
            }
        }
        result
    });
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_astrbot_android_core_NativeArchive_extractManifestTarNative(
    mut env: JNIEnv,
    _class: JClass,
    descriptor: jint,
    offset: jlong,
    length: jlong,
    expected_archive_sha256: JString,
    manifest_files_json: JString,
    destination: JString,
    expected_unpacked_bytes: jlong,
    progress: JObject,
    cancellation: jlong,
) {
    crate::jni_call(&mut env, |env| {
        if expected_unpacked_bytes < 0 || progress.is_null() {
            return Err("Invalid native manifest archive arguments".into());
        }
        let expected_archive_sha256: String = env
            .get_string(&expected_archive_sha256)
            .map_err(|error| error.to_string())?
            .into();
        let manifest_files_json: String = env
            .get_string(&manifest_files_json)
            .map_err(|error| error.to_string())?
            .into();
        let destination: String = env
            .get_string(&destination)
            .map_err(|error| error.to_string())?
            .into();
        let token = crate::cancellation(cancellation)?;
        let source = RegionReader::duplicate(descriptor, offset, length)?;
        extract_manifest_tar_reader(
            source,
            &expected_archive_sha256,
            &manifest_files_json,
            Path::new(&destination),
            expected_unpacked_bytes as u64,
            &token,
            |name, written, total| {
                env.with_local_frame(4, |env| -> jni::errors::Result<()> {
                    let jname = JObject::from(env.new_string(name)?);
                    env.call_method(
                        &progress,
                        "onProgress",
                        "(Ljava/lang/String;JJ)V",
                        &[
                            JValue::Object(&jname),
                            JValue::Long(written as jlong),
                            JValue::Long(total as jlong),
                        ],
                    )?;
                    Ok(())
                })
                .map_err(|error| error.to_string())
            },
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::{Cursor, Seek, SeekFrom};
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "whaletalk-archive-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn root(&self) -> PathBuf {
            let root = self.0.join("guest");
            fs::create_dir(&root).unwrap();
            root
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(build: impl FnOnce(&mut tar::Builder<GzEncoder<Vec<u8>>>)) -> Vec<u8> {
        let gzip = GzEncoder::new(Vec::new(), Compression::fast());
        let mut builder = tar::Builder::new(gzip);
        build(&mut builder);
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn file(builder: &mut tar::Builder<GzEncoder<Vec<u8>>>, name: &str, content: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o640);
        header.set_mtime(1_600_000_000);
        header.set_cksum();
        builder.append_data(&mut header, name, content).unwrap();
    }

    fn link(builder: &mut tar::Builder<GzEncoder<Vec<u8>>>, name: &str, target: &str, hard: bool) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(if hard {
            tar::EntryType::Link
        } else {
            tar::EntryType::Symlink
        });
        header.set_size(0);
        header.set_mode(0o777);
        header.set_mtime(0);
        header.set_link_name(target).unwrap();
        header.set_cksum();
        builder.append_data(&mut header, name, io::empty()).unwrap();
    }

    fn extract(bytes: &[u8], root: &Path, expected: u64, replace: bool) -> Result<(), String> {
        extract_reader(
            Cursor::new(bytes),
            root,
            expected,
            replace,
            &AtomicBool::new(false),
            |_, _| Ok(()),
        )
    }

    #[test]
    fn descriptor_region_preserves_source_cursor_and_ownership() {
        let sandbox = Sandbox::new();
        let source = sandbox.0.join("region");
        fs::write(&source, b"prefix-content-suffix").unwrap();
        let mut original = File::open(&source).unwrap();
        original.seek(SeekFrom::Start(2)).unwrap();
        let mut region = RegionReader::duplicate(original.as_raw_fd(), 7, 7).unwrap();
        let mut bytes = Vec::new();
        region.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"content");
        drop(region);
        assert_eq!(original.stream_position().unwrap(), 2);
        assert!(original.metadata().is_ok());
        assert!(RegionReader::duplicate(original.as_raw_fd(), 7, i64::MAX).is_err());
        assert!(RegionReader::duplicate(original.as_raw_fd(), 0, 100).is_err());
    }

    #[test]
    fn unix_paths_and_guest_links_keep_existing_normalization_rules() {
        assert_eq!(
            entry_path("./usr//lib/../bin").unwrap(),
            Path::new("usr/bin")
        );
        assert_eq!(
            entry_path("system/\\x80file").unwrap(),
            Path::new("system/\\x80file")
        );
        for name in [
            "/absolute",
            "../escape",
            "usr/../../escape",
            "bad\\name",
            "bad\\x0q",
            "bad\0name",
        ] {
            assert!(entry_path(name).is_err(), "accepted {name:?}");
        }
        assert_eq!(
            link_target(Path::new("usr/lib/current"), "/usr/bin").unwrap(),
            Path::new("../bin")
        );
        assert_eq!(
            link_target(Path::new("usr/current"), ".").unwrap(),
            Path::new(".")
        );
        assert_eq!(
            link_target(Path::new("root-link"), "/").unwrap(),
            Path::new(".")
        );
        assert!(link_target(Path::new("usr/current"), "../../outside").is_err());
    }

    #[test]
    fn unicode_multi_buffer_files_and_metadata_are_preserved() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let content = "鲸语🐳".repeat(40_000).into_bytes();
        let name = format!("usr/{}/state", "long-鲸语".repeat(20));
        let bytes = fixture(|builder| file(builder, &name, &content));
        extract(&bytes, &root, content.len() as u64, false).unwrap();
        let restored = root.join(name);
        assert_eq!(fs::read(&restored).unwrap(), content);
        let metadata = fs::metadata(restored).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o640);
        assert_eq!(
            metadata.modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_600_000_000)
        );
    }

    #[test]
    fn pax_fractional_mtime_is_preserved() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            builder
                .append_pax_extensions([("mtime", b"1600000000.123456789".as_slice())])
                .unwrap();
            file(builder, "state", b"pax");
        });
        extract(&bytes, &root, 3, false).unwrap();
        assert_eq!(
            fs::metadata(root.join("state"))
                .unwrap()
                .modified()
                .unwrap(),
            UNIX_EPOCH + Duration::new(1_600_000_000, 123_456_789)
        );
    }

    #[test]
    fn old_gnu_sparse_files_expand_holes_instead_of_being_ignored() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            let mut header = tar::Header::new_gnu();
            header.set_path("sparse").unwrap();
            header.set_entry_type(tar::EntryType::GNUSparse);
            header.set_size(3);
            header.set_mode(0o600);
            header.set_mtime(0);
            let gnu = header.as_gnu_mut().unwrap();
            gnu.set_real_size(1027);
            gnu.sparse[0].set_offset(1024);
            gnu.sparse[0].set_length(3);
            header.set_cksum();
            builder.append(&header, b"abc".as_slice()).unwrap();
        });
        extract(&bytes, &root, 1027, false).unwrap();
        let content = fs::read(root.join("sparse")).unwrap();
        assert_eq!(content.len(), 1027);
        assert!(content[..1024].iter().all(|byte| *byte == 0));
        assert_eq!(&content[1024..], b"abc");
    }

    #[test]
    fn deferred_links_and_hard_link_copies_preserve_guest_scope() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            link(builder, "usr/current", "data/state", false);
            link(builder, "root-current", "/usr/data/state", false);
            link(builder, "copy", "usr/data/state", true);
            file(builder, "usr/data/state", b"fixture");
        });
        extract(&bytes, &root, 7, false).unwrap();
        assert_eq!(fs::read(root.join("usr/current")).unwrap(), b"fixture");
        assert_eq!(
            fs::read_link(root.join("root-current")).unwrap(),
            Path::new("usr/data/state")
        );
        assert_eq!(fs::read(root.join("copy")).unwrap(), b"fixture");
        use std::os::unix::fs::MetadataExt;
        assert_ne!(
            fs::metadata(root.join("copy")).unwrap().ino(),
            fs::metadata(root.join("usr/data/state")).unwrap().ino()
        );
    }

    #[test]
    fn overlay_hard_link_replaces_a_symbolic_alias_to_its_source() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        fs::write(root.join("source"), b"retained").unwrap();
        std::os::unix::fs::symlink("source", root.join("alias")).unwrap();
        let bytes = fixture(|builder| link(builder, "alias", "source", true));
        extract(&bytes, &root, 0, true).unwrap();
        assert_eq!(fs::read(root.join("alias")).unwrap(), b"retained");
        assert!(!fs::symlink_metadata(root.join("alias"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(root.join("source")).unwrap(), b"retained");
        let self_link = fixture(|builder| link(builder, "source", "source", true));
        assert!(extract(&self_link, &root, 0, true).is_err());
        assert_eq!(fs::read(root.join("source")).unwrap(), b"retained");
    }

    #[test]
    fn existing_outside_parents_are_blocked_but_overlay_leaf_links_are_unlinked() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let outside = sandbox.0.join("outside");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("redirect")).unwrap();
        let bytes = fixture(|builder| file(builder, "redirect/blocked", b"bad"));
        assert!(extract(&bytes, &root, 3, true).is_err());
        assert!(!outside.join("blocked").exists());
        let retained = outside.join("retained");
        fs::write(&retained, b"retained").unwrap();
        std::os::unix::fs::symlink(&retained, root.join("state")).unwrap();
        let bytes = fixture(|builder| file(builder, "state", b"overlay"));
        extract(&bytes, &root, 7, true).unwrap();
        assert_eq!(fs::read(root.join("state")).unwrap(), b"overlay");
        assert_eq!(fs::read(retained).unwrap(), b"retained");
        assert!(!fs::symlink_metadata(root.join("state"))
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn checksum_truncation_and_unpacked_size_limits_are_enforced() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| file(builder, "state", b"fixture"));
        assert!(extract(&bytes[..bytes.len() - 5], &root, 7, false).is_err());
        let mut corrupt = bytes.clone();
        let checksum = corrupt.len() - 8;
        corrupt[checksum] ^= 1;
        assert!(extract(&corrupt, &root, 7, false).is_err());
        let bytes =
            fixture(|builder| file(builder, "too-large", &vec![0; SIZE_ALLOWANCE as usize + 1]));
        assert!(extract(&bytes, &root, 0, false).is_err());
        assert!(!root.join("too-large").exists());
        assert!(extract(&bytes, &root, u64::MAX, false).is_err());
    }

    #[test]
    fn deferred_symlink_through_symlink_cannot_escape_staging_root() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let escape = fixture(|builder| {
            link(builder, "a/b/c/loop", "/", false);
            link(builder, "a/b/c/loop/escape", "../../outside", false);
        });
        assert!(extract(&escape, &root, 0, false).is_err());
        assert!(fs::symlink_metadata(root.join("escape")).is_err());

        let merged_root = sandbox.0.join("merged-usr");
        fs::create_dir(&merged_root).unwrap();
        let merged = fixture(|builder| {
            file(builder, "usr/bin/placeholder", b"ok");
            file(builder, "etc/alternatives/awk", b"awk-bin");
            link(builder, "bin", "usr/bin", false);
            link(builder, "bin/awk", "/etc/alternatives/awk", false);
        });
        extract(&merged, &merged_root, 9, false).unwrap();
        assert_eq!(
            fs::read_link(merged_root.join("usr/bin/awk")).unwrap(),
            Path::new("../../etc/alternatives/awk")
        );
        assert_eq!(fs::read(merged_root.join("bin/awk")).unwrap(), b"awk-bin");
    }

    #[test]
    fn hard_link_copies_enforce_total_size_budget() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            file(builder, "base.bin", &[b'x'; 64]);
            link(builder, "copy-1.bin", "base.bin", true);
            link(builder, "copy-2.bin", "base.bin", true);
            link(builder, "copy-3.bin", "base.bin", true);
        });
        let blocked = extract_reader_with_limits(
            Cursor::new(&bytes),
            &root,
            ExtractLimits {
                expected_bytes: 64,
                max_hard_link_bytes: 128,
            },
            false,
            &AtomicBool::new(false),
            |_, _| Ok(()),
        );
        assert!(blocked.is_err());
        assert!(!root.join("copy-3.bin").exists());

        let allowed_root = sandbox.0.join("allowed-hardlinks");
        fs::create_dir(&allowed_root).unwrap();
        extract_reader_with_limits(
            Cursor::new(&bytes),
            &allowed_root,
            ExtractLimits {
                expected_bytes: 64,
                max_hard_link_bytes: 192,
            },
            false,
            &AtomicBool::new(false),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(fs::read(allowed_root.join("copy-3.bin")).unwrap().len(), 64);

        let default_root = sandbox.0.join("default-hardlink-budget");
        fs::create_dir(&default_root).unwrap();
        let amplification = fixture(|builder| {
            file(builder, "base.bin", &vec![b'x'; 65_536]);
            for index in 0..17 {
                link(builder, &format!("copy-{index}.bin"), "base.bin", true);
            }
        });
        assert!(extract(&amplification, &default_root, 65_536, false).is_err());
    }

    #[test]
    fn single_pass_verified_extract_and_manifest_tar_enforce_sha256_and_resume() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            file(builder, "node", b"node-binary");
            file(builder, "native/hook.so", b"hook-payload");
        });
        let archive_sha = format!("{:x}", Sha256::digest(&bytes));
        extract_verified_reader(
            Cursor::new(&bytes),
            &archive_sha,
            &root,
            23,
            false,
            &AtomicBool::new(false),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(fs::read(root.join("node")).unwrap(), b"node-binary");

        // Wrong archive SHA-256 is rejected
        let bad_root = sandbox.0.join("bad-sha");
        fs::create_dir(&bad_root).unwrap();
        assert!(extract_verified_reader(
            Cursor::new(&bytes),
            &"0".repeat(64),
            &bad_root,
            23,
            false,
            &AtomicBool::new(false),
            |_, _| Ok(()),
        )
        .is_err());

        // Manifest tar extraction + resume skips already-valid file
        let manifest_root = sandbox.0.join("manifest-extract");
        fs::create_dir(&manifest_root).unwrap();
        let node_sha = format!("{:x}", Sha256::digest(b"node-binary"));
        let hook_sha = format!("{:x}", Sha256::digest(b"hook-payload"));
        let manifest_json = serde_json::json!({
            "node": {"bytes": 11, "sha256": node_sha},
            "native/hook.so": {"bytes": 12, "sha256": hook_sha},
        })
        .to_string();
        extract_manifest_tar_reader(
            Cursor::new(&bytes),
            &archive_sha,
            &manifest_json,
            &manifest_root,
            23,
            &AtomicBool::new(false),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(
            fs::metadata(manifest_root.join("node"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        // Second run resumes cleanly over existing verified files
        extract_manifest_tar_reader(
            Cursor::new(&bytes),
            &archive_sha,
            &manifest_json,
            &manifest_root,
            23,
            &AtomicBool::new(false),
            |_, _, _| Ok(()),
        )
        .unwrap();
    }

    #[test]
    fn cancellation_is_observed_during_native_entry_processing() {
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        let bytes = fixture(|builder| {
            for index in 0..1000 {
                file(builder, &format!("entry-{index:04}"), b"");
            }
        });
        let token = AtomicBool::new(false);
        let result = extract_reader(
            Cursor::new(bytes),
            &root,
            0,
            false,
            &token,
            |entries, links| {
                if links < 0 && entries >= 500 {
                    token.store(true, Ordering::Release);
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(!root.join("entry-0999").exists());
    }

    /// Cloud release validation uses the exact assets recovered from the signed
    /// previous release; this test never downloads or substitutes a tiny image.
    #[test]
    #[ignore = "requires WHALETALK_RUNTIME_ASSETS pointing to recovered complete ARM64 assets"]
    fn complete_runtime_overlay() {
        let assets = PathBuf::from(
            std::env::var_os("WHALETALK_RUNTIME_ASSETS")
                .expect("WHALETALK_RUNTIME_ASSETS is required"),
        );
        let sandbox = Sandbox::new();
        let root = sandbox.root();
        for (directory, archive) in [
            ("bootstrap/arm64-v8a", "ubuntu.tar.bin"),
            ("desktop-snapshot/arm64-v8a", "desktop.tar.bin"),
        ] {
            let manifest: serde_json::Value = serde_json::from_slice(
                &fs::read(assets.join(directory).join("manifest.json")).unwrap(),
            )
            .unwrap();
            let expected = manifest["unpackedBytes"].as_u64().expect("unpackedBytes");
            if directory.starts_with("desktop") {
                for removed in manifest["removed"]
                    .as_array()
                    .expect("desktop removed entries")
                {
                    let relative = entry_path(removed.as_str().expect("removed path")).unwrap();
                    assert!(!relative.as_os_str().is_empty());
                    ensure_directory(
                        &root,
                        relative.parent().unwrap_or_else(|| Path::new("")),
                        None,
                    )
                    .unwrap();
                    let path = root.join(relative);
                    match fs::symlink_metadata(&path) {
                        Ok(metadata) if metadata.is_dir() => fs::remove_dir(path).unwrap(),
                        Ok(_) => fs::remove_file(path).unwrap(),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => panic!("Cannot remove overlay entry: {error}"),
                    }
                }
            }
            let source = File::open(assets.join(directory).join(archive)).unwrap();
            let token = AtomicBool::new(false);
            extract_verified_reader(
                source,
                manifest["sha256"].as_str().unwrap(),
                &root,
                expected,
                directory.starts_with("desktop"),
                &token,
                |entries, links| {
                    if links >= 0 {
                        eprintln!(
                            "{directory}: extracted {entries} entries, preparing {links} links"
                        );
                    }
                    Ok(())
                },
            )
            .unwrap();
        }
        let snow = assets.join("snowluma/arm64-v8a");
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(snow.join("manifest.json")).unwrap()).unwrap();
        let runtime = sandbox.0.join("snowluma");
        fs::create_dir(&runtime).unwrap();
        extract_manifest_tar_reader(
            File::open(snow.join("runtime.tar.bin")).unwrap(),
            manifest["sha256"].as_str().unwrap(),
            &manifest["files"].to_string(),
            &runtime,
            manifest["unpackedBytes"].as_u64().unwrap(),
            &AtomicBool::new(false),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert!(runtime.join("node").is_file());
        assert!(runtime.join("index.mjs").is_file());
        for relative in [
            "usr/bin/env",
            "usr/bin/python3",
            "opt/astrbot/main.py",
            "opt/astrbot-venv/pyvenv.cfg",
            "var/lib/astrbot-manager/desktop-packages.json",
        ] {
            assert!(
                root.join(relative).is_file(),
                "Missing runtime file: {relative}"
            );
        }
        assert!(
            !root.join("opt/qq").exists(),
            "QQ remains separately bundled, rather than an obsolete guest copy"
        );
    }
}

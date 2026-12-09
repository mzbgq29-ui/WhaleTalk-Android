//! Android-compatible portable-v2 and shared-v1 backup containers.
//!
//! Imports produce an exclusively owned, verified transfer tree. In particular the
//! shared `home/.config/QQ` scope is never mapped onto the live Windows `qq-home`.
//! A supervisor can subsequently activate selected application scopes while stopped.

use crate::archive::{create_safe_symlink, resolve_link, validate_relative_path};
use crate::files::{self, StagingDirectory, BUFFER_SIZE};
use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use zip::write::SimpleFileOptions;

pub const PORTABLE_SCOPES: &[&str] = &["astrbot", "snowluma"];
pub const SHARED_SCOPES: &[&str] = &["astrbot", "snowluma", "home/.config/QQ"];
pub const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024 * 1024;
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 50_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupKind {
    Portable,
    Shared,
}

impl BackupKind {
    pub fn format(self) -> &'static str {
        match self {
            Self::Portable => "bigfish-portable-v2",
            Self::Shared => "whaletalk-shared-v1",
        }
    }

    pub fn schema(self) -> u32 {
        match self {
            Self::Portable => 2,
            Self::Shared => 1,
        }
    }

    pub fn scopes(self) -> &'static [&'static str] {
        match self {
            Self::Portable => PORTABLE_SCOPES,
            Self::Shared => SHARED_SCOPES,
        }
    }

    fn contains(self, name: &str) -> bool {
        self.scopes()
            .iter()
            .any(|scope| name == *scope || name.starts_with(&format!("{scope}/")))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BackupVersions {
    pub components: BTreeMap<String, String>,
    pub compatibility_key: String,
    /// Only explicitly approved source identities may cross platform boundaries.
    pub legacy_compatibility_keys: BTreeSet<String>,
}

impl BackupVersions {
    fn json(&self) -> Result<BTreeMap<String, String>> {
        if self.compatibility_key.is_empty() || self.components.contains_key("compatibilityKey") {
            return Err(CoreError::Invalid(
                "invalid backup compatibility identity".into(),
            ));
        }
        let mut result = self.components.clone();
        result.insert("compatibilityKey".into(), self.compatibility_key.clone());
        Ok(result)
    }

    fn accepts(&self, value: &str) -> bool {
        !value.is_empty()
            && (value == self.compatibility_key || self.legacy_compatibility_keys.contains(value))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BackupEntry {
    pub name: String,
    pub kind: EntryKind,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub executable: bool,
    #[serde(default)]
    pub target: String,
}

impl BackupEntry {
    fn directory(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: EntryKind::Directory,
            bytes: 0,
            sha256: String::new(),
            executable: false,
            target: String::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub schema: u32,
    pub format: String,
    pub id: String,
    pub created_at: u64,
    pub versions: BTreeMap<String, String>,
    pub scopes: Vec<String>,
    pub qq_sessions_included: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caches_excluded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<bool>,
    pub entries: Vec<BackupEntry>,
}

impl BackupManifest {
    pub fn kind(&self) -> Result<BackupKind> {
        match (self.schema, self.format.as_str()) {
            (2, "bigfish-portable-v2") => Ok(BackupKind::Portable),
            (1, "whaletalk-shared-v1") => Ok(BackupKind::Shared),
            _ => Err(CoreError::Invalid(
                "unsupported backup schema or format".into(),
            )),
        }
    }

    pub fn info(&self) -> BackupInfo {
        BackupInfo {
            id: self.id.clone(),
            created_at: self.created_at,
            bytes: self.entries.iter().map(|entry| entry.bytes).sum(),
            count: self.entries.len(),
            versions: self
                .versions
                .iter()
                .filter(|(key, _)| key.as_str() != "compatibilityKey")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            automatic: self.automatic.unwrap_or(false),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupInfo {
    pub id: String,
    pub created_at: u64,
    pub bytes: u64,
    pub count: usize,
    pub versions: BTreeMap<String, String>,
    pub automatic: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Complete {
    manifest_sha256: String,
    entries: usize,
}

/// Exact SharedBackupPolicy exclusions, including media under QQ's nt_data.
pub fn shared_excluded(relative: &str) -> bool {
    let normalized = relative.replace('\\', "/");
    let normalized = normalized.trim().trim_start_matches('/');
    if normalized.is_empty() {
        return true;
    }
    let parts: Vec<_> = normalized.split('/').map(str::to_lowercase).collect();
    let skipped = [
        "cache",
        "code cache",
        "code_cache",
        "gpucache",
        "gpu_cache",
        "dawncache",
        "shadercache",
        "crash_files",
        "crashpad",
        "logs",
        "log",
        "tmp",
        "temp",
        ".cache",
        "cachestorage",
        "service worker",
        "service-worker",
        "cacheddata",
        "cached data",
        "thumbnails",
    ];
    if parts.iter().any(|part| skipped.contains(&part.as_str())) {
        return true;
    }
    let last = parts.last().map(String::as_str).unwrap_or("");
    if last.ends_with(".log") || last.ends_with(".tmp") || last == "core" {
        return true;
    }
    let media = ["pic", "video", "emojis", "emoji", "pfile", "nt_emoji"];
    parts.iter().any(|part| part == "nt_data")
        && parts.iter().any(|part| media.contains(&part.as_str()))
}

pub fn shared_retain(relative: &str) -> bool {
    let normalized = relative.replace('\\', "/");
    let normalized = normalized.trim().trim_start_matches('/');
    BackupKind::Shared.contains(normalized) && !shared_excluded(normalized)
}

pub fn ids_to_delete(created_at_by_id: &[(String, u64)], keep: usize) -> Result<Vec<String>> {
    if keep == 0 {
        return Err(CoreError::Invalid(
            "backup retention must keep at least one archive".into(),
        ));
    }
    let mut values: Vec<_> = created_at_by_id.iter().collect();
    values.sort_by_key(|value| std::cmp::Reverse(value.1));
    Ok(values
        .into_iter()
        .skip(keep)
        .map(|value| value.0.clone())
        .collect())
}

fn utf16_order(left: &str, right: &str) -> std::cmp::Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

fn validate_name(name: &str) -> Result<()> {
    if name.encode_utf16().count() > 1024 {
        return Err(CoreError::Invalid(
            "backup path exceeds the supported length".into(),
        ));
    }
    validate_relative_path(name)?;
    Ok(())
}

fn valid_link(kind: BackupKind, name: &str, target: &str) -> Result<String> {
    if target.encode_utf16().count() > 1024 {
        return Err(CoreError::Invalid("backup link target is too long".into()));
    }
    if kind == BackupKind::Shared && target != "." {
        // Shared-v1 accepts normalized relative targets (leading .. is meaningful).
        let mut normalized: Vec<&str> = Vec::new();
        for part in target.split('/') {
            match part {
                "." | "" => continue,
                ".." if normalized.last().is_some_and(|value| *value != "..") => {
                    normalized.pop();
                }
                _ => normalized.push(part),
            }
        }
        if normalized.join("/") != target {
            return Err(CoreError::Invalid(
                "shared backup link target is not normalized".into(),
            ));
        }
    }
    let resolved = resolve_link(name, target)?;
    if !kind.contains(&resolved) {
        return Err(CoreError::Invalid(
            "backup link leaves declared data scopes".into(),
        ));
    }
    Ok(resolved)
}

pub fn validate_manifest(manifest: &BackupManifest, versions: &BackupVersions) -> Result<()> {
    let kind = manifest.kind()?;
    let id = Uuid::parse_str(&manifest.id)
        .map_err(|_| CoreError::Invalid("backup id is not a UUID".into()))?;
    if id.to_string() != manifest.id
        || !manifest
            .scopes
            .iter()
            .map(String::as_str)
            .eq(kind.scopes().iter().copied())
        || manifest.qq_sessions_included != (kind == BackupKind::Shared)
        || (kind == BackupKind::Shared && manifest.caches_excluded != Some(true))
    {
        return Err(CoreError::Invalid(
            "invalid backup identity or data scopes".into(),
        ));
    }
    if !manifest
        .versions
        .get("compatibilityKey")
        .is_some_and(|key| versions.accepts(key))
    {
        return Err(CoreError::Invalid(
            "backup runtime compatibility key is not approved".into(),
        ));
    }
    validate_entries(kind, &manifest.entries)
}

fn validate_entries(kind: BackupKind, entries: &[BackupEntry]) -> Result<()> {
    if !(kind.scopes().len()..=MAX_ENTRIES).contains(&entries.len()) {
        return Err(CoreError::Invalid("invalid backup entry count".into()));
    }
    let by_name: BTreeMap<_, _> = entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry))
        .collect();
    let mut aliases = BTreeMap::new();
    if by_name.len() != entries.len()
        || kind.scopes().iter().any(|scope| {
            by_name
                .get(scope)
                .is_none_or(|entry| entry.kind != EntryKind::Directory)
        })
        || (kind == BackupKind::Portable
            && entries
                .windows(2)
                .any(|pair| utf16_order(&pair[0].name, &pair[1].name).is_gt()))
    {
        return Err(CoreError::Invalid(
            "backup has duplicate, unsorted or missing scope entries".into(),
        ));
    }
    let mut total = 0_u64;
    for entry in entries {
        validate_name(&entry.name)?;
        if !kind.contains(&entry.name)
            || (kind == BackupKind::Shared && !shared_retain(&entry.name))
        {
            return Err(CoreError::Invalid(
                "backup path is outside retained data scopes".into(),
            ));
        }
        let parts: Vec<_> = entry.name.split('/').collect();
        for end in 1..=parts.len() {
            let prefix = parts[..end].join("/");
            if let Some(previous) = aliases.insert(prefix.to_lowercase(), prefix.clone()) {
                if previous != prefix {
                    return Err(CoreError::Invalid("backup has case-aliased paths".into()));
                }
            }
            if end < parts.len()
                && !(kind == BackupKind::Shared
                    && matches!(prefix.as_str(), "home" | "home/.config"))
                && by_name
                    .get(prefix.as_str())
                    .is_none_or(|value| value.kind != EntryKind::Directory)
            {
                return Err(CoreError::Invalid(
                    "backup parent directory is missing or linked".into(),
                ));
            }
        }
        match entry.kind {
            EntryKind::File => {
                if entry.bytes > MAX_FILE_BYTES
                    || entry.sha256.len() != 64
                    || !entry
                        .sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                    || !entry.target.is_empty()
                {
                    return Err(CoreError::Invalid("invalid backup file record".into()));
                }
                total = total
                    .checked_add(entry.bytes)
                    .ok_or_else(|| CoreError::Invalid("backup size overflow".into()))?;
                if total > MAX_UNPACKED_BYTES {
                    return Err(CoreError::Invalid(
                        "backup exceeds unpacked size limit".into(),
                    ));
                }
            }
            EntryKind::Directory => {
                if entry.bytes != 0
                    || !entry.sha256.is_empty()
                    || !entry.target.is_empty()
                    || entry.executable
                {
                    return Err(CoreError::Invalid("invalid backup directory record".into()));
                }
            }
            EntryKind::Symlink => {
                if entry.bytes != 0 || !entry.sha256.is_empty() || entry.executable {
                    return Err(CoreError::Invalid("invalid backup link record".into()));
                }
                valid_link(kind, &entry.name, &entry.target)?;
            }
        }
    }
    // Resolve links through the complete manifest, including links used inside targets.
    // This catches indirect escapes and cycles before touching the destination tree.
    for entry in entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Symlink)
    {
        let mut resolved = valid_link(kind, &entry.name, &entry.target)?;
        let mut visited = BTreeSet::new();
        loop {
            let parts: Vec<_> = resolved.split('/').collect();
            let linked = (1..=parts.len()).find_map(|end| {
                let prefix = parts[..end].join("/");
                by_name
                    .get(prefix.as_str())
                    .filter(|value| value.kind == EntryKind::Symlink)
                    .map(|value| (*value, parts[end..].join("/")))
            });
            let Some((link, suffix)) = linked else {
                break;
            };
            if !visited.insert(link.name.as_str()) {
                return Err(CoreError::Invalid("backup contains cyclic links".into()));
            }
            resolved = valid_link(kind, &link.name, &link.target)?;
            if !suffix.is_empty() {
                resolved.push('/');
                resolved.push_str(&suffix);
            }
            if !kind.contains(&resolved) {
                return Err(CoreError::Invalid(
                    "backup link resolves outside data scopes".into(),
                ));
            }
        }
    }
    Ok(())
}

fn check_real_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !files::is_link(&metadata) => Ok(true),
        Ok(_) => Err(CoreError::Invalid(
            "backup scope or ancestor is linked or not a directory".into(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn path_name(root: &Path, path: &Path) -> Result<String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| CoreError::Invalid("backup scan escaped source tree".into()))?;
    relative
        .components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| CoreError::Invalid("backup paths must be UTF-8".into()))
        })
        .collect::<Result<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

fn executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o100 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn permissions(path: &Path, directory: bool, executable: bool) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if directory || executable {
                0o700
            } else {
                0o600
            }),
        )?;
    }
    #[cfg(not(unix))]
    let _ = (path, directory, executable);
    Ok(())
}

pub fn scan(source: &Path, kind: BackupKind) -> Result<Vec<BackupEntry>> {
    if !check_real_directory(source)? {
        return Err(CoreError::Invalid("backup source does not exist".into()));
    }
    let mut entries = Vec::new();
    let mut pending = Vec::new();
    for scope in kind.scopes() {
        let mut path = source.to_path_buf();
        let mut present = true;
        for part in scope.split('/') {
            path.push(part);
            if !check_real_directory(&path)? {
                present = false;
                break;
            }
        }
        if present {
            pending.push(path);
        } else {
            entries.push(BackupEntry::directory(scope));
        }
    }
    let mut buffer = vec![0; BUFFER_SIZE];
    let mut total = 0_u64;
    while let Some(path) = pending.pop() {
        if entries.len() >= MAX_ENTRIES {
            return Err(CoreError::Invalid(
                "too many retained backup entries".into(),
            ));
        }
        let name = path_name(source, &path)?;
        validate_name(&name)?;
        if kind == BackupKind::Shared && shared_excluded(&name) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)?;
        if files::is_link(&metadata) {
            let target_path = fs::read_link(&path)?;
            let target = target_path
                .to_str()
                .ok_or_else(|| CoreError::Invalid("backup link target is not UTF-8".into()))?;
            #[cfg(windows)]
            let target = target.replace('\\', "/");
            #[cfg(windows)]
            let target = target.as_str();
            if kind == BackupKind::Shared && valid_link(kind, &name, target).is_err() {
                continue;
            }
            valid_link(kind, &name, target)?;
            entries.push(BackupEntry {
                name,
                kind: EntryKind::Symlink,
                bytes: 0,
                sha256: String::new(),
                executable: false,
                target: target.to_owned(),
            });
        } else if metadata.is_dir() {
            entries.push(BackupEntry::directory(&name));
            for child in fs::read_dir(path)? {
                pending.push(child?.path());
            }
        } else if metadata.is_file() {
            let bytes = metadata.len();
            total = total
                .checked_add(bytes)
                .ok_or_else(|| CoreError::Invalid("backup size overflow".into()))?;
            if bytes > MAX_FILE_BYTES || total > MAX_UNPACKED_BYTES {
                return Err(CoreError::Invalid("backup data exceeds size limits".into()));
            }
            let mut input = files::open_regular(&path)?;
            let digest =
                files::hash_copy(&mut input, &mut std::io::sink(), Some(bytes), &mut buffer)?.1;
            entries.push(BackupEntry {
                name,
                kind: EntryKind::File,
                bytes,
                sha256: digest,
                executable: executable(&metadata),
                target: String::new(),
            });
        } else {
            return Err(CoreError::Invalid("backup contains a special file".into()));
        }
    }
    entries.sort_by(|left, right| utf16_order(&left.name, &right.name));
    validate_entries(kind, &entries)?;
    Ok(entries)
}

struct LimitedWriter<'a>(&'a mut File);

impl Write for LimitedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.stream_position()?.saturating_add(bytes.len() as u64) > MAX_ARCHIVE_BYTES {
            return Err(std::io::Error::other("backup ZIP exceeds 2 GiB limit"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Seek for LimitedWriter<'_> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let position = self.0.seek(position)?;
        if position > MAX_ARCHIVE_BYTES {
            return Err(std::io::Error::other("backup ZIP exceeds 2 GiB limit"));
        }
        Ok(position)
    }
}

pub fn write(
    source: &Path,
    destination: &Path,
    kind: BackupKind,
    versions: &BackupVersions,
    automatic: bool,
) -> Result<BackupManifest> {
    let manifest = BackupManifest {
        schema: kind.schema(),
        format: kind.format().into(),
        id: Uuid::new_v4().to_string(),
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| CoreError::Invalid("system clock predates Unix epoch".into()))?
            .as_millis()
            .try_into()
            .map_err(|_| CoreError::Invalid("timestamp overflow".into()))?,
        versions: versions.json()?,
        scopes: kind.scopes().iter().map(|scope| (*scope).into()).collect(),
        qq_sessions_included: kind == BackupKind::Shared,
        caches_excluded: (kind == BackupKind::Shared).then_some(true),
        automatic: (kind == BackupKind::Shared).then_some(automatic),
        entries: scan(source, kind)?,
    };
    write_verified(source, destination, &manifest, versions)?;
    Ok(manifest)
}

/// Re-exporting an imported manifest preserves POSIX executable metadata on Windows.
pub fn write_verified(
    source: &Path,
    destination: &Path,
    manifest: &BackupManifest,
    versions: &BackupVersions,
) -> Result<()> {
    validate_manifest(manifest, versions)?;
    verify_contents(source, manifest, versions, false)?;
    let source = source.canonicalize()?;
    let destination_parent = destination.parent().unwrap_or_else(|| Path::new("."));
    files::ensure_real_directory(destination_parent)?;
    if destination_parent.canonicalize()?.starts_with(&source) {
        return Err(CoreError::Invalid(
            "backup archive must be outside the source tree".into(),
        ));
    }
    let manifest_bytes = serde_json::to_vec(manifest)?;
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(CoreError::Invalid("backup manifest is too large".into()));
    }
    files::atomic_write_with(destination, |raw| {
        let mut zip = zip::ZipWriter::new(LimitedWriter(raw));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", options)?;
        zip.write_all(&manifest_bytes)?;
        let mut buffer = vec![0; BUFFER_SIZE];
        for entry in manifest
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::File)
        {
            zip.start_file(format!("data/{}", entry.name), options)?;
            let mut input =
                files::open_regular(&source.join(validate_relative_path(&entry.name)?))?;
            let digest = files::hash_copy(&mut input, &mut zip, Some(entry.bytes), &mut buffer)?.1;
            if digest != entry.sha256 {
                return Err(CoreError::Integrity(
                    "source file changed during backup".into(),
                ));
            }
        }
        let complete = Complete {
            manifest_sha256: files::sha256_bytes(&manifest_bytes),
            entries: manifest.entries.len(),
        };
        zip.start_file("complete.json", options)?;
        zip.write_all(&serde_json::to_vec(&complete)?)?;
        zip.finish()?.flush()?;
        verify_contents(&source, manifest, versions, false).map(|_| ())
    })
}

fn limited(input: &mut impl Read, maximum: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(maximum as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err(CoreError::Invalid("backup JSON exceeds size limit".into()));
    }
    Ok(bytes)
}

fn validate_container(file: &mut File, expected_entries: usize) -> Result<()> {
    let size = file.metadata()?.len();
    if size == 0 || size > MAX_ARCHIVE_BYTES {
        return Err(CoreError::Invalid("invalid backup archive size".into()));
    }
    let start = size.saturating_sub(65_557);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    file.take(65_557).read_to_end(&mut tail)?;
    let short = |at: usize| u16::from_le_bytes([tail[at], tail[at + 1]]) as u64;
    let long =
        |at: usize| u32::from_le_bytes([tail[at], tail[at + 1], tail[at + 2], tail[at + 3]]) as u64;
    let end = tail
        .len()
        .checked_sub(22)
        .and_then(|last| {
            (0..=last).rev().find(|at| {
                long(*at) == 0x0605_4b50 && *at + 22 + short(*at + 20) as usize == tail.len()
            })
        })
        .ok_or_else(|| CoreError::Invalid("backup ZIP directory is incomplete".into()))?;
    if short(end + 4) != 0
        || short(end + 6) != 0
        || short(end + 8) != expected_entries as u64
        || short(end + 10) != expected_entries as u64
        || long(end + 12) < expected_entries as u64 * 46
        || long(end + 16) == 0
        || long(end + 16) + long(end + 12) != start + end as u64
    {
        return Err(CoreError::Invalid(
            "invalid, split or ZIP64 backup container".into(),
        ));
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(())
}

pub fn peek_manifest(archive: &Path, versions: &BackupVersions) -> Result<BackupManifest> {
    let input = files::open_regular(archive)?;
    if input.metadata()?.len() > MAX_ARCHIVE_BYTES {
        return Err(CoreError::Invalid("backup archive is too large".into()));
    }
    let mut zip = zip::ZipArchive::new(input)?;
    let mut first = zip.by_index(0)?;
    if first.name() != "manifest.json" {
        return Err(CoreError::Invalid("backup manifest is not first".into()));
    }
    let bytes = limited(&mut first, MAX_MANIFEST_BYTES)?;
    let manifest: BackupManifest = serde_json::from_slice(&bytes)?;
    validate_manifest(&manifest, versions)?;
    Ok(manifest)
}

/// Destination must be new: this never overwrites the caller's active persistent tree.
pub fn read(
    archive: &Path,
    destination: &Path,
    versions: &BackupVersions,
) -> Result<BackupManifest> {
    match fs::symlink_metadata(destination) {
        Ok(_) => {
            return Err(CoreError::Invalid(
                "backup transfer destination already exists".into(),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let input = files::open_regular(archive)?;
    if input.metadata()?.len() > MAX_ARCHIVE_BYTES {
        return Err(CoreError::Invalid("backup archive is too large".into()));
    }
    let mut zip = zip::ZipArchive::new(input)?;
    let manifest_bytes = {
        let mut first = zip.by_index(0)?;
        if first.name() != "manifest.json" || first.is_dir() {
            return Err(CoreError::Invalid("backup manifest is not first".into()));
        }
        limited(&mut first, MAX_MANIFEST_BYTES)?
    };
    let manifest: BackupManifest = serde_json::from_slice(&manifest_bytes)?;
    validate_manifest(&manifest, versions)?;
    let expected_count = manifest
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .count()
        + 2;
    if zip.len() != expected_count {
        return Err(CoreError::Invalid(
            "backup ZIP contains undeclared or missing entries".into(),
        ));
    }
    validate_container(&mut files::open_regular(archive)?, expected_count)?;
    let stage = StagingDirectory::new_for(destination)?;
    if manifest.kind()? == BackupKind::Shared {
        files::ensure_real_directory(&stage.path().join("home/.config"))?;
    }
    let mut directories: Vec<_> = manifest
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Directory)
        .collect();
    directories.sort_by_key(|entry| entry.name.matches('/').count());
    for entry in directories {
        let path = stage.path().join(validate_relative_path(&entry.name)?);
        fs::create_dir(&path)?;
        permissions(&path, true, false)?;
    }
    let mut index = 1;
    let mut buffer = vec![0; BUFFER_SIZE];
    for entry in manifest
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
    {
        let mut zipped = zip.by_index(index)?;
        if zipped.name() != format!("data/{}", entry.name)
            || zipped.size() != entry.bytes
            || zipped.is_dir()
        {
            return Err(CoreError::Invalid(
                "backup file order or size mismatch".into(),
            ));
        }
        let path = stage.path().join(validate_relative_path(&entry.name)?);
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let digest = files::hash_copy(&mut zipped, &mut output, Some(entry.bytes), &mut buffer)?.1;
        if digest != entry.sha256 {
            return Err(CoreError::Integrity("backup file SHA-256 mismatch".into()));
        }
        output.sync_all()?;
        permissions(&path, false, entry.executable)?;
        index += 1;
    }
    let complete: Complete = {
        let mut last = zip.by_index(index)?;
        if last.name() != "complete.json" {
            return Err(CoreError::Invalid("backup lacks completion record".into()));
        }
        serde_json::from_slice(&limited(&mut last, 1024)?)?
    };
    if complete.entries != manifest.entries.len()
        || complete.manifest_sha256 != files::sha256_bytes(&manifest_bytes)
    {
        return Err(CoreError::Integrity(
            "backup completion record mismatch".into(),
        ));
    }
    for entry in manifest
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Symlink)
    {
        let resolved = valid_link(manifest.kind()?, &entry.name, &entry.target)?;
        create_safe_symlink(
            &entry.target,
            &stage.path().join(&entry.name),
            &stage.path().join(resolved),
        )?;
    }
    verify_tree(stage.path(), &manifest, versions)?;
    if fs::symlink_metadata(destination).is_ok() {
        return Err(CoreError::Invalid(
            "backup destination appeared during import".into(),
        ));
    }
    stage.commit(destination)?;
    Ok(manifest)
}

pub fn verify_tree(
    tree: &Path,
    manifest: &BackupManifest,
    versions: &BackupVersions,
) -> Result<BackupInfo> {
    verify_contents(tree, manifest, versions, true)
}

fn verify_contents(
    tree: &Path,
    manifest: &BackupManifest,
    versions: &BackupVersions,
    exclusive: bool,
) -> Result<BackupInfo> {
    validate_manifest(manifest, versions)?;
    let actual = scan(tree, manifest.kind()?)?;
    let mut expected = manifest.entries.clone();
    expected.sort_by(|left, right| utf16_order(&left.name, &right.name));
    #[cfg(windows)]
    for entry in &mut expected {
        entry.executable = false;
    }
    if actual != expected {
        return Err(CoreError::Integrity(
            "backup transfer tree differs from manifest".into(),
        ));
    }
    if exclusive {
        let mut allowed: BTreeSet<_> = manifest
            .entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        if manifest.kind()? == BackupKind::Shared {
            allowed.insert("home".into());
            allowed.insert("home/.config".into());
        }
        let mut observed = BTreeSet::new();
        let mut pending = vec![tree.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for child in fs::read_dir(directory)? {
                let path = child?.path();
                let name = path_name(tree, &path)?;
                if !allowed.contains(&name) {
                    return Err(CoreError::Invalid(
                        "backup transfer tree has undeclared data".into(),
                    ));
                }
                observed.insert(name);
                let metadata = fs::symlink_metadata(&path)?;
                if metadata.is_dir() && !files::is_link(&metadata) {
                    pending.push(path);
                }
            }
        }
        if observed != allowed {
            return Err(CoreError::Integrity(
                "backup transfer tree has missing paths".into(),
            ));
        }
    }
    Ok(manifest.info())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;

    fn versions() -> BackupVersions {
        BackupVersions {
            components: BTreeMap::from([("AstrBot".into(), "4.29.3".into())]),
            compatibility_key: "android-fixture-key".into(),
            legacy_compatibility_keys: BTreeSet::new(),
        }
    }

    fn source(root: &Path) -> PathBuf {
        let source = root.join("source");
        fs::create_dir_all(source.join("astrbot/data")).unwrap();
        fs::create_dir_all(source.join("snowluma")).unwrap();
        fs::write(
            source.join("astrbot/data/cmd_config.json"),
            b"{\"hello\":\"world\"}",
        )
        .unwrap();
        source
    }

    /// Independent Android-like compact JSON bytes, including the actual format strings.
    fn android_fixture(
        root: &Path,
        manifest: &[u8],
        payload: &[u8],
        complete_hash: Option<&str>,
    ) -> PathBuf {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(manifest).unwrap();
        zip.start_file("data/astrbot/config.json", options).unwrap();
        zip.write_all(payload).unwrap();
        zip.start_file("complete.json", options).unwrap();
        let hash = complete_hash
            .map(str::to_owned)
            .unwrap_or_else(|| files::sha256_bytes(manifest));
        write!(zip, "{{\"manifestSha256\":\"{hash}\",\"entries\":3}}").unwrap();
        let path = root.join("android.zip");
        fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        path
    }

    fn android_manifest() -> Vec<u8> {
        // Deliberately differs from serde's key ordering and has a trailing space.
        br#"{"schema":2,"format":"bigfish-portable-v2","id":"123e4567-e89b-42d3-a456-426614174000","createdAt":1700000000000,"versions":{"AstrBot":"4.29.3","compatibilityKey":"android-fixture-key"},"scopes":["astrbot","snowluma"],"qqSessionsIncluded":false,"entries":[{"name":"astrbot","kind":"directory","bytes":0,"sha256":"","executable":false,"target":""},{"name":"astrbot/config.json","kind":"file","bytes":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","executable":false,"target":""},{"name":"snowluma","kind":"directory","bytes":0,"sha256":"","executable":false,"target":""}]} "#.to_vec()
    }

    #[test]
    fn reads_android_schema_two_fixture_using_original_manifest_bytes() {
        let root = tempfile::tempdir().unwrap();
        let archive = android_fixture(root.path(), &android_manifest(), b"abc", None);
        let destination = root.path().join("transfer");
        let manifest = read(&archive, &destination, &versions()).unwrap();
        assert_eq!(manifest.kind().unwrap(), BackupKind::Portable);
        assert_eq!(
            fs::read(destination.join("astrbot/config.json")).unwrap(),
            b"abc"
        );
        assert!(!destination.join("qq-home").exists());
        assert_eq!(
            verify_tree(&destination, &manifest, &versions())
                .unwrap()
                .count,
            3
        );
    }

    #[test]
    fn writer_emits_android_field_names_file_order_and_completion_hash() {
        let root = tempfile::tempdir().unwrap();
        let source = source(root.path());
        let archive = root.path().join("windows.zip");
        let manifest = write(&source, &archive, BackupKind::Portable, &versions(), false).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        let raw = {
            let mut first = zip.by_index(0).unwrap();
            assert_eq!(first.name(), "manifest.json");
            let mut bytes = Vec::new();
            first.read_to_end(&mut bytes).unwrap();
            bytes
        };
        let value: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(value["schema"], 2);
        assert_eq!(value["format"], "bigfish-portable-v2");
        assert_eq!(value["qqSessionsIncluded"], false);
        assert!(value.get("created_at").is_none());
        assert!(value.get("automatic").is_none());
        assert_eq!(
            zip.by_index(1).unwrap().name(),
            "data/astrbot/data/cmd_config.json"
        );
        let complete: serde_json::Value =
            serde_json::from_reader(zip.by_index(2).unwrap()).unwrap();
        assert_eq!(complete["manifestSha256"], files::sha256_bytes(&raw));
        assert_eq!(complete["entries"], manifest.entries.len());
        let target = root.path().join("transfer");
        read(&archive, &target, &versions()).unwrap();
        assert_eq!(
            scan(&source, BackupKind::Portable).unwrap(),
            scan(&target, BackupKind::Portable).unwrap()
        );
    }

    #[test]
    fn shared_schema_one_excludes_caches_and_keeps_qq_transfer_separate() {
        let root = tempfile::tempdir().unwrap();
        let source = source(root.path());
        for path in [
            "home/.config/QQ/session",
            "home/.config/QQ/Cache",
            "home/.config/QQ/nt_data/pic",
            "qq-home",
        ] {
            fs::create_dir_all(source.join(path)).unwrap();
        }
        for path in [
            "home/.config/QQ/session/login",
            "home/.config/QQ/Cache/private",
            "home/.config/QQ/nt_data/pic/large",
            "qq-home/do-not-transfer",
        ] {
            fs::write(source.join(path), b"data").unwrap();
        }
        let archive = root.path().join("shared.zip");
        let manifest = write(&source, &archive, BackupKind::Shared, &versions(), true).unwrap();
        assert_eq!(manifest.schema, 1);
        assert_eq!(manifest.format, "whaletalk-shared-v1");
        assert_eq!(manifest.caches_excluded, Some(true));
        assert_eq!(manifest.automatic, Some(true));
        let target = root.path().join("transfer");
        read(&archive, &target, &versions()).unwrap();
        assert_eq!(
            fs::read(target.join("home/.config/QQ/session/login")).unwrap(),
            b"data"
        );
        assert!(!target.join("home/.config/QQ/Cache").exists());
        assert!(!target.join("qq-home").exists());
    }

    #[test]
    fn corrupt_payload_or_completion_record_never_publishes_a_tree() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("transfer");
        let archive = android_fixture(root.path(), &android_manifest(), b"bad", None);
        assert!(read(&archive, &target, &versions()).is_err());
        assert!(!target.exists());
        let archive = android_fixture(root.path(), &android_manifest(), b"abc", Some("wrong"));
        assert!(read(&archive, &target, &versions()).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn runtime_keys_require_an_explicitly_approved_compatibility_identity() {
        let root = tempfile::tempdir().unwrap();
        let archive = android_fixture(root.path(), &android_manifest(), b"abc", None);
        let mut current = versions();
        current.compatibility_key = "windows-current-key".into();
        assert!(peek_manifest(&archive, &current).is_err());
        current
            .legacy_compatibility_keys
            .insert("android-fixture-key".into());
        assert!(peek_manifest(&archive, &current).is_ok());
    }

    #[test]
    fn existing_destination_and_source_nested_archive_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let source = source(root.path());
        let archive = root.path().join("backup.zip");
        write(&source, &archive, BackupKind::Portable, &versions(), false).unwrap();
        assert!(read(&archive, &source, &versions()).is_err());
        assert_eq!(
            fs::read(source.join("astrbot/data/cmd_config.json")).unwrap(),
            b"{\"hello\":\"world\"}"
        );
        assert!(write(
            &source,
            &source.join("nested.zip"),
            BackupKind::Portable,
            &versions(),
            false
        )
        .is_err());
    }

    #[test]
    fn malformed_manifests_reject_unsafe_names_parent_links_and_duplicate_aliases() {
        let original: BackupManifest = serde_json::from_slice(&android_manifest()).unwrap();
        for path in [
            "astrbot/../escape",
            "astrbot/C:drive",
            "astrbot/NUL",
            "astrbot/part.",
            "astrbot\\file",
            "qq-home/private",
        ] {
            let mut manifest = original.clone();
            manifest.entries[1].name = path.into();
            assert!(validate_manifest(&manifest, &versions()).is_err(), "{path}");
        }
        let mut manifest = original.clone();
        manifest.entries[1].name = "astrbot/missing/file".into();
        assert!(validate_manifest(&manifest, &versions()).is_err());
        let mut manifest = original;
        let mut duplicate = manifest.entries[1].clone();
        duplicate.name = "astrbot/CONFIG.json".into();
        manifest.entries.push(duplicate);
        manifest
            .entries
            .sort_by(|left, right| utf16_order(&left.name, &right.name));
        assert!(validate_manifest(&manifest, &versions()).is_err());
    }

    #[test]
    fn truncated_or_trailing_zip_directory_is_rejected() {
        let root = tempfile::tempdir().unwrap();
        let archive = android_fixture(root.path(), &android_manifest(), b"abc", None);
        let bytes = fs::read(&archive).unwrap();
        fs::write(&archive, &bytes[..bytes.len() - 5]).unwrap();
        assert!(read(&archive, &root.path().join("transfer"), &versions()).is_err());
        let mut trailing = bytes;
        trailing.extend_from_slice(b"extra");
        fs::write(&archive, trailing).unwrap();
        assert!(read(&archive, &root.path().join("transfer"), &versions()).is_err());
    }

    #[test]
    fn shared_policy_matches_cache_media_and_retention_rules() {
        for path in [
            "snowluma/bootstrap-password",
            "astrbot/data/cmd_config.json",
            "home/.config/QQ/versions/config.json",
        ] {
            assert!(shared_retain(path), "{path}");
        }
        for path in [
            "home/.config/QQ/Cache/index",
            "home/.config/QQ/GPUCache/data",
            "astrbot/data/logs/a.log",
            "home/.config/QQ/nt_qq/nt_data/pic/a.jpg",
            "persistent/other",
        ] {
            assert!(!shared_retain(path), "{path}");
        }
        let ids: Vec<_> = (1..=7).map(|index| (format!("id{index}"), index)).collect();
        assert_eq!(ids_to_delete(&ids, 5).unwrap(), ["id2", "id1"]);
        assert!(ids_to_delete(&ids, 0).is_err());
    }

    #[test]
    fn scan_uses_kotlin_utf16_sort_order_and_synthesizes_absent_scopes() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("astrbot")).unwrap();
        fs::write(root.path().join("astrbot/\u{e000}"), []).unwrap();
        fs::write(root.path().join("astrbot/\u{10000}"), []).unwrap();
        let entries = scan(root.path(), BackupKind::Portable).unwrap();
        assert_eq!(entries[1].name, "astrbot/\u{10000}");
        assert_eq!(entries[2].name, "astrbot/\u{e000}");
        assert_eq!(entries[3], BackupEntry::directory("snowluma"));
    }

    #[cfg(unix)]
    #[test]
    fn safe_posix_symlinks_and_execute_bits_round_trip_without_following_outside_links() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        let source = source(root.path());
        fs::set_permissions(
            source.join("astrbot/data/cmd_config.json"),
            fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        symlink("data/cmd_config.json", source.join("astrbot/link")).unwrap();
        let archive = root.path().join("backup.zip");
        write(&source, &archive, BackupKind::Portable, &versions(), false).unwrap();
        let target = root.path().join("transfer");
        read(&archive, &target, &versions()).unwrap();
        assert_eq!(
            fs::read_link(target.join("astrbot/link")).unwrap(),
            Path::new("data/cmd_config.json")
        );
        assert_eq!(
            fs::metadata(target.join("astrbot/data/cmd_config.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        symlink("../../outside", source.join("astrbot/escape")).unwrap();
        assert!(scan(&source, BackupKind::Portable).is_err());
        assert!(!scan(&source, BackupKind::Shared)
            .unwrap()
            .iter()
            .any(|entry| entry.name == "astrbot/escape"));
    }

    #[cfg(unix)]
    #[test]
    fn cyclic_or_symlinked_scope_roots_cannot_enter_backups() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let source = source(root.path());
        symlink("second", source.join("astrbot/first")).unwrap();
        symlink("first", source.join("astrbot/second")).unwrap();
        assert!(scan(&source, BackupKind::Portable).is_err());
        fs::remove_file(source.join("astrbot/first")).unwrap();
        fs::remove_file(source.join("astrbot/second")).unwrap();
        fs::create_dir(source.join("home")).unwrap();
        symlink(root.path(), source.join("home/.config")).unwrap();
        assert!(scan(&source, BackupKind::Shared).is_err());
    }
}

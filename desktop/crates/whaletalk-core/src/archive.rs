//! Bounded streaming extraction into an isolated sibling tree.

use crate::files::{self, StagingDirectory, BUFFER_SIZE};
use crate::{CoreError, Result};
use flate2::read::MultiGzDecoder;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub struct ExtractLimits {
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_entries: usize,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 2 * 1024 * 1024 * 1024,
            max_total_bytes: 8 * 1024 * 1024 * 1024,
            max_entries: 200_000,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtractReport {
    pub entries: usize,
    pub bytes: u64,
    pub sha256: BTreeMap<String, String>,
}

/// Uses the same rules on every OS, including Windows device names and ADS syntax.
pub fn validate_relative_path(name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.len() > 4096 || name.contains('\\') {
        return Err(CoreError::Invalid(format!("unsafe relative path: {name}")));
    }
    let mut path = PathBuf::new();
    for part in name.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || part.chars().any(|value| {
                value < ' ' || matches!(value, ':' | '<' | '>' | '"' | '|' | '?' | '*')
            })
            || device
        {
            return Err(CoreError::Invalid(format!("unsafe relative path: {name}")));
        }
        path.push(part);
    }
    Ok(path)
}

/// Resolve a POSIX link lexically before any filesystem operation.
pub(crate) fn resolve_link(name: &str, target: &str) -> Result<String> {
    if target.is_empty() || target.len() > 4096 || target.starts_with('/') || target.contains('\\')
    {
        return Err(CoreError::Invalid("invalid archive link target".into()));
    }
    let mut parts: Vec<&str> = name.split('/').collect();
    parts.pop();
    for part in target.split('/') {
        match part {
            "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(CoreError::Invalid("link escapes extraction root".into()));
                }
            }
            "" => return Err(CoreError::Invalid("empty link path component".into())),
            _ => {
                validate_relative_path(part)?;
                parts.push(part);
            }
        }
    }
    let resolved = parts.join("/");
    validate_relative_path(&resolved)?;
    Ok(resolved)
}

pub(crate) fn create_safe_symlink(target: &str, link: &Path, resolved: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let _ = resolved;
        std::os::unix::fs::symlink(target, link)?;
    }
    #[cfg(windows)]
    {
        if resolved.is_dir() {
            std::os::windows::fs::symlink_dir(target, link)?;
        } else {
            std::os::windows::fs::symlink_file(target, link)?;
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link, resolved);
        return Err(CoreError::Invalid("symbolic links are unsupported".into()));
    }
    Ok(())
}

struct DeferredLink {
    name: String,
    target: String,
    resolved: String,
    hard: bool,
}

struct Extraction {
    stage: StagingDirectory,
    report: ExtractReport,
    seen: HashSet<String>,
    spellings: BTreeMap<String, String>,
    links: Vec<DeferredLink>,
    buffer: Vec<u8>,
    limits: ExtractLimits,
}

impl Extraction {
    fn new(target: &Path, limits: ExtractLimits) -> Result<Self> {
        if limits.max_entries == 0 || limits.max_file_bytes > limits.max_total_bytes {
            return Err(CoreError::Invalid("invalid extraction limits".into()));
        }
        Ok(Self {
            stage: StagingDirectory::new_for(target)?,
            report: ExtractReport::default(),
            seen: HashSet::new(),
            spellings: BTreeMap::new(),
            links: Vec::new(),
            buffer: vec![0; BUFFER_SIZE],
            limits,
        })
    }

    fn entry(&mut self, name: &str) -> Result<PathBuf> {
        let relative = validate_relative_path(name)?;
        let mut prefix = String::new();
        for part in name.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(previous) = self.spellings.insert(prefix.to_lowercase(), prefix.clone()) {
                if previous != prefix {
                    return Err(CoreError::Invalid(
                        "archive has case-aliased directories".into(),
                    ));
                }
            }
        }
        if self.report.entries >= self.limits.max_entries || !self.seen.insert(name.to_lowercase())
        {
            return Err(CoreError::Invalid(
                "duplicate path or too many archive entries".into(),
            ));
        }
        self.report.entries += 1;
        let path = self.stage.path().join(relative);
        if let Some(parent) = path.parent() {
            files::ensure_real_directory(parent)?;
        }
        Ok(path)
    }

    fn directory(&mut self, name: &str) -> Result<()> {
        let path = self.entry(name)?;
        files::ensure_real_directory(&path)
    }

    fn file(&mut self, name: &str, size: u64, input: &mut impl Read) -> Result<()> {
        self.add_bytes(size)?;
        let path = self.entry(name)?;
        let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
        let (_, digest) = files::hash_copy(input, &mut output, Some(size), &mut self.buffer)?;
        output.sync_all()?;
        self.report.sha256.insert(name.to_owned(), digest);
        Ok(())
    }

    fn add_bytes(&mut self, size: u64) -> Result<()> {
        let total = self.report.bytes.checked_add(size);
        if size > self.limits.max_file_bytes
            || total.is_none_or(|value| value > self.limits.max_total_bytes)
        {
            return Err(CoreError::Invalid(
                "archive exceeds extraction size limits".into(),
            ));
        }
        self.report.bytes = total.expect("checked total");
        Ok(())
    }

    fn link(&mut self, name: &str, target: &str, hard: bool) -> Result<()> {
        let resolved = if hard {
            validate_relative_path(target)?;
            target.to_owned()
        } else {
            resolve_link(name, target)?
        };
        let path = self.entry(name)?;
        if fs::symlink_metadata(path).is_ok() {
            return Err(CoreError::Invalid(
                "link collides with an archive directory".into(),
            ));
        }
        self.links.push(DeferredLink {
            name: name.to_owned(),
            target: target.to_owned(),
            resolved,
            hard,
        });
        Ok(())
    }

    fn finish(
        mut self,
        target: &Path,
        expected: &BTreeMap<String, String>,
    ) -> Result<ExtractReport> {
        let root = self.stage.path().canonicalize()?;
        let mut pending = std::mem::take(&mut self.links);
        while !pending.is_empty() {
            let before = pending.len();
            let mut remaining = Vec::new();
            for link in pending {
                let resolved = self.stage.path().join(&link.resolved);
                let canonical = match resolved.canonicalize() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        remaining.push(link);
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                };
                if !canonical.starts_with(&root) {
                    return Err(CoreError::Invalid("archive link escaped staging".into()));
                }
                let path = self.stage.path().join(&link.name);
                if link.hard {
                    let mut input = files::open_regular(&canonical)?;
                    let size = input.metadata()?.len();
                    self.add_bytes(size)?;
                    let digest = files::hash_copy(
                        &mut input,
                        &mut std::io::sink(),
                        Some(size),
                        &mut self.buffer,
                    )?
                    .1;
                    fs::hard_link(&canonical, path)?;
                    self.report.sha256.insert(link.name, digest);
                } else {
                    create_safe_symlink(&link.target, &path, &canonical)?;
                }
            }
            if remaining.len() == before {
                return Err(CoreError::Invalid(
                    "archive contains dangling or cyclic links".into(),
                ));
            }
            pending = remaining;
        }
        if !expected.is_empty() && &self.report.sha256 != expected {
            return Err(CoreError::Integrity(
                "archive file SHA-256 manifest mismatch".into(),
            ));
        }
        self.stage.commit(target)?;
        Ok(self.report)
    }
}

/// A nonempty hash map must describe every extracted regular file and hard link.
pub fn extract_tar_gz<R: Read>(
    input: R,
    target: &Path,
    expected: &BTreeMap<String, String>,
    limits: ExtractLimits,
) -> Result<ExtractReport> {
    let mut extraction = Extraction::new(target, limits)?;
    let mut archive = tar::Archive::new(MultiGzDecoder::new(input));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let raw = entry.path()?;
        let name = raw
            .to_str()
            .ok_or_else(|| CoreError::Invalid("archive path is not UTF-8".into()))?
            .trim_end_matches('/')
            .to_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            extraction.directory(&name)?;
        } else if kind.is_file() {
            let size = entry.size();
            extraction.file(&name, size, &mut entry)?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            let link = entry
                .link_name()?
                .ok_or_else(|| CoreError::Invalid("archive link lacks target".into()))?;
            let target = link
                .to_str()
                .ok_or_else(|| CoreError::Invalid("archive link target is not UTF-8".into()))?;
            extraction.link(&name, target, kind.is_hard_link())?;
        } else {
            return Err(CoreError::Invalid(
                "archive contains unsupported special entry".into(),
            ));
        }
    }
    // Finish the gzip stream too, so its CRC/trailer cannot be silently truncated.
    let mut gzip = archive.into_inner();
    let mut trailing = 0_usize;
    loop {
        let count = gzip.read(&mut extraction.buffer)?;
        if count == 0 {
            break;
        }
        trailing += count;
        if trailing > 1024 * 1024 || extraction.buffer[..count].iter().any(|byte| *byte != 0) {
            return Err(CoreError::Invalid(
                "invalid or excessive trailing tar padding".into(),
            ));
        }
    }
    extraction.finish(target, expected)
}

pub fn extract_zip<R: Read + Seek>(
    input: R,
    target: &Path,
    expected: &BTreeMap<String, String>,
    limits: ExtractLimits,
) -> Result<ExtractReport> {
    let mut extraction = Extraction::new(target, limits)?;
    let mut archive = zip::ZipArchive::new(input)?;
    if archive.len() > limits.max_entries {
        return Err(CoreError::Invalid("too many archive entries".into()));
    }
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().trim_end_matches('/').to_owned();
        let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
        if mode == 0o120000 {
            if entry.size() > 4096 {
                return Err(CoreError::Invalid("archive link target is too long".into()));
            }
            let mut target = String::new();
            (&mut entry).take(4097).read_to_string(&mut target)?;
            if target.len() > 4096 {
                return Err(CoreError::Invalid("archive link target is too long".into()));
            }
            extraction.link(&name, &target, false)?;
        } else if entry.is_dir() {
            extraction.directory(&name)?;
        } else if mode == 0 || mode == 0o100000 {
            let size = entry.size();
            extraction.file(&name, size, &mut entry)?;
        } else {
            return Err(CoreError::Invalid("ZIP contains a special file".into()));
        }
    }
    extraction.finish(target, expected)
}

pub fn extract_tar_gz_file(
    source: &Path,
    target: &Path,
    expected: &BTreeMap<String, String>,
    limits: ExtractLimits,
) -> Result<ExtractReport> {
    extract_tar_gz(files::open_regular(source)?, target, expected, limits)
}

pub fn extract_zip_file(
    source: &Path,
    target: &Path,
    expected: &BTreeMap<String, String>,
    limits: ExtractLimits,
) -> Result<ExtractReport> {
    extract_zip(files::open_regular(source)?, target, expected, limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn paths_reject_traversal_drives_devices_and_cross_platform_aliases() {
        for name in [
            "../escape",
            "x/../escape",
            "/absolute",
            "C:/drive",
            "a\\b",
            "x//y",
            "x/./y",
            "a:",
            "NUL",
            "Com1.txt",
            "x/aux.json",
            "a.",
            "a ",
            "a\0b",
            "x?y",
        ] {
            assert!(validate_relative_path(name).is_err(), "{name}");
        }
        assert_eq!(
            validate_relative_path("中文/🙂.json").unwrap(),
            Path::new("中文/🙂.json")
        );
    }

    #[test]
    fn zip_streaming_hash_and_activation_replace_only_after_validation() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("runtime");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("old"), b"old").unwrap();
        let bytes = vec![42; BUFFER_SIZE * 2 + 1];
        let archive = zip_bytes(&[("中文/file", &bytes)]);
        let mut hashes = BTreeMap::new();
        hashes.insert("中文/file".into(), files::sha256_bytes(b"wrong"));
        assert!(extract_zip(
            Cursor::new(&archive),
            &target,
            &hashes,
            ExtractLimits::default()
        )
        .is_err());
        assert_eq!(fs::read(target.join("old")).unwrap(), b"old");
        hashes.insert("中文/file".into(), files::sha256_bytes(&bytes));
        let report = extract_zip(
            Cursor::new(archive),
            &target,
            &hashes,
            ExtractLimits::default(),
        )
        .unwrap();
        assert_eq!(report.bytes, bytes.len() as u64);
        assert_eq!(fs::read(target.join("中文/file")).unwrap(), bytes);
        assert!(!target.join("old").exists());
    }

    #[test]
    fn malicious_zip_and_size_limits_leave_no_destination() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("runtime");
        for archive in [
            zip_bytes(&[("../escape", b"bad")]),
            zip_bytes(&[("same", b"a"), ("SAME", b"b")]),
        ] {
            assert!(extract_zip(
                Cursor::new(archive),
                &target,
                &BTreeMap::new(),
                ExtractLimits::default()
            )
            .is_err());
            assert!(!target.exists());
        }
        let archive = zip_bytes(&[("big", b"large")]);
        let limits = ExtractLimits {
            max_file_bytes: 4,
            max_total_bytes: 4,
            max_entries: 3,
        };
        assert!(extract_zip(Cursor::new(archive), &target, &BTreeMap::new(), limits).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn tar_gzip_extracts_streamed_files_and_checks_trailer() {
        let mut compressed = Vec::new();
        {
            let gzip =
                flate2::write::GzEncoder::new(&mut compressed, flate2::Compression::default());
            let mut tar = tar::Builder::new(gzip);
            let mut header = tar::Header::new_gnu();
            header.set_size(5);
            header.set_mode(0o600);
            header.set_cksum();
            tar.append_data(&mut header, "data/file", &b"hello"[..])
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("runtime");
        extract_tar_gz(
            Cursor::new(&compressed),
            &target,
            &BTreeMap::new(),
            ExtractLimits::default(),
        )
        .unwrap();
        assert_eq!(fs::read(target.join("data/file")).unwrap(), b"hello");
        compressed.truncate(compressed.len() - 5);
        assert!(extract_tar_gz(
            Cursor::new(compressed),
            &target,
            &BTreeMap::new(),
            ExtractLimits::default()
        )
        .is_err());
        assert_eq!(fs::read(target.join("data/file")).unwrap(), b"hello");
    }

    #[test]
    fn link_resolution_blocks_escape_and_windows_special_names() {
        assert_eq!(resolve_link("a/b/link", "../file").unwrap(), "a/file");
        for target in [
            "../../../outside",
            "/outside",
            "C:/outside",
            "a\\b",
            "a//b",
            "NUL",
        ] {
            assert!(resolve_link("a/link", target).is_err(), "{target}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn safe_links_are_deferred_and_escape_links_are_rejected() {
        fn archive(target: &str) -> Vec<u8> {
            let mut result = Vec::new();
            {
                let gzip =
                    flate2::write::GzEncoder::new(&mut result, flate2::Compression::default());
                let mut tar = tar::Builder::new(gzip);
                let mut link = tar::Header::new_gnu();
                link.set_entry_type(tar::EntryType::Symlink);
                link.set_size(0);
                link.set_mode(0o777);
                link.set_link_name(target).unwrap();
                link.set_cksum();
                tar.append_data(&mut link, "dir/link", std::io::empty())
                    .unwrap();
                let mut file = tar::Header::new_gnu();
                file.set_size(2);
                file.set_mode(0o600);
                file.set_cksum();
                tar.append_data(&mut file, "dir/file", &b"ok"[..]).unwrap();
                tar.into_inner().unwrap().finish().unwrap();
            }
            result
        }
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("runtime");
        extract_tar_gz(
            Cursor::new(archive("file")),
            &target,
            &BTreeMap::new(),
            ExtractLimits::default(),
        )
        .unwrap();
        assert_eq!(fs::read(target.join("dir/link")).unwrap(), b"ok");
        assert!(extract_tar_gz(
            Cursor::new(archive("../../escape")),
            &target,
            &BTreeMap::new(),
            ExtractLimits::default()
        )
        .is_err());
        assert_eq!(fs::read(target.join("dir/file")).unwrap(), b"ok");
    }
}

//! Backup traversal, streaming hashes and durable copies. No Java callback is made per file/block.

use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong, jstring};
use jni::JNIEnv;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

const BUFFER_BYTES: usize = 128 * 1024;
const BATCH_ENTRIES: usize = 512;
const SCOPED_MAX_FILE: u64 = 2 * 1024 * 1024 * 1024;
const SCOPED_MAX_TOTAL: u64 = 8 * 1024 * 1024 * 1024;
const PORTABLE_SCOPES: &[&str] = &["astrbot", "snowluma"];
const SHARED_SCOPES: &[&str] = &["astrbot", "snowluma", "home/.config/QQ"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScanMode {
    Local,
    Portable,
    Shared,
}

impl TryFrom<jint> for ScanMode {
    type Error = String;

    fn try_from(value: jint) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Local),
            1 => Ok(Self::Portable),
            2 => Ok(Self::Shared),
            _ => Err("unsupported backup scan mode".into()),
        }
    }
}

impl ScanMode {
    fn max_entries(self) -> usize {
        if self == Self::Local {
            200_000
        } else {
            50_000
        }
    }
}

#[derive(Debug, Serialize, Eq, PartialEq)]
struct Entry {
    name: String,
    kind: &'static str,
    bytes: u64,
    sha256: String,
    mode: u32,
    executable: bool,
    target: String,
}

impl Entry {
    fn directory(name: String, mode: u32) -> Self {
        Self {
            name,
            kind: "directory",
            bytes: 0,
            sha256: String::new(),
            mode,
            executable: false,
            target: String::new(),
        }
    }
}

fn failure(context: &str, error: impl std::fmt::Display) -> String {
    format!("{context}: {error}")
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "backup paths must be valid UTF-8".into())
}

fn add(entries: &mut Vec<Entry>, value: Entry, mode: ScanMode) -> Result<(), String> {
    if entries.len() >= mode.max_entries() {
        return Err("too many backup entries".into());
    }
    entries.push(value);
    Ok(())
}

// Same normalization/filter as SharedBackupPolicy. The original name remains in the manifest,
// where Kotlin validates separators, scopes and supported characters before publishing a backup.
fn shared_excluded(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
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
    let name = parts.last().map(String::as_str).unwrap_or("");
    if name.ends_with(".log") || name.ends_with(".tmp") || name == "core" {
        return true;
    }
    let media = ["pic", "video", "emojis", "emoji", "pfile", "nt_emoji"];
    parts.iter().any(|part| part == "nt_data")
        && parts.iter().any(|part| media.contains(&part.as_str()))
}

fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if result.file_name().is_some_and(|name| name != "..") {
                    result.pop();
                } else {
                    result.push("..");
                }
            }
            _ => result.push(component.as_os_str()),
        }
    }
    result
}

fn in_shared_scope(name: &str) -> bool {
    SHARED_SCOPES
        .iter()
        .any(|scope| name == *scope || name.starts_with(&format!("{scope}/")))
}

fn shared_valid_link(name: &str, target: &str) -> bool {
    if target.is_empty()
        || target.encode_utf16().count() > 1024
        || target.starts_with('/')
        || target.chars().any(|ch| ch == '\\' || (ch as u32) < 32)
    {
        return false;
    }
    if target != "." && lexical(Path::new(target)).to_str() != Some(target) {
        return false;
    }
    Path::new(name)
        .parent()
        .map(|parent| lexical(&parent.join(target)))
        .and_then(|path| path.to_str().map(str::to_owned))
        .is_some_and(|resolved| in_shared_scope(&resolved))
}

fn open_regular(path: &Path) -> Result<File, String> {
    let input = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|error| failure("open backup file", error))?;
    if !input
        .metadata()
        .map_err(|error| failure("stat open backup file", error))?
        .is_file()
    {
        return Err("backup contains a special file".into());
    }
    Ok(input)
}

fn hash_file(
    path: &Path,
    expected: u64,
    buffer: &mut [u8],
    cancel: &AtomicBool,
) -> Result<String, String> {
    let mut input = open_regular(path)?;
    let mut digest = Sha256::new();
    let mut length = 0_u64;
    loop {
        crate::check_cancelled(cancel)?;
        let count = input
            .read(buffer)
            .map_err(|error| failure("read backup file", error))?;
        if count == 0 {
            break;
        }
        length = length
            .checked_add(count as u64)
            .ok_or("backup file length overflow")?;
        if length > expected {
            return Err("backup file changed while reading".into());
        }
        digest.update(&buffer[..count]);
    }
    if length != expected {
        return Err("backup file is missing or truncated".into());
    }
    Ok(format!("{:x}", digest.finalize()))
}

// Scope roots must be physical directories. Checking fixed ancestors also prevents a symlink
// such as home/.config from moving the shared QQ scope outside the persistent data directory.
fn scope_metadata(root: &Path, scope: &str) -> Result<Option<fs::Metadata>, String> {
    let mut path = root.to_path_buf();
    let parts: Vec<_> = Path::new(scope).components().collect();
    for (index, component) in parts.iter().enumerate() {
        path.push(component.as_os_str());
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if !metadata.is_dir() || metadata.file_type().is_symlink() {
                    return Err("backup scope roots and ancestors must be real directories".into());
                }
                if index + 1 == parts.len() {
                    return Ok(Some(metadata));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failure("read backup scope", error)),
        }
    }
    Err("empty backup scope".into())
}

enum ScanStep {
    Enter(PathBuf),
    Children(fs::ReadDir),
}

fn scan(root: &Path, mode: ScanMode, cancel: &AtomicBool) -> Result<Vec<Entry>, String> {
    crate::check_cancelled(cancel)?;
    let root_metadata =
        fs::symlink_metadata(root).map_err(|error| failure("read backup root", error))?;
    if !root_metadata.is_dir() || root_metadata.file_type().is_symlink() {
        return Err("backup root must be a real directory".into());
    }
    let mut entries = Vec::new();
    let mut pending = Vec::new();
    if mode == ScanMode::Local {
        pending.push(ScanStep::Children(
            fs::read_dir(root).map_err(|error| failure("read backup directory", error))?,
        ));
    } else {
        let scopes = if mode == ScanMode::Portable {
            PORTABLE_SCOPES
        } else {
            SHARED_SCOPES
        };
        for scope in scopes {
            if scope_metadata(root, scope)?.is_none() {
                add(&mut entries, Entry::directory((*scope).into(), 0), mode)?;
            } else {
                pending.push(ScanStep::Enter(root.join(scope)));
            }
        }
    }
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    let mut total = 0_u64;
    while let Some(step) = pending.pop() {
        crate::check_cancelled(cancel)?;
        let path = match step {
            ScanStep::Enter(path) => path,
            ScanStep::Children(mut children) => {
                let Some(child) = children.next() else {
                    continue;
                };
                pending.push(ScanStep::Children(children));
                child
                    .map_err(|error| failure("read backup entry", error))?
                    .path()
            }
        };
        let name = text(
            path.strip_prefix(root)
                .map_err(|_| "backup path escaped root")?,
        )?;
        if mode == ScanMode::Shared && shared_excluded(&name) {
            continue;
        }
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| failure("stat backup entry", error))?;
        if metadata.file_type().is_symlink() {
            let target =
                text(&fs::read_link(&path).map_err(|error| failure("read backup link", error))?)?;
            if mode != ScanMode::Shared || shared_valid_link(&name, &target) {
                add(
                    &mut entries,
                    Entry {
                        name,
                        kind: "symlink",
                        bytes: 0,
                        sha256: String::new(),
                        mode: 0,
                        executable: false,
                        target,
                    },
                    mode,
                )?;
            }
        } else if metadata.is_dir() {
            add(
                &mut entries,
                Entry::directory(name, metadata.permissions().mode() & 0o777),
                mode,
            )?;
            // Keep one iterator per depth, rather than collecting an entire large directory.
            // Excluded cache entries do not consume the manifest's retained-entry allowance.
            pending.push(ScanStep::Children(
                fs::read_dir(&path).map_err(|error| failure("read backup directory", error))?,
            ));
        } else if metadata.is_file() {
            let bytes = metadata.len();
            total = total
                .checked_add(bytes)
                .ok_or("backup byte count overflow")?;
            if mode != ScanMode::Local && (bytes > SCOPED_MAX_FILE || total > SCOPED_MAX_TOTAL) {
                return Err("backup data exceeds the supported size".into());
            }
            let digest = hash_file(&path, bytes, &mut buffer, cancel)?;
            add(
                &mut entries,
                Entry {
                    name,
                    kind: "file",
                    bytes,
                    sha256: digest,
                    mode: metadata.permissions().mode() & 0o777,
                    executable: metadata.permissions().mode() & 0o100 != 0,
                    target: String::new(),
                },
                mode,
            )?;
        } else {
            return Err("backup contains a special file".into());
        }
    }
    // Kotlin String.compareTo sorts UTF-16 code units, which differs from UTF-8 order for
    // supplementary characters. Old metadata must remain byte-for-byte comparable by name.
    entries.sort_by(|left, right| left.name.encode_utf16().cmp(right.name.encode_utf16()));
    Ok(entries)
}

enum CopyStep {
    Enter(PathBuf),
    Children(fs::ReadDir),
    FinishDirectory(PathBuf, u32, File),
}

fn emit_batches(
    values: Vec<Entry>,
    cancel: &AtomicBool,
    mut consumer: impl FnMut(&[Entry]) -> Result<(), String>,
) -> Result<(), String> {
    let mut values = values.into_iter();
    let mut batch = Vec::with_capacity(BATCH_ENTRIES);
    loop {
        crate::check_cancelled(cancel)?;
        batch.extend(values.by_ref().take(BATCH_ENTRIES));
        if batch.is_empty() {
            return Ok(());
        }
        consumer(&batch)?;
        // Moves into a bounded batch free each emitted name/hash/target before the next one.
        batch.clear();
    }
}

fn copy_tree(source: &Path, destination: &Path, cancel: &AtomicBool) -> Result<(), String> {
    crate::check_cancelled(cancel)?;
    let root =
        fs::symlink_metadata(source).map_err(|error| failure("read backup copy root", error))?;
    if !root.is_dir() || root.file_type().is_symlink() {
        return Err("backup copy source must be a real directory".into());
    }
    match fs::symlink_metadata(destination) {
        Ok(_) => return Err("backup destination already exists".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failure("read backup destination", error)),
    }
    let canonical_source = source
        .canonicalize()
        .map_err(|error| failure("resolve backup source", error))?;
    let parent = destination
        .parent()
        .ok_or("backup destination has no parent")?;
    let output = parent
        .canonicalize()
        .map_err(|error| failure("resolve backup destination parent", error))?
        .join(
            destination
                .file_name()
                .ok_or("backup destination has no name")?,
        );
    if output.starts_with(&canonical_source) {
        return Err("backup destination must be outside the source tree".into());
    }
    let mut pending = vec![CopyStep::Enter(source.to_path_buf())];
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    while let Some(step) = pending.pop() {
        crate::check_cancelled(cancel)?;
        match step {
            CopyStep::Enter(path) => {
                let target = destination.join(
                    path.strip_prefix(source)
                        .map_err(|_| "backup copy path escaped root")?,
                );
                let metadata = fs::symlink_metadata(&path)
                    .map_err(|error| failure("stat backup copy entry", error))?;
                if metadata.file_type().is_symlink() {
                    let value = fs::read_link(&path)
                        .map_err(|error| failure("read backup copy link", error))?;
                    symlink(value, &target)
                        .map_err(|error| failure("create backup copy link", error))?;
                } else if metadata.is_dir() {
                    fs::create_dir(&target)
                        .map_err(|error| failure("create backup directory", error))?;
                    // Keep a descriptor open before applying possibly unreadable final modes.
                    let directory = File::open(&target)
                        .map_err(|error| failure("open backup directory", error))?;
                    pending.push(CopyStep::FinishDirectory(
                        target,
                        metadata.permissions().mode() & 0o777,
                        directory,
                    ));
                    pending
                        .push(CopyStep::Children(fs::read_dir(&path).map_err(
                            |error| failure("read backup copy directory", error),
                        )?));
                } else if metadata.is_file() {
                    let mut input = open_regular(&path)?;
                    let mut stream = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                        .open(&target)
                        .map_err(|error| failure("create backup file", error))?;
                    loop {
                        crate::check_cancelled(cancel)?;
                        let count = input
                            .read(&mut buffer)
                            .map_err(|error| failure("read backup copy file", error))?;
                        if count == 0 {
                            break;
                        }
                        stream
                            .write_all(&buffer[..count])
                            .map_err(|error| failure("write backup file", error))?;
                    }
                    // The caller re-scans before commit; neither fsync nor the verification pass
                    // is removed by moving the copy loop out of the JVM.
                    stream
                        .sync_all()
                        .map_err(|error| failure("sync backup file", error))?;
                    stream
                        .set_permissions(fs::Permissions::from_mode(
                            metadata.permissions().mode() & 0o777,
                        ))
                        .map_err(|error| failure("set backup file permissions", error))?;
                } else {
                    return Err("backup contains a special file".into());
                }
            }
            CopyStep::FinishDirectory(path, mode, directory) => {
                fs::set_permissions(&path, fs::Permissions::from_mode(mode))
                    .map_err(|error| failure("set backup directory permissions", error))?;
                directory
                    .sync_all()
                    .map_err(|error| failure("sync backup directory", error))?;
            }
            CopyStep::Children(mut children) => {
                if let Some(child) = children.next() {
                    pending.push(CopyStep::Children(children));
                    pending.push(CopyStep::Enter(
                        child
                            .map_err(|error| failure("read backup copy entry", error))?
                            .path(),
                    ));
                }
            }
        }
    }
    Ok(())
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeFiles_scanNative(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    mode: jint,
    cancellation: jlong,
) -> jstring {
    crate::jni_call(&mut env, |env| {
        let root: String = env
            .get_string(&root)
            .map_err(|error| error.to_string())?
            .into();
        let cancel = crate::cancellation(cancellation)?;
        let values = scan(Path::new(&root), ScanMode::try_from(mode)?, &cancel)?;
        let json = serde_json::to_string(&values).map_err(|error| error.to_string())?;
        env.new_string(json)
            .map(|value| value.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeFiles_scanBatchesNative(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    mode: jint,
    cancellation: jlong,
    consumer: JObject,
) {
    crate::jni_call(&mut env, |env| {
        let root: String = env
            .get_string(&root)
            .map_err(|error| error.to_string())?
            .into();
        let cancel = crate::cancellation(cancellation)?;
        let values = scan(Path::new(&root), ScanMode::try_from(mode)?, &cancel)?;
        emit_batches(values, &cancel, |batch| {
            let json = serde_json::to_string(batch).map_err(|error| error.to_string())?;
            // The local frame bounds JNI references as well as the JSON/JSONObject graph.
            // A Java consumer exception stays pending and stops delivery immediately.
            env.with_local_frame(4, |env| -> jni::errors::Result<()> {
                let value = JObject::from(env.new_string(json)?);
                env.call_method(
                    &consumer,
                    "accept",
                    "(Ljava/lang/String;)V",
                    &[JValue::Object(&value)],
                )?;
                Ok(())
            })
            .map_err(|error| error.to_string())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeFiles_copyTreeNative(
    mut env: JNIEnv,
    _class: JClass,
    source: JString,
    destination: JString,
    cancellation: jlong,
) {
    crate::jni_call(&mut env, |env| {
        let source: String = env
            .get_string(&source)
            .map_err(|error| error.to_string())?
            .into();
        let destination: String = env
            .get_string(&destination)
            .map_err(|error| error.to_string())?
            .into();
        let cancel = crate::cancellation(cancellation)?;
        copy_tree(Path::new(&source), Path::new(&destination), &cancel)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "whaletalk-files-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn local_scan_and_durable_copy_preserve_bytes_modes_links_and_unicode_order() {
        let fixture = Fixture::new();
        let source = fixture.0.join("source");
        fs::create_dir_all(source.join("中文")).unwrap();
        let data: Vec<u8> = (0..BUFFER_BYTES * 3 + 17)
            .map(|index| index as u8)
            .collect();
        fs::write(source.join("中文/脚本"), &data).unwrap();
        fs::set_permissions(source.join("中文/脚本"), fs::Permissions::from_mode(0o751)).unwrap();
        fs::set_permissions(source.join("中文"), fs::Permissions::from_mode(0o750)).unwrap();
        fs::write(source.join("\u{e000}"), []).unwrap();
        fs::write(source.join("\u{10000}"), []).unwrap();
        symlink("../missing", source.join("中文/link")).unwrap();
        symlink("/guest/path", source.join("absolute")).unwrap();
        let cancel = AtomicBool::new(false);
        let before = scan(&source, ScanMode::Local, &cancel).unwrap();
        let file = before
            .iter()
            .find(|entry| entry.name == "中文/脚本")
            .unwrap();
        assert_eq!(file.mode, 0o751);
        assert_eq!(file.bytes, data.len() as u64);
        assert_eq!(file.sha256, format!("{:x}", Sha256::digest(&data)));
        let names: Vec<_> = before.iter().map(|entry| entry.name.as_str()).collect();
        assert!(
            names.iter().position(|name| *name == "\u{10000}").unwrap()
                < names.iter().position(|name| *name == "\u{e000}").unwrap()
        );
        let destination = fixture.0.join("copy");
        copy_tree(&source, &destination, &cancel).unwrap();
        assert_eq!(
            scan(&destination, ScanMode::Local, &cancel).unwrap(),
            before
        );
        assert_eq!(fs::read(destination.join("中文/脚本")).unwrap(), data);
    }

    #[test]
    fn portable_scan_keeps_scopes_and_owner_execute_without_following_links() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("astrbot")).unwrap();
        fs::create_dir(fixture.0.join("qq-private")).unwrap();
        fs::write(fixture.0.join("qq-private/secret"), "must not appear").unwrap();
        fs::write(fixture.0.join("astrbot/file"), "hello").unwrap();
        fs::set_permissions(
            fixture.0.join("astrbot/file"),
            fs::Permissions::from_mode(0o610),
        )
        .unwrap();
        symlink("missing", fixture.0.join("astrbot/dangling")).unwrap();
        let values = scan(&fixture.0, ScanMode::Portable, &AtomicBool::new(false)).unwrap();
        assert_eq!(values.len(), 4);
        assert_eq!(values.last().unwrap().name, "snowluma");
        assert!(values
            .iter()
            .all(|entry| !entry.name.starts_with("qq-private")));
        assert!(
            !values
                .iter()
                .find(|entry| entry.name == "astrbot/file")
                .unwrap()
                .executable
        );
        assert_eq!(
            values
                .iter()
                .find(|entry| entry.name == "astrbot/dangling")
                .unwrap()
                .kind,
            "symlink"
        );
    }

    #[test]
    fn shared_scan_excludes_cache_media_and_invalid_links() {
        let fixture = Fixture::new();
        for path in [
            "astrbot/cache",
            "astrbot/data",
            "home/.config/QQ/nt_data/pic",
            "home/.config/QQ/session",
        ] {
            fs::create_dir_all(fixture.0.join(path)).unwrap();
        }
        for path in [
            "astrbot/cache/skip",
            "astrbot/data/a.log",
            "home/.config/QQ/nt_data/pic/image",
            "home/.config/QQ/session/login",
        ] {
            fs::write(fixture.0.join(path), "fixture").unwrap();
        }
        symlink("../../outside", fixture.0.join("astrbot/invalid")).unwrap();
        symlink("data", fixture.0.join("astrbot/valid")).unwrap();
        let values = scan(&fixture.0, ScanMode::Shared, &AtomicBool::new(false)).unwrap();
        let names: Vec<_> = values.iter().map(|entry| entry.name.as_str()).collect();
        assert!(names.contains(&"home/.config/QQ/session/login"));
        assert!(names.contains(&"astrbot/valid"));
        assert!(!names.iter().any(|name| name.contains("cache")
            || name.ends_with(".log")
            || name.contains("/pic")
            || name.ends_with("invalid")));
    }

    #[test]
    fn cancellation_and_symlinked_scopes_are_rejected_without_traversal() {
        let fixture = Fixture::new();
        let cancelled = AtomicBool::new(true);
        assert!(scan(&fixture.0, ScanMode::Local, &cancelled).is_err());
        assert!(copy_tree(&fixture.0, &fixture.0.join("copy"), &cancelled).is_err());
        symlink("/tmp", fixture.0.join("astrbot")).unwrap();
        assert!(scan(&fixture.0, ScanMode::Portable, &AtomicBool::new(false)).is_err());
        fs::remove_file(fixture.0.join("astrbot")).unwrap();
        symlink("/tmp", fixture.0.join("home")).unwrap();
        assert!(scan(&fixture.0, ScanMode::Shared, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn copies_never_replace_an_existing_destination_or_copy_into_source() {
        let fixture = Fixture::new();
        let source = fixture.0.join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("kept"), "unchanged").unwrap();
        let cancel = AtomicBool::new(false);
        assert!(copy_tree(&source, &source.join("nested"), &cancel).is_err());
        assert!(!source.join("nested").exists());
        let target = fixture.0.join("existing");
        fs::write(&target, "keep this").unwrap();
        assert!(copy_tree(&source, &target, &cancel).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "keep this");
    }

    #[test]
    fn shared_link_policy_preserves_normalized_in_scope_links_only() {
        assert!(shared_valid_link("astrbot/d/link", "../file"));
        assert!(shared_valid_link("astrbot/link", "."));
        assert!(shared_valid_link("astrbot/link", "../snowluma"));
        for target in [
            "/astrbot",
            "../../outside",
            "a//b",
            "a/../b",
            "a/",
            "a\\b",
            "",
        ] {
            assert!(!shared_valid_link("astrbot/link", target), "{target}");
        }
    }

    #[test]
    fn batches_are_bounded_preserve_order_and_observe_cancellation_between_callbacks() {
        let values: Vec<_> = (0..1301)
            .map(|index| Entry::directory(format!("{index:05}"), 0o700))
            .collect();
        let cancel = AtomicBool::new(false);
        let mut lengths = Vec::new();
        let mut names = Vec::new();
        emit_batches(values, &cancel, |batch| {
            lengths.push(batch.len());
            names.extend(batch.iter().map(|entry| entry.name.clone()));
            Ok(())
        })
        .unwrap();
        assert_eq!(lengths, [512, 512, 277]);
        assert_eq!(
            names,
            (0..1301)
                .map(|index| format!("{index:05}"))
                .collect::<Vec<_>>()
        );

        let values = (0..1301)
            .map(|index| Entry::directory(index.to_string(), 0))
            .collect();
        let mut calls = 0;
        assert!(emit_batches(values, &cancel, |_| {
            calls += 1;
            cancel.store(true, Ordering::Release);
            Ok(())
        })
        .is_err());
        assert_eq!(calls, 1);
    }
}

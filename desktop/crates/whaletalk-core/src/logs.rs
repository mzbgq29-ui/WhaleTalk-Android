//! Complete-line log tails and bounded, redacted rotating logs.

use crate::files;
use crate::{CoreError, Result};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BLOCK_BYTES: usize = 8192;
const MAX_TAIL_BYTES: u64 = 4 * 1024 * 1024;
const OVERSIZED_LINE_NOTICE: &str = "[日志行超出长度，已省略]";

enum TailStart {
    Offset(u64),
    OversizedSingleLine,
}

fn tail_offset<R: Read + Seek>(
    input: &mut R,
    lines: usize,
    max_bytes: u64,
) -> io::Result<TailStart> {
    let length = input.seek(SeekFrom::End(0))?;
    let floor = length.saturating_sub(max_bytes);
    let mut position = length;
    let mut separators = 0;
    let mut followed_by_lf = false;
    let mut earliest_complete = None;
    let mut buffer = [0; BLOCK_BYTES];
    while position > floor {
        let count = (position - floor).min(BLOCK_BYTES as u64) as usize;
        position -= count as u64;
        input.seek(SeekFrom::Start(position))?;
        match input.read_exact(&mut buffer[..count]) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Ok(TailStart::Offset(0));
            }
            Err(error) => return Err(error),
        }
        for index in (0..count).rev() {
            let value = buffer[index];
            if value == b'\r' && followed_by_lf {
                followed_by_lf = false;
                continue;
            }
            followed_by_lf = value == b'\n';
            if (value == b'\n' || value == b'\r') && position + index as u64 != length - 1 {
                separators += 1;
                let next_line = position + index as u64 + 1;
                earliest_complete = Some(next_line);
                if separators == lines {
                    return Ok(TailStart::Offset(next_line));
                }
            }
        }
    }
    if floor == 0 {
        return Ok(TailStart::Offset(0));
    }
    Ok(match earliest_complete {
        Some(offset) => TailStart::Offset(offset),
        None => TailStart::OversizedSingleLine,
    })
}

fn normalize_tail(bytes: &[u8], lines: usize) -> Vec<u8> {
    let mut selected: VecDeque<Range<usize>> = VecDeque::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\r' && bytes[index] != b'\n' {
            index += 1;
            continue;
        }
        selected.push_back(start..index);
        if selected.len() > lines {
            selected.pop_front();
        }
        if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
            index += 1;
        }
        index += 1;
        start = index;
    }
    if start < bytes.len() {
        selected.push_back(start..bytes.len());
        if selected.len() > lines {
            selected.pop_front();
        }
    }
    let capacity =
        selected.iter().map(Range::len).sum::<usize>() + selected.len().saturating_sub(1);
    let mut result = Vec::with_capacity(capacity);
    for (index, range) in selected.into_iter().enumerate() {
        if index != 0 {
            result.push(b'\n');
        }
        result.extend_from_slice(&bytes[range]);
    }
    result
}

pub fn tail_reader<R: Read + Seek>(input: &mut R, lines: usize, max_bytes: u64) -> Result<String> {
    if !(1..=1000).contains(&lines) || max_bytes == 0 || max_bytes > MAX_TAIL_BYTES {
        return Err(CoreError::Invalid("invalid log tail limits".into()));
    }
    let offset = match tail_offset(input, lines, max_bytes)? {
        TailStart::Offset(offset) => offset,
        TailStart::OversizedSingleLine => return Ok(OVERSIZED_LINE_NOTICE.into()),
    };
    input.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    input.take(max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        bytes.truncate(max_bytes as usize);
        if let Some(last_break) = bytes
            .iter()
            .rposition(|&byte| byte == b'\r' || byte == b'\n')
        {
            bytes.truncate(last_break + 1);
        } else {
            return Ok(OVERSIZED_LINE_NOTICE.into());
        }
    }
    // Decode after selecting complete lines, so UTF-8 and credential labels stay intact.
    Ok(String::from_utf8_lossy(&normalize_tail(&bytes, lines)).into_owned())
}

pub fn tail_file(path: &Path, lines: usize) -> Result<String> {
    tail_reader(&mut files::open_regular(path)?, lines, MAX_TAIL_BYTES)
}

pub struct RotatingLog {
    directory: PathBuf,
    name: String,
    max_bytes: u64,
    archives: usize,
    lock: Mutex<()>,
}

impl RotatingLog {
    pub fn new(
        directory: impl Into<PathBuf>,
        name: &str,
        max_bytes: u64,
        archives: usize,
    ) -> Result<Self> {
        crate::archive::validate_relative_path(name)?;
        if name.contains('/') || max_bytes < 256 || !(1..=10).contains(&archives) {
            return Err(CoreError::Invalid("invalid rotating log options".into()));
        }
        Ok(Self {
            directory: directory.into(),
            name: name.to_owned(),
            max_bytes,
            archives,
            lock: Mutex::new(()),
        })
    }

    fn path(&self, archive: usize) -> PathBuf {
        if archive == 0 {
            self.directory.join(format!("{}.log", self.name))
        } else {
            self.directory.join(format!("{}.{archive}.log", self.name))
        }
    }

    fn check_file(path: &Path) -> Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() && !files::is_link(&metadata) => Ok(true),
            Ok(_) => Err(CoreError::Invalid(
                "log path is linked or not a regular file".into(),
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub fn append(&self, line: &str) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::Invalid("log writer lock is poisoned".into()))?;
        files::ensure_real_directory(&self.directory)?;
        for index in 0..=self.archives {
            Self::check_file(&self.path(index))?;
        }
        // Redact before truncation; cutting a label off must never expose a secret suffix.
        let redacted = crate::redactor::redact(line);
        let mut text: String = redacted.chars().take(16_000).collect();
        text.push('\n');
        let bounded = if text.len() as u64 > self.max_bytes {
            "[日志行超出容量，已省略]\n"
        } else {
            &text
        };
        let path = self.path(0);
        let length = fs::metadata(&path).map(|value| value.len()).unwrap_or(0);
        if length.saturating_add(bounded.len() as u64) > self.max_bytes {
            let oldest = self.path(self.archives);
            if Self::check_file(&oldest)? {
                fs::remove_file(oldest)?;
            }
            for index in (1..self.archives).rev() {
                let old = self.path(index);
                if Self::check_file(&old)? {
                    fs::rename(old, self.path(index + 1))?;
                }
            }
            if Self::check_file(&path)? {
                fs::rename(&path, self.path(1))?;
            }
        }
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let mut file = options.open(path)?;
        if !file.metadata()?.is_file() || files::is_link(&file.metadata()?) {
            return Err(CoreError::Invalid(
                "log writer did not open a regular file".into(),
            ));
        }
        file.write_all(bounded.as_bytes())?;
        file.sync_data()?;
        Ok(())
    }

    pub fn tail(&self, lines: usize) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::Invalid("log reader lock is poisoned".into()))?;
        if !(1..=1000).contains(&lines) {
            return Err(CoreError::Invalid(
                "log tail count must be between 1 and 1000".into(),
            ));
        }
        if let Ok(metadata) = fs::symlink_metadata(&self.directory) {
            if files::is_link(&metadata) {
                return Ok("[日志目录为链接，已省略]".into());
            }
        }
        let path = self.path(0);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if files::is_link(&metadata) => Ok("[日志文件为链接，已省略]".into()),
            Ok(metadata) if metadata.is_file() => {
                Ok(crate::redactor::redact(&tail_file(&path, lines)?))
            }
            Ok(_) => Ok("暂无日志".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok("暂无日志".into()),
            Err(error) => Err(error.into()),
        }
    }

    /// Oldest archive first, with fresh redaction and complete-line byte limits.
    pub fn export_to(&self, output: &mut impl Write, max_file_bytes: u64) -> Result<()> {
        if !(256..=MAX_TAIL_BYTES).contains(&max_file_bytes) {
            return Err(CoreError::Invalid("invalid log export byte limit".into()));
        }
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::Invalid("log reader lock is poisoned".into()))?;
        files::ensure_real_directory(&self.directory)?;
        for index in (0..=self.archives).rev() {
            let path = self.path(index);
            if Self::check_file(&path)? {
                let mut file = files::open_regular(&path)?;
                if file.metadata()?.len() > max_file_bytes {
                    writeln!(output, "[较早日志超出诊断采集上限，已省略]")?;
                }
                let text = tail_reader(&mut file, 1000, max_file_bytes)?;
                if !text.is_empty() {
                    writeln!(output, "{}", crate::redactor::redact(&text))?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn reference(bytes: &[u8], count: usize) -> String {
        let text = String::from_utf8_lossy(bytes);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<_> = normalized.split_terminator('\n').collect();
        lines[lines.len().saturating_sub(count)..].join("\n")
    }

    #[test]
    fn every_short_line_ending_combination_matches_full_scan() {
        let alphabet = [b'x', b'\r', b'\n'];
        for size in 0..=7_u32 {
            for mut permutation in 0..3_usize.pow(size) {
                let mut bytes = vec![0; size as usize];
                for byte in &mut bytes {
                    *byte = alphabet[permutation % 3];
                    permutation /= 3;
                }
                for count in [1, 2, 3, 160] {
                    assert_eq!(
                        tail_reader(&mut Cursor::new(&bytes), count, MAX_TAIL_BYTES).unwrap(),
                        reference(&bytes, count)
                    );
                }
            }
        }
    }

    #[test]
    fn utf8_crlf_and_long_credential_lines_remain_complete() {
        for padding in [8190, 8191, 8192, 8193, 16383, 16384] {
            let text = format!(
                "older\r\n边界🙂\r\n{}\r\npassword: {}\r\n末尾鲸鱼🙂\r\n",
                "x".repeat(padding),
                "secret".repeat(6000)
            );
            for count in [1, 2, 3, 160] {
                assert_eq!(
                    tail_reader(&mut Cursor::new(text.as_bytes()), count, MAX_TAIL_BYTES).unwrap(),
                    reference(text.as_bytes(), count)
                );
            }
        }
    }

    #[test]
    fn bounded_tail_discards_partial_secrets_and_oversized_single_lines() {
        let bytes = format!("password: {}\nok-line\n", "s".repeat(512));
        assert_eq!(
            tail_reader(&mut Cursor::new(bytes.as_bytes()), 5, 64).unwrap(),
            "ok-line"
        );
        let bytes = format!("password: {}", "s".repeat(512));
        assert_eq!(
            tail_reader(&mut Cursor::new(bytes.as_bytes()), 5, 64).unwrap(),
            OVERSIZED_LINE_NOTICE
        );
        assert!(tail_reader(&mut Cursor::new(b"x"), 0, 64).is_err());
    }

    #[test]
    fn rotation_enforces_file_count_size_and_redacts_old_logs_on_export() {
        let root = tempfile::tempdir().unwrap();
        let log = RotatingLog::new(root.path(), "manager", 256, 2).unwrap();
        assert_eq!(log.tail(2).unwrap(), "暂无日志");
        for index in 0..80 {
            log.append(&format!("line {index}: {}", "鲸".repeat(30)))
                .unwrap();
        }
        assert!(fs::read_dir(root.path()).unwrap().count() <= 3);
        for index in 0..=2 {
            assert!(fs::metadata(log.path(index)).unwrap().len() <= 256);
        }
        log.append("password: private-value").unwrap();
        assert!(!log.tail(160).unwrap().contains("private-value"));
        fs::write(log.path(1), "password: old-secret\n").unwrap();
        let mut output = Vec::new();
        log.export_to(&mut output, 256).unwrap();
        assert!(!String::from_utf8(output).unwrap().contains("old-secret"));
    }

    #[test]
    fn oversized_lines_produce_a_bounded_notice_and_names_are_validated() {
        let root = tempfile::tempdir().unwrap();
        let log = RotatingLog::new(root.path(), "manager", 256, 1).unwrap();
        log.append(&"鲸".repeat(200)).unwrap();
        assert_eq!(log.tail(1).unwrap(), "[日志行超出容量，已省略]");
        assert!(RotatingLog::new(root.path(), "../escape", 256, 1).is_err());
        assert!(RotatingLog::new(root.path(), "manager", 255, 1).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_log_files_and_directories_are_never_read_or_written() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        fs::write(&outside, b"private").unwrap();
        let directory = root.path().join("logs");
        fs::create_dir(&directory).unwrap();
        symlink(&outside, directory.join("manager.log")).unwrap();
        let log = RotatingLog::new(&directory, "manager", 256, 1).unwrap();
        assert_eq!(log.tail(2).unwrap(), "[日志文件为链接，已省略]");
        assert!(log.append("unsafe").is_err());
        let linked = root.path().join("linked");
        symlink(directory, &linked).unwrap();
        let log = RotatingLog::new(linked, "manager", 256, 1).unwrap();
        assert_eq!(log.tail(2).unwrap(), "[日志目录为链接，已省略]");
        assert!(log.append("unsafe").is_err());
        assert_eq!(fs::read(outside).unwrap(), b"private");
    }
}

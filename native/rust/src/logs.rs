use jni::objects::{JClass, JString};
use jni::sys::{jbyteArray, jint};
use jni::JNIEnv;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

const BLOCK_BYTES: usize = 8192;

/// Find complete lines before decoding. A line may contain credentials whose
/// label must never be removed by a byte-sized truncation.
fn tail_offset<R: Read + Seek>(input: &mut R, lines: usize) -> io::Result<u64> {
    let length = input.seek(SeekFrom::End(0))?;
    let mut position = length;
    let mut separators = 0;
    let mut followed_by_lf = false;
    let mut buffer = [0_u8; BLOCK_BYTES];
    while position > 0 {
        let count = position.min(BLOCK_BYTES as u64) as usize;
        position -= count as u64;
        input.seek(SeekFrom::Start(position))?;
        match input.read_exact(&mut buffer[..count]) {
            Ok(()) => {}
            // Another process truncated the file. The caller will read the
            // current file from zero and retain the requested number of lines.
            Err(failure) if failure.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
            Err(failure) => return Err(failure),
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
                if separators == lines {
                    return Ok(position + index as u64 + 1);
                }
            }
        }
    }
    Ok(0)
}

/// BufferedReader.readLine semantics, applied to bytes so the JVM remains the
/// authority for malformed UTF-8 decoding. CRLF is one separator; a terminal
/// separator terminates its preceding line without adding another empty line.
fn normalize_tail(bytes: &[u8], lines: usize) -> Vec<u8> {
    if lines == 0 {
        return Vec::new();
    }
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
        selected.iter().map(|range| range.len()).sum::<usize>() + selected.len().saturating_sub(1);
    let mut result = Vec::with_capacity(capacity);
    for (index, range) in selected.into_iter().enumerate() {
        if index != 0 {
            result.push(b'\n');
        }
        result.extend_from_slice(&bytes[range]);
    }
    result
}

fn read_tail<R: Read + Seek>(input: &mut R, lines: usize) -> io::Result<Vec<u8>> {
    if lines == 0 {
        return Ok(Vec::new());
    }
    let offset = tail_offset(input, lines)?;
    input.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    Ok(normalize_tail(&bytes, lines))
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeLogs_tailNative(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
    lines: jint,
) -> jbyteArray {
    crate::jni_call(&mut env, |env| {
        if !(1..=1000).contains(&lines) {
            return Err("log tail line count must be between 1 and 1000".to_owned());
        }
        let path: String = env
            .get_string(&path)
            .map_err(|error| error.to_string())?
            .into();
        let mut input = File::open(path).map_err(|error| error.to_string())?;
        let bytes = read_tail(&mut input, lines as usize).map_err(|error| error.to_string())?;
        env.byte_array_from_slice(&bytes)
            .map(|array| array.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // Explicit Java readLine oracle, deliberately separate from the reverse
    // offset and range selection used by production.
    fn reference(bytes: &[u8], count: usize) -> Vec<u8> {
        let mut all = Vec::new();
        let mut line = Vec::new();
        let mut after_cr = false;
        for &byte in bytes {
            if after_cr && byte == b'\n' {
                after_cr = false;
                continue;
            }
            after_cr = byte == b'\r';
            if byte == b'\r' || byte == b'\n' {
                all.push(std::mem::take(&mut line));
            } else {
                line.push(byte);
            }
        }
        if !line.is_empty() {
            all.push(line);
        }
        all.into_iter()
            .rev()
            .take(count)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(b"\n".as_slice())
    }

    #[test]
    fn every_short_line_ending_combination_matches_full_scan() {
        let alphabet = [b'x', b'\r', b'\n'];
        for size in 0..=8_u32 {
            for mut permutation in 0..3_usize.pow(size) {
                let mut bytes = vec![0; size as usize];
                for byte in &mut bytes {
                    *byte = alphabet[permutation % 3];
                    permutation /= 3;
                }
                for count in [1, 2, 3, 4, 160, 1000] {
                    let actual = read_tail(&mut Cursor::new(&bytes), count).unwrap();
                    assert_eq!(reference(&bytes, count), actual, "{bytes:?}, count {count}");
                }
            }
        }
    }

    #[test]
    fn multibyte_and_crlf_boundaries_keep_complete_long_lines() {
        for padding in [8190, 8191, 8192, 8193, 16383, 16384] {
            let value = format!(
                "older\r\n边界🙂\r\n{}\r\npassword: {}\r\n末尾鲸鱼🙂\r\n",
                "x".repeat(padding),
                "secret".repeat(6000)
            );
            for count in [1, 2, 3, 4, 160] {
                assert_eq!(
                    reference(value.as_bytes(), count),
                    read_tail(&mut Cursor::new(value.as_bytes()), count).unwrap()
                );
            }
        }
    }

    struct CountingReader {
        inner: Cursor<Vec<u8>>,
        read_bytes: usize,
    }

    impl Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.inner.read(buffer)?;
            self.read_bytes += count;
            Ok(count)
        }
    }

    impl Seek for CountingReader {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.inner.seek(position)
        }
    }

    #[test]
    fn recent_lines_do_not_scan_old_megabytes() {
        let bytes = format!("{}\nnew one\nnew two\n", "old log\n".repeat(300_000)).into_bytes();
        let mut input = CountingReader {
            inner: Cursor::new(bytes),
            read_bytes: 0,
        };
        assert_eq!(
            b"new one\nnew two",
            read_tail(&mut input, 2).unwrap().as_slice()
        );
        assert!(input.read_bytes < BLOCK_BYTES + 64);
    }

    #[test]
    fn malformed_utf8_is_returned_for_java_decoding_without_cutting_it() {
        let bytes = b"old\npassword: \xff\xed\xa0\x80\r\nlast\xf0\x9f\n";
        for count in [1, 2, 3] {
            assert_eq!(
                reference(bytes, count),
                read_tail(&mut Cursor::new(bytes), count).unwrap()
            );
        }
    }
}

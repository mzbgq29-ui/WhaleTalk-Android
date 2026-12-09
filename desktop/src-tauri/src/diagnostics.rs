use crate::error::{HostError, Result};
use crate::paths::AppPaths;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use whaletalk_core::redactor;
use zip::write::SimpleFileOptions;

pub fn export(
    paths: &AppPaths,
    destination: &Path,
    snapshot: serde_json::Value,
) -> Result<PathBuf> {
    let parent = destination
        .parent()
        .ok_or_else(|| HostError::Invalid("diagnostic destination has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let temporary = destination.with_extension("tmp");
    let result = (|| {
        let file = File::create(&temporary)?;
        let mut zip = zip::ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let report = serde_json::json!({"schema":1,"format":"whaletalk-windows-diagnostics","createdAt":epoch_ms(),"snapshot":snapshot,"scope":{"businessFilesIncluded":false,"qqSessionsIncluded":false,"recognizedSecretsRedacted":true}});
        zip.start_file("report.json", options)?;
        zip.write_all(redactor::redact(&report.to_string()).as_bytes())?;
        zip.start_file("README.txt", options)?;
        zip.write_all(b"WhaleTalk diagnostic export contains redacted logs and runtime status.\n")?;
        for (name, path) in [
            ("logs/manager.log", paths.logs().join("manager.log")),
            ("logs/astrbot.log", paths.logs().join("astrbot.log")),
            ("logs/snowluma.log", paths.logs().join("snowluma.log")),
        ] {
            zip.start_file(name, options)?;
            if let Ok(bytes) = fs::read(path) {
                let text = String::from_utf8_lossy(&bytes);
                zip.write_all(redactor::redact(&text).as_bytes())?;
            }
        }
        zip.finish()?.sync_all()?;
        fs::rename(&temporary, destination)?;
        Ok::<(), HostError>(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map(|_| destination.to_path_buf())
}

fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |v| v.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use tempfile::tempdir;

    #[test]
    fn exports_redacted_report_without_business_data() {
        let root = tempdir().unwrap();
        let paths = AppPaths::for_testing(root.path().to_path_buf());
        paths.initialize().unwrap();
        fs::write(paths.logs().join("manager.log"), "token=private-value\n").unwrap();
        let out = root.path().join("diag.zip");
        export(&paths, &out, serde_json::json!({"ok":true})).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(out).unwrap()).unwrap();
        let mut data = String::new();
        use std::io::Read;
        zip.by_name("logs/manager.log")
            .unwrap()
            .read_to_string(&mut data)
            .unwrap();
        assert!(!data.contains("private-value"));
    }
}

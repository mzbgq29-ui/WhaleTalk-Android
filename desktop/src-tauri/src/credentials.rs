use crate::error::{HostError, Result};
use crate::paths::{validate_absolute, AppPaths};
use serde_json::Value;
use std::time::Duration;

pub async fn manage(paths: &AppPaths, action: &str) -> Result<Value> {
    if !matches!(action, "read" | "reset" | "initialize") {
        return Err(HostError::message("invalid credential action"));
    }
    let python = paths.runtime("python")?.join("python.exe");
    validate_absolute(&python)?;
    validate_absolute(&paths.root)?;
    let mut command = tokio::process::Command::new(python);
    command
        .args([
            "-I",
            "-B",
            "-X",
            "utf8",
            "-c",
            include_str!("credentials.py"),
        ])
        .arg(&paths.root)
        .arg(action)
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| HostError::Timeout("本机账号操作超时".into()))??;
    if !output.status.success() || output.stdout.len() > 16 * 1024 {
        return Err(HostError::NotReady(
            "初始凭据不可用，请在本机管理账号中登录或重置密码".into(),
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|_| HostError::message("本机账号结果格式无效"))
}

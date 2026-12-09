//! One job per service. Assignment happens while the primary thread is suspended,
//! so even immediate grandchildren cannot escape the kill-on-close job.
use crate::error::{HostError, Result};
use crate::events::EventBus;
use crate::paths::AppPaths;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;
use whaletalk_core::policy::ServiceId;

#[derive(Clone, Debug)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub visible: bool,
}

impl LaunchSpec {
    pub fn validate(&self, paths: &AppPaths) -> Result<()> {
        crate::paths::safe_existing(&paths.root.join("runtime"), &self.program)?;
        crate::paths::validate_absolute(&self.cwd)?;
        if !self.cwd.is_dir() || !self.program.is_file() {
            return Err(HostError::message(
                "invalid process executable or working directory",
            ));
        }
        if self.args.iter().any(|v| v.contains('\0'))
            || self
                .env
                .iter()
                .any(|(k, v)| k.is_empty() || k.contains(['=', '\0']) || v.contains('\0'))
        {
            return Err(HostError::message(
                "process arguments contain invalid characters",
            ));
        }
        Ok(())
    }
}

pub fn service_key(service: ServiceId) -> &'static str {
    match service {
        ServiceId::AstrBot => "astrbot",
        ServiceId::SnowLuma => "snowluma",
        ServiceId::Qq => "qq",
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetrics {
    pub running_processes: usize,
    pub process_ids: Vec<u32>,
}

#[derive(Clone)]
pub struct ProcessManager {
    paths: AppPaths,
    events: EventBus,
    processes: Arc<Mutex<BTreeMap<String, ManagedProcess>>>,
}

struct ManagedProcess {
    child: tokio::process::Child,
    job: WinJobObject,
    readers: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        // Close the job before dropping pipe readers or the root process handle.
        self.job.close();
        for reader in &self.readers {
            reader.abort();
        }
    }
}

impl ProcessManager {
    pub fn new(paths: AppPaths, events: EventBus) -> Self {
        Self {
            paths,
            events,
            processes: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    pub async fn spawn(&self, service: ServiceId, spec: LaunchSpec) -> Result<u32> {
        spec.validate(&self.paths)?;
        self.spawn_platform(service, spec).await
    }

    #[cfg(not(windows))]
    async fn spawn_platform(&self, _service: ServiceId, _spec: LaunchSpec) -> Result<u32> {
        // The host can be checked/tested elsewhere, but never launches a Linux QQ.
        let _ = &self.events;
        Err(HostError::NotReady(
            "Windows process hosting is unavailable on this platform".into(),
        ))
    }

    #[cfg(windows)]
    async fn spawn_platform(&self, service: ServiceId, spec: LaunchSpec) -> Result<u32> {
        use std::process::Stdio;
        use windows_sys::Win32::System::Threading::{
            CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        };
        let key = service_key(service);
        let mut processes = self.processes.lock().await;
        if let Some(process) = processes.get_mut(key) {
            if process.child.try_wait()?.is_none() {
                return process
                    .child
                    .id()
                    .ok_or_else(|| HostError::message("process has no id"));
            }
        }
        processes.remove(key);
        let job = WinJobObject::new()?;
        let flags = CREATE_NEW_PROCESS_GROUP
            | CREATE_SUSPENDED
            | if spec.visible { 0 } else { CREATE_NO_WINDOW };
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .envs(&spec.env)
            .creation_flags(flags)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| HostError::message("process has no id"))?;
        let log = Arc::new(whaletalk_core::logs::RotatingLog::new(
            self.paths.logs(),
            key,
            4 * 1024 * 1024,
            3,
        )?);
        // A failure kills the suspended child through kill_on_drop or the job.
        job.assign(&child)?;
        resume_primary_thread(pid)?;
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            readers.push(capture(
                stdout,
                key,
                "stdout",
                log.clone(),
                self.events.clone(),
            ));
        }
        if let Some(stderr) = child.stderr.take() {
            readers.push(capture(stderr, key, "stderr", log, self.events.clone()));
        }
        processes.insert(
            key.into(),
            ManagedProcess {
                child,
                job,
                readers,
            },
        );
        self.events.emit(
            "process:state",
            serde_json::json!({"service":key,"running":true,"pid":pid}),
        );
        Ok(pid)
    }

    pub async fn is_running(&self, service: ServiceId) -> bool {
        let mut processes = self.processes.lock().await;
        let key = service_key(service);
        let running = processes
            .get_mut(key)
            .is_some_and(|p| matches!(p.child.try_wait(), Ok(None)));
        if !running {
            processes.remove(key);
        }
        running
    }

    pub async fn stop(&self, service: ServiceId) -> Result<()> {
        // Keep the lifecycle mutex until the old tree is gone, preventing overlapping generations.
        let mut processes = self.processes.lock().await;
        if let Some(mut process) = processes.remove(service_key(service)) {
            if let Some(pid) = process.child.id() {
                request_graceful_stop(pid);
            }
            let wait =
                tokio::time::timeout(std::time::Duration::from_secs(3), process.child.wait()).await;
            process.job.close();
            if wait.is_err() {
                let _ = process.child.kill().await;
            }
            for reader in process.readers.drain(..) {
                if !reader.is_finished() {
                    reader.abort();
                }
                let _ = reader.await;
            }
            self.events.emit(
                "process:state",
                serde_json::json!({"service":service_key(service),"running":false,"pid":null}),
            );
        }
        Ok(())
    }

    pub async fn stop_all(&self) -> Result<()> {
        for service in [ServiceId::SnowLuma, ServiceId::Qq, ServiceId::AstrBot] {
            self.stop(service).await?;
        }
        Ok(())
    }

    pub async fn metrics(&self) -> ProcessMetrics {
        let mut processes = self.processes.lock().await;
        processes.retain(|_, p| matches!(p.child.try_wait(), Ok(None)));
        let process_ids = processes
            .values()
            .filter_map(|p| p.child.id())
            .collect::<Vec<_>>();
        ProcessMetrics {
            running_processes: process_ids.len(),
            process_ids,
        }
    }
}

/// Bound every line before redaction. Oversized lines are entirely omitted rather
/// than emitting fragments which could split a credential across two events.
#[cfg(any(windows, test))]
async fn capture_lines<R: tokio::io::AsyncRead + Unpin>(
    mut input: R,
    service: &str,
    stream: &str,
    log: Arc<whaletalk_core::logs::RotatingLog>,
    events: EventBus,
) {
    use tokio::io::AsyncReadExt;
    let mut chunk = [0; 8192];
    let mut line = Vec::new();
    let mut oversized = false;
    loop {
        let count = match input.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &byte in &chunk[..count] {
            if byte == b'\n' {
                publish_line(&line, oversized, service, stream, &log, &events);
                line.clear();
                oversized = false;
            } else if line.len() < 64 * 1024 {
                line.push(byte);
            } else {
                oversized = true;
            }
        }
    }
    if !line.is_empty() || oversized {
        publish_line(&line, oversized, service, stream, &log, &events);
    }
}

#[cfg(any(windows, test))]
fn publish_line(
    bytes: &[u8],
    oversized: bool,
    service: &str,
    stream: &str,
    log: &whaletalk_core::logs::RotatingLog,
    events: &EventBus,
) {
    let text = if oversized {
        "[日志行超出长度，已省略]".into()
    } else {
        whaletalk_core::redactor::redact(String::from_utf8_lossy(bytes).trim_end_matches('\r'))
    };
    if let Err(error) = log.append(&text) {
        events.emit(
            "host:error",
            serde_json::json!({"operation":"log","message":crate::commands::safe_error(error)}),
        );
    }
    events.emit(
        "runtime:log",
        serde_json::json!({"service":service,"stream":stream,"text":text}),
    );
}

#[cfg(windows)]
fn capture<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    input: R,
    service: &'static str,
    stream: &'static str,
    log: Arc<whaletalk_core::logs::RotatingLog>,
    events: EventBus,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(capture_lines(input, service, stream, log, events))
}

#[cfg(windows)]
pub struct WinJobObject {
    handle: Option<std::os::windows::io::OwnedHandle>,
}
#[cfg(not(windows))]
pub struct WinJobObject;

#[cfg(windows)]
impl WinJobObject {
    pub fn new() -> Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // No name is used, so another application cannot reopen and retain this job.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self {
            handle: Some(handle),
        })
    }
    fn assign(&self, child: &tokio::process::Child) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        let process = child
            .raw_handle()
            .ok_or_else(|| HostError::message("process handle unavailable"))?;
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| HostError::message("job is closed"))?;
        if unsafe {
            windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                handle.as_raw_handle(),
                process,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub fn close(&mut self) {
        self.handle.take();
    }
}

#[cfg(not(windows))]
impl WinJobObject {
    pub fn new() -> Result<Self> {
        Err(HostError::NotReady(
            "Windows Job Objects are unavailable".into(),
        ))
    }
    pub fn close(&mut self) {}
}

#[cfg(windows)]
fn resume_primary_thread(pid: u32) -> Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of_val(&entry) as u32;
    let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while found != 0 {
        if entry.th32OwnerProcessID == pid {
            let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if raw.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let thread = unsafe { OwnedHandle::from_raw_handle(raw) };
            if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                return Err(std::io::Error::last_os_error().into());
            }
            return Ok(());
        }
        found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    Err(HostError::message("suspended primary thread not found"))
}

#[cfg(windows)]
fn request_graceful_stop(pid: u32) {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };
    unsafe extern "system" fn close_window(hwnd: HWND, pid: LPARAM) -> BOOL {
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
        }
        if owner == pid as u32 {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    unsafe {
        windows_sys::Win32::System::Console::GenerateConsoleCtrlEvent(
            windows_sys::Win32::System::Console::CTRL_BREAK_EVENT,
            pid,
        );
        EnumWindows(Some(close_window), pid as LPARAM);
    }
}
#[cfg(not(windows))]
fn request_graceful_stop(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn empty_manager_is_idempotent_and_shared() {
        let dir = tempfile::tempdir().unwrap();
        let manager = ProcessManager::new(
            AppPaths::for_testing(dir.path().into()),
            EventBus::default(),
        );
        manager.clone().stop_all().await.unwrap();
        assert!(!manager.is_running(ServiceId::AstrBot).await);
        assert_eq!(manager.metrics().await.running_processes, 0);
    }
    #[test]
    fn launch_spec_cannot_escape_managed_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(dir.path().into());
        paths.initialize().unwrap();
        let executable = dir.path().join("outside.exe");
        std::fs::write(&executable, []).unwrap();
        let spec = LaunchSpec {
            program: executable,
            cwd: dir.path().into(),
            args: vec![],
            env: BTreeMap::new(),
            visible: false,
        };
        assert!(spec.validate(&paths).is_err());
    }
    #[tokio::test]
    async fn capture_redacts_credentials_and_omits_oversized_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(
            whaletalk_core::logs::RotatingLog::new(dir.path(), "test", 1024 * 1024, 1).unwrap(),
        );
        let events = EventBus::default();
        let mut receiver = events.subscribe();
        let text = format!("token=private-value\n{}\n", "x".repeat(70_000));
        capture_lines(text.as_bytes(), "astrbot", "stdout", log.clone(), events).await;
        assert!(!receiver
            .recv()
            .await
            .unwrap()
            .payload
            .to_string()
            .contains("private-value"));
        assert!(receiver.recv().await.unwrap().payload["text"]
            .as_str()
            .unwrap()
            .contains("省略"));
        assert!(!log.tail(10).unwrap().contains("private-value"));
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn suspended_child_is_assigned_and_logs_are_captured() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_testing(dir.path().into());
        paths.initialize().unwrap();
        let cmd = paths.runtime("python").unwrap().join("cmd.exe");
        std::fs::copy(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/cmd.exe"),
            &cmd,
        )
        .unwrap();
        let manager = ProcessManager::new(paths.clone(), EventBus::default());
        manager
            .spawn(
                ServiceId::AstrBot,
                LaunchSpec {
                    program: cmd,
                    args: vec!["/D".into(), "/C".into(), "echo token=private-value".into()],
                    cwd: paths.root.clone(),
                    env: BTreeMap::new(),
                    visible: false,
                },
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !paths.logs().join("astrbot.log").exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        manager.stop_all().await.unwrap();
        assert!(!std::fs::read_to_string(paths.logs().join("astrbot.log"))
            .unwrap()
            .contains("private-value"));
    }
}

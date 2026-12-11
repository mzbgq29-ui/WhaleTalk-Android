use super::{safe_error, validate_identifier};
use crate::prefs::{DesktopPrefs, GROUP_PLUGIN, MEMORY_PLUGIN};
use crate::state::AppState;
use crate::updater;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use whaletalk_core::logs::tail_file;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogTail {
    pub service: String,
    pub lines: usize,
    pub text: String,
}

#[tauri::command]
pub fn system_log_tail(request: LogTail, state: State<'_, AppState>) -> Result<LogTail, String> {
    validate_identifier(&request.service, "日志服务")?;
    validate_log_lines(request.lines)?;
    let path = state.paths.logs().join(format!("{}.log", request.service));
    let text = if path.is_file() {
        tail_file(&path, request.lines).map_err(safe_error)?
    } else {
        String::new()
    };
    Ok(LogTail { text, ..request })
}

fn validate_log_lines(lines: usize) -> Result<(), String> {
    if !(1..=1000).contains(&lines) {
        return Err("日志行数超出范围".into());
    }
    Ok(())
}

#[tauri::command]
pub fn system_storage(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    serde_json::to_value(state.paths.storage().map_err(safe_error)?).map_err(safe_error)
}

#[tauri::command]
pub fn system_open_path(path: String, state: State<'_, AppState>) -> Result<String, String> {
    open_folder(&path, &state)
}

#[tauri::command]
pub async fn system_update_check(_state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(safe_error)?;
    let endpoint = "https://api.github.com/repos/mzbgq29-ui/WhaleTalk-Android/releases/latest";
    let release = updater::check(&client, current, endpoint)
        .await
        .map_err(safe_error)?;
    Ok(serde_json::json!({"current": current, "available": release.is_some(), "release": release}))
}

#[tauri::command]
pub fn system_bootstrap_password(state: State<'_, AppState>) -> Result<String, String> {
    let path = state
        .paths
        .persistent("snowluma")
        .join("bootstrap-password");
    let bytes = crate::paths::read_bounded(&path, 4096).map_err(safe_error)?;
    let value = String::from_utf8(bytes)
        .map_err(safe_error)?
        .trim()
        .to_owned();
    if value.len() < 16 {
        return Err("初始密码尚未准备好".into());
    }
    Ok(value)
}

#[tauri::command]
pub fn system_get_prefs(state: State<'_, AppState>) -> Result<DesktopPrefs, String> {
    DesktopPrefs::load(&state.paths).map_err(safe_error)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PreferenceSync {
    live_companions: bool,
    companion_files: bool,
    onebot_files: bool,
}

fn preference_sync(
    previous: &DesktopPrefs,
    prefs: &DesktopPrefs,
    running: bool,
    deferred: bool,
) -> PreferenceSync {
    // Live profile writes persist all config, which would erase deferred disk edits.
    // Apply the same policy to rollback so a window error cannot trigger those writes.
    if deferred {
        return PreferenceSync::default();
    }
    let companions = prefs.companion_memory_enabled != previous.companion_memory_enabled
        || prefs.companion_group_chat_enabled != previous.companion_group_chat_enabled
        || prefs.segmented_reply_enabled != previous.segmented_reply_enabled
        || prefs.group_speaker_identity_enabled != previous.group_speaker_identity_enabled;
    PreferenceSync {
        live_companions: companions && running,
        companion_files: companions,
        onebot_files: prefs.status_command_enabled != previous.status_command_enabled
            || prefs.version_lock_enabled != previous.version_lock_enabled,
    }
}

#[tauri::command]
pub async fn system_set_prefs(
    prefs: DesktopPrefs,
    defer_application: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DesktopPrefs, String> {
    let _guard = state.mutations.lock().await;
    let _lifecycle = state.supervisor.config_guard().await;
    prefs.validate().map_err(safe_error)?;
    let previous = DesktopPrefs::load(&state.paths).map_err(safe_error)?;
    let deferred = defer_application.unwrap_or(false);
    let running = !deferred
        && state
            .supervisor
            .astrbot()
            .status()
            .await
            .map_err(safe_error)?
            .running;
    let sync = preference_sync(&previous, &prefs, running, deferred);
    if sync.live_companions {
        sync_live_companions(&prefs, &state).await?;
    }
    if let Err(error) = prefs.save(&state.paths) {
        if sync.live_companions {
            sync_live_companions(&previous, &state).await?;
        }
        return Err(safe_error(error));
    }
    let result = (|| {
        if sync.companion_files {
            prefs.sync_files(&state.paths)?;
        }
        if sync.onebot_files {
            state.supervisor.snowluma().sync_config()?;
        }
        if let Some(window) = app.get_webview_window("main") {
            crate::window_fx::apply_prefs(&window, &prefs)?;
        }
        Ok::<(), crate::error::HostError>(())
    })();
    if let Err(error) = result {
        let rollback = (|| {
            previous.save(&state.paths)?;
            if sync.companion_files {
                previous.sync_files(&state.paths)?;
            }
            if sync.onebot_files {
                state.supervisor.snowluma().sync_config()?;
            }
            if let Some(window) = app.get_webview_window("main") {
                crate::window_fx::apply_prefs(&window, &previous)?;
            }
            Ok::<(), crate::error::HostError>(())
        })();
        if sync.live_companions {
            sync_live_companions(&previous, &state).await?;
        }
        rollback.map_err(safe_error)?;
        return Err(safe_error(error));
    }
    app.emit("system:prefs", &prefs).map_err(safe_error)?;
    Ok(prefs)
}

async fn sync_live_companions(prefs: &DesktopPrefs, state: &AppState) -> Result<(), String> {
    let profile = state
        .api
        .bot_request("GET", "/api/v1/config-profiles/default", None)
        .await
        .map_err(safe_error)?;
    let bot = prefs
        .bot_config(profile["config"].clone())
        .map_err(safe_error)?;
    let mut updates = vec![(
        "/api/v1/config-profiles/default",
        bot.clone(),
        profile["config"].clone(),
    )];
    for plugin in [MEMORY_PLUGIN, GROUP_PLUGIN] {
        let value = state
            .api
            .bot_request(
                "GET",
                &format!("/api/v1/plugins/config?plugin_id={plugin}"),
                None,
            )
            .await
            .map_err(safe_error)?;
        let original = value["config"].clone();
        let config = prefs
            .plugin_config(plugin, original.clone(), &bot)
            .map_err(safe_error)?;
        updates.push((
            "/api/v1/plugins/config",
            json!({"plugin_id": plugin, "config": config}),
            json!({"plugin_id": plugin, "config": original}),
        ));
    }
    for (index, (path, config, _)) in updates.iter().enumerate() {
        if let Err(error) = state
            .api
            .bot_request("PUT", path, Some(config.clone()))
            .await
        {
            let mut rollback_errors = Vec::new();
            for (path, _, original) in updates[..=index].iter().rev() {
                if let Err(error) = state
                    .api
                    .bot_request("PUT", path, Some(original.clone()))
                    .await
                {
                    rollback_errors.push(safe_error(error));
                }
            }
            let mut message = safe_error(error);
            if !rollback_errors.is_empty() {
                message.push_str(&format!("；部分回滚未完成：{}", rollback_errors.join("；")));
            }
            return Err(message);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn system_autostart_get(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(safe_error)
}

#[tauri::command]
pub fn system_autostart_set(enabled: bool, app: AppHandle) -> Result<bool, String> {
    let autostart = app.autolaunch();
    if enabled {
        #[cfg(windows)]
        let mut registration = {
            let executable = std::env::current_exe().map_err(safe_error)?;
            let value = autostart_value(&executable)?;
            let mut command = windows_command("System32/reg.exe")?;
            command.args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                &app.package_info().name,
                "/t",
                "REG_SZ",
                "/d",
                &value,
                "/f",
            ]);
            command
        };
        // The plugin also clears Task Manager's StartupApproved override.
        autostart.enable().map_err(safe_error)?;
        #[cfg(windows)]
        {
            // Arguments use CreateProcessW; never decode reg.exe's localized output.
            let result = registration
                .output()
                .map_err(safe_error)
                .and_then(|output| {
                    if output.status.success() {
                        Ok(())
                    } else {
                        Err("写入 Windows 开机自启注册表失败".to_owned())
                    }
                });
            if let Err(error) = result {
                let _ = autostart.disable();
                return Err(error);
            }
        }
    } else if autostart.is_enabled().map_err(safe_error)? {
        autostart.disable().map_err(safe_error)?;
    }
    autostart.is_enabled().map_err(safe_error)
}

#[cfg(any(windows, test))]
fn autostart_value(executable: &Path) -> Result<String, String> {
    let path = executable
        .to_str()
        .filter(|value| !value.contains('"') && !value.chars().any(char::is_control))
        .ok_or_else(|| "开机自启程序路径无效".to_owned())?;
    Ok(format!("\"{path}\""))
}

#[cfg(windows)]
fn windows_command(relative: &str) -> Result<std::process::Command, String> {
    use std::os::windows::process::CommandExt;

    let program = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "Windows 系统目录不可用".to_owned())?
        .join(relative);
    let mut command = std::process::Command::new(program);
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    Ok(command)
}

#[tauri::command]
pub fn system_open_folder(path: String, state: State<'_, AppState>) -> Result<String, String> {
    open_folder(&path, &state)
}

fn open_folder(path: &str, state: &AppState) -> Result<String, String> {
    let path = Path::new(path);
    crate::paths::validate_absolute(path).map_err(safe_error)?;
    let candidate = path.canonicalize().map_err(safe_error)?;
    let root = state.paths.root.canonicalize().map_err(safe_error)?;
    let resources = state.paths.resources.canonicalize().ok();
    if !candidate.starts_with(root)
        && !resources
            .as_ref()
            .is_some_and(|root| candidate.starts_with(root))
    {
        return Err("只能打开鲸语数据或资源目录".into());
    }
    open_directory(&candidate)?;
    Ok(candidate.display().to_string())
}

pub(crate) fn open_directory(path: &Path) -> Result<(), String> {
    crate::paths::validate_absolute(path).map_err(safe_error)?;
    if !path.is_dir() {
        return Err("文件夹不存在".into());
    }
    let path = explorer_path(path);
    launch_system_target(path.as_os_str())
}

fn explorer_path(path: &Path) -> PathBuf {
    // canonicalize() returns verbatim paths on Windows, which Explorer cannot open.
    let mut components = path.components();
    let mut result = match components.next() {
        Some(std::path::Component::Prefix(prefix)) => match prefix.kind() {
            std::path::Prefix::VerbatimDisk(drive) => {
                PathBuf::from(format!("{}:", char::from(drive)))
            }
            std::path::Prefix::VerbatimUNC(server, share) => {
                let mut root = PathBuf::from(r"\\");
                root.push(server);
                root.push(share);
                root
            }
            _ => return path.to_path_buf(),
        },
        _ => return path.to_path_buf(),
    };
    result.extend(components);
    result
}

fn launch_system_target(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = windows_command("explorer.exe")?;
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("xdg-open");
    let mut child = command.arg(target).spawn().map_err(safe_error)?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub fn system_open_external(url: String) -> Result<(), String> {
    let url = external_url(&url)?;
    launch_system_target(std::ffi::OsStr::new(url.as_str()))
}

pub(crate) fn external_url(raw: &str) -> Result<reqwest::Url, String> {
    if raw.len() > 8192 || raw.chars().any(char::is_control) {
        return Err("外部链接格式无效".into());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "外部链接格式无效".to_owned())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("外部链接不能包含账号密码".into());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "外部链接缺少主机".to_owned())?;
    if url.scheme() == "http" && host == "127.0.0.1" {
        return Ok(url);
    }
    if url.scheme() != "https" || !public_host(host) {
        return Err("仅支持本机 HTTP 或公开 HTTPS 链接".into());
    }
    Ok(url)
}

fn public_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    if let Ok(address) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return match address {
            std::net::IpAddr::V4(ip) => {
                !ip.is_private()
                    && !ip.is_loopback()
                    && !ip.is_link_local()
                    && !ip.is_unspecified()
                    && !ip.is_broadcast()
                    && !ip.is_multicast()
                    && !ip.is_documentation()
                    && ip.octets()[0] != 0
                    && ip.octets()[0] < 240
                    && !(ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
            }
            std::net::IpAddr::V6(ip) => {
                !ip.is_loopback()
                    && !ip.is_unspecified()
                    && !ip.is_multicast()
                    && !ip.is_unique_local()
                    && !ip.is_unicast_link_local()
                    && ip.to_ipv4_mapped().is_none()
            }
        };
    }
    host.contains('.')
        && ![
            "localhost",
            "local",
            "internal",
            "test",
            "invalid",
            "example",
        ]
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_preferences_skip_all_config_sync_for_running_and_stopped_engines() {
        let previous = DesktopPrefs::default();
        for companions in [false, true] {
            for onebot in [false, true] {
                let prefs = DesktopPrefs {
                    group_speaker_identity_enabled: !companions,
                    status_command_enabled: !onebot,
                    ..previous.clone()
                };
                for running in [false, true] {
                    for deferred in [false, true] {
                        assert_eq!(
                            preference_sync(&previous, &prefs, running, deferred),
                            PreferenceSync {
                                live_companions: !deferred && running && companions,
                                companion_files: !deferred && companions,
                                onebot_files: !deferred && onebot,
                            },
                            "comp={companions}, onebot={onebot}, run={running}, defer={deferred}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn appearance_preferences_do_not_sync_astrbot_or_onebot_configuration() {
        let previous = DesktopPrefs::default();
        let prefs = DesktopPrefs {
            theme: "dark".into(),
            glass: false,
            minimize_to_tray: false,
            ..previous.clone()
        };
        assert_eq!(
            preference_sync(&previous, &prefs, true, false),
            PreferenceSync::default()
        );
    }

    #[test]
    fn log_tail_limits_are_bounded() {
        assert!(validate_log_lines(0).is_err());
        assert!(validate_log_lines(1).is_ok());
        assert!(validate_log_lines(1000).is_ok());
        assert!(validate_log_lines(1001).is_err());
    }

    #[test]
    fn autostart_quotes_unicode_and_space_in_executable_paths() {
        assert_eq!(
            autostart_value(Path::new(r"C:\Program Files\鲸语\WhaleTalk.exe")).unwrap(),
            "\"C:\\Program Files\\鲸语\\WhaleTalk.exe\""
        );
        assert!(autostart_value(Path::new("bad\"name.exe")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn explorer_paths_remove_verbatim_disk_and_unc_prefixes() {
        for (raw, expected) in [
            (r"\\?\C:\鲸语 数据", r"C:\鲸语 数据"),
            (r"\\?\UNC\server\share\鲸语", r"\\server\share\鲸语"),
        ] {
            assert_eq!(explorer_path(Path::new(raw)), PathBuf::from(expected));
        }
    }

    #[test]
    fn external_links_reject_credentials_and_private_networks() {
        assert!(external_url("http://127.0.0.1:6185").is_ok());
        assert!(external_url("https://github.com/mzbgq29-ui").is_ok());
        for url in [
            "file:///C:/Windows",
            "https://user:secret@github.com",
            "https://127.0.0.1",
            "https://192.168.1.1",
            "https://[::1]",
            "https://service.internal",
            "https://github.com/\n",
        ] {
            assert!(external_url(url).is_err(), "{url}");
        }
    }
}

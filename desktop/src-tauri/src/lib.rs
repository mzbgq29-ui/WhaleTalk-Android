#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
pub mod commands;
pub mod diagnostics;
pub mod engines;
pub mod error;
pub mod events;
pub mod paths;
pub mod process_win;
pub mod state;
pub mod studio_api;
pub mod supervisor;
pub mod tray;
pub mod updater;
pub mod window_fx;

use error::Result;
use state::AppState;
use std::path::PathBuf;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};

pub fn build() -> Result<tauri::Builder<tauri::Wry>> {
    let resource_dir = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.parent().map(PathBuf::from).map(|parent| {
                if parent.join("manifest.json").is_file() {
                    parent
                } else if parent.join("resources/manifest.json").is_file() {
                    parent.join("resources")
                } else {
                    parent
                }
            })
        })
        .unwrap_or_else(|| PathBuf::from("."));
    let paths = paths::AppPaths::detect(&resource_dir.join("WhaleTalk.exe"), resource_dir.clone())?;
    let state = tauri::async_runtime::block_on(AppState::new(paths))?;
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::runtime_snapshot,
            commands::runtime_prepare,
            commands::runtime_start,
            commands::runtime_stop,
            commands::runtime_restart,
            commands::runtime_service_status,
            commands::runtime_wake_qq,
            commands::runtime_health_once,
            commands::config_read,
            commands::config_write,
            commands::config_preview_onebot,
            commands::config_validate_model,
            commands::config_preview_reply_rule,
            commands::chat_sessions,
            commands::chat_history,
            commands::chat_create_session,
            commands::chat_delete_session,
            commands::chat_send,
            commands::chat_cancel,
            commands::studio_builtin_personas,
            commands::studio_import_character,
            commands::studio_preview_character,
            commands::studio_apply_persona,
            commands::studio_export_persona,
            commands::studio_list_plugins,
            commands::studio_list_knowledge,
            commands::studio_list_tasks,
            commands::studio_usage,
            commands::backup_preview,
            commands::backup_import,
            commands::backup_verify,
            commands::system_log_tail,
            commands::system_storage,
            commands::system_open_path,
            commands::system_update_check,
            commands::system_bootstrap_password,
            commands::diagnostics_export
        ])
        .setup(|app| {
            tray::install(app.handle(), app.state::<AppState>().events.clone())?;
            // Bridge the supervisor's bounded event bus to the WebView. Keeping the
            // bus as the source of truth means tray actions and the UI observe the
            // same snapshots; log:line is the stable public alias for runtime:log.
            let events = app.state::<AppState>().events.clone();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut receiver = events.subscribe();
                loop {
                    match receiver.recv().await {
                        Ok(event) => {
                            let _ = handle.emit(&event.name, event.payload.clone());
                            if event.name == "runtime:log" {
                                let _ = handle.emit("log:line", event.payload);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            if let Some(window) = app.get_webview_window("main") {
                let _ = window_fx::apply_mica(&window, false);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        });
    Ok(builder)
}

pub fn run() -> Result<()> {
    let builder = build()?;
    builder
        .build(tauri::generate_context!())
        .map_err(|e| error::HostError::message(e.to_string()))?
        .run(|app, event| {
            if matches!(event, RunEvent::ExitRequested { .. }) {
                let state = app.state::<AppState>();
                tauri::async_runtime::block_on(state.supervisor.stop_all()).ok();
            }
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn host_modules_are_linked_into_one_library() {
        assert_eq!(
            crate::engines::astrbot::AstrBotStatus::default_version(),
            "4.29.3"
        );
    }
}

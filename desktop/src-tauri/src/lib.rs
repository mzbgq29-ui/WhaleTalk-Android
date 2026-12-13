#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
pub mod commands;
mod config_journal;
pub mod credentials;
pub mod diagnostics;
pub mod engines;
pub mod error;
pub mod events;
pub mod paths;
pub mod prefs;
pub mod process_win;
pub mod state;
pub mod studio_api;
pub mod supervisor;
pub mod tray;
pub mod updater;
pub mod window_fx;

use error::Result;
use state::AppState;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};

pub fn build() -> Result<tauri::Builder<tauri::Wry>> {
    let executable = std::env::current_exe()?;
    let directory = executable
        .parent()
        .ok_or_else(|| error::HostError::InvalidPath(executable.clone()))?;
    let resource_dir = if !directory.join("manifest.json").is_file()
        && directory.join("resources/manifest.json").is_file()
    {
        directory.join("resources")
    } else {
        directory.to_path_buf()
    };
    let paths = paths::AppPaths::detect(&executable, resource_dir)?;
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
            commands::config_transaction,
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
            commands::studio_bot_request,
            commands::studio_bot_upload,
            commands::studio_bot_login,
            commands::studio_bot_initial_credentials,
            commands::studio_bot_reset_credentials,
            commands::studio_snowluma_request,
            commands::studio_tavern_library,
            commands::studio_save_tavern_card,
            commands::studio_delete_tavern_card,
            commands::studio_fish_letters_list,
            commands::studio_fish_discover,
            commands::studio_builtin_personas,
            commands::studio_import_character,
            commands::studio_preview_character,
            commands::studio_apply_persona,
            commands::studio_export_persona,
            commands::studio_list_plugins,
            commands::studio_list_knowledge,
            commands::studio_list_tasks,
            commands::studio_usage,
            commands::backup_export,
            commands::backup_list_snapshots,
            commands::backup_create_snapshot,
            commands::backup_preview,
            commands::backup_import,
            commands::backup_verify,
            commands::system_get_prefs,
            commands::system_set_prefs,
            commands::system_autostart_get,
            commands::system_autostart_set,
            commands::system_open_folder,
            commands::system_open_external,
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
                let prefs = prefs::DesktopPrefs::load(&app.state::<AppState>().paths)?;
                window_fx::apply_prefs(&window, &prefs)?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                let prefs = prefs::DesktopPrefs::load(&state.paths).unwrap_or_default();
                if prefs.minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            if let WindowEvent::ThemeChanged(theme) = event {
                let state = window.state::<AppState>();
                let Ok(prefs) = prefs::DesktopPrefs::load(&state.paths) else {
                    return;
                };
                if prefs.theme != "system" || !prefs.glass {
                    return;
                }
                if let Some(webview) = window.app_handle().get_webview_window("main") {
                    let _ = window_fx::apply_mica(&webview, *theme == tauri::Theme::Dark);
                }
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

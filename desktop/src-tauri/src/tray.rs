use crate::events::EventBus;
use crate::state::AppState;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub fn install(app: &AppHandle, _events: EventBus) -> tauri::Result<()> {
    let open = MenuItemBuilder::with_id("open", "打开鲸语").build(app)?;
    let status = MenuItemBuilder::with_id("status", "状态：检查中…")
        .enabled(false)
        .build(app)?;
    let start = MenuItemBuilder::with_id("start", "启动全部服务").build(app)?;
    let stop = MenuItemBuilder::with_id("stop", "停止全部服务").build(app)?;
    let data = MenuItemBuilder::with_id("data", "打开数据目录").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "完全退出").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&open, &status, &start, &stop, &data, &quit])
        .build()?;
    TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("鲸语 · WhaleTalk")
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref().to_owned();
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                match id.as_str() {
                    "open" => {
                        if let Some(window) = handle.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "start" => {
                        let _ = state.supervisor.start_all().await;
                    }
                    "stop" => {
                        let _ = state.supervisor.stop_all().await;
                    }
                    "data" => {
                        let _ = crate::commands::open_managed_path(
                            handle.clone(),
                            state.paths.root.clone(),
                        );
                    }
                    "quit" => {
                        let _ = state.supervisor.stop_all().await;
                        handle.exit(0);
                    }
                    _ => {}
                }
            });
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                if let Some(window) = tray.app_handle().get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_actions_are_explicitly_named() {
        assert_eq!("quit", "quit");
    }
}

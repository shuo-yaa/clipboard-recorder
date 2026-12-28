//! 系统托盘：左键打开主窗口，右键菜单「打开主窗口」/「退出程序」
use crate::log::error_log;
use crate::state::AppState;
use crate::window;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::AppHandle;

fn build_tray(app: &AppHandle) -> tauri::Result<TrayIcon<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", "打开主窗口", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出程序", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("剪切板记录器")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => window::show_window(app),
            "quit" => window::quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => window::show_window(tray.app_handle()),
            TrayIconEvent::DoubleClick { .. } => window::show_window(tray.app_handle()),
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)
}

/// 确保托盘图标存在；创建失败返回 false（调用方回落为最小化/显示窗口）
pub fn ensure_tray(app: &AppHandle, state: &Arc<AppState>) -> bool {
    let mut guard = state.tray.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_some() {
        return true;
    }
    match build_tray(app) {
        Ok(t) => {
            *guard = Some(t);
            true
        }
        Err(e) => {
            error_log(&state.data_dir, &format!("tray create failed: {e}"));
            false
        }
    }
}

pub fn stop_tray(state: &Arc<AppState>) {
    let mut guard = state.tray.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = guard.take() {
        let _ = t.set_visible(false);
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod clipboard;
mod commands;
mod geom;
mod images;
mod items;
mod log;
mod state;
mod store;
mod tray;
mod window;

use state::AppState;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::Manager;

fn main() {
    let startup = std::env::args().skip(1).any(|a| a == "--startup");

    // panic = abort：只用 panic hook 落盘错误信息，不使用 catch_unwind
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default();
        let data = state::resolve_data_dir();
        log::error_log(&data, &format!("panic at {}\n{}", loc, info));
        prev(info);
    }));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::show_window(app);
        }))
        .invoke_handler(tauri::generate_handler![
            commands::app_init,
            commands::ui_ready,
            commands::view_open,
            commands::copy_item,
            commands::toggle_pin,
            commands::delete_item,
            commands::clear_all,
            commands::get_thumb,
            commands::get_autostart,
            commands::set_autostart,
            commands::save_settings,
            commands::quit_app
        ])
        .setup(move |app| {
            let data_dir = state::resolve_data_dir();
            let img_dir = data_dir.join("images");
            let _ = std::fs::create_dir_all(&img_dir);
            let store_path = data_dir.join("store.json");

            let store = store::load(&store_path, &img_dir);
            let store = Arc::new(Mutex::new(store));
            let writer = store::spawn_writer(store.clone(), store_path.clone(), data_dir.clone());
            let scale = window::system_scale(app);

            let st = Arc::new(AppState {
                data_dir,
                img_dir,
                store_path,
                store: store.clone(),
                writer,
                startup,
                scale,
                clip_tx: Mutex::new(None),
                exiting: AtomicBool::new(false),
                tray: Mutex::new(None),
                view_gen: std::sync::atomic::AtomicU64::new(0),
            });
            app.manage(st.clone());

            {
                let s = store.lock().unwrap_or_else(|e| e.into_inner());
                window::init_main_window(app, &s)?;
            }

            let handle = app.handle().clone();
            let tx = clipboard::spawn(handle, st.clone());
            if let Ok(mut g) = st.clip_tx.lock() {
                *g = Some(tx);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                window::on_close_requested(window.app_handle());
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Clipboard Recorder");
}

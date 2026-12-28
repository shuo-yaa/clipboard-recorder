use crate::geom::plan_geometry;
use crate::state::AppState;
use crate::store::Store;
use crate::tray;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

/// 主屏系统缩放（优先主显示器，取不到回落 GetDpiForSystem）
pub fn system_scale(app: &tauri::App) -> f64 {
    if let Ok(Some(m)) = app.primary_monitor() {
        let s = m.scale_factor();
        if s > 0.0 {
            return s;
        }
    }
    let dpi = unsafe { GetDpiForSystem() } as f64;
    if dpi > 0.0 {
        dpi / 96.0
    } else {
        1.0
    }
}

/// 主屏物理尺寸与缩放（与现版 S = winfo_fpixels("1i") / 96 等价）
fn screen_metrics_win(win: &tauri::WebviewWindow) -> (f64, f64, f64) {
    if let Ok(Some(m)) = win.primary_monitor() {
        let s = m.size();
        return (s.width as f64, s.height as f64, m.scale_factor());
    }
    let (w, h) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) as f64,
            GetSystemMetrics(SM_CYSCREEN) as f64,
        )
    };
    let dpi = unsafe { GetDpiForSystem() } as f64;
    let scale = if dpi > 0.0 { dpi / 96.0 } else { 1.0 };
    (
        if w > 0.0 { w } else { 1920.0 },
        if h > 0.0 { h } else { 1080.0 },
        scale,
    )
}

/// 按 saved geometry / 默认规则施加尺寸与位置（全部物理像素计算，再 ÷ scale 转逻辑）
fn apply_geometry(win: &tauri::WebviewWindow, store: &Store) {
    let (sw, sh, scale) = screen_metrics_win(win);
    let (w, h, x, y) = plan_geometry(sw, sh, scale, &store.geometry);
    let _ = win.set_size(LogicalSize::new(w, h));
    let _ = win.set_position(LogicalPosition::new(x, y));
    if store.always_top {
        let _ = win.set_always_on_top(true);
    }
}

/// 主窗口已在 tauri.conf.json 中定义（visible=false）；这里按 saved geometry / 默认规则施加尺寸与位置
pub fn init_main_window(app: &tauri::App, store: &Store) -> tauri::Result<()> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(());
    };
    apply_geometry(&win, store);
    Ok(())
}

fn state_of(app: &AppHandle) -> Option<Arc<AppState>> {
    app.try_state::<Arc<AppState>>().map(|s| s.inner().clone())
}

/// 启动首次显示（不做短暂置顶闪烁；窗口从未显示过，不要调用 unminimize/SW_RESTORE）
pub fn reveal_window(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let _ = w.show();
    let _ = w.set_focus();
    // 显示后再落一次几何，避免个别情况下 tao/系统首次显示时覆盖 setup 阶段的位置
    if let Some(st) = state_of(app) {
        let s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        apply_geometry(&w, &s);
    }
}

/// 单实例回调 / 托盘恢复：把已有窗口唤到前台；短暂强制置顶后恢复 always_top
pub fn show_window(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if w.is_minimized().unwrap_or(false) {
        let _ = w.unminimize();
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.set_always_on_top(true);

    let always_top = state_of(app)
        .map(|st| {
            st.store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .always_top
        })
        .unwrap_or(false);
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        let app3 = app2.clone();
        let _ = app2.run_on_main_thread(move || {
            if let Some(w) = app3.get_webview_window("main") {
                let _ = w.set_always_on_top(always_top);
                let _ = w.set_focus();
            }
        });
    });
}

/// 快照窗口几何（物理像素直接拼接，仅在可见且未最小化时记）
fn snapshot_geometry(app: &AppHandle, state: &Arc<AppState>) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let visible = w.is_visible().unwrap_or(false);
    let minimized = w.is_minimized().unwrap_or(false);
    if !visible || minimized {
        return;
    }
    let (Ok(sz), Ok(pos)) = (w.inner_size(), w.outer_position()) else {
        return;
    };
    if sz.width <= 1 || sz.height <= 1 {
        return;
    }
    let mut s = state.store.lock().unwrap_or_else(|e| e.into_inner());
    s.geometry = format!("{}x{}+{}+{}", sz.width, sz.height, pos.x, pos.y);
}

/// 点 × 后隐藏到系统托盘；托盘创建失败则回落为最小化
pub fn hide_to_tray(app: &AppHandle, state: &Arc<AppState>) {
    if tray::ensure_tray(app, state) {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.hide();
        }
    } else if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
}

/// 真正退出：落盘 + 停托盘 + 退出进程
pub fn quit_app(app: &AppHandle) {
    let Some(state) = state_of(app) else {
        app.exit(0);
        return;
    };
    if state.exiting.swap(true, Ordering::SeqCst) {
        return;
    }
    snapshot_geometry(app, &state);
    state.writer.flush();
    tray::stop_tray(&state);
    app.exit(0);
}

/// CloseRequested 处理：快照 + 落盘；勾选托盘则隐藏，否则退出
pub fn on_close_requested(app: &AppHandle) {
    let Some(state) = state_of(app) else {
        app.exit(0);
        return;
    };
    if state.exiting.load(Ordering::SeqCst) {
        return;
    }
    let minimize = {
        state
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .minimize_on_close
    };
    snapshot_geometry(app, &state);
    state.writer.flush();
    if minimize {
        hide_to_tray(app, &state);
    } else {
        quit_app(app);
    }
}

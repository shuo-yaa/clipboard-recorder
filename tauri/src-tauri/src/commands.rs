use crate::clipboard::{ClipCmd, CopyResult};
use crate::items::{layout_cards, trim_store, CardDto};
use crate::state::AppState;
use crate::store::{remove_item_files, safe_image_name, MAX_MAX_ITEMS, MIN_MAX_ITEMS};
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize)]
pub struct InitDto {
    pub max_items: usize,
    pub record_images: bool,
    pub always_top: bool,
    pub minimize_on_close: bool,
}

#[tauri::command]
pub fn app_init(state: State<'_, Arc<AppState>>) -> InitDto {
    let s = state
        .inner()
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    InitDto {
        max_items: s.max_items,
        record_images: s.record_images,
        always_top: s.always_top,
        minimize_on_close: s.minimize_on_close,
    }
}

#[tauri::command]
pub fn ui_ready(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let st = state.inner().clone();
    let silent = st.startup
        && st
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .minimize_on_close;
    if silent && crate::tray::ensure_tray(&app, &st) {
        // 开机自启 + 已勾选托盘：静默进托盘，保持窗口隐藏
        return;
    }
    crate::window::reveal_window(&app);
}

/// 首屏即时下发的卡片数（覆盖首屏可视区 + overscan；余下卡片放在同一响应的 body 里，
/// 前端在首帧渲染之后用 idle 解析，避免 5000 条大 JSON 拖慢窗口可见时间）
const FIRST_CARDS: usize = 64;

#[derive(Serialize)]
pub struct ViewMeta {
    pub gen: u64,
    pub total: usize,
    pub shown: usize,
    pub max_items: usize,
    pub heights: Vec<f64>,
    /// 前 FIRST_CARDS 张卡片元数据，供首帧同步建卡
    pub first: Vec<CardDto>,
}

/// 打开列表视图：按搜索词过滤、按当前画布宽度/字体度量计算每张卡片高度与元数据。
/// 一次性下发全部卡片（原始字节帧：u32 LE 头长度 + 头部 JSON + 全部卡片 JSON 数组）；
/// 头部的 heights + first 足够首帧渲染，body 由前端在首帧后 idle 解析。
#[tauri::command]
pub fn view_open(
    state: State<'_, Arc<AppState>>,
    query: String,
    cw: f64,
    char_w: f64,
    line_h: f64,
    head_h: f64,
    thumb_h: f64,
) -> tauri::ipc::Response {
    let st = state.inner().clone();
    let kw = query.trim().to_lowercase();
    let (cards, heights, total, max_items) = {
        let s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        let (cards, heights) = layout_cards(
            &s,
            &kw,
            cw,
            char_w,
            line_h,
            head_h,
            thumb_h,
            &st.img_dir,
        );
        (cards, heights, s.items.len(), s.max_items)
    };
    let gen = st.view_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let shown = heights.len();
    let first = cards[..shown.min(FIRST_CARDS)].to_vec();
    let header = ViewMeta {
        gen,
        total,
        shown,
        max_items,
        heights,
        first,
    };
    let hb = serde_json::to_vec(&header).unwrap_or_default();
    let cb = serde_json::to_vec(&cards).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + hb.len() + cb.len());
    out.extend_from_slice(&(hb.len() as u32).to_le_bytes());
    out.extend_from_slice(&hb);
    out.extend_from_slice(&cb);
    tauri::ipc::Response::new(out)
}

#[derive(Serialize)]
pub struct CopyOut {
    pub ok: bool,
    pub verify: String,
}

#[tauri::command]
pub fn copy_item(state: State<'_, Arc<AppState>>, id: String) -> CopyOut {
    let st = state.inner().clone();
    let found = {
        let s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        s.items.iter().find(|it| it.id == id).cloned()
    };
    let fail = |verify: &str| CopyOut {
        ok: false,
        verify: verify.to_string(),
    };
    let Some(it) = found else {
        return fail("not_found");
    };
    if it.kind != "text" && it.kind != "image" {
        return fail("unsupported_type");
    }
    let sender = st.clip_tx.lock().ok().and_then(|g| g.clone());
    let Some(sender) = sender else {
        return fail("no_clipboard_thread");
    };
    let (tx, rx) = mpsc::channel::<CopyResult>();
    let sent = if it.kind == "image" {
        let Some(file) = it.file.clone() else {
            return fail("missing_file");
        };
        if !safe_image_name(&file) {
            return fail("invalid_file");
        }
        sender
            .send(ClipCmd::CopyImage {
                id,
                path: st.img_dir.join(file),
                reply: tx,
            })
            .is_ok()
    } else {
        sender
            .send(ClipCmd::CopyText {
                id,
                text: it.text.unwrap_or_default(),
                reply: tx,
            })
            .is_ok()
    };
    if !sent {
        return fail("clipboard_thread_dead");
    }
    match rx.recv_timeout(Duration::from_secs(6)) {
        Ok(r) => CopyOut {
            ok: r.ok,
            verify: r.verify,
        },
        Err(_) => fail("timeout"),
    }
}

#[tauri::command]
pub fn toggle_pin(app: AppHandle, state: State<'_, Arc<AppState>>) -> bool {
    let st = state.inner().clone();
    let on = {
        let mut s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        s.always_top = !s.always_top;
        s.always_top
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_always_on_top(on);
    }
    st.writer.flush();
    on
}

#[tauri::command]
pub fn delete_item(app: AppHandle, state: State<'_, Arc<AppState>>, id: String) {
    let st = state.inner().clone();
    let removed = {
        let mut s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(idx) = s.items.iter().position(|x| x.id == id) {
            let it = s.items.remove(idx);
            remove_item_files(&it, &st.img_dir);
            true
        } else {
            false
        }
    };
    if removed {
        st.writer.flush();
        let _ = app.emit("items-changed", ());
    }
}

#[tauri::command]
pub fn clear_all(app: AppHandle, state: State<'_, Arc<AppState>>) -> usize {
    let st = state.inner().clone();
    let count = {
        let mut s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        let items = std::mem::take(&mut s.items);
        let n = items.len();
        for it in &items {
            remove_item_files(it, &st.img_dir);
        }
        n
    };
    if count > 0 {
        st.writer.flush();
        let _ = app.emit("items-changed", ());
    }
    count
}

/// 缩略图原始 PNG 字节（前端以 ArrayBuffer + Blob URL 使用）
#[tauri::command]
pub fn get_thumb(state: State<'_, Arc<AppState>>, id: String) -> tauri::ipc::Response {
    let st = state.inner().clone();
    let path = {
        let s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        let Some(it) = s.items.iter().find(|x| x.id == id) else {
            return tauri::ipc::Response::new(Vec::<u8>::new());
        };
        if it.kind != "image" {
            return tauri::ipc::Response::new(Vec::<u8>::new());
        }
        let Some(name) = it
            .thumb
            .clone()
            .filter(|n| safe_image_name(n))
            .or_else(|| it.file.clone().filter(|n| safe_image_name(n)))
        else {
            return tauri::ipc::Response::new(Vec::<u8>::new());
        };
        st.img_dir.join(name)
    };
    let bytes = std::fs::read(path).unwrap_or_default();
    tauri::ipc::Response::new(bytes)
}

#[tauri::command]
pub fn get_autostart() -> bool {
    crate::autostart::get_autostart()
}

#[tauri::command]
pub fn set_autostart(enabled: bool) -> bool {
    crate::autostart::set_autostart(enabled)
}

#[derive(Serialize)]
pub struct SaveOut {
    pub max_items: usize,
    pub total: usize,
    pub autostart_changed: bool,
    pub autostart_ok: bool,
}

/// 保存设置（对应现版 open_settings.do_save）：
/// 夹取上限 → 写入字段 → 未勾选托盘则停止托盘 → 自启有变化才写注册表 → trim 删尾部及文件 → 立即落盘
#[tauri::command]
pub fn save_settings(
    state: State<'_, Arc<AppState>>,
    max_items: usize,
    record_images: bool,
    minimize_on_close: bool,
    autostart: bool,
) -> SaveOut {
    let st = state.inner().clone();
    let max_items = max_items.clamp(MIN_MAX_ITEMS, MAX_MAX_ITEMS);
    let total = {
        let mut s = st.store.lock().unwrap_or_else(|e| e.into_inner());
        s.max_items = max_items;
        s.record_images = record_images;
        s.minimize_on_close = minimize_on_close;
        trim_store(&mut s, &st.img_dir);
        s.items.len()
    };
    if !minimize_on_close {
        crate::tray::stop_tray(&st);
    }
    let want_auto = autostart;
    let cur_auto = crate::autostart::get_autostart();
    let mut changed = false;
    let mut ok = true;
    if want_auto != cur_auto {
        changed = true;
        ok = crate::autostart::set_autostart(want_auto);
    }
    st.writer.flush();
    SaveOut {
        max_items,
        total,
        autostart_changed: changed,
        autostart_ok: ok,
    }
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::window::quit_app(&app);
}

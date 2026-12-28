use crate::images;
use crate::items::{add_image, add_text, image_id, text_id};
use crate::log::{click_log, error_log};
use crate::state::AppState;
use image::DynamicImage;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

// 剪贴板格式常量（Win32 固定值）
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;
const CF_ATTEMPTS: u32 = 8;
const CF_RETRY_DELAY: Duration = Duration::from_millis(20);

pub struct CopyResult {
    pub ok: bool,
    pub verify: String,
}

pub enum ClipCmd {
    CopyText {
        id: String,
        text: String,
        reply: Sender<CopyResult>,
    },
    CopyImage {
        id: String,
        path: PathBuf,
        reply: Sender<CopyResult>,
    },
}

pub fn clip_seq() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// OpenClipboard 重试（8 次 × 20ms，与现版 _open_clip 一致）
fn open_clip(retry: u32, delay: Duration) -> bool {
    for _ in 0..retry {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        std::thread::sleep(delay);
    }
    false
}

struct ClipGuard;
impl Drop for ClipGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn png_format() -> Option<u32> {
    static PNG_FMT: OnceLock<u32> = OnceLock::new();
    if let Some(&v) = PNG_FMT.get() {
        return Some(v);
    }
    let id = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if id == 0 {
        return None;
    }
    let _ = PNG_FMT.set(id);
    Some(id)
}

// ---------------- 剪贴板内存辅助 ----------------
unsafe fn alloc_global(data: &[u8]) -> Option<HGLOBAL> {
    if data.is_empty() {
        return None;
    }
    let h = GlobalAlloc(GMEM_MOVEABLE, data.len()).ok()?;
    let p = GlobalLock(h);
    if p.is_null() {
        let _ = GlobalFree(Some(h));
        return None;
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
    let _ = GlobalUnlock(h);
    Some(h)
}

unsafe fn copy_global(h: HANDLE) -> Option<Vec<u8>> {
    let hg = HGLOBAL(h.0);
    let size = GlobalSize(hg);
    if size == 0 {
        return None;
    }
    let p = GlobalLock(hg);
    if p.is_null() {
        return None;
    }
    let data = std::slice::from_raw_parts(p as *const u8, size).to_vec();
    let _ = GlobalUnlock(hg);
    Some(data)
}

unsafe fn set_one_format(fmt: u32, data: &[u8]) -> bool {
    let Some(h) = alloc_global(data) else {
        return false;
    };
    match SetClipboardData(fmt, Some(HANDLE(h.0))) {
        Ok(_) => true,
        Err(_) => {
            let _ = GlobalFree(Some(h));
            false
        }
    }
}

/// 先 EmptyClipboard，依次写入主格式与可选附加格式；主格式失败则返回 false 并重试一轮
fn fill_clipboard(primary_fmt: u32, primary: &[u8], extra: Option<(u32, &[u8])>) -> bool {
    for attempt in 0..2 {
        if open_clip(CF_ATTEMPTS, CF_RETRY_DELAY) {
            let ok = {
                let _g = ClipGuard;
                unsafe {
                    let _ = EmptyClipboard();
                    let ok = set_one_format(primary_fmt, primary);
                    if ok {
                        if let Some((fmt, data)) = extra {
                            // 附加格式失败不影响主格式（CF_DIB 是微信/QQ/Word/WPS 的必做项）
                            let _ = set_one_format(fmt, data);
                        }
                    }
                    ok
                }
            };
            if ok {
                return true;
            }
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    false
}

// ---------------- 文本读写 ----------------
pub enum TextRead {
    Text(String),
    Empty,
    Locked,
}

/// 手写 UTF-16LE（带结尾 0x0000）。
/// 不依赖 Python 的编码器，也不依赖 arboard 内部编码细节。
fn utf16le_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2 + 2);
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    out
}

pub fn read_clip_text() -> TextRead {
    if !open_clip(CF_ATTEMPTS, CF_RETRY_DELAY) {
        return TextRead::Locked;
    }
    let _g = ClipGuard;
    let h = match unsafe { GetClipboardData(CF_UNICODETEXT) } {
        Ok(h) => h,
        Err(_) => return TextRead::Empty,
    };
    let hg = HGLOBAL(h.0);
    let size = unsafe { GlobalSize(hg) };
    if size < 2 {
        return TextRead::Empty;
    }
    let p = unsafe { GlobalLock(hg) };
    if p.is_null() {
        return TextRead::Locked;
    }
    let units = unsafe { std::slice::from_raw_parts(p as *const u16, size / 2) };
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    let s = String::from_utf16_lossy(&units[..end]);
    let _ = unsafe { GlobalUnlock(hg) };
    TextRead::Text(s)
}

pub fn set_clip_text(text: &str) -> bool {
    let data = utf16le_bytes(text);
    fill_clipboard(CF_UNICODETEXT, &data, None)
}

// ---------------- 图片读写 ----------------
pub enum Grab {
    Image(DynamicImage),
    Files(Vec<String>),
    None,
}

unsafe fn drop_files(h: HANDLE) -> Vec<String> {
    let hdrop = HDROP(h.0);
    let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
    let mut out = Vec::new();
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; len + 1];
        let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
        out.push(String::from_utf16_lossy(&buf[..got.min(buf.len())]));
    }
    out
}

/// 读取剪贴板图片 / 文件列表（对应现版 ImageGrab.grabclipboard）。
/// 优先 CF_DIB，其次 CF_DIBV5，再注册格式 PNG，最后 CF_HDROP。
pub fn grab_clipboard() -> Grab {
    if !open_clip(CF_ATTEMPTS, CF_RETRY_DELAY) {
        return Grab::None;
    }
    let _g = ClipGuard;

    for fmt in [CF_DIB, CF_DIBV5] {
        if unsafe { IsClipboardFormatAvailable(fmt) }.is_ok() {
            if let Ok(h) = unsafe { GetClipboardData(fmt) } {
                if let Some(bytes) = unsafe { copy_global(h) } {
                    if let Some(img) = images::decode_dib(&bytes) {
                        return Grab::Image(img);
                    }
                }
            }
        }
    }

    if let Some(pfmt) = png_format() {
        if unsafe { IsClipboardFormatAvailable(pfmt) }.is_ok() {
            if let Ok(h) = unsafe { GetClipboardData(pfmt) } {
                if let Some(bytes) = unsafe { copy_global(h) } {
                    if let Some(img) = images::decode_png(&bytes) {
                        return Grab::Image(img);
                    }
                }
            }
        }
    }

    if unsafe { IsClipboardFormatAvailable(CF_HDROP) }.is_ok() {
        if let Ok(h) = unsafe { GetClipboardData(CF_HDROP) } {
            let files = unsafe { drop_files(h) };
            if !files.is_empty() {
                return Grab::Files(files);
            }
        }
    }
    Grab::None
}

/// 把 data/images 里的 PNG 写入剪贴板：CF_DIB（必需）+ 注册格式 PNG（兼容兜底）
pub fn write_image_to_clipboard(path: &Path) -> bool {
    let raw = match std::fs::read(path) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let Some(img) = images::decode_png(&raw) else {
        return false;
    };
    let Some(dib) = images::build_dib(&img) else {
        return false;
    };
    let extra_fmt = png_format();
    let extra = extra_fmt.map(|f| (f, raw.as_slice()));
    fill_clipboard(CF_DIB, &dib, extra)
}

// ---------------- 专用剪贴板线程 ----------------
pub fn spawn(app: AppHandle, state: Arc<AppState>) -> Sender<ClipCmd> {
    let (tx, rx) = mpsc::channel::<ClipCmd>();
    let _ = std::thread::Builder::new()
        .name("clipboard".to_string())
        .spawn(move || run(app, state, rx));
    tx
}

fn is_recent_self(recent: &Option<(String, Instant)>, id: &str) -> bool {
    matches!(recent, Some((h, t)) if h.as_str() == id && t.elapsed() < Duration::from_secs(2))
}

fn run(app: AppHandle, state: Arc<AppState>, rx: Receiver<ClipCmd>) {
    let mut last_seq: Option<u32> = None;
    let mut retry: u32 = 0;
    let mut recent_self: Option<(String, Instant)> = None;

    loop {
        if state.exiting.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(260)) {
            Ok(ClipCmd::CopyText {
                id,
                text,
                reply,
            }) => {
                let res = do_copy_text(&state, &id, &text, &mut last_seq, &mut recent_self);
                let _ = reply.send(res);
            }
            Ok(ClipCmd::CopyImage { id, path, reply }) => {
                let res = do_copy_image(&state, &id, &path, &mut last_seq, &mut recent_self);
                let _ = reply.send(res);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        // ---- 轮询：变化才读取；被占用本次不算，下一轮同 seq 重试，满 6 次放弃该 seq ----
        let seq = clip_seq();
        if last_seq == Some(seq) {
            continue;
        }
        if capture(&app, &state, &mut recent_self) {
            last_seq = Some(seq);
            retry = 0;
        } else {
            retry += 1;
            if retry >= 6 {
                last_seq = Some(seq);
                retry = 0;
            }
        }
    }
}

/// 捕获一次剪贴板；返回 false 表示剪贴板被占用需重试（对应现版 capture() -> bool）
fn capture(app: &AppHandle, state: &Arc<AppState>, recent_self: &mut Option<(String, Instant)>) -> bool {
    match read_clip_text() {
        TextRead::Locked => return false,
        TextRead::Text(text) => {
            if !text.trim().is_empty() {
                let (id, _) = text_id(&text);
                if !is_recent_self(recent_self, &id) {
                    {
                        let mut st = state.store.lock().unwrap_or_else(|e| e.into_inner());
                        add_text(&mut st, &text, &state.img_dir, &state.writer);
                    }
                    let _ = app.emit("items-changed", ());
                }
                return true;
            }
            // 空白文本：继续尝试按图片/文件列表读取
        }
        TextRead::Empty => {}
    }

    let record_images = {
        state
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record_images
    };
    if !record_images {
        return true;
    }

    match grab_clipboard() {
        Grab::None => true,
        Grab::Files(files) => {
            if !files.is_empty() {
                let joined = files.join("\n");
                let (id, _) = text_id(&joined);
                if !is_recent_self(recent_self, &id) {
                    {
                        let mut st = state.store.lock().unwrap_or_else(|e| e.into_inner());
                        add_text(&mut st, &joined, &state.img_dir, &state.writer);
                    }
                    let _ = app.emit("items-changed", ());
                }
            }
            true
        }
        Grab::Image(img) => {
            let img = images::normalize(img);
            if let Some(raw) = images::encode_png(&img) {
                let id = image_id(&raw);
                if !is_recent_self(recent_self, &id) {
                    let changed = {
                        let mut st = state.store.lock().unwrap_or_else(|e| e.into_inner());
                        add_image(&mut st, img, raw, &state.img_dir, &state.writer, state.scale)
                    };
                    if changed {
                        let _ = app.emit("items-changed", ());
                    }
                }
            }
            true
        }
    }
}

fn do_copy_text(
    state: &Arc<AppState>,
    id: &str,
    text: &str,
    last_seq: &mut Option<u32>,
    recent_self: &mut Option<(String, Instant)>,
) -> CopyResult {
    let mut ok = false;
    for attempt in 0..2 {
        if set_clip_text(text) {
            ok = true;
            break;
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    std::thread::sleep(Duration::from_millis(30));
    *last_seq = Some(clip_seq());

    let mut verify = String::new();
    if ok {
        match read_clip_text() {
            TextRead::Text(t) => {
                if t == text {
                    verify = "equal".to_string();
                } else {
                    ok = false;
                    let head: String = t.chars().take(30).collect();
                    verify = format!("diff:{:?}", head);
                }
            }
            TextRead::Empty => {
                ok = false;
                verify = "readback_err:empty".to_string();
            }
            TextRead::Locked => {
                // 现版行为：读回被占用时跳过校验，保留写入成功结果
            }
        }
    } else {
        verify = "write_err".to_string();
    }

    if ok {
        *recent_self = Some((id.to_string(), Instant::now()));
    }
    let short_id: String = id.chars().take(10).collect();
    click_log(
        &state.data_dir,
        &format!("copy id={} type=text ok={} verify={}", short_id, ok, verify),
    );
    CopyResult { ok, verify }
}

fn do_copy_image(
    state: &Arc<AppState>,
    id: &str,
    path: &Path,
    last_seq: &mut Option<u32>,
    recent_self: &mut Option<(String, Instant)>,
) -> CopyResult {
    let mut ok = false;
    for attempt in 0..2 {
        if write_image_to_clipboard(path) {
            ok = true;
            break;
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    std::thread::sleep(Duration::from_millis(30));
    *last_seq = Some(clip_seq());

    let verify = if ok {
        String::new()
    } else {
        error_log(
            &state.data_dir,
            &format!("copy image failed id={} path={}", &id[..id.len().min(10)], path.display()),
        );
        "write_err".to_string()
    };

    if ok {
        *recent_self = Some((id.to_string(), Instant::now()));
    }
    let short_id: String = id.chars().take(10).collect();
    click_log(
        &state.data_dir,
        &format!(
            "copy id={} type=image ok={} verify={}",
            short_id, ok, verify
        ),
    );
    CopyResult { ok, verify }
}

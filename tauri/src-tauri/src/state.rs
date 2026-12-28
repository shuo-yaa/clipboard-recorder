use crate::clipboard::ClipCmd;
use crate::store::{Store, StoreHandle};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use tauri::tray::TrayIcon;
use tauri::Wry;

pub struct AppState {
    pub data_dir: PathBuf,
    pub img_dir: PathBuf,
    pub store_path: PathBuf,
    pub store: Arc<Mutex<Store>>,
    pub writer: StoreHandle,
    pub startup: bool,
    /// 主屏系统缩放（1.0/1.25/1.5/2.0…），用于缩略图尺寸 round(96 × scale)
    pub scale: f64,
    pub clip_tx: Mutex<Option<Sender<ClipCmd>>>,
    pub exiting: AtomicBool,
    pub tray: Mutex<Option<TrayIcon<Wry>>>,
    pub view_gen: AtomicU64,
}

/// 数据目录：CLIP_DATA_DIR / CB_DATA_DIR → exe 同级 data（可写探测）→ %APPDATA%\ClipboardRecorder
pub fn resolve_data_dir() -> PathBuf {
    for key in ["CLIP_DATA_DIR", "CB_DATA_DIR"] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                let p = PathBuf::from(v);
                if fs::create_dir_all(&p).is_ok() {
                    return p;
                }
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(base) = exe.parent() {
            let d = base.join("data");
            if fs::create_dir_all(&d).is_ok() {
                let probe = d.join(".probe");
                if fs::write(&probe, b"1").is_ok() {
                    let _ = fs::remove_file(&probe);
                    return d;
                }
            }
        }
    }
    let appdata = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
                .unwrap_or_else(|_| PathBuf::from("."))
        });
    let d = appdata.join("ClipboardRecorder");
    let _ = fs::create_dir_all(&d);
    d
}

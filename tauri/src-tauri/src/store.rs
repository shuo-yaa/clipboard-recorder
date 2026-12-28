use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const APP_VERSION: &str = "1.1";
pub const DEFAULT_MAX_ITEMS: usize = 500;
pub const MIN_MAX_ITEMS: usize = 10;
pub const MAX_MAX_ITEMS: usize = 5000;

fn default_version() -> String {
    APP_VERSION.to_string()
}
fn default_max_items() -> usize {
    DEFAULT_MAX_ITEMS
}
fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    #[serde(default)]
    pub ts: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Item {
    pub fn new_text(id: String, text: String, ts: f64) -> Self {
        Item {
            id,
            kind: "text".to_string(),
            text: Some(text),
            file: None,
            thumb: None,
            w: None,
            h: None,
            ts,
            extra: Map::new(),
        }
    }

    pub fn new_image(
        id: String,
        file: String,
        thumb: String,
        w: u32,
        h: u32,
        ts: f64,
    ) -> Self {
        Item {
            id,
            kind: "image".to_string(),
            text: None,
            file: Some(file),
            thumb: Some(thumb),
            w: Some(w),
            h: Some(h),
            ts,
            extra: Map::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Store {
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default = "default_max_items")]
    pub max_items: usize,
    #[serde(default = "default_true")]
    pub record_images: bool,
    #[serde(default)]
    pub always_top: bool,
    #[serde(default)]
    pub minimize_on_close: bool,
    #[serde(default)]
    pub geometry: String,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            version: APP_VERSION.to_string(),
            max_items: DEFAULT_MAX_ITEMS,
            record_images: true,
            always_top: false,
            minimize_on_close: false,
            geometry: String::new(),
            items: Vec::new(),
            extra: Map::new(),
        }
    }
}

/// 安全图片文件名：20 位十六进制 + ".png" 或 "_t.png"
pub fn safe_image_name(name: &str) -> bool {
    let b = name.as_bytes();
    match b.len() {
        24 => name.ends_with(".png") && b[..20].iter().all(|c| c.is_ascii_hexdigit()),
        26 => name.ends_with("_t.png") && b[..20].iter().all(|c| c.is_ascii_hexdigit()),
        _ => false,
    }
}

pub fn remove_item_files(it: &Item, img_dir: &Path) {
    if it.kind != "image" {
        return;
    }
    for name in [&it.file, &it.thumb] {
        if let Some(n) = name {
            if safe_image_name(n) {
                let _ = fs::remove_file(img_dir.join(n));
            }
        }
    }
}

/// 加载并做现版同样的校验：丢弃缺图的图片项、夹取上限、裁剪超出的旧项并删文件
pub fn load(store_path: &Path, img_dir: &Path) -> Store {
    let mut st = match fs::read(store_path) {
        Ok(bytes) => serde_json::from_slice::<Store>(&bytes).unwrap_or_default(),
        Err(_) => Store::default(),
    };
    st.max_items = st.max_items.clamp(MIN_MAX_ITEMS, MAX_MAX_ITEMS);
    st.items.retain(|it| {
        if it.kind == "image" {
            match &it.file {
                Some(f) if !f.is_empty() && img_dir.join(f).exists() => true,
                _ => false,
            }
        } else {
            true
        }
    });
    if st.items.len() > st.max_items {
        let overflow: Vec<Item> = st.items.drain(st.max_items..).collect();
        for it in &overflow {
            remove_item_files(it, img_dir);
        }
    }
    st
}

pub enum WriteMsg {
    Debounced,
    Flush(Sender<()>),
    Shutdown,
}

#[derive(Clone)]
pub struct StoreHandle {
    tx: Arc<Mutex<Sender<WriteMsg>>>,
}

impl StoreHandle {
    /// 普通变更：700ms 防抖合并，距首次变脏满 3 秒强制落盘
    pub fn debounced(&self) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(WriteMsg::Debounced);
        }
    }

    /// 立即落盘并等待完成
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel::<()>();
        let sent = if let Ok(tx) = self.tx.lock() {
            tx.send(WriteMsg::Flush(ack_tx)).is_ok()
        } else {
            false
        };
        if sent {
            let _ = ack_rx.recv_timeout(Duration::from_secs(5));
        }
    }
}

pub fn spawn_writer(store: Arc<Mutex<Store>>, store_path: PathBuf, data_dir: PathBuf) -> StoreHandle {
    let (tx, rx) = mpsc::channel::<WriteMsg>();
    let _ = std::thread::Builder::new()
        .name("store-writer".to_string())
        .spawn(move || writer_loop(rx, store, store_path, data_dir));
    StoreHandle {
        tx: Arc::new(Mutex::new(tx)),
    }
}

fn writer_loop(rx: Receiver<WriteMsg>, store: Arc<Mutex<Store>>, store_path: PathBuf, data_dir: PathBuf) {
    const DEBOUNCE: Duration = Duration::from_millis(700);
    const HARD_CAP: Duration = Duration::from_millis(3000);
    let mut dirty_since: Option<Instant> = None;
    let mut last_change: Option<Instant> = None;

    loop {
        let timeout = match dirty_since {
            Some(since) => {
                let hard = since + HARD_CAP;
                let soft = last_change.unwrap_or(since) + DEBOUNCE;
                soft.min(hard).saturating_duration_since(Instant::now())
            }
            None => Duration::from_secs(3600),
        };
        match rx.recv_timeout(timeout) {
            Ok(WriteMsg::Debounced) => {
                let now = Instant::now();
                if dirty_since.is_none() {
                    dirty_since = Some(now);
                }
                last_change = Some(now);
            }
            Ok(WriteMsg::Flush(ack)) => {
                write_store(&store, &store_path, &data_dir);
                dirty_since = None;
                last_change = None;
                let _ = ack.send(());
            }
            Ok(WriteMsg::Shutdown) => {
                if dirty_since.is_some() {
                    write_store(&store, &store_path, &data_dir);
                }
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                if dirty_since.is_some() {
                    write_store(&store, &store_path, &data_dir);
                    dirty_since = None;
                    last_change = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                if dirty_since.is_some() {
                    write_store(&store, &store_path, &data_dir);
                }
                break;
            }
        }
    }
}

pub fn write_store(store: &Arc<Mutex<Store>>, store_path: &Path, data_dir: &Path) {
    let bytes = {
        let guard = store.lock().unwrap_or_else(|e| e.into_inner());
        match serde_json::to_vec(&*guard) {
            Ok(b) => b,
            Err(e) => {
                crate::log::error_log(data_dir, &format!("serialize store failed: {e}"));
                return;
            }
        }
    };
    let tmp = store_path.with_extension("json.tmp");
    let res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.flush()?;
        drop(f);
        fs::rename(&tmp, store_path)
    })();
    if let Err(e) = res {
        crate::log::error_log(data_dir, &format!("write store failed: {e}"));
        let _ = fs::remove_file(&tmp);
    }
}

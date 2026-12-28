use crate::images;
use crate::log::error_log;
use crate::store::{remove_item_files, Item, Store, StoreHandle};
use image::DynamicImage;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_TEXT_STORE: usize = 100_000;

pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// 按字符（Unicode scalar）截断，等价于 Python 的 text[:max]
pub fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

pub fn sha1_hex(s: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(s.as_bytes());
    hex(&h.finalize())
}

pub fn sha1_hex_bytes(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(bytes);
    hex(&h.finalize())
}

pub fn text_id(raw: &str) -> (String, String) {
    let text = truncate_chars(raw, MAX_TEXT_STORE);
    let id = sha1_hex(&text);
    (id, text)
}

/// 图片 id = sha1(PNG 原始字节) 的前 20 位十六进制
pub fn image_id(png: &[u8]) -> String {
    let h = sha1_hex_bytes(png);
    h[..20].to_string()
}

/// 超出上限裁剪尾部并删除对应图片文件
pub fn trim_store(store: &mut Store, img_dir: &Path) {
    if store.items.len() <= store.max_items {
        return;
    }
    let overflow: Vec<Item> = store.items.drain(store.max_items..).collect();
    for it in &overflow {
        remove_item_files(it, img_dir);
    }
}

/// 先写临时文件再 rename，避免半截 PNG 被其它读者看到
fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let res = (|| -> std::io::Result<()> {
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

pub fn add_text(store: &mut Store, raw: &str, img_dir: &Path, writer: &StoreHandle) {
    let (id, text) = text_id(raw);
    let now = now_secs();
    if let Some(idx) = store.items.iter().position(|x| x.id == id) {
        store.items[idx].ts = now;
        if idx > 0 {
            let it = store.items.remove(idx);
            store.items.insert(0, it);
        }
        writer.debounced();
        return;
    }
    store.items.insert(0, Item::new_text(id, text, now));
    trim_store(store, img_dir);
    writer.debounced();
}

/// 新增图片：raw_png 为待落盘的 PNG 原始字节（id 由它计算）；去重命中则只移顶并刷新时间。
/// 返回是否真正改动了列表（新增或移顶/刷新时间）。
pub fn add_image(
    store: &mut Store,
    img: DynamicImage,
    raw_png: Vec<u8>,
    img_dir: &Path,
    writer: &StoreHandle,
    scale: f64,
) -> bool {
    let id = image_id(&raw_png);
    let now = now_secs();

    // 先查重，再做任何写盘
    if let Some(idx) = store.items.iter().position(|x| x.id == id) {
        store.items[idx].ts = now;
        if idx > 0 {
            let it = store.items.remove(idx);
            store.items.insert(0, it);
        }
        writer.debounced();
        return true;
    }

    let fname = format!("{}.png", id);
    let fpath = img_dir.join(&fname);
    if !fpath.exists() {
        if let Err(e) = write_file_atomic(&fpath, &raw_png) {
            error_log(
                img_dir.parent().unwrap_or(img_dir),
                &format!("write image failed id={}: {}", id, e),
            );
            return false;
        }
    }

    // 缩略图：最长边 round(96 × scale)，等比不放大；失败时 thumb 回落到 file
    let mut tname = format!("{}_t.png", id);
    let tpath = img_dir.join(&tname);
    if !tpath.exists() {
        let thumb = images::make_thumbnail(&img, scale);
        match images::encode_png(&thumb) {
            Some(tb) => {
                if write_file_atomic(&tpath, &tb).is_err() {
                    tname = fname.clone();
                }
            }
            None => {
                tname = fname.clone();
            }
        }
    }

    let (w, h) = (img.width(), img.height());
    store
        .items
        .insert(0, Item::new_image(id, fname, tname, w, h, now));
    trim_store(store, img_dir);
    writer.debounced();
    true
}

/// 虚拟列表卡片元数据（view_open 一次性下发给前端，前端滚动时同步建卡）
#[derive(Serialize, Clone)]
pub struct CardDto {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub ts: f64,
    pub preview: String,
    pub chars: usize,
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub size: String,
    /// 卡片行高（像素，含标题与正文/缩略图区，由 Rust 侧统一计算）
    pub height: f64,
}

pub fn human_size(n: u64) -> String {
    if n < 1024 {
        format!("{} B", n)
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}

/// 按现版算法生成预览文本与估算行数（1–2 行）
pub fn preview_and_rows(it: &Item, wrap_w: f64, char_w: f64) -> (String, usize) {
    let raw = it.text.as_deref().unwrap_or("");
    let txt = raw.replace("\r\n", "\n").replace('\r', "\n");
    let txt = txt.replace('\t', "    ");
    let body = txt
        .split('\n')
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");

    let wrap_w = wrap_w.max(1.0);
    let char_w = char_w.max(1.0);
    let cap = (wrap_w / char_w).max(4.0);
    let budget = (cap * 2.0 * 0.94) as usize;
    let n0 = body.chars().count();
    let body = if n0 > budget {
        let keep = budget.saturating_sub(1).max(1);
        let mut s: String = body.chars().take(keep).collect();
        s.push('…');
        s
    } else {
        body
    };

    if body.is_empty() {
        return (body, 1);
    }
    let n = body.chars().count();
    let wide = body.chars().filter(|&ch| (ch as u32) > 127).count();
    let eff = (wide as f64 + (n - wide) as f64 * 0.56) * 1.02;
    let cap_row = (wrap_w / char_w).max(1.0);
    let rows = ((eff / cap_row).ceil() as usize).clamp(1, 2);
    (body, rows)
}

/// 搜索过滤 + 计算每张卡片高度与卡片 DTO
pub fn layout_cards(
    store: &Store,
    kw_lower: &str,
    cw: f64,
    char_w: f64,
    line_h: f64,
    head_h: f64,
    thumb_h: f64,
    img_dir: &Path,
) -> (Vec<CardDto>, Vec<f64>) {
    let cw = cw.max(240.0);
    let card_w = (cw - 20.0).max(1.0);
    let wrap_w = (card_w - 24.0).max(120.0);
    let line_h = line_h.max(1.0);
    let head_h = head_h.max(1.0);
    let thumb_h = thumb_h.max(1.0);
    let head_total = 6.0 + head_h + 5.0;

    let mut cards = Vec::new();
    let mut heights = Vec::new();
    for it in &store.items {
        if !kw_lower.is_empty() {
            let hit = it.kind == "text"
                && it
                    .text
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(kw_lower);
            if !hit {
                continue;
            }
        }
        if it.kind == "image" {
            let mut size = String::new();
            if let Some(f) = &it.file {
                if let Ok(m) = fs::metadata(img_dir.join(f)) {
                    size = human_size(m.len());
                }
            }
            let h_px = head_total + thumb_h + 9.0;
            heights.push(h_px);
            cards.push(CardDto {
                id: it.id.clone(),
                kind: it.kind.clone(),
                ts: it.ts,
                preview: String::new(),
                chars: 0,
                w: it.w,
                h: it.h,
                size,
                height: h_px,
            });
        } else {
            let (preview, rows) = preview_and_rows(it, wrap_w, char_w);
            let h_px = head_total + rows as f64 * line_h + 10.0;
            heights.push(h_px);
            cards.push(CardDto {
                id: it.id.clone(),
                kind: it.kind.clone(),
                ts: it.ts,
                preview,
                chars: it.text.as_ref().map(|t| t.chars().count()).unwrap_or(0),
                w: None,
                h: None,
                size: String::new(),
                height: h_px,
            });
        }
    }
    (cards, heights)
}

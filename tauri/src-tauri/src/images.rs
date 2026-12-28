//! 图片编解码：CF_DIB 解码、PNG 编码、BMP(DIB) 生成、缩略图
use image::codecs::bmp::BmpDecoder;
use image::{DynamicImage, ImageFormat};
use std::io::Cursor;

/// 解码剪贴板里的 CF_DIB / CF_DIBV5 字节（无 14 字节 BMP 文件头）
pub fn decode_dib(dib: &[u8]) -> Option<DynamicImage> {
    if dib.len() < 12 {
        return None;
    }
    let dec = BmpDecoder::new_without_file_header(Cursor::new(dib)).ok()?;
    DynamicImage::from_decoder(dec).ok()
}

pub fn decode_png(bytes: &[u8]) -> Option<DynamicImage> {
    image::load_from_memory_with_format(bytes, ImageFormat::Png).ok()
}

/// 统一成 8 位 RGB / RGBA（有 alpha 保留 RGBA，否则 RGB）
pub fn normalize(img: DynamicImage) -> DynamicImage {
    if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    }
}

pub fn encode_png(img: &DynamicImage) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(Vec::new());
    img.write_to(&mut cur, ImageFormat::Png).ok()?;
    Some(cur.into_inner())
}

/// 缩略图：最长边 = round(96 × 系统缩放)，等比不放大（与现版 Image.thumbnail(px(96), px(96)) 一致）
pub fn make_thumbnail(img: &DynamicImage, scale: f64) -> DynamicImage {
    let target = (96.0 * scale.max(1.0)).round().max(1.0) as u32;
    img.thumbnail(target, target)
}

/// 生成 CF_DIB 字节：24 位 BI_RGB、BITMAPINFOHEADER(40)、自底向上、行 4 字节对齐；
/// 含 alpha 的图先压到白底（与 PIL: 转 RGBA 后 paste 到白底 RGB，再 save BMP 去 14 字节头一致）
pub fn build_dib(img: &DynamicImage) -> Option<Vec<u8>> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 {
        return None;
    }
    let w_us = w as usize;
    let h_us = h as usize;
    let stride = ((w_us * 3 + 3) / 4) * 4;
    let img_size = stride.checked_mul(h_us)?;
    if img_size > u32::MAX as usize {
        return None;
    }

    let mut out = Vec::with_capacity(40 + img_size);
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(w as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&(h as i32).to_le_bytes()); // biHeight（正数 = 自底向上）
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    out.extend_from_slice(&(img_size as u32).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&3780i32.to_le_bytes()); // biXPelsPerMeter（96 DPI，同 PIL BMP）
    out.extend_from_slice(&3780i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let mut row = vec![0u8; stride];
    if let Some(rgb) = img.as_rgb8() {
        let raw = rgb.as_raw();
        for y in (0..h).rev() {
            let row_off = y as usize * w_us * 3;
            let src = &raw[row_off..row_off + w_us * 3];
            for x in 0..w_us {
                row[x * 3] = src[x * 3 + 2]; // B
                row[x * 3 + 1] = src[x * 3 + 1]; // G
                row[x * 3 + 2] = src[x * 3]; // R
            }
            out.extend_from_slice(&row);
        }
    } else {
        let rgba = img.to_rgba8();
        let raw = rgba.as_raw();
        for y in (0..h).rev() {
            let row_off = y as usize * w_us * 4;
            let src = &raw[row_off..row_off + w_us * 4];
            for x in 0..w_us {
                let r = src[x * 4] as u32;
                let g = src[x * 4 + 1] as u32;
                let b = src[x * 4 + 2] as u32;
                let a = src[x * 4 + 3] as u32;
                let comp = |c: u32| ((c * a + 255 * (255 - a) + 127) / 255) as u8;
                row[x * 3] = comp(b);
                row[x * 3 + 1] = comp(g);
                row[x * 3 + 2] = comp(r);
            }
            out.extend_from_slice(&row);
        }
    }
    Some(out)
}

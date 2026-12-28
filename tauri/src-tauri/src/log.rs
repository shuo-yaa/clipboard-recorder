use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

fn now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

/// "MM-DD HH:MM:SS"（与现版 click.log 一致）
fn stamp_click(t: &SYSTEMTIME) -> String {
    format!(
        "{:02}-{:02} {:02}:{:02}:{:02}",
        t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn rotate(path: &Path) -> std::io::Result<()> {
    let meta = fs::metadata(path)?;
    if meta.len() <= 200 * 1024 {
        return Ok(());
    }
    let content = fs::read(path)?;
    let text = String::from_utf8_lossy(&content);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(300);
    let mut out = String::new();
    for l in &lines[start..] {
        out.push_str(l);
        out.push('\n');
    }
    fs::write(path, out)
}

pub fn click_log(data_dir: &Path, line: &str) {
    let p = data_dir.join("click.log");
    let _ = rotate(&p);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let t = now();
        let _ = writeln!(f, "{}  {}", stamp_click(&t), line);
    }
}

pub fn error_log(data_dir: &Path, text: &str) {
    let p = data_dir.join("error.log");
    let t = now();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(
            f,
            "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}]\n{}\n",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, text
        );
    }
}

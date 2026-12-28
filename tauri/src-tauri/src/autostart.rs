//! 开机自启：HKCU\Software\Microsoft\Windows\CurrentVersion\Run
//! 项名 ClipboardRecorder，值 `"<完整 exe 路径>" --startup`（与旧 Python 版一致）
use std::io::ErrorKind;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

pub const AUTOSTART_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_NAME: &str = "ClipboardRecorder";

pub fn launch_command() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    format!("\"{}\" --startup", exe.to_string_lossy())
}

pub fn get_autostart() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey(AUTOSTART_KEY) {
        Ok(k) => k.get_value::<String, _>(AUTOSTART_NAME).is_ok(),
        Err(_) => false,
    }
}

pub fn set_autostart(on: bool) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = match hkcu.create_subkey(AUTOSTART_KEY) {
        Ok((k, _)) => k,
        Err(_) => return false,
    };
    if on {
        key.set_value(AUTOSTART_NAME, &launch_command()).is_ok()
    } else {
        match key.delete_value(AUTOSTART_NAME) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound => true,
            Err(_) => false,
        }
    }
}

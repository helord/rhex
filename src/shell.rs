//! Explorer context menu entries ("Open with rhex", "Open with rhex (read-only)") for all files,
//! registered per user under HKCU\Software\Classes\*\shell (no administrator rights needed).

use std::io;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const BASE: &str = r"Software\Classes\*\shell";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Open,
    OpenReadOnly,
}

impl Entry {
    fn key(self) -> &'static str {
        match self {
            Entry::Open => "rhex",
            Entry::OpenReadOnly => "rhex.readonly",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Entry::Open => t!("rhex로 열기", "Open with rhex"),
            Entry::OpenReadOnly => t!("rhex로 열기 (읽기 전용)", "Open with rhex (read-only)"),
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(r: u32) -> io::Result<()> {
    if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn create(path: &str) -> io::Result<Key> {
    let mut h: HKEY = std::ptr::null_mut();
    let p = wide(path);
    check(unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, std::ptr::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, std::ptr::null(), &mut h, std::ptr::null_mut()) })?;
    Ok(Key(h))
}

fn set(k: &Key, name: Option<&str>, value: &str) -> io::Result<()> {
    let v = wide(value);
    let n = name.map(wide);
    let np = n.as_ref().map(|n| n.as_ptr()).unwrap_or(std::ptr::null());
    check(unsafe { RegSetValueExW(k.0, np, 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32) })
}

fn exists(path: &str) -> bool {
    let mut h: HKEY = std::ptr::null_mut();
    let p = wide(path);
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, KEY_READ, &mut h) };
    if r == ERROR_SUCCESS {
        drop(Key(h));
        true
    } else {
        false
    }
}

fn entry_path(base: &str, e: Entry) -> String {
    format!(r"{base}\{}", e.key())
}

fn install_in(base: &str, e: Entry, exe: &str) -> io::Result<()> {
    let p = entry_path(base, e);
    let k = create(&p)?;
    set(&k, None, e.label())?;
    set(&k, Some("Icon"), &format!("\"{exe}\",0"))?;
    let c = create(&format!(r"{p}\command"))?;
    let args = if e == Entry::OpenReadOnly { " --readonly" } else { "" };
    set(&c, None, &format!("\"{exe}\"{args} \"%1\""))
}

fn remove_in(base: &str, e: Entry) -> io::Result<()> {
    let p = wide(&entry_path(base, e));
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr()) };
    // 이미 없으면 성공으로 본다
    if r == ERROR_SUCCESS || r == 2 { Ok(()) } else { check(r) }
}

pub fn is_installed(e: Entry) -> bool {
    exists(&entry_path(BASE, e))
}

/// Adds or removes the context menu entry for the running rhex.exe.
pub fn set_installed(e: Entry, on: bool) -> io::Result<()> {
    if on {
        let exe = std::env::current_exe()?;
        install_in(BASE, e, &exe.display().to_string())?;
    } else {
        remove_in(BASE, e)?;
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_and_remove_under_test_key() {
        // 실제 탐색기 메뉴는 건드리지 않고 시험용 키에서만 확인한다
        let base = r"Software\rhex-test\shell";
        install_in(base, Entry::OpenReadOnly, r"C:\x\rhex.exe").unwrap();
        assert!(exists(&entry_path(base, Entry::OpenReadOnly)));
        assert!(exists(&format!(r"{}\command", entry_path(base, Entry::OpenReadOnly))));
        remove_in(base, Entry::OpenReadOnly).unwrap();
        assert!(!exists(&entry_path(base, Entry::OpenReadOnly)));
        remove_in(base, Entry::OpenReadOnly).unwrap();
        let p = wide(r"Software\rhex-test");
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr()) };
    }
}

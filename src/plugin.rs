//! Data inspector plugins, compatible with the HxD plugin framework (C interface):
//! DLLs in a "Plugins" folder next to rhex.exe export GetDataTypeConverterClassIDs, CreateConverter,
//! DestroyConverter, AssignConverter, ChangeByteOrder, BytesToStr and StrToBytes (stdcall).
//! rhex is 64-bit, so plugins must be 64-bit DLLs. Strings and byte arrays returned by a plugin
//! belong to the plugin and are copied right after each call.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type Bool = i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FormattingOptions {
    pub integer_base: i32,        // 0 = decimal, 1 = hexadecimal
    pub hex_base_indication: i32, // 0 = none
    pub hex_casing: i32,          // 0 = upper case
    pub instruction_casing: i32,  // 0 = upper case
}

type GetIds = unsafe extern "system" fn(*mut *mut *mut c_void, *mut i32) -> Bool;
type Create = unsafe extern "system" fn(*mut c_void, *mut *const u16, *mut *const u16, *mut i32, *mut i32, *mut i32, *mut u8, *mut Bool) -> *mut c_void;
type Destroy = unsafe extern "system" fn(*mut c_void);
type ChangeOrder = unsafe extern "system" fn(*mut c_void, *mut u8, i32, i32);
type BytesToStr = unsafe extern "system" fn(*mut c_void, *mut u8, i32, FormattingOptions, *mut i32, *mut *const u16) -> i32;
type StrToBytes = unsafe extern "system" fn(*mut c_void, *const u16, FormattingOptions, *mut *mut u8, *mut i32) -> i32;

struct Lib {
    h: HMODULE,
    destroy: Destroy,
    change_order: ChangeOrder,
    bytes_to_str: BytesToStr,
    str_to_bytes: StrToBytes,
}

impl Drop for Lib {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.h) };
    }
}

/// One data type provided by a plugin.
pub struct Converter {
    lib: std::rc::Rc<Lib>,
    this: *mut c_void,
    /// Internal type name
    pub type_name: String,
    /// Name shown in the inspector
    pub friendly_name: String,
    /// Fixed width (true) or variable
    pub fixed: bool,
    pub max_size: usize,
    pub big_endian_ok: bool,
    pub can_edit: bool,
    pub dll: String,
}

impl Drop for Converter {
    fn drop(&mut self) {
        unsafe { (self.lib.destroy)(self.this) };
    }
}

unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 && n < 1 << 20 {
        n += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

fn opts(hex: bool) -> FormattingOptions {
    FormattingOptions { integer_base: hex as i32, hex_base_indication: 0, hex_casing: 0, instruction_casing: 0 }
}

impl Converter {
    /// Decodes `bytes` (file order). Err = message for an invalid or too short value.
    pub fn decode(&self, bytes: &[u8], big_endian: bool, hex: bool) -> Result<String, String> {
        if big_endian && !self.big_endian_ok {
            return Err(t!("빅 엔디언 지원 안 함", "big endian not supported").into());
        }
        let n = bytes.len().min(self.max_size.max(1));
        let mut b = bytes[..n].to_vec();
        if b.is_empty() {
            return Err(t!("바이트 부족", "too few bytes").into());
        }
        unsafe {
            if big_endian {
                // 파일의 빅 엔디언 바이트를 플러그인이 기대하는 리틀 엔디언으로
                (self.lib.change_order)(self.this, b.as_mut_ptr(), b.len() as i32, 0);
            }
            let mut used = 0i32;
            let mut out: *const u16 = std::ptr::null();
            match (self.lib.bytes_to_str)(self.this, b.as_mut_ptr(), b.len() as i32, opts(hex), &mut used, &mut out) {
                0 => Ok(wstr(out)),
                2 => Err(t!("바이트 부족", "too few bytes").into()),
                _ => Err(t!("올바르지 않은 바이트", "invalid bytes").into()),
            }
        }
    }

    /// Encodes `text` into bytes in file order.
    pub fn encode(&self, text: &str, big_endian: bool, hex: bool) -> Result<Vec<u8>, String> {
        let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut p: *mut u8 = std::ptr::null_mut();
            let mut n = 0i32;
            let r = (self.lib.str_to_bytes)(self.this, w.as_ptr(), opts(hex), &mut p, &mut n);
            match r {
                0 => {}
                2 => return Err(t!("값이 너무 작습니다", "value too small").into()),
                3 => return Err(t!("값이 너무 큽니다", "value too large").into()),
                4 => return Err(t!("범위를 벗어났습니다", "out of range").into()),
                _ => return Err(t!("올바르지 않은 값", "invalid value").into()),
            }
            if p.is_null() || n <= 0 {
                return Err(t!("올바르지 않은 값", "invalid value").into());
            }
            let mut b = std::slice::from_raw_parts(p, n as usize).to_vec();
            if big_endian && self.big_endian_ok {
                (self.lib.change_order)(self.this, b.as_mut_ptr(), b.len() as i32, 1);
            }
            Ok(b)
        }
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Loads one plugin DLL and creates one converter per data type it offers.
pub fn load_dll(path: &Path) -> Result<Vec<Converter>, String> {
    let h = unsafe { LoadLibraryW(wide(path).as_ptr()) };
    if h.is_null() {
        return Err(tf!("불러올 수 없습니다 (64비트 DLL인지 확인하세요): {}", "Cannot load (make sure it is a 64-bit DLL): {}", std::io::Error::last_os_error()));
    }
    let sym = |name: &[u8]| unsafe { GetProcAddress(h, name.as_ptr()) };
    let (Some(ids), Some(create), Some(destroy), Some(order), Some(b2s), Some(s2b)) = (
        sym(b"GetDataTypeConverterClassIDs\0"),
        sym(b"CreateConverter\0"),
        sym(b"DestroyConverter\0"),
        sym(b"ChangeByteOrder\0"),
        sym(b"BytesToStr\0"),
        sym(b"StrToBytes\0"),
    ) else {
        unsafe { FreeLibrary(h) };
        return Err(t!("필요한 함수를 내보내지 않습니다 (HxD 데이터 변환기 플러그인이 아님)", "Does not export the required functions (not an HxD data inspector plugin)").into());
    };
    // 함수 포인터 형식만 바꾼다 (같은 크기)
    let (ids, create): (GetIds, Create) = unsafe { (std::mem::transmute(ids), std::mem::transmute(create)) };
    let lib = std::rc::Rc::new(Lib {
        h,
        destroy: unsafe { std::mem::transmute::<_, Destroy>(destroy) },
        change_order: unsafe { std::mem::transmute::<_, ChangeOrder>(order) },
        bytes_to_str: unsafe { std::mem::transmute::<_, BytesToStr>(b2s) },
        str_to_bytes: unsafe { std::mem::transmute::<_, StrToBytes>(s2b) },
    });
    let dll = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut list: *mut *mut c_void = std::ptr::null_mut();
    let mut count = 0i32;
    if unsafe { ids(&mut list, &mut count) } == 0 || list.is_null() || count <= 0 {
        return Err(t!("데이터 형식이 없습니다", "No data types").into());
    }
    let class_ids: Vec<*mut c_void> = unsafe { std::slice::from_raw_parts(list, count.min(1000) as usize) }.to_vec();
    let mut out = Vec::new();
    for cid in class_ids {
        let (mut tn, mut fname) = (std::ptr::null(), std::ptr::null());
        let (mut cat, mut width, mut max) = (0i32, 0i32, 0i32);
        let mut orders = 0u8;
        let mut s2b_ok: Bool = 0;
        let this = unsafe { create(cid, &mut tn, &mut fname, &mut cat, &mut width, &mut max, &mut orders, &mut s2b_ok) };
        if this.is_null() {
            continue;
        }
        let type_name = unsafe { wstr(tn) };
        let friendly = unsafe { wstr(fname) };
        out.push(Converter {
            lib: lib.clone(),
            this,
            friendly_name: if friendly.is_empty() { type_name.clone() } else { friendly },
            type_name,
            fixed: width == 1,
            max_size: max.clamp(1, 4096) as usize,
            big_endian_ok: orders & 2 != 0,
            can_edit: s2b_ok != 0,
            dll: dll.clone(),
        });
    }
    Ok(out)
}

/// The "Plugins" folder next to rhex.exe.
pub fn folder() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|e| e.with_file_name("Plugins"))
}

/// Loads every DLL in the Plugins folder. Returns the converters and load errors (file, message).
pub fn load_all() -> (Vec<Converter>, Vec<(String, String)>) {
    let mut conv = Vec::new();
    let mut errs = Vec::new();
    let Some(dir) = folder() else { return (conv, errs) };
    let Ok(rd) = std::fs::read_dir(&dir) else { return (conv, errs) };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll"))).collect();
    files.sort();
    for f in files {
        match load_dll(&f) {
            Ok(mut v) => conv.append(&mut v),
            Err(e) => errs.push((f.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), e)),
        }
    }
    (conv, errs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a plugin DLL: set RHEX_TEST_PLUGIN to its path (a UInt16 test converter).
    #[test]
    #[ignore]
    fn loads_external_plugin() {
        let p = std::env::var("RHEX_TEST_PLUGIN").expect("RHEX_TEST_PLUGIN");
        let v = load_dll(Path::new(&p)).unwrap();
        assert_eq!(v.len(), 1);
        let c = &v[0];
        assert!(c.fixed && c.can_edit && c.big_endian_ok && c.max_size == 2);
        assert_eq!(c.decode(&[0x34, 0x12], false, false).unwrap(), "4660");
        assert_eq!(c.decode(&[0x12, 0x34], true, true).unwrap(), "1234");
        assert_eq!(c.encode("4660", false, false).unwrap(), vec![0x34, 0x12]);
        assert_eq!(c.encode("1234", true, true).unwrap(), vec![0x12, 0x34]);
        assert!(c.encode("70000", false, false).is_err());
        assert!(c.decode(&[1], false, false).is_err());
    }
}

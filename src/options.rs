//! Settings that the Options dialog edits: editor colors, editor font, data inspector type list.

use crate::inspector::Ty;
use egui::Color32;

/// Colors of the hex editor (one set per theme).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub offset_fg: Color32,
    pub offset_bg: Color32,
    pub data_fg: Color32,
    pub data_bg: Color32,
    pub odd_fg: Color32,
    pub sel_fg: Color32,
    pub sel_bg: Color32,
    pub mod_fg: Color32,
    /// Background of modified bytes; transparent = same as the data background.
    pub mod_bg: Color32,
    pub mod_bold: bool,
    pub mod_italic: bool,
    pub mod_underline: bool,
}

impl Palette {
    pub fn light() -> Self {
        use crate::theme::LIGHT as t;
        Self {
            offset_fg: Color32::from_rgb(0x6B, 0x72, 0x7C),
            offset_bg: t.canvas,
            data_fg: t.text,
            data_bg: t.canvas,
            odd_fg: t.text,
            sel_fg: Color32::from_rgb(0x0B, 0x24, 0x52),
            sel_bg: Color32::from_rgb(0xC9, 0xDC, 0xFB),
            mod_fg: Color32::from_rgb(0xD1, 0x24, 0x2F),
            mod_bg: Color32::TRANSPARENT,
            mod_bold: false,
            mod_italic: false,
            mod_underline: false,
        }
    }

    pub fn dark() -> Self {
        use crate::theme::DARK as t;
        Self {
            offset_fg: Color32::from_rgb(0x6F, 0x75, 0x7D),
            offset_bg: t.canvas,
            data_fg: Color32::from_rgb(0xD6, 0xD8, 0xDB),
            data_bg: t.canvas,
            odd_fg: Color32::from_rgb(0xD6, 0xD8, 0xDB),
            sel_fg: Color32::WHITE,
            sel_bg: Color32::from_rgb(0x2A, 0x4A, 0x7A),
            mod_fg: Color32::from_rgb(0xFF, 0x7B, 0x72),
            mod_bg: Color32::TRANSPARENT,
            mod_bold: false,
            mod_italic: false,
            mod_underline: false,
        }
    }

    /// Defaults of earlier versions: a saved palette equal to one of these was never customised,
    /// so it is replaced by the current default.
    pub fn upgrade(self, dark: bool) -> Self {
        let rgb = Color32::from_rgb;
        let old = if dark {
            [rgb(150, 150, 150), rgb(30, 30, 30), rgb(220, 220, 220), rgb(30, 30, 30), rgb(120, 170, 255), Color32::WHITE, rgb(38, 79, 120), rgb(255, 90, 90), Color32::TRANSPARENT]
        } else {
            let blue = rgb(0, 0, 191);
            [blue, Color32::WHITE, Color32::BLACK, Color32::WHITE, blue, Color32::WHITE, rgb(0, 120, 215), rgb(255, 0, 0), Color32::TRANSPARENT]
        };
        if self.colors() == old && !self.mod_bold && !self.mod_italic && !self.mod_underline {
            if dark { Self::dark() } else { Self::light() }
        } else {
            self
        }
    }
    fn colors(&self) -> [Color32; 9] {
        [self.offset_fg, self.offset_bg, self.data_fg, self.data_bg, self.odd_fg, self.sel_fg, self.sel_bg, self.mod_fg, self.mod_bg]
    }

    /// "RRGGBBAA,..,flags" for the settings file.
    pub fn to_string(&self) -> String {
        let mut s: Vec<String> = self.colors().iter().map(|c| format!("{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a())).collect();
        s.push(format!("{}{}{}", self.mod_bold as u8, self.mod_italic as u8, self.mod_underline as u8));
        s.join(",")
    }

    pub fn parse(s: &str, default: Palette) -> Palette {
        let parts: Vec<&str> = s.split(',').collect();
        if parts.len() != 10 {
            return default;
        }
        let mut c = [Color32::BLACK; 9];
        for (i, p) in parts[..9].iter().enumerate() {
            let Ok(v) = u32::from_str_radix(p, 16) else { return default };
            let [r, g, b, a] = v.to_be_bytes();
            c[i] = Color32::from_rgba_premultiplied(r, g, b, a);
        }
        let f = parts[9].as_bytes();
        let flag = |i: usize| f.get(i) == Some(&b'1');
        Palette {
            offset_fg: c[0],
            offset_bg: c[1],
            data_fg: c[2],
            data_bg: c[3],
            odd_fg: c[4],
            sel_fg: c[5],
            sel_bg: c[6],
            mod_fg: c[7],
            mod_bg: c[8],
            mod_bold: flag(0),
            mod_italic: flag(1),
            mod_underline: flag(2),
        }
    }
}

/// One row of the data inspector: which type, whether it is shown, and an optional custom name.
#[derive(Clone, Debug, PartialEq)]
pub struct InspItem {
    pub ty: Ty,
    pub show: bool,
    pub name: String,
}

impl InspItem {
    pub fn label(&self) -> &str {
        if self.name.is_empty() { self.ty.name() } else { &self.name }
    }
}

pub fn default_insp_items() -> Vec<InspItem> {
    Ty::ALL.iter().map(|&ty| InspItem { ty, show: true, name: String::new() }).collect()
}

fn ty_key(ty: Ty) -> String {
    format!("{ty:?}")
}

pub fn insp_to_string(items: &[InspItem]) -> String {
    items
        .iter()
        .map(|i| format!("{}:{}:{}", ty_key(i.ty), i.show as u8, i.name.replace([';', ':', '\n', '\r'], " ")))
        .collect::<Vec<_>>()
        .join(";")
}

/// Parse the stored list; types missing from it (new in a later version) are appended, shown.
pub fn insp_parse(s: &str) -> Vec<InspItem> {
    let mut out: Vec<InspItem> = Vec::new();
    for part in s.split(';') {
        let mut f = part.splitn(3, ':');
        let (Some(k), Some(show)) = (f.next(), f.next()) else { continue };
        let Some(&ty) = Ty::ALL.iter().find(|t| ty_key(**t) == k) else { continue };
        if out.iter().any(|i| i.ty == ty) {
            continue;
        }
        out.push(InspItem { ty, show: show == "1", name: f.next().unwrap_or("").trim().to_owned() });
    }
    for ty in Ty::ALL {
        if !out.iter().any(|i| i.ty == ty) {
            out.push(InspItem { ty, show: true, name: String::new() });
        }
    }
    out
}

/// Installed fixed-pitch font families with the file that holds their regular face.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFile {
    pub family: String,
    pub path: std::path::PathBuf,
    /// Face index inside a .ttc collection.
    pub index: u32,
}

/// Fixed-pitch TrueType/OpenType families installed for the machine or the user.
pub fn monospace_fonts() -> Vec<FontFile> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Foundation::LPARAM;

    unsafe extern "system" fn cb(lf: *const LOGFONTW, _tm: *const TEXTMETRICW, ty: u32, lp: LPARAM) -> i32 {
        unsafe {
            let lf = &*lf;
            // FIXED_PITCH in the low bits; only TrueType/OpenType, and skip vertical "@" fonts
            if lf.lfPitchAndFamily & 3 == FIXED_PITCH as u8 && ty & TRUETYPE_FONTTYPE != 0 {
                let n = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(32);
                let name = String::from_utf16_lossy(&lf.lfFaceName[..n]);
                if !name.starts_with('@') {
                    let v = &mut *(lp as *mut Vec<String>);
                    if !v.contains(&name) {
                        v.push(name);
                    }
                }
            }
            1
        }
    }

    let mut families: Vec<String> = Vec::new();
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfCharSet = DEFAULT_CHARSET as u8;
        EnumFontFamiliesExW(dc, &lf, Some(cb), &mut families as *mut _ as LPARAM, 0);
        ReleaseDC(std::ptr::null_mut(), dc);
    }
    let files = registry_fonts();
    let mut out: Vec<FontFile> = families
        .into_iter()
        .filter_map(|fam| {
            let want = [fam.clone(), format!("{fam} Regular")];
            files.iter().find_map(|(names, path)| {
                let idx = names.iter().position(|n| want.iter().any(|w| w.eq_ignore_ascii_case(n)))?;
                Some(FontFile { family: fam.clone(), path: path.clone(), index: idx as u32 })
            })
        })
        .collect();
    out.sort_by_key(|f| f.family.to_lowercase());
    out
}

/// (face names, file) from the Fonts registry keys of the machine and the user.
fn registry_fonts() -> Vec<(Vec<String>, std::path::PathBuf)> {
    use windows_sys::Win32::System::Registry::*;
    let fonts_dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts\0".encode_utf16().collect();
    let mut out = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, key.as_ptr(), 0, KEY_READ, &mut h) != 0 {
                continue;
            }
            let mut i = 0;
            loop {
                let mut name = [0u16; 512];
                let mut name_len = name.len() as u32;
                let mut data = [0u16; 1024];
                let mut data_len = (data.len() * 2) as u32;
                let mut ty = 0u32;
                let r = RegEnumValueW(h, i, name.as_mut_ptr(), &mut name_len, std::ptr::null(), &mut ty, data.as_mut_ptr() as *mut u8, &mut data_len);
                if r != 0 {
                    break;
                }
                i += 1;
                if ty != REG_SZ {
                    continue;
                }
                let name = String::from_utf16_lossy(&name[..name_len as usize]);
                let dl = (data_len as usize / 2).min(data.len());
                let file = String::from_utf16_lossy(&data[..dl]).trim_end_matches('\0').to_owned();
                let lower = file.to_lowercase();
                if !(lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc")) {
                    continue;
                }
                let path = if file.contains('\\') { std::path::PathBuf::from(&file) } else { fonts_dir.join(&file) };
                let base = name.rsplit_once(" (").map(|(a, _)| a).unwrap_or(&name);
                let names = base.split(" & ").map(|s| s.trim().to_owned()).collect();
                out.push((names, path));
            }
            RegCloseKey(h);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_roundtrip() {
        let mut p = Palette::dark();
        p.mod_bold = true;
        p.mod_underline = true;
        p.sel_bg = Color32::from_rgb(1, 2, 3);
        assert_eq!(Palette::parse(&p.to_string(), Palette::light()), p);
        assert_eq!(Palette::parse("garbage", Palette::light()), Palette::light());
    }

    #[test]
    fn insp_roundtrip() {
        let mut v = default_insp_items();
        v.swap(0, 3);
        v[1].show = false;
        v[2].name = "My: name;".into();
        let back = insp_parse(&insp_to_string(&v));
        assert_eq!(back.len(), Ty::ALL.len());
        assert_eq!(back[0].ty, v[0].ty);
        assert!(!back[1].show);
        assert_eq!(back[2].name, "My  name");
        // unknown / partial input still yields every type
        assert_eq!(insp_parse("Nope:1:x;Int8:0:").len(), Ty::ALL.len());
        assert!(!insp_parse("Int8:0:")[0].show);
    }

    #[test]
    fn finds_consolas() {
        let f = monospace_fonts();
        assert!(f.iter().any(|x| x.family == "Consolas" && x.path.exists()), "{f:?}");
    }
}

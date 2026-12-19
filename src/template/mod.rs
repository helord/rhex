//! Structure templates: recognise common binary file formats (PE/EXE/DLL, ELF, PNG, BMP, WAV, ZIP)
//! and show their headers and fields as a tree, like the structure view of 010 Editor or ImHex.
//! Each node knows its byte range, so the editor can highlight it, and number fields can be edited.

mod bmp;
mod elf;
mod pe;
mod png;
pub mod user;
mod wav;
mod zip;

/// Where a template reads its bytes from (a document, or a byte vector in tests).
pub trait Src {
    fn len(&self) -> u64;
    /// Reads up to `n` bytes at `off`; fewer at the end of the data, none if unreadable.
    fn read(&mut self, off: u64, n: usize) -> Vec<u8>;
}

impl Src for crate::document::Document {
    fn len(&self) -> u64 {
        crate::document::Document::len(self)
    }
    fn read(&mut self, off: u64, n: usize) -> Vec<u8> {
        let end = off.saturating_add(n as u64).min(crate::document::Document::len(self));
        if off >= end {
            return Vec::new();
        }
        self.read_range(off, end).unwrap_or_default()
    }
}

#[cfg(test)]
impl Src for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }
    fn read(&mut self, off: u64, n: usize) -> Vec<u8> {
        let len = self.as_slice().len() as u64;
        if off >= len {
            return Vec::new();
        }
        let end = off.saturating_add(n as u64).min(len);
        self[off as usize..end as usize].to_vec()
    }
}

/// An editable number field: width in bytes, signedness and byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Num {
    pub size: u8,
    pub signed: bool,
    pub be: bool,
}

impl Num {
    /// Parses decimal or 0x-hex text and returns the bytes to write.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        let t = text.trim().replace(['_', ','], "");
        let (neg, t) = match t.strip_prefix('-') {
            Some(r) => (true, r.to_string()),
            None => (false, t),
        };
        let mag: i128 = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            i128::from_str_radix(h, 16).map_err(|_| t!("숫자가 아닙니다.", "Not a number.").to_string())?
        } else {
            t.parse::<i128>().map_err(|_| t!("숫자가 아닙니다.", "Not a number.").to_string())?
        };
        let v = if neg { -mag } else { mag };
        let bits = self.size as u32 * 8;
        let (lo, hi) = if self.signed { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) };
        if v < lo || v > hi {
            return Err(tf!("{lo} ~ {hi} 사이의 값이어야 합니다.", "The value must be between {lo} and {hi}."));
        }
        let mut out = (v as u128).to_le_bytes()[..self.size as usize].to_vec();
        if self.be {
            out.reverse();
        }
        Ok(out)
    }
}

/// One line of the structure tree.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub off: u64,
    pub size: u64,
    /// Value as shown, e.g. "800" or "6 (RGBA)"
    pub value: String,
    /// Set for number fields that can be edited in place
    pub num: Option<Num>,
    /// The value looks wrong (bad checksum, bad signature, data cut off)
    pub bad: bool,
    pub children: Vec<Node>,
}

impl Node {
    pub fn group(name: impl Into<String>, off: u64, size: u64) -> Self {
        Node { name: name.into(), off, size, ..Default::default() }
    }

    pub fn leaf(name: impl Into<String>, off: u64, size: u64, value: impl Into<String>) -> Self {
        Node { name: name.into(), off, size, value: value.into(), ..Default::default() }
    }

    /// Appends an explanation to the value: "6" → "6 (RGBA)".
    pub fn note(mut self, d: &str) -> Self {
        if !d.is_empty() {
            self.value = if self.value.is_empty() { d.to_string() } else { format!("{} ({d})", self.value) };
        }
        self
    }

    pub fn bad_if(mut self, bad: bool) -> Self {
        self.bad |= bad;
        self
    }

    pub fn with_value(mut self, v: impl Into<String>) -> Self {
        self.value = v.into();
        self
    }

    pub fn push(&mut self, n: Node) {
        self.bad |= n.bad;
        self.children.push(n);
    }

    /// The first token of the value (the number itself), used to start editing.
    pub fn edit_text(&self) -> String {
        self.value.split_whitespace().next().unwrap_or("").to_string()
    }

    /// Node at a child-index path.
    pub fn at(&self, path: &[usize]) -> Option<&Node> {
        let mut n = self;
        for &i in path {
            n = n.children.get(i)?;
        }
        Some(n)
    }
}

/// Upper bound on the number of nodes one template makes (huge archives, damaged files).
const NODE_LIMIT: usize = 50_000;
/// Upper bound on the entries of one list (ZIP files, imports, sections …).
pub const LIST_LIMIT: usize = 3_000;

/// Template parsing context: reads numbers in the current byte order and counts nodes.
pub struct P<'a> {
    s: &'a mut dyn Src,
    pub be: bool,
    nodes: usize,
}

impl<'a> P<'a> {
    pub fn new(s: &'a mut dyn Src) -> Self {
        P { s, be: false, nodes: 0 }
    }

    pub fn len(&self) -> u64 {
        self.s.len()
    }

    /// True once the node limit is reached; templates stop adding entries then.
    pub fn full(&self) -> bool {
        self.nodes >= NODE_LIMIT
    }

    pub fn bytes(&mut self, off: u64, n: u64) -> Vec<u8> {
        self.s.read(off, n.min(64 << 20) as usize)
    }

    pub fn uint(&mut self, off: u64, size: u8) -> Option<u64> {
        let b = self.bytes(off, size as u64);
        if b.len() < size as usize {
            return None;
        }
        let mut v = 0u64;
        if self.be {
            for &x in &b {
                v = (v << 8) | x as u64;
            }
        } else {
            for &x in b.iter().rev() {
                v = (v << 8) | x as u64;
            }
        }
        Some(v)
    }

    pub fn u8(&mut self, off: u64) -> Option<u64> {
        self.uint(off, 1)
    }
    pub fn u16(&mut self, off: u64) -> Option<u64> {
        self.uint(off, 2)
    }
    pub fn u32(&mut self, off: u64) -> Option<u64> {
        self.uint(off, 4)
    }
    pub fn u64(&mut self, off: u64) -> Option<u64> {
        self.uint(off, 8)
    }

    fn count(&mut self) {
        self.nodes += 1;
    }

    /// Unsigned number field shown in decimal. Returns the node and the value (0 if unreadable).
    pub fn num(&mut self, name: impl Into<String>, off: u64, size: u8) -> (Node, u64) {
        self.count();
        let v = self.uint(off, size);
        let mut n = Node::leaf(name, off, size as u64, v.map(|v| v.to_string()).unwrap_or_else(|| "?".into()));
        n.num = Some(Num { size, signed: false, be: self.be });
        n.bad = v.is_none();
        (n, v.unwrap_or(0))
    }

    /// Unsigned number field shown in hex (addresses, offsets, flags).
    pub fn hex(&mut self, name: impl Into<String>, off: u64, size: u8) -> (Node, u64) {
        let (mut n, v) = self.num(name, off, size);
        if !n.bad {
            n.value = format!("0x{v:X}");
        }
        (n, v)
    }

    /// Signed number field.
    pub fn int(&mut self, name: impl Into<String>, off: u64, size: u8) -> (Node, i64) {
        let (mut n, v) = self.num(name, off, size);
        let shift = 64 - size as u32 * 8;
        let s = ((v << shift) as i64) >> shift;
        if !n.bad {
            n.value = s.to_string();
        }
        n.num = Some(Num { size, signed: true, be: self.be });
        (n, s)
    }

    /// IEEE floating-point field (4 or 8 bytes). Not editable in place.
    pub fn float(&mut self, name: impl Into<String>, off: u64, size: u8) -> (Node, f64) {
        let (mut n, v) = self.num(name, off, size);
        let f = if size == 4 { f32::from_bits(v as u32) as f64 } else { f64::from_bits(v) };
        if !n.bad {
            n.value = format!("{f}");
        }
        n.num = None;
        (n, f)
    }

    /// Fixed-length text field (NULs and control characters are cut / shown as dots).
    pub fn ascii(&mut self, name: impl Into<String>, off: u64, n: u64) -> (Node, String) {
        self.count();
        let b = self.bytes(off, n);
        let s = text_of(&b);
        (Node::leaf(name, off, n, format!("\"{s}\"")), s)
    }

    /// NUL-terminated string starting at `off` (at most `max` bytes).
    pub fn cstr(&mut self, off: u64, max: u64) -> String {
        let b = self.bytes(off, max);
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).chars().map(|c| if c.is_control() { '.' } else { c }).collect()
    }

    /// Opaque bytes: shows the first few in hex.
    pub fn raw(&mut self, name: impl Into<String>, off: u64, size: u64) -> Node {
        self.count();
        let b = self.bytes(off, size.min(16));
        let mut v: String = b.iter().map(|x| format!("{x:02X} ")).collect();
        v = v.trim_end().to_string();
        if size > 16 {
            v += " …";
        }
        let v = if size == 0 { String::new() } else { format!("{v}  [{}]", size_text(size)) };
        Node::leaf(name, off, size, v)
    }

    /// Group node (counts toward the limit too).
    pub fn group(&mut self, name: impl Into<String>, off: u64, size: u64) -> Node {
        self.count();
        Node::group(name, off, size)
    }
}

/// Bytes as printable text (stops at the first NUL).
pub fn text_of(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).chars().map(|c| if c.is_control() { '.' } else { c }).collect()
}

/// "1.5 KB"-style size, with the exact byte count for small values.
pub fn size_text(n: u64) -> String {
    match n {
        0..1024 => tf!("{n}바이트", "{n} bytes"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

/// Names of the bits set in `v`, joined with " | " (unknown bits as hex).
pub fn flags(v: u64, names: &[(u64, &str)]) -> String {
    let mut out = Vec::new();
    let mut rest = v;
    for &(bit, name) in names {
        if v & bit == bit && bit != 0 {
            out.push(name.to_string());
            rest &= !bit;
        }
    }
    if rest != 0 {
        out.push(format!("0x{rest:X}"));
    }
    out.join(" | ")
}

/// Name for a value from a table, or "" if unknown.
pub fn name_of(v: u64, names: &[(u64, &'static str)]) -> &'static str {
    names.iter().find(|(k, _)| *k == v).map(|(_, n)| *n).unwrap_or("")
}

/// Unix time → "2024-05-01 12:34:56 UTC".
pub fn unix_time(t: u64) -> String {
    let days = (t / 86400) as i64;
    let secs = t % 86400;
    // civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", secs / 3600, secs / 60 % 60, secs % 60)
}

/// CRC-32 (ISO-HDLC, as used by PNG and ZIP).
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pe,
    Elf,
    Png,
    Bmp,
    Wav,
    Zip,
}

impl Format {
    pub const ALL: [Format; 6] = [Format::Pe, Format::Elf, Format::Png, Format::Bmp, Format::Wav, Format::Zip];

    pub fn name(self) -> &'static str {
        match self {
            Format::Pe => t!("PE 실행 파일 (EXE/DLL)", "PE executable (EXE/DLL)"),
            Format::Elf => t!("ELF 실행 파일", "ELF executable"),
            Format::Png => t!("PNG 그림", "PNG image"),
            Format::Bmp => t!("BMP 그림", "BMP image"),
            Format::Wav => t!("WAV 소리", "WAV audio"),
            Format::Zip => t!("ZIP 압축 파일", "ZIP archive"),
        }
    }

    /// Recognises the format from the first bytes (and the PE header for EXE/DLL).
    pub fn detect(s: &mut dyn Src) -> Option<Format> {
        let h = s.read(0, 64);
        if h.starts_with(&png::SIGNATURE) {
            return Some(Format::Png);
        }
        if h.starts_with(b"\x7FELF") {
            return Some(Format::Elf);
        }
        if h.len() >= 12 && &h[..4] == b"RIFF" && &h[8..12] == b"WAVE" {
            return Some(Format::Wav);
        }
        if h.starts_with(b"PK\x03\x04") || h.starts_with(b"PK\x05\x06") {
            return Some(Format::Zip);
        }
        if h.len() >= 64 && h.starts_with(b"MZ") {
            let lf = u32::from_le_bytes([h[60], h[61], h[62], h[63]]) as u64;
            if s.read(lf, 4) == b"PE\0\0" {
                return Some(Format::Pe);
            }
        }
        if h.len() >= 18 && h.starts_with(b"BM") {
            let dib = u32::from_le_bytes([h[14], h[15], h[16], h[17]]);
            if matches!(dib, 12 | 40 | 52 | 56 | 64 | 108 | 124) {
                return Some(Format::Bmp);
            }
        }
        None
    }
}

/// Parses the whole data with the given template.
pub fn parse(fmt: Format, s: &mut dyn Src) -> Node {
    let mut p = P::new(s);
    let mut root = match fmt {
        Format::Pe => pe::parse(&mut p),
        Format::Elf => elf::parse(&mut p),
        Format::Png => png::parse(&mut p),
        Format::Bmp => bmp::parse(&mut p),
        Format::Wav => wav::parse(&mut p),
        Format::Zip => zip::parse(&mut p),
    };
    if p.full() {
        root.children.push(Node::leaf(t!("(항목이 너무 많아 나머지는 생략했습니다)", "(too many items; the rest is not shown)"), 0, 0, ""));
    }
    root
}

/// Adds a "… N more" line when a list was cut at LIST_LIMIT.
pub fn more(node: &mut Node, total: u64) {
    if total > LIST_LIMIT as u64 {
        node.children.push(Node::leaf(tf!("… 그 밖에 {}개", "… {} more", total - LIST_LIMIT as u64), 0, 0, ""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_encode() {
        let n = Num { size: 2, signed: false, be: false };
        assert_eq!(n.encode("0x1234").unwrap(), vec![0x34, 0x12]);
        assert_eq!(n.encode("65535").unwrap(), vec![0xFF, 0xFF]);
        assert!(n.encode("65536").is_err());
        assert!(n.encode("-1").is_err());
        let s = Num { size: 4, signed: true, be: true };
        assert_eq!(s.encode("-2").unwrap(), vec![0xFF, 0xFF, 0xFF, 0xFE]);
        assert!(s.encode("abc").is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(unix_time(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(unix_time(1_700_000_000), "2023-11-14 22:13:20 UTC");
        assert_eq!(flags(0x22, &[(0x2, "A"), (0x20, "B")]), "A | B");
        assert_eq!(flags(0x5, &[(0x1, "A")]), "A | 0x4");
    }

    /// Damaged and random files must never crash or hang a template (debug build: overflow panics too).
    #[test]
    fn fuzz_templates_do_not_panic() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // A valid-looking start for each format, then random or damaged bytes
        let mut pe = vec![0u8; 0x200];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[0x86] = 4; // sections
        pe[0x94] = 0xF0; // optional header size
        pe[0x98..0x9A].copy_from_slice(&0x20Bu16.to_le_bytes());
        let mut elf = vec![0u8; 0x80];
        elf[..4].copy_from_slice(b"\x7FELF");
        elf[4] = 2;
        elf[5] = 1;
        let mut png = super::png::SIGNATURE.to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&[16, 0, 0, 0]);
        let zip = b"PK\x03\x04".to_vec();
        let mut bmp = b"BM".to_vec();
        bmp.resize(14, 0);
        bmp.extend_from_slice(&40u32.to_le_bytes());
        let seeds: Vec<(Format, Vec<u8>)> = vec![(Format::Pe, pe), (Format::Elf, elf), (Format::Png, png), (Format::Wav, wav), (Format::Zip, zip), (Format::Bmp, bmp)];
        let user: Vec<user::Template> = [user::example(), include_str!("../../templates/gif.rtpl"), include_str!("../../templates/tga.rtpl")]
            .iter()
            .map(|src| user::compile("t", src).expect("bundled template compiles"))
            .collect();
        for round in 0..400 {
            for (fmt, head) in &seeds {
                let mut v = head.clone();
                let extra = (rnd() % 600) as usize;
                v.extend((0..extra).map(|_| rnd() as u8));
                // Damage some bytes, including the header: huge counts and offsets live there
                for _ in 0..(rnd() % 12) {
                    let i = (rnd() as usize) % v.len();
                    v[i] = match rnd() % 4 {
                        0 => 0xFF,
                        1 => 0,
                        _ => rnd() as u8,
                    };
                }
                if round % 7 == 0 {
                    let cut = (rnd() as usize) % v.len();
                    v.truncate(cut.max(1));
                }
                let _ = Format::detect(&mut v);
                let _ = parse(*fmt, &mut v);
                for t in &user {
                    let _ = user::run(t, &mut v);
                }
            }
        }
    }

    #[test]
    fn signed_and_order() {
        let mut v: Vec<u8> = vec![0xFE, 0xFF, 0x12, 0x34];
        let mut p = P::new(&mut v);
        assert_eq!(p.int("x", 0, 2).1, -2);
        p.be = true;
        assert_eq!(p.num("y", 2, 2).1, 0x1234);
        assert!(p.num("z", 3, 2).0.bad);
    }
}

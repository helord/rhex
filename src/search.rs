//! 찾기·바꾸기: 검색 패턴 만들기와 조각 단위(프레임마다 일부씩) 검색.

use crate::buffer::PieceTable;
use crate::encoding::{CharTable, Encoding};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Hex,
    Int,
    Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEnc {
    /// 보기에서 선택한 8비트 인코딩
    Current,
    Utf16Le,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntWidth {
    W8,
    W16,
    W24,
    W32,
    W64,
    Any,
}

impl IntWidth {
    pub const ALL: [IntWidth; 6] = [IntWidth::W8, IntWidth::W16, IntWidth::W24, IntWidth::W32, IntWidth::W64, IntWidth::Any];
    pub fn label(self) -> &'static str {
        match self {
            IntWidth::W8 => t!("8비트", "8-bit"),
            IntWidth::W16 => t!("16비트", "16-bit"),
            IntWidth::W24 => t!("24비트", "24-bit"),
            IntWidth::W32 => t!("32비트", "32-bit"),
            IntWidth::W64 => t!("64비트", "64-bit"),
            IntWidth::Any => t!("모두", "All"),
        }
    }
    fn bytes(self) -> Option<usize> {
        match self {
            IntWidth::W8 => Some(1),
            IntWidth::W16 => Some(2),
            IntWidth::W24 => Some(3),
            IntWidth::W32 => Some(4),
            IntWidth::W64 => Some(8),
            IntWidth::Any => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatType {
    Single,
    Double,
    Real48,
    Extended,
}

impl FloatType {
    pub const ALL: [FloatType; 4] = [FloatType::Single, FloatType::Double, FloatType::Real48, FloatType::Extended];
    pub fn label(self) -> &'static str {
        match self {
            FloatType::Single => t!("Single (float32), 4바이트", "Single (float32), 4 bytes"),
            FloatType::Double => t!("Double (float64), 8바이트", "Double (float64), 8 bytes"),
            FloatType::Real48 => t!("Real, 6바이트", "Real, 6 bytes"),
            FloatType::Extended => t!("Extended (float80), 10바이트", "Extended (float80), 10 bytes"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Params {
    pub kind: Kind,
    pub text_enc: TextEnc,
    pub case_sensitive: bool,
    pub int_width: IntWidth,
    pub big_endian: bool,
    pub float_type: FloatType,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            kind: Kind::Text,
            text_enc: TextEnc::Current,
            case_sensitive: false,
            int_width: IntWidth::W32,
            big_endian: false,
            float_type: FloatType::Double,
        }
    }
}

/// 위치마다 허용되는 바이트 집합(대소문자 무시 등).
#[derive(Clone, Debug)]
pub struct Pattern {
    classes: Vec<[u64; 4]>,
}

impl Pattern {
    pub fn exact(bytes: &[u8]) -> Self {
        Self {
            classes: bytes
                .iter()
                .map(|&b| {
                    let mut c = [0u64; 4];
                    c[(b >> 6) as usize] |= 1 << (b & 63);
                    c
                })
                .collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.classes.len()
    }

    fn add(&mut self, pos: usize, b: u8) {
        self.classes[pos][(b >> 6) as usize] |= 1 << (b & 63);
    }

    #[inline]
    fn matches_at(&self, data: &[u8]) -> bool {
        self.classes.iter().zip(data).all(|(c, &b)| c[(b >> 6) as usize] & (1 << (b & 63)) != 0)
    }
}

/// 정수 문자열 해석: 10진수(+/- 허용) 또는 0x 16진수.
pub fn parse_int(s: &str) -> Result<i128, String> {
    let t = s.trim().replace('_', "");
    let (neg, body) = if let Some(r) = t.strip_prefix('-') {
        (true, r.trim())
    } else if let Some(r) = t.strip_prefix('+') {
        (false, r.trim())
    } else {
        (false, t.as_str())
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")).or_else(|| body.strip_prefix('$')) {
        i128::from_str_radix(h, 16)
    } else {
        body.parse::<i128>()
    }
    .map_err(|_| t!("올바른 정수가 아닙니다.", "Not a valid integer.").to_string())?;
    Ok(if neg { -v } else { v })
}

/// 정수를 지정 바이트 폭의 2의 보수로. 범위를 넘으면 None.
pub fn encode_int(v: i128, bytes: usize, big_endian: bool) -> Option<Vec<u8>> {
    let bits = bytes as u32 * 8;
    let min = -(1i128 << (bits - 1));
    let max_u = (1i128 << bits) - 1;
    if v < min || v > max_u {
        return None;
    }
    let u = (v as u128) & (max_u as u128);
    let mut out: Vec<u8> = (0..bytes).map(|i| (u >> (8 * i)) as u8).collect();
    if big_endian {
        out.reverse();
    }
    Some(out)
}

/// Turbo Pascal Real48 (6바이트).
pub fn f64_to_real48(v: f64) -> Option<[u8; 6]> {
    if v == 0.0 {
        return Some([0; 6]);
    }
    if !v.is_finite() {
        return None;
    }
    let bits = v.to_bits();
    let sign = (bits >> 63) as u8;
    let exp = ((bits >> 52) & 0x7FF) as i32 - 1023; // |v| = 1.f * 2^exp (정규화 수 가정)
    let frac = bits & ((1u64 << 52) - 1);
    let e = exp + 129;
    if !(1..=255).contains(&e) {
        return None;
    }
    let m = frac >> (52 - 39); // 39비트 가수
    let mut out = [0u8; 6];
    out[0] = e as u8;
    for i in 0..5 {
        out[1 + i] = (m >> (8 * i)) as u8;
    }
    out[5] = (out[5] & 0x7F) | (sign << 7);
    Some(out)
}

pub fn real48_to_f64(b: &[u8; 6]) -> f64 {
    if b[0] == 0 {
        return 0.0;
    }
    let mut m: u64 = 0;
    for i in 0..5 {
        m |= (b[1 + i] as u64) << (8 * i);
    }
    let sign = m >> 39 & 1;
    m &= (1u64 << 39) - 1;
    let v = (1.0 + m as f64 / (1u64 << 39) as f64) * 2f64.powi(b[0] as i32 - 129);
    if sign == 1 { -v } else { v }
}

/// x87 80비트 확장 정밀도.
pub fn f64_to_ext80(v: f64) -> [u8; 10] {
    let bits = v.to_bits();
    let sign = (bits >> 63) as u16;
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (e, m) = if exp == 0 && frac == 0 {
        (0u16, 0u64)
    } else if exp == 0x7FF {
        (0x7FFF, (1u64 << 63) | (frac << 11))
    } else if exp == 0 {
        // 비정규화 수: 정규화해서 넣는다
        let lz = frac.leading_zeros() - 11; // 52비트 기준 선행 0
        let e = 1 - 1023 - lz as i32 + 16383;
        (e as u16, (frac << (11 + lz + 1)) | (1u64 << 63))
    } else {
        ((exp - 1023 + 16383) as u16, (1u64 << 63) | (frac << 11))
    };
    let mut out = [0u8; 10];
    out[..8].copy_from_slice(&m.to_le_bytes());
    out[8..].copy_from_slice(&((sign << 15) | e).to_le_bytes());
    out
}

pub fn ext80_to_f64(b: &[u8; 10]) -> f64 {
    let m = u64::from_le_bytes(b[..8].try_into().unwrap());
    let se = u16::from_le_bytes([b[8], b[9]]);
    let sign = if se & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = (se & 0x7FFF) as i32;
    if e == 0 && m == 0 {
        return 0.0 * sign;
    }
    if e == 0x7FFF {
        return if m << 1 == 0 { sign * f64::INFINITY } else { f64::NAN };
    }
    sign * (m as f64 / (1u64 << 63) as f64) * 2f64.powi(e - 16383)
}

fn float_bytes(v: f64, t: FloatType, big_endian: bool) -> Result<Vec<u8>, String> {
    let mut b = match t {
        FloatType::Single => (v as f32).to_le_bytes().to_vec(),
        FloatType::Double => v.to_le_bytes().to_vec(),
        FloatType::Real48 => f64_to_real48(v).ok_or(t!("Real48 범위를 벗어났습니다.", "Out of Real48 range."))?.to_vec(),
        FloatType::Extended => f64_to_ext80(v).to_vec(),
    };
    if big_endian {
        b.reverse();
    }
    Ok(b)
}

fn text_bytes(s: &str, p: &Params, table: &CharTable, enc: Encoding) -> Result<Vec<u8>, String> {
    match p.text_enc {
        TextEnc::Utf16Le => Ok(s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()),
        TextEnc::Current => s
            .chars()
            .map(|c| {
                table
                    .encode(c)
                    .or_else(|| (enc != Encoding::Ebcdic && (c as u32) < 0x80).then_some(c as u8))
                    .ok_or_else(|| tf!("'{c}' 문자는 선택한 인코딩으로 나타낼 수 없습니다.", "The character '{c}' cannot be represented in the selected encoding."))
            })
            .collect(),
    }
}

/// 검색어를 패턴(여러 개일 수 있음)으로.
pub fn build_patterns(input: &str, p: &Params, table: &CharTable, enc: Encoding) -> Result<Vec<Pattern>, String> {
    if input.is_empty() {
        return Err(t!("검색할 내용을 입력하세요.", "Enter something to search for.").into());
    }
    match p.kind {
        Kind::Hex => crate::document::parse_hex(input)
            .map(|b| vec![Pattern::exact(&b)])
            .ok_or_else(|| t!("올바른 16진수가 아닙니다 (짝수 개의 16진 숫자).", "Not valid hex (an even number of hex digits).").into()),
        Kind::Text => {
            let bytes = text_bytes(input, p, table, enc)?;
            let mut pat = Pattern::exact(&bytes);
            if !p.case_sensitive {
                match p.text_enc {
                    TextEnc::Current => {
                        for (i, c) in input.chars().enumerate() {
                            for alt in c.to_lowercase().chain(c.to_uppercase()) {
                                if let Some(b) = table.encode(alt).or_else(|| (enc != Encoding::Ebcdic && (alt as u32) < 0x80).then_some(alt as u8)) {
                                    pat.add(i, b);
                                }
                            }
                        }
                    }
                    TextEnc::Utf16Le => {
                        let mut i = 0;
                        for c in input.chars() {
                            let n = c.len_utf16();
                            if n == 1 {
                                for alt in c.to_lowercase().chain(c.to_uppercase()) {
                                    if alt.len_utf16() == 1 {
                                        let mut buf = [0u16; 1];
                                        alt.encode_utf16(&mut buf);
                                        let [lo, hi] = buf[0].to_le_bytes();
                                        pat.add(i, lo);
                                        pat.add(i + 1, hi);
                                    }
                                }
                            }
                            i += 2 * n;
                        }
                    }
                }
            }
            Ok(vec![pat])
        }
        Kind::Int => {
            let v = parse_int(input)?;
            match p.int_width.bytes() {
                Some(n) => encode_int(v, n, p.big_endian)
                    .map(|b| vec![Pattern::exact(&b)])
                    .ok_or_else(|| tf!("값이 {} 범위를 벗어났습니다.", "The value is out of {} range.", p.int_width.label())),
                None => {
                    let pats: Vec<Pattern> = [1, 2, 3, 4, 8]
                        .iter()
                        .filter_map(|&n| encode_int(v, n, p.big_endian))
                        .map(|b| Pattern::exact(&b))
                        .collect();
                    if pats.is_empty() { Err(t!("값이 64비트 범위를 벗어났습니다.", "The value is out of 64-bit range.").into()) } else { Ok(pats) }
                }
            }
        }
        Kind::Float => {
            let v: f64 = input.trim().replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            Ok(vec![Pattern::exact(&float_bytes(v, p.float_type, p.big_endian)?)])
        }
    }
}

/// 바꿀 값을 바이트로. 정수 "모두"는 검색에서 찾은 길이에 맞춘다.
pub fn build_replacement(input: &str, p: &Params, table: &CharTable, enc: Encoding, found_len: usize) -> Result<Vec<u8>, String> {
    match p.kind {
        Kind::Hex => {
            if input.trim().is_empty() {
                return Ok(Vec::new());
            }
            crate::document::parse_hex(input).ok_or_else(|| t!("바꿀 값이 올바른 16진수가 아닙니다.", "The replacement is not valid hex.").into())
        }
        Kind::Text => text_bytes(input, p, table, enc),
        Kind::Int => {
            let v = parse_int(input)?;
            let n = p.int_width.bytes().unwrap_or(found_len);
            encode_int(v, n, p.big_endian).ok_or_else(|| t!("바꿀 값이 범위를 벗어났습니다.", "The replacement is out of range.").into())
        }
        Kind::Float => {
            let v: f64 = input.trim().replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            float_bytes(v, p.float_type, p.big_endian)
        }
    }
}

const CHUNK: u64 = 4 << 20;

/// 프레임마다 조금씩 진행하는 검색 작업.
pub struct SearchJob {
    pats: Vec<Pattern>,
    max_len: usize,
    pub pos: u64,
    pub start: u64,
    pub forward: bool,
    /// 모두 찾기: 결과를 모으고 끝까지 진행
    pub collect: bool,
    pub results: Vec<(u64, usize)>,
    pub done: bool,
    pub found: Option<(u64, usize)>,
    pub limit: usize,
}

impl SearchJob {
    pub fn new(pats: Vec<Pattern>, start: u64, forward: bool, collect: bool) -> Self {
        let max_len = pats.iter().map(|p| p.len()).max().unwrap_or(1);
        Self { pats, max_len, pos: start, start, forward, collect, results: Vec::new(), done: false, found: None, limit: 1_000_000 }
    }

    fn match_at(&self, data: &[u8]) -> Option<usize> {
        self.pats.iter().filter(|p| p.len() <= data.len() && p.matches_at(data)).map(|p| p.len()).max()
    }

    /// 진행률(0..1)
    pub fn progress(&self, len: u64) -> f32 {
        if len == 0 {
            return 1.0;
        }
        if self.forward {
            ((self.pos.saturating_sub(self.start)) as f64 / (len.saturating_sub(self.start)).max(1) as f64) as f32
        } else {
            ((self.start - self.pos.min(self.start)) as f64 / self.start.max(1) as f64) as f32
        }
    }

    /// 최대 `budget`바이트를 검사한다.
    pub fn step(&mut self, buf: &mut PieceTable, budget: u64) {
        let len = buf.len();
        let mut spent = 0u64;
        while !self.done && spent < budget {
            if self.forward {
                // 읽을 수 없는 구간(프로세스 메모리의 빈 곳)은 건너뛴다
                match buf.next_data(self.pos) {
                    Some(p) => self.pos = p,
                    None => {
                        self.pos = len;
                        self.done = true;
                        break;
                    }
                }
                let n = CHUNK.min(len - self.pos);
                let read_len = (n + self.max_len as u64 - 1).min(len - self.pos);
                let Ok(data) = buf.read_vec(self.pos, read_len) else {
                    self.done = true;
                    break;
                };
                let mut i = 0usize;
                while (i as u64) < n {
                    if let Some(m) = self.match_at(&data[i..]) {
                        let off = self.pos + i as u64;
                        if self.collect {
                            self.results.push((off, m));
                            if self.results.len() >= self.limit {
                                self.done = true;
                                return;
                            }
                            i += m;
                            continue;
                        } else {
                            self.found = Some((off, m));
                            self.done = true;
                            return;
                        }
                    }
                    i += 1;
                }
                self.pos += i as u64;
                spent += n;
            } else {
                match buf.prev_data_end(self.pos) {
                    Some(p) if p > 0 => self.pos = p,
                    _ => {
                        self.pos = 0;
                        self.done = true;
                        break;
                    }
                }
                let s = self.pos.saturating_sub(CHUNK);
                let read_end = (self.pos + self.max_len as u64 - 1).min(len);
                let Ok(data) = buf.read_vec(s, read_end - s) else {
                    self.done = true;
                    break;
                };
                let count = (self.pos - s) as usize;
                for i in (0..count).rev() {
                    if let Some(m) = self.match_at(&data[i..]) {
                        self.found = Some((s + i as u64, m));
                        self.done = true;
                        return;
                    }
                }
                spent += self.pos - s;
                self.pos = s;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_encoding() {
        assert_eq!(encode_int(-1, 2, false), Some(vec![0xFF, 0xFF]));
        assert_eq!(encode_int(0x1234, 2, true), Some(vec![0x12, 0x34]));
        assert_eq!(encode_int(0x123456, 3, false), Some(vec![0x56, 0x34, 0x12]));
        assert_eq!(encode_int(256, 1, false), None);
        assert_eq!(encode_int(-129, 1, false), None);
        assert_eq!(encode_int(255, 1, false), Some(vec![0xFF]));
        assert_eq!(parse_int("0x1F").unwrap(), 31);
        assert_eq!(parse_int("-5").unwrap(), -5);
    }

    #[test]
    fn real_and_extended_roundtrip() {
        for v in [1.0, -2.5, 3.141592653589793, 1e10, -1e-10, 0.0] {
            let r = f64_to_real48(v).unwrap();
            assert!((real48_to_f64(&r) - v).abs() <= v.abs() * 1e-11, "real48 {v}");
            let e = f64_to_ext80(v);
            assert_eq!(ext80_to_f64(&e), v, "ext {v}");
        }
        // 1.0 = 3F FF 80 00 00 00 00 00 00 00 (빅 엔디언 표기)
        assert_eq!(f64_to_ext80(1.0), [0, 0, 0, 0, 0, 0, 0, 0x80, 0xFF, 0x3F]);
        // Real48 1.0 = 81 00 00 00 00 00
        assert_eq!(f64_to_real48(1.0).unwrap(), [0x81, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn case_insensitive_text() {
        let t = CharTable::new(Encoding::Ansi);
        let p = Params { case_sensitive: false, ..Default::default() };
        let pats = build_patterns("Ab", &p, &t, Encoding::Ansi).unwrap();
        assert!(pats[0].matches_at(b"aB"));
        assert!(pats[0].matches_at(b"AB"));
        assert!(!pats[0].matches_at(b"AC"));
        let p16 = Params { text_enc: TextEnc::Utf16Le, ..p };
        let pats = build_patterns("a", &p16, &t, Encoding::Ansi).unwrap();
        assert!(pats[0].matches_at(&[b'A', 0]));
    }
}

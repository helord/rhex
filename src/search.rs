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
    /// UTF-16 case-insensitive: the code units allowed at each 2-byte position. The byte
    /// classes alone would also let the low byte of one variant pair with the high byte of
    /// another (a false match), so each unit is checked as a whole.
    units: Option<Vec<Vec<u16>>>,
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
            units: None,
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
            && self.units.as_ref().is_none_or(|units| {
                units.iter().enumerate().all(|(k, alts)| {
                    let u = u16::from_le_bytes([data[2 * k], data[2 * k + 1]]);
                    alts.contains(&u)
                })
            })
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

/// The other-case forms of `c` that are a single character (ß → "SS" is not a byte-for-byte
/// variant and must not be used: it would let 'S' match where ß is).
fn case_variants(c: char) -> impl Iterator<Item = char> {
    fn one(mut it: impl Iterator<Item = char>) -> Option<char> {
        let first = it.next()?;
        it.next().is_none().then_some(first)
    }
    one(c.to_lowercase()).into_iter().chain(one(c.to_uppercase()))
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
                            for alt in case_variants(c) {
                                if let Some(b) = table.encode(alt).or_else(|| (enc != Encoding::Ebcdic && (alt as u32) < 0x80).then_some(alt as u8)) {
                                    pat.add(i, b);
                                }
                            }
                        }
                    }
                    TextEnc::Utf16Le => {
                        let mut i = 0;
                        let mut units: Vec<Vec<u16>> = Vec::new();
                        for c in input.chars() {
                            let mut buf = [0u16; 2];
                            let own = c.encode_utf16(&mut buf).to_vec();
                            let mut alts = vec![own[0]];
                            if own.len() == 1 {
                                for alt in case_variants(c) {
                                    if alt.len_utf16() == 1 {
                                        let mut b = [0u16; 1];
                                        alt.encode_utf16(&mut b);
                                        let [lo, hi] = b[0].to_le_bytes();
                                        pat.add(i, lo);
                                        pat.add(i + 1, hi);
                                        alts.push(b[0]);
                                    }
                                }
                            }
                            units.push(alts);
                            for &u in &own[1..] {
                                units.push(vec![u]);
                            }
                            i += 2 * own.len();
                        }
                        pat.units = Some(units);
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

/// Bytes read per step. Tests use a tiny chunk so that matches cross chunk edges often.
const CHUNK: u64 = if cfg!(test) { 37 } else { 4 << 20 };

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
                // 한 번에 읽는 범위는 읽을 수 있는 구간 안으로 (빈 곳은 0으로 읽혀 가짜 일치가 생긴다)
                let lim = buf.data_span(self.pos, false).1.max(self.pos + 1).min(len);
                let n = CHUNK.min(lim - self.pos);
                let read_len = (n + self.max_len as u64 - 1).min(lim - self.pos);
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
                let (lo, hi) = buf.data_span(self.pos, true);
                let s = self.pos.saturating_sub(CHUNK).max(lo.min(self.pos - 1));
                let read_end = (self.pos + self.max_len as u64 - 1).min(hi.max(self.pos)).min(len);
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

    /// 프로세스 메모리처럼 빈 곳이 있는 소스: 빈 곳은 0으로 읽히지만 검색에 걸리면 안 된다.
    struct Holes;
    impl crate::source::DataSource for Holes {
        fn len(&self) -> u64 {
            64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            for (k, b) in buf.iter_mut().enumerate() {
                let o = offset + k as u64;
                *b = if (16..32).contains(&o) || (48..64).contains(&o) { 0xAA } else { 0 };
            }
            Ok(buf.len())
        }
        fn data_ranges(&self) -> Option<&[(u64, u64)]> {
            Some(&[(16, 32), (48, 64)])
        }
    }

    #[test]
    fn search_skips_unreadable_holes() {
        let mut t = PieceTable::new(Box::new(Holes));
        // 00 00은 빈 곳에만 있다
        let mut j = SearchJob::new(vec![Pattern::exact(&[0, 0])], 0, true, true);
        j.step(&mut t, u64::MAX);
        assert!(j.results.is_empty(), "{:?}", j.results);
        let mut j = SearchJob::new(vec![Pattern::exact(&[0, 0])], 64, false, false);
        j.step(&mut t, u64::MAX);
        assert_eq!(j.found, None);
        // AA AA는 두 구간 모두에서 찾는다 (구간 끝을 넘는 일치는 없다)
        let mut j = SearchJob::new(vec![Pattern::exact(&[0xAA, 0xAA])], 0, true, true);
        j.step(&mut t, u64::MAX);
        assert_eq!(j.results.len(), 16);
        assert_eq!(j.results.first(), Some(&(16, 2)));
        assert_eq!(j.results.last(), Some(&(62, 2)));
        let mut j = SearchJob::new(vec![Pattern::exact(&[0xAA, 0xAA])], 64, false, false);
        j.step(&mut t, u64::MAX);
        assert_eq!(j.found, Some((62, 2)));
        let mut j = SearchJob::new(vec![Pattern::exact(&[0xAA, 0xAA])], 48, false, false);
        j.step(&mut t, u64::MAX);
        assert_eq!(j.found, Some((30, 2)));
    }

    fn table_of(data: &[u8]) -> PieceTable {
        struct Mem(Vec<u8>);
        impl crate::source::DataSource for Mem {
            fn len(&self) -> u64 {
                self.0.len() as u64
            }
            fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
                let o = (offset as usize).min(self.0.len());
                let n = buf.len().min(self.0.len() - o);
                buf[..n].copy_from_slice(&self.0[o..o + n]);
                Ok(n)
            }
        }
        PieceTable::new(Box::new(Mem(data.to_vec())))
    }

    fn run(j: &mut SearchJob, t: &mut PieceTable) {
        // Small budgets: the job stops and resumes many times, like it does across frames
        while !j.done {
            j.step(t, 50);
        }
    }

    /// Forward, backward and find-all against a plain scan, on data full of near-matches, with
    /// several patterns of different lengths, a tiny read chunk (matches cross chunk edges) and
    /// edits in the table (matches cross piece edges).
    #[test]
    fn search_matches_plain_scan() {
        let mut seed = 0xACE1u64;
        let mut rnd = move |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m.max(1)
        };
        for _ in 0..300 {
            let n = rnd(400) as usize;
            let mut data: Vec<u8> = (0..n).map(|_| b"ABab"[rnd(4) as usize]).collect();
            let mut t = table_of(&data);
            // A few edits so the data is spread over pieces
            for _ in 0..rnd(6) {
                let len = data.len() as u64;
                let off = rnd(len + 1);
                let del = rnd(3).min(len - off);
                let ins: Vec<u8> = (0..rnd(4)).map(|_| b"ABab"[rnd(4) as usize]).collect();
                t.replace(off, del, &ins, 0, 0);
                data.splice(off as usize..(off + del) as usize, ins);
            }
            let pats: Vec<Pattern> = (0..1 + rnd(3)).map(|_| Pattern::exact(&(0..1 + rnd(5)).map(|_| b"ABab"[rnd(4) as usize]).collect::<Vec<u8>>())).collect();
            let at = |i: usize| pats.iter().filter(|p| i + p.len() <= data.len() && p.matches_at(&data[i..])).map(|p| p.len()).max();
            let len = data.len() as u64;
            let start = rnd(len + 1);
            // Forward: first match starting at or after `start`
            let want = (start as usize..data.len()).find_map(|i| at(i).map(|m| (i as u64, m)));
            let mut j = SearchJob::new(pats.clone(), start, true, false);
            run(&mut j, &mut t);
            assert_eq!(j.found, want, "forward from {start} in {:?}", String::from_utf8_lossy(&data));
            // Backward: last match starting before `start`
            let want = (0..start as usize).rev().find_map(|i| at(i).map(|m| (i as u64, m)));
            let mut j = SearchJob::new(pats.clone(), start, false, false);
            run(&mut j, &mut t);
            assert_eq!(j.found, want, "backward from {start} in {:?}", String::from_utf8_lossy(&data));
            // Find all: non-overlapping, left to right from `start`
            let mut want = Vec::new();
            let mut i = start as usize;
            while i < data.len() {
                match at(i) {
                    Some(m) => {
                        want.push((i as u64, m));
                        i += m;
                    }
                    None => i += 1,
                }
            }
            let mut j = SearchJob::new(pats.clone(), start, true, true);
            run(&mut j, &mut t);
            assert_eq!(j.results, want, "find all from {start}");
        }
    }

    /// Case-insensitive text: real other-case forms only, never a mix of two characters' bytes.
    #[test]
    fn case_insensitive_has_no_false_matches() {
        let table = CharTable::new(Encoding::Ansi);
        let p = Params { case_sensitive: false, ..Default::default() };
        let find = |pats: &[Pattern], data: &[u8]| {
            let mut t = table_of(data);
            let mut j = SearchJob::new(pats.to_vec(), 0, true, true);
            run(&mut j, &mut t);
            j.results.iter().map(|r| r.0).collect::<Vec<_>>()
        };
        // 8-bit: "straße" must not match "strasse"-like bytes where ß is, nor "STRASE"
        let pats = build_patterns("straße", &p, &table, Encoding::Ansi).unwrap();
        assert_eq!(find(&pats, b"xxSTRA\xDFExxstraSexx"), vec![2]);
        let pats = build_patterns("é", &p, &table, Encoding::Ansi).unwrap();
        assert_eq!(find(&pats, b"e\xE9\xC9E"), vec![1, 2]);
        // UTF-16: Kelvin sign K (U+212A) lowercases to 'k'; its bytes must not pair with others
        let u16 = Params { text_enc: TextEnc::Utf16Le, ..p.clone() };
        let pats = build_patterns("\u{212A}", &u16, &table, Encoding::Ansi).unwrap();
        let data: Vec<u8> = ["\u{212A}", "k", "\u{216B}", "*"].iter().flat_map(|s| s.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(find(&pats, &data), vec![0, 2], "Kelvin sign and k, not U+216B or '*'");
        let pats = build_patterns("Ab", &u16, &table, Encoding::Ansi).unwrap();
        let data: Vec<u8> = "aB AB ab A\u{100}".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(find(&pats, &data), vec![0, 6, 12]);
    }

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

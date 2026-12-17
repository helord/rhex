//! 데이터 변환기: 캐럿 위치의 바이트를 여러 데이터 형식으로 해석하고, 입력한 값을 다시 바이트로 바꾼다.

use crate::encoding::CharTable;
use crate::search::{encode_int, parse_int};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Binary,
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int24,
    UInt24,
    Int32,
    UInt32,
    Int64,
    UInt64,
    Leb128,
    ULeb128,
    AnsiChar,
    WideChar,
    Utf8,
    Single,
    Double,
    Real48,
    Extended,
    OleTime,
    FileTime,
    DosDate,
    DosTime,
    DosDateTime,
    TimeT32,
    TimeT64,
    Guid,
    Dis16,
    Dis32,
    Dis64,
}

impl Ty {
    pub const ALL: [Ty; 31] = [
        Ty::Binary, Ty::Int8, Ty::UInt8, Ty::Int16, Ty::UInt16, Ty::Int24, Ty::UInt24, Ty::Int32, Ty::UInt32, Ty::Int64, Ty::UInt64,
        Ty::Leb128, Ty::ULeb128, Ty::AnsiChar, Ty::WideChar, Ty::Utf8, Ty::Single, Ty::Double, Ty::Real48, Ty::Extended, Ty::OleTime, Ty::FileTime, Ty::DosDate,
        Ty::DosTime, Ty::DosDateTime, Ty::TimeT32, Ty::TimeT64, Ty::Guid, Ty::Dis16, Ty::Dis32, Ty::Dis64,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Ty::Binary => "Binary (8 bit)",
            Ty::Int8 => "Int8",
            Ty::UInt8 => "UInt8",
            Ty::Int16 => "Int16",
            Ty::UInt16 => "UInt16",
            Ty::Int24 => "Int24",
            Ty::UInt24 => "UInt24",
            Ty::Int32 => "Int32",
            Ty::UInt32 => "UInt32",
            Ty::Int64 => "Int64",
            Ty::UInt64 => "UInt64",
            Ty::Leb128 => "LEB128",
            Ty::ULeb128 => "ULEB128",
            Ty::AnsiChar => "AnsiChar / char8_t",
            Ty::WideChar => "WideChar / char16_t",
            Ty::Utf8 => "UTF-8 code point",
            Ty::Single => "Single (float32)",
            Ty::Double => "Double (float64)",
            Ty::Real48 => "Real48",
            Ty::Extended => "Extended (float80)",
            Ty::OleTime => "OLETIME",
            Ty::FileTime => "FILETIME",
            Ty::DosDate => "DOS date",
            Ty::DosTime => "DOS time",
            Ty::DosDateTime => "DOS time & date",
            Ty::TimeT32 => "time_t (32 bit)",
            Ty::TimeT64 => "time_t (64 bit)",
            Ty::Guid => "GUID",
            Ty::Dis16 => "Disassembly (x86-16)",
            Ty::Dis32 => "Disassembly (x86-32)",
            Ty::Dis64 => "Disassembly (x86-64)",
        }
    }

    /// 고정 폭(바이트). 가변 폭이면 None.
    pub fn width(self) -> Option<usize> {
        Some(match self {
            Ty::Binary | Ty::Int8 | Ty::UInt8 | Ty::AnsiChar => 1,
            Ty::Int16 | Ty::UInt16 | Ty::WideChar | Ty::DosDate | Ty::DosTime => 2,
            Ty::Int24 | Ty::UInt24 => 3,
            Ty::Int32 | Ty::UInt32 | Ty::Single | Ty::DosDateTime | Ty::TimeT32 => 4,
            Ty::Int64 | Ty::UInt64 | Ty::Double | Ty::OleTime | Ty::FileTime | Ty::TimeT64 => 8,
            Ty::Real48 => 6,
            Ty::Extended => 10,
            Ty::Guid => 16,
            _ => return None,
        })
    }

    pub fn is_int(self) -> bool {
        matches!(self, Ty::Int8 | Ty::UInt8 | Ty::Int16 | Ty::UInt16 | Ty::Int24 | Ty::UInt24 | Ty::Int32 | Ty::UInt32 | Ty::Int64 | Ty::UInt64)
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Ty::Int8 | Ty::Int16 | Ty::Int24 | Ty::Int32 | Ty::Int64 | Ty::Leb128)
    }

    pub fn read_only(self) -> bool {
        matches!(self, Ty::Dis16 | Ty::Dis32 | Ty::Dis64)
    }

    /// 바이트 순서 설정이 적용되는지(UTF-8, 디스어셈블리 등은 순서가 하나뿐).
    fn has_byte_order(self) -> bool {
        !matches!(self, Ty::Binary | Ty::Int8 | Ty::UInt8 | Ty::AnsiChar | Ty::Utf8 | Ty::Leb128 | Ty::ULeb128 | Ty::Dis16 | Ty::Dis32 | Ty::Dis64)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub big_endian: bool,
    pub ints_hex: bool,
}

fn ordered(bytes: &[u8], n: usize, o: Opts) -> Option<Vec<u8>> {
    let mut v = bytes.get(..n)?.to_vec();
    if o.big_endian {
        v.reverse();
    }
    Some(v)
}

fn le_u(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64)
}

fn sign_extend(v: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((v << shift) as i64) >> shift
}

// ── 날짜 계산 (그레고리력, Howard Hinnant 알고리즘)

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 유닉스 시각(초) → "YYYY-MM-DD HH:MM:SS"
fn fmt_unix(secs: i64, frac: Option<u32>) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let base = format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60);
    match frac {
        Some(f) if f > 0 => format!("{base}.{f:07}"),
        _ => base,
    }
}

/// "YYYY-MM-DD[ HH:MM[:SS[.fffffff]]]" → (유닉스 초, 100ns 단위 나머지)
fn parse_datetime(s: &str) -> Result<(i64, u32), String> {
    let err = || t!("날짜 형식: YYYY-MM-DD HH:MM:SS", "Date format: YYYY-MM-DD HH:MM:SS").to_string();
    let s = s.trim();
    let (date, time) = match s.split_once([' ', 'T']) {
        Some((a, b)) => (a, b.trim()),
        None => (s, ""),
    };
    let dp: Vec<&str> = date.split(['-', '.', '/']).collect();
    if dp.len() != 3 {
        return Err(err());
    }
    let y: i64 = dp[0].parse().map_err(|_| err())?;
    let m: i64 = dp[1].parse().map_err(|_| err())?;
    let d: i64 = dp[2].parse().map_err(|_| err())?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(err());
    }
    let (mut hh, mut mm, mut ss, mut frac) = (0i64, 0i64, 0i64, 0u32);
    if !time.is_empty() {
        let (hms, f) = match time.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (time, None),
        };
        let tp: Vec<&str> = hms.split(':').collect();
        hh = tp.first().ok_or_else(err)?.parse().map_err(|_| err())?;
        mm = tp.get(1).map(|x| x.parse()).transpose().map_err(|_| err())?.unwrap_or(0);
        ss = tp.get(2).map(|x| x.parse()).transpose().map_err(|_| err())?.unwrap_or(0);
        if let Some(f) = f {
            let mut f = f.to_string();
            f.truncate(7);
            while f.len() < 7 {
                f.push('0');
            }
            frac = f.parse().map_err(|_| err())?;
        }
        if hh > 23 || mm > 59 || ss > 59 {
            return Err(err());
        }
    }
    Ok((days_from_civil(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss, frac))
}

const FILETIME_EPOCH_DIFF: i64 = 11_644_473_600; // 1601-01-01 → 1970-01-01 초
const OLE_EPOCH_DAYS: i64 = -25569; // 1899-12-30 (유닉스 일 기준)

fn disasm(bytes: &[u8], bitness: u32, ip: u64) -> Result<(String, usize), String> {
    use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
    let mut dec = Decoder::with_ip(bitness, bytes, ip, DecoderOptions::NONE);
    let ins = dec.decode();
    if ins.is_invalid() {
        return Err(t!("잘못된 명령어", "invalid instruction").into());
    }
    let mut s = String::new();
    let mut f = IntelFormatter::new();
    f.options_mut().set_uppercase_hex(true);
    f.format(&ins, &mut s);
    Ok((s, ins.len()))
}

fn utf8_decode(bytes: &[u8]) -> Result<(char, usize), String> {
    let b0 = *bytes.first().ok_or(t!("데이터 없음", "no data"))?;
    let n = match b0 {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        0x80..=0xBF => return Err(t!("UTF-8 연속 바이트로 시작함", "starts with a UTF-8 continuation byte").into()),
        _ => return Err(t!("잘못된 UTF-8 시작 바이트", "invalid UTF-8 lead byte").into()),
    };
    if bytes.len() < n {
        return Err(t!("UTF-8 시퀀스가 잘림", "truncated UTF-8 sequence").into());
    }
    match std::str::from_utf8(&bytes[..n]) {
        Ok(s) => Ok((s.chars().next().unwrap(), n)),
        Err(_) => Err(t!("잘못된 UTF-8 연속 바이트", "invalid UTF-8 continuation byte").into()),
    }
}

fn leb128(bytes: &[u8], signed: bool) -> Result<(i128, usize), String> {
    let mut result: i128 = 0;
    let mut shift = 0u32;
    for (i, &b) in bytes.iter().enumerate().take(10) {
        result |= ((b & 0x7F) as i128) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            if signed && shift < 128 && (b & 0x40) != 0 {
                result |= -1i128 << shift;
            }
            return Ok((result, i + 1));
        }
    }
    Err(t!("LEB128 시퀀스가 끝나지 않음", "unterminated LEB128 sequence").into())
}

fn leb128_encode(v: i128, signed: bool) -> Result<Vec<u8>, String> {
    if !signed && v < 0 {
        return Err(t!("ULEB128은 음수를 나타낼 수 없습니다.", "ULEB128 cannot be negative.").into());
    }
    if v > u64::MAX as i128 || v < i64::MIN as i128 {
        return Err(t!("64비트 범위를 벗어났습니다.", "Out of 64-bit range.").into());
    }
    let mut out = Vec::new();
    let mut v = v;
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = if signed { (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0) } else { v == 0 };
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            return Ok(out);
        }
    }
}

/// 값을 문자열로. 데이터가 모자라거나 해석할 수 없으면 Err.
pub fn decode(ty: Ty, bytes: &[u8], o: Opts, table: &CharTable, offset: u64) -> Result<String, String> {
    let short = || t!("데이터 부족", "not enough data").to_string();
    let need = |n: usize| ordered(bytes, n, Opts { big_endian: o.big_endian && ty.has_byte_order(), ..o }).ok_or_else(short);
    if ty.is_int() {
        let n = ty.width().unwrap();
        let b = need(n)?;
        let u = le_u(&b);
        let bits = n as u32 * 8;
        return Ok(if o.ints_hex {
            if ty.is_signed() {
                let s = sign_extend(u, bits);
                if s < 0 { format!("-{:X}", s.unsigned_abs()) } else { format!("{s:X}") }
            } else {
                format!("{u:X}")
            }
        } else if ty.is_signed() {
            sign_extend(u, bits).to_string()
        } else {
            u.to_string()
        });
    }
    match ty {
        Ty::Binary => Ok(format!("{:08b}", bytes.first().ok_or_else(short)?)),
        Ty::Leb128 | Ty::ULeb128 => {
            let (v, _) = leb128(bytes, ty == Ty::Leb128)?;
            Ok(if o.ints_hex { if v < 0 { format!("-{:X}", -v) } else { format!("{v:X}") } } else { v.to_string() })
        }
        Ty::AnsiChar => Ok(table.display(*bytes.first().ok_or_else(short)?).to_string()),
        Ty::WideChar => {
            let b = need(2)?;
            let u = le_u(&b) as u32;
            char::from_u32(u).map(|c| c.to_string()).ok_or_else(|| t!("서로게이트 반쪽", "surrogate half").into())
        }
        Ty::Utf8 => {
            let (c, _) = utf8_decode(bytes)?;
            Ok(c.to_string())
        }
        Ty::Single => Ok(fmt_float(f32::from_bits(le_u(&need(4)?) as u32) as f64, true)),
        Ty::Double => Ok(fmt_float(f64::from_bits(le_u(&need(8)?)), false)),
        Ty::Real48 => {
            let b: [u8; 6] = need(6)?.try_into().unwrap();
            Ok(fmt_float(crate::search::real48_to_f64(&b), false))
        }
        Ty::Extended => {
            let b: [u8; 10] = need(10)?.try_into().unwrap();
            Ok(fmt_float(crate::search::ext80_to_f64(&b), false))
        }
        Ty::OleTime => {
            let v = f64::from_bits(le_u(&need(8)?));
            if !v.is_finite() || v.abs() > 3_000_000.0 {
                return Err(t!("범위를 벗어남", "out of range").into());
            }
            // OLE 날짜: 정수부 = 1899-12-30부터 일수, 소수부 = 하루 중 시각(음수일 때도 시각은 절댓값)
            let days = v.trunc() as i64;
            let frac = v.fract().abs();
            let secs = (frac * 86400.0).round() as i64;
            Ok(fmt_unix((days + OLE_EPOCH_DAYS) * 86400 + secs, None))
        }
        Ty::FileTime => {
            let v = le_u(&need(8)?);
            let secs = (v / 10_000_000) as i64 - FILETIME_EPOCH_DIFF;
            Ok(fmt_unix(secs, Some((v % 10_000_000) as u32)))
        }
        Ty::DosDate => {
            let v = le_u(&need(2)?) as u32;
            dos_date_str(v as u16)
        }
        Ty::DosTime => {
            let v = le_u(&need(2)?) as u32;
            dos_time_str(v as u16)
        }
        Ty::DosDateTime => {
            // FAT 형식: 하위 워드 = 시각, 상위 워드 = 날짜
            let b = need(4)?;
            let v = le_u(&b) as u32;
            Ok(format!("{} {}", dos_date_str((v >> 16) as u16)?, dos_time_str(v as u16)?))
        }
        Ty::TimeT32 => Ok(fmt_unix(le_u(&need(4)?) as u32 as i64, None)),
        Ty::TimeT64 => {
            let v = le_u(&need(8)?) as i64;
            if !(-62_135_596_800..=253_402_300_799).contains(&v) {
                return Err(t!("범위를 벗어남", "out of range").into());
            }
            Ok(fmt_unix(v, None))
        }
        Ty::Guid => {
            let b = bytes.get(..16).ok_or_else(short)?;
            // 필드별 바이트 순서: Data1(4) Data2(2) Data3(2) Data4(8, 순서 고정)
            let f = |r: std::ops::Range<usize>| {
                let mut v = b[r].to_vec();
                if !o.big_endian {
                    v.reverse();
                }
                v.iter().map(|x| format!("{x:02X}")).collect::<String>()
            };
            let d4: String = b[8..].iter().map(|x| format!("{x:02X}")).collect();
            Ok(format!("{{{}-{}-{}-{}-{}}}", f(0..4), f(4..6), f(6..8), &d4[..4], &d4[4..]))
        }
        Ty::Dis16 => disasm(bytes, 16, offset).map(|x| x.0),
        Ty::Dis32 => disasm(bytes, 32, offset).map(|x| x.0),
        Ty::Dis64 => disasm(bytes, 64, offset).map(|x| x.0),
        _ => unreachable!(),
    }
}

/// 실수 표시: 아주 크거나 작으면 지수 표기(1.5E+300).
fn fmt_float(v: f64, single: bool) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "+Inf".into() } else { "-Inf".into() };
    }
    let a = v.abs();
    if v == 0.0 || (1e-5..1e15).contains(&a) {
        if single { format!("{}", v as f32) } else { format!("{v}") }
    } else {
        let s = if single { format!("{:e}", v as f32) } else { format!("{v:e}") };
        match s.split_once('e') {
            Some((m, e)) if e.starts_with('-') => format!("{m}E{e}"),
            Some((m, e)) => format!("{m}E+{e}"),
            None => s,
        }
    }
}

fn dos_date_str(v: u16) -> Result<String, String> {
    let d = v & 0x1F;
    let m = (v >> 5) & 0x0F;
    let y = (v >> 9) + 1980;
    if d == 0 || m == 0 || m > 12 {
        return Err(t!("잘못된 DOS 날짜", "invalid DOS date").into());
    }
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}

fn dos_time_str(v: u16) -> Result<String, String> {
    let s = (v & 0x1F) * 2;
    let mi = (v >> 5) & 0x3F;
    let h = v >> 11;
    if h > 23 || mi > 59 || s > 59 {
        return Err(t!("잘못된 DOS 시각", "invalid DOS time").into());
    }
    Ok(format!("{h:02}:{mi:02}:{s:02}"))
}

/// 이 형식이 차지하는 바이트 수(가변 폭 포함). 해석 불가면 None.
pub fn length_at(ty: Ty, bytes: &[u8]) -> Option<usize> {
    match ty {
        Ty::Leb128 | Ty::ULeb128 => leb128(bytes, ty == Ty::Leb128).ok().map(|x| x.1),
        Ty::Utf8 => utf8_decode(bytes).ok().map(|x| x.1),
        Ty::Dis16 => disasm(bytes, 16, 0).ok().map(|x| x.1),
        Ty::Dis32 => disasm(bytes, 32, 0).ok().map(|x| x.1),
        Ty::Dis64 => disasm(bytes, 64, 0).ok().map(|x| x.1),
        _ => ty.width(),
    }
}

fn finish(mut v: Vec<u8>, ty: Ty, o: Opts) -> Vec<u8> {
    if o.big_endian && ty.has_byte_order() {
        v.reverse();
    }
    v
}

/// 입력한 문자열 → 바이트(캐럿 위치에 덮어쓸 내용).
pub fn encode(ty: Ty, text: &str, o: Opts, table: &CharTable) -> Result<Vec<u8>, String> {
    let t = text.trim();
    if ty.is_int() {
        let n = ty.width().unwrap();
        let v = if o.ints_hex {
            let (neg, body) = match t.strip_prefix('-') {
                Some(r) => (true, r),
                None => (false, t.strip_prefix('+').unwrap_or(t)),
            };
            let x = i128::from_str_radix(body.trim_start_matches("0x").trim_start_matches("0X"), 16).map_err(|_| t!("올바른 16진수가 아닙니다.", "Not a valid hex number.").to_string())?;
            if neg { -x } else { x }
        } else {
            parse_int(t)?
        };
        let bits = n as u32 * 8;
        let (lo, hi) = if ty.is_signed() {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        } else {
            (0, (1i128 << bits) - 1)
        };
        // 16진 표시일 때 부호 없는 값을 부호 있는 형식에 넣는 것도 허용(예: Int8에 FF)
        let ok = (lo..=hi).contains(&v) || (o.ints_hex && ty.is_signed() && (0..1i128 << bits).contains(&v));
        if !ok {
            return Err(tf!("범위를 벗어났습니다 ({lo} - {hi}).", "Out of range ({lo} - {hi})."));
        }
        return encode_int(v, n, o.big_endian).ok_or_else(|| t!("범위를 벗어났습니다.", "Out of range.").into());
    }
    match ty {
        Ty::Binary => {
            let s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
            if s.is_empty() || s.len() > 8 || !s.chars().all(|c| c == '0' || c == '1') {
                return Err(t!("0과 1로 된 최대 8자리 값을 입력하세요.", "Enter up to 8 digits of 0 and 1.").into());
            }
            Ok(vec![u8::from_str_radix(&s, 2).unwrap()])
        }
        Ty::Leb128 | Ty::ULeb128 => {
            let v = if o.ints_hex { i128::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|_| t!("올바른 16진수가 아닙니다.", "Not a valid hex number.").to_string())? } else { parse_int(t)? };
            leb128_encode(v, ty == Ty::Leb128)
        }
        Ty::AnsiChar => {
            let mut it = text.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => table.encode(c).map(|b| vec![b]).ok_or_else(|| t!("이 인코딩에 없는 문자입니다.", "This character is not in the selected encoding.").into()),
                _ => Err(t!("문자 하나를 입력하세요.", "Enter a single character.").into()),
            }
        }
        Ty::WideChar => {
            let mut it = text.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if c.len_utf16() == 1 => Ok(finish((c as u16).to_le_bytes().to_vec(), ty, o)),
                _ => Err(t!("BMP 문자 하나를 입력하세요.", "Enter a single BMP character.").into()),
            }
        }
        Ty::Utf8 => {
            let mut it = text.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => {
                    let mut b = [0u8; 4];
                    Ok(c.encode_utf8(&mut b).as_bytes().to_vec())
                }
                _ => Err(t!("문자 하나를 입력하세요.", "Enter a single character.").into()),
            }
        }
        Ty::Single => {
            let v: f32 = t.replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::Double => {
            let v: f64 = t.replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::Real48 => {
            let v: f64 = t.replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            let b = crate::search::f64_to_real48(v).ok_or_else(|| t!("Real48로 나타낼 수 없는 값입니다.", "The value cannot be represented as Real48.").to_string())?;
            Ok(finish(b.to_vec(), ty, o))
        }
        Ty::Extended => {
            let v: f64 = t.replace(',', ".").parse().map_err(|_| t!("올바른 실수가 아닙니다.", "Not a valid number.").to_string())?;
            Ok(finish(crate::search::f64_to_ext80(v).to_vec(), ty, o))
        }
        Ty::OleTime => {
            let (secs, frac) = parse_datetime(t)?;
            let days = secs.div_euclid(86400) - OLE_EPOCH_DAYS;
            let tod = (secs.rem_euclid(86400) as f64 + frac as f64 / 1e7) / 86400.0;
            let v = if days >= 0 { days as f64 + tod } else { days as f64 - tod };
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::FileTime => {
            let (secs, frac) = parse_datetime(t)?;
            let v = (secs + FILETIME_EPOCH_DIFF).checked_mul(10_000_000).filter(|v| *v >= 0).ok_or(t!("범위를 벗어났습니다.", "Out of range."))? as u64 + frac as u64;
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::DosDate => Ok(finish(dos_date_encode(t)?.to_le_bytes().to_vec(), ty, o)),
        Ty::DosTime => Ok(finish(dos_time_encode(t)?.to_le_bytes().to_vec(), ty, o)),
        Ty::DosDateTime => {
            let (d, tm) = t.split_once(' ').ok_or(t!("형식: YYYY-MM-DD HH:MM:SS", "Format: YYYY-MM-DD HH:MM:SS"))?;
            let v = ((dos_date_encode(d)? as u32) << 16) | dos_time_encode(tm)? as u32;
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::TimeT32 => {
            let (secs, _) = parse_datetime(t)?;
            let v = u32::try_from(secs).map_err(|_| t!("32비트 time_t 범위를 벗어났습니다.", "Out of 32-bit time_t range."))?;
            Ok(finish(v.to_le_bytes().to_vec(), ty, o))
        }
        Ty::TimeT64 => {
            let (secs, _) = parse_datetime(t)?;
            Ok(finish(secs.to_le_bytes().to_vec(), ty, o))
        }
        Ty::Guid => {
            let h: String = t.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            if h.len() != 32 {
                return Err(t!("GUID 형식: {XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}", "GUID format: {XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}").into());
            }
            let raw = crate::document::parse_hex(&h).unwrap();
            let mut out = raw.clone();
            if !o.big_endian {
                out[0..4].reverse();
                out[4..6].reverse();
                out[6..8].reverse();
            }
            Ok(out)
        }
        _ => Err(t!("이 형식은 편집할 수 없습니다.", "This type cannot be edited.").into()),
    }
}

fn dos_date_encode(s: &str) -> Result<u16, String> {
    let (secs, _) = parse_datetime(s)?;
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    if !(1980..=2107).contains(&y) {
        return Err(t!("DOS 날짜는 1980-2107년만 가능합니다.", "DOS dates only cover 1980-2107.").into());
    }
    Ok((((y - 1980) as u16) << 9) | ((m as u16) << 5) | d as u16)
}

fn dos_time_encode(s: &str) -> Result<u16, String> {
    let (secs, _) = parse_datetime(&format!("2000-01-01 {}", s.trim()))?;
    let r = secs.rem_euclid(86400);
    Ok((((r / 3600) as u16) << 11) | (((r / 60 % 60) as u16) << 5) | ((r % 60) / 2) as u16)
}

#[cfg(test)]
mod tests {
    #[test]
    fn real48_extended_roundtrip() {
        let t = crate::encoding::CharTable::new(crate::encoding::Encoding::Ansi);
        let o = super::Opts { big_endian: false, ints_hex: false };
        for ty in [super::Ty::Real48, super::Ty::Extended] {
            let b = super::encode(ty, "-12.5", o, &t).unwrap();
            assert_eq!(super::decode(ty, &b, o, &t, 0).unwrap(), "-12.5");
        }
    }

    use super::*;
    use crate::encoding::Encoding;

    fn t() -> CharTable {
        CharTable::new(Encoding::Ansi)
    }
    const LE: Opts = Opts { big_endian: false, ints_hex: false };

    #[test]
    fn ints() {
        let b = [0xFE, 0xFF, 0xFF, 0x7F, 0, 0, 0, 0];
        assert_eq!(decode(Ty::Int8, &b, LE, &t(), 0).unwrap(), "-2");
        assert_eq!(decode(Ty::UInt16, &b, LE, &t(), 0).unwrap(), "65534");
        assert_eq!(decode(Ty::Int32, &b, LE, &t(), 0).unwrap(), "2147483646");
        assert_eq!(decode(Ty::Int16, &b, Opts { big_endian: true, ints_hex: false }, &t(), 0).unwrap(), "-257");
        assert_eq!(decode(Ty::Int8, &b, Opts { big_endian: false, ints_hex: true }, &t(), 0).unwrap(), "-2");
        assert_eq!(encode(Ty::Int16, "-2", LE, &t()).unwrap(), vec![0xFE, 0xFF]);
        assert!(encode(Ty::UInt8, "256", LE, &t()).is_err());
        assert_eq!(encode(Ty::UInt24, "0x123456", LE, &t()).unwrap(), vec![0x56, 0x34, 0x12]);
    }

    #[test]
    fn leb() {
        assert_eq!(decode(Ty::ULeb128, &[0xE5, 0x8E, 0x26], LE, &t(), 0).unwrap(), "624485");
        assert_eq!(decode(Ty::Leb128, &[0xC0, 0xBB, 0x78], LE, &t(), 0).unwrap(), "-123456");
        assert_eq!(encode(Ty::ULeb128, "624485", LE, &t()).unwrap(), vec![0xE5, 0x8E, 0x26]);
        assert_eq!(encode(Ty::Leb128, "-123456", LE, &t()).unwrap(), vec![0xC0, 0xBB, 0x78]);
    }

    #[test]
    fn dates_roundtrip() {
        let tt = t();
        for ty in [Ty::FileTime, Ty::OleTime, Ty::TimeT32, Ty::TimeT64, Ty::DosDateTime] {
            let b = encode(ty, "2026-12-15 13:45:30", LE, &tt).unwrap();
            assert_eq!(decode(ty, &b, LE, &tt, 0).unwrap(), "2026-12-15 13:45:30", "{ty:?}");
        }
        // FILETIME 0 = 1601-01-01
        assert_eq!(decode(Ty::FileTime, &[0; 8], LE, &tt, 0).unwrap(), "1601-01-01 00:00:00");
        // OLE 0.0 = 1899-12-30
        assert_eq!(decode(Ty::OleTime, &[0; 8], LE, &tt, 0).unwrap(), "1899-12-30 00:00:00");
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn guid_and_text() {
        let g = encode(Ty::Guid, "{00112233-4455-6677-8899-AABBCCDDEEFF}", LE, &t()).unwrap();
        assert_eq!(g[..4], [0x33, 0x22, 0x11, 0x00]);
        assert_eq!(decode(Ty::Guid, &g, LE, &t(), 0).unwrap(), "{00112233-4455-6677-8899-AABBCCDDEEFF}");
        assert_eq!(decode(Ty::Utf8, "한".as_bytes(), LE, &t(), 0).unwrap(), "한");
        assert_eq!(encode(Ty::Binary, "1001", LE, &t()).unwrap(), vec![9]);
    }

    #[test]
    fn disassembly() {
        assert_eq!(decode(Ty::Dis32, &[0x90], LE, &t(), 0).unwrap(), "nop");
        assert_eq!(decode(Ty::Dis64, &[0x48, 0x89, 0xC8], LE, &t(), 0).unwrap(), "mov rax,rcx");
    }
}

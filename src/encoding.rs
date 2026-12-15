//! 텍스트 열에 쓰는 8비트 문자 인코딩. Windows의 코드 페이지 변환으로 표를 만든다.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Windows (ANSI) – Windows-1252
    Ansi,
    /// DOS/IBM-ASCII (OEM) – CP437
    Oem,
    /// Macintosh – Mac Roman
    Mac,
    /// EBCDIC – CP037
    Ebcdic,
}

impl Encoding {
    pub const ALL: [Encoding; 4] = [Encoding::Ansi, Encoding::Oem, Encoding::Mac, Encoding::Ebcdic];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Ansi => "Windows (ANSI)",
            Encoding::Oem => "DOS/IBM-ASCII (OEM)",
            Encoding::Mac => "Macintosh",
            Encoding::Ebcdic => "EBCDIC",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Encoding::Ansi => "ansi",
            Encoding::Oem => "oem",
            Encoding::Mac => "mac",
            Encoding::Ebcdic => "ebcdic",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.key() == s)
    }

    fn codepage(self) -> u32 {
        match self {
            Encoding::Ansi => 1252,
            Encoding::Oem => 437,
            Encoding::Mac => 10000,
            Encoding::Ebcdic => 37,
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, srclen: i32, dst: *mut u16, dstlen: i32) -> i32;
}

/// 바이트 ↔ 문자 변환 표.
#[derive(Clone)]
pub struct CharTable {
    /// 바이트 → 표시 문자 (제어 문자는 None)
    pub decode: [Option<char>; 256],
}

impl CharTable {
    pub fn new(enc: Encoding) -> Self {
        let mut decode = [None; 256];
        for b in 0..=255u8 {
            let mut out = [0u16; 4];
            // SAFETY: 1바이트 입력, 4칸 출력 버퍼.
            let n = unsafe { MultiByteToWideChar(enc.codepage(), 0, &b, 1, out.as_mut_ptr(), 4) };
            if n == 1 {
                if let Some(c) = char::from_u32(out[0] as u32) {
                    if !c.is_control() && c != '\u{FFFD}' {
                        decode[b as usize] = Some(c);
                    }
                }
            }
        }
        Self { decode }
    }

    pub fn display(&self, b: u8) -> char {
        self.decode[b as usize].unwrap_or('.')
    }

    /// 문자 → 바이트 (표에 없는 문자는 None)
    pub fn encode(&self, c: char) -> Option<u8> {
        self.decode.iter().position(|&d| d == Some(c)).map(|i| i as u8)
    }

    pub fn encode_str(&self, s: &str) -> Vec<u8> {
        s.chars().map(|c| self.encode(c).unwrap_or(b'?')).collect()
    }
}

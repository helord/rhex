//! 체크섬·CRC·해시 계산.

use digest::Digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomSum {
    /// 결과 비트 폭 (8/16/32/64)
    pub result_bits: u32,
    /// 더하는 단위의 비트 폭 (8/16/32/64)
    pub addend_bits: u32,
    pub big_endian: bool,
}

impl Default for CustomSum {
    fn default() -> Self {
        Self { result_bits: 16, addend_bits: 16, big_endian: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrcParams {
    pub width: u32,
    pub poly: u64,
    pub init: u64,
    pub xor_out: u64,
    pub refin: bool,
    pub refout: bool,
}

impl CrcParams {
    pub const CRC16: CrcParams = CrcParams { width: 16, poly: 0x8005, init: 0, xor_out: 0, refin: true, refout: true };
    pub const CRC16_CCITT_FALSE: CrcParams = CrcParams { width: 16, poly: 0x1021, init: 0xFFFF, xor_out: 0, refin: false, refout: false };
    pub const CRC32: CrcParams = CrcParams { width: 32, poly: 0x04C1_1DB7, init: 0xFFFF_FFFF, xor_out: 0xFFFF_FFFF, refin: true, refout: true };
    pub const CRC32C: CrcParams = CrcParams { width: 32, poly: 0x1EDC_6F41, init: 0xFFFF_FFFF, xor_out: 0xFFFF_FFFF, refin: true, refout: true };
}

impl Default for CrcParams {
    fn default() -> Self {
        Self::CRC32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    Sum8,
    Sum16,
    Sum32,
    Sum64,
    CustomSum(CustomSum),
    Crc16,
    Crc16CcittFalse,
    Crc32,
    Crc32C,
    CustomCrc(CrcParams),
    Sha1,
    Sha256,
    Sha384,
    Sha512,
    Md2,
    Md4,
    Md5,
}

impl Algo {
    /// 체크섬 창에 나열하는 순서(사용자 정의 두 개는 설정값을 따로 받는다).
    pub const LIST: [Algo; 17] = [
        Algo::Sum8,
        Algo::Sum16,
        Algo::Sum32,
        Algo::Sum64,
        Algo::CustomSum(CustomSum { result_bits: 16, addend_bits: 16, big_endian: false }),
        Algo::Crc16,
        Algo::Crc16CcittFalse,
        Algo::Crc32,
        Algo::Crc32C,
        Algo::CustomCrc(CrcParams::CRC32),
        Algo::Sha1,
        Algo::Sha256,
        Algo::Sha384,
        Algo::Sha512,
        Algo::Md2,
        Algo::Md4,
        Algo::Md5,
    ];

    pub fn name(&self) -> String {
        match self {
            Algo::Sum8 => "Checksum-8".into(),
            Algo::Sum16 => "Checksum-16".into(),
            Algo::Sum32 => "Checksum-32".into(),
            Algo::Sum64 => "Checksum-64".into(),
            Algo::CustomSum(c) => tf!("사용자 설정 체크섬 ({}비트, 단위 {}비트, {})", "Custom checksum ({}-bit, {}-bit words, {})", c.result_bits, c.addend_bits, if c.big_endian { t!("빅 엔디언", "Big endian") } else { t!("리틀 엔디언", "Little endian") }),
            Algo::Crc16 => "CRC-16".into(),
            Algo::Crc16CcittFalse => "CRC-16/CCITT-FALSE".into(),
            Algo::Crc32 => "CRC-32".into(),
            Algo::Crc32C => "CRC-32C".into(),
            Algo::CustomCrc(p) => tf!(
                "사용자 설정 CRC (폭 {}, 다항식 {:X}, 초기값 {:X}, XOR {:X}, 반사 {}/{})", "Custom CRC (width {}, poly {:X}, init {:X}, XOR {:X}, reflect {}/{})",
                p.width, p.poly, p.init, p.xor_out, if p.refin { t!("예", "Yes") } else { t!("아니요", "No") }, if p.refout { t!("예", "Yes") } else { t!("아니요", "No") }
            ),
            Algo::Sha1 => "SHA-1".into(),
            Algo::Sha256 => "SHA-256".into(),
            Algo::Sha384 => "SHA-384".into(),
            Algo::Sha512 => "SHA-512".into(),
            Algo::Md2 => "MD-2".into(),
            Algo::Md4 => "MD-4".into(),
            Algo::Md5 => "MD5".into(),
        }
    }

    pub fn short_name(&self) -> &'static str {
        match self {
            Algo::CustomSum(_) => t!("사용자 설정 체크섬", "Custom checksum"),
            Algo::CustomCrc(_) => t!("사용자 설정 CRC", "Custom CRC"),
            Algo::Sum8 => "Checksum-8",
            Algo::Sum16 => "Checksum-16",
            Algo::Sum32 => "Checksum-32",
            Algo::Sum64 => "Checksum-64",
            Algo::Crc16 => "CRC-16",
            Algo::Crc16CcittFalse => "CRC-16/CCITT-FALSE",
            Algo::Crc32 => "CRC-32",
            Algo::Crc32C => "CRC-32C",
            Algo::Sha1 => "SHA-1",
            Algo::Sha256 => "SHA-256",
            Algo::Sha384 => "SHA-384",
            Algo::Sha512 => "SHA-512",
            Algo::Md2 => "MD-2",
            Algo::Md4 => "MD-4",
            Algo::Md5 => "MD5",
        }
    }
}

fn reflect(mut v: u64, width: u32) -> u64 {
    let mut r = 0u64;
    for _ in 0..width {
        r = (r << 1) | (v & 1);
        v >>= 1;
    }
    r
}

fn mask(width: u32) -> u64 {
    if width >= 64 { u64::MAX } else { (1u64 << width) - 1 }
}

/// 표 기반 범용 CRC (폭 8~64비트).
pub struct Crc {
    p: CrcParams,
    table: Box<[u64; 256]>,
    reg: u64,
}

impl Crc {
    pub fn new(p: CrcParams) -> Self {
        let w = p.width.clamp(8, 64);
        let p = CrcParams { width: w, poly: p.poly & mask(w), init: p.init & mask(w), xor_out: p.xor_out & mask(w), ..p };
        let mut table = Box::new([0u64; 256]);
        if p.refin {
            let rpoly = reflect(p.poly, w);
            for (i, e) in table.iter_mut().enumerate() {
                let mut c = i as u64;
                for _ in 0..8 {
                    c = if c & 1 != 0 { (c >> 1) ^ rpoly } else { c >> 1 };
                }
                *e = c;
            }
        } else {
            let top = 1u64 << (w - 1);
            for (i, e) in table.iter_mut().enumerate() {
                let mut c = (i as u64) << (w - 8);
                for _ in 0..8 {
                    c = if c & top != 0 { (c << 1) ^ p.poly } else { c << 1 };
                }
                *e = c & mask(w);
            }
        }
        let reg = if p.refin { reflect(p.init, w) } else { p.init };
        Self { p, table, reg }
    }

    pub fn update(&mut self, data: &[u8]) {
        let w = self.p.width;
        if self.p.refin {
            for &b in data {
                self.reg = (self.reg >> 8) ^ self.table[((self.reg ^ b as u64) & 0xFF) as usize];
            }
        } else {
            let m = mask(w);
            for &b in data {
                let idx = ((self.reg >> (w - 8)) ^ b as u64) & 0xFF;
                self.reg = ((self.reg << 8) ^ self.table[idx as usize]) & m;
            }
        }
    }

    pub fn finish(&self) -> u64 {
        let w = self.p.width;
        let mut r = self.reg;
        if self.p.refin != self.p.refout {
            r = reflect(r, w);
        }
        (r ^ self.p.xor_out) & mask(w)
    }
}

enum State {
    Sum { acc: u64, bits: u32 },
    Custom { acc: u64, c: CustomSum, pending: Vec<u8> },
    Crc(Crc),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha384(sha2::Sha384),
    Sha512(sha2::Sha512),
    Md2(md2::Md2),
    Md4(md4::Md4),
    Md5(md5::Md5),
}

pub struct Hasher {
    pub algo: Algo,
    st: State,
}

impl Hasher {
    pub fn new(algo: Algo) -> Self {
        let st = match algo {
            Algo::Sum8 => State::Sum { acc: 0, bits: 8 },
            Algo::Sum16 => State::Sum { acc: 0, bits: 16 },
            Algo::Sum32 => State::Sum { acc: 0, bits: 32 },
            Algo::Sum64 => State::Sum { acc: 0, bits: 64 },
            Algo::CustomSum(c) => State::Custom { acc: 0, c, pending: Vec::new() },
            Algo::Crc16 => State::Crc(Crc::new(CrcParams::CRC16)),
            Algo::Crc16CcittFalse => State::Crc(Crc::new(CrcParams::CRC16_CCITT_FALSE)),
            Algo::Crc32 => State::Crc(Crc::new(CrcParams::CRC32)),
            Algo::Crc32C => State::Crc(Crc::new(CrcParams::CRC32C)),
            Algo::CustomCrc(p) => State::Crc(Crc::new(p)),
            Algo::Sha1 => State::Sha1(sha1::Sha1::new()),
            Algo::Sha256 => State::Sha256(sha2::Sha256::new()),
            Algo::Sha384 => State::Sha384(sha2::Sha384::new()),
            Algo::Sha512 => State::Sha512(sha2::Sha512::new()),
            Algo::Md2 => State::Md2(md2::Md2::new()),
            Algo::Md4 => State::Md4(md4::Md4::new()),
            Algo::Md5 => State::Md5(md5::Md5::new()),
        };
        Self { algo, st }
    }

    pub fn update(&mut self, data: &[u8]) {
        match &mut self.st {
            State::Sum { acc, .. } => {
                for &b in data {
                    *acc = acc.wrapping_add(b as u64);
                }
            }
            State::Custom { acc, c, pending } => {
                let n = (c.addend_bits / 8) as usize;
                let mut take = |w: &[u8]| {
                    let v = if c.big_endian {
                        w.iter().fold(0u64, |a, &b| (a << 8) | b as u64)
                    } else {
                        w.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64)
                    };
                    *acc = acc.wrapping_add(v);
                };
                let mut d = data;
                if !pending.is_empty() {
                    let need = n - pending.len();
                    let k = need.min(d.len());
                    pending.extend_from_slice(&d[..k]);
                    d = &d[k..];
                    if pending.len() == n {
                        take(pending);
                        pending.clear();
                    }
                }
                let mut chunks = d.chunks_exact(n);
                for w in &mut chunks {
                    take(w);
                }
                pending.extend_from_slice(chunks.remainder());
            }
            State::Crc(c) => c.update(data),
            State::Sha1(h) => h.update(data),
            State::Sha256(h) => h.update(data),
            State::Sha384(h) => h.update(data),
            State::Sha512(h) => h.update(data),
            State::Md2(h) => h.update(data),
            State::Md4(h) => h.update(data),
            State::Md5(h) => h.update(data),
        }
    }

    /// 16진 대문자 문자열.
    pub fn finish(self) -> String {
        fn hex(b: &[u8]) -> String {
            b.iter().map(|x| format!("{x:02X}")).collect()
        }
        fn int(v: u64, bits: u32) -> String {
            format!("{:0w$X}", v & mask(bits), w = (bits / 4) as usize)
        }
        match self.st {
            State::Sum { acc, bits } => int(acc, bits),
            State::Custom { mut acc, c, pending } => {
                if !pending.is_empty() {
                    // 남은 바이트는 0으로 채운 단위로 더한다
                    let n = (c.addend_bits / 8) as usize;
                    let mut w = pending.clone();
                    w.resize(n, 0);
                    let v = if c.big_endian {
                        w.iter().fold(0u64, |a, &b| (a << 8) | b as u64)
                    } else {
                        w.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64)
                    };
                    acc = acc.wrapping_add(v);
                }
                int(acc, c.result_bits)
            }
            State::Crc(c) => int(c.finish(), c.p.width.div_ceil(4) * 4),
            State::Sha1(h) => hex(&h.finalize()),
            State::Sha256(h) => hex(&h.finalize()),
            State::Sha384(h) => hex(&h.finalize()),
            State::Sha512(h) => hex(&h.finalize()),
            State::Md2(h) => hex(&h.finalize()),
            State::Md4(h) => hex(&h.finalize()),
            State::Md5(h) => hex(&h.finalize()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: Algo, data: &[u8]) -> String {
        let mut h = Hasher::new(a);
        // 여러 번 나눠 넣어도 결과가 같아야 한다
        for c in data.chunks(3) {
            h.update(c);
        }
        h.finish()
    }

    #[test]
    fn crc_check_values() {
        let d = b"123456789";
        assert_eq!(run(Algo::Crc16, d), "BB3D");
        assert_eq!(run(Algo::Crc16CcittFalse, d), "29B1");
        assert_eq!(run(Algo::Crc32, d), "CBF43926");
        assert_eq!(run(Algo::Crc32C, d), "E3069283");
        // CRC-64/XZ
        let xz = CrcParams { width: 64, poly: 0x42F0E1EBA9EA3693, init: u64::MAX, xor_out: u64::MAX, refin: true, refout: true };
        assert_eq!(run(Algo::CustomCrc(xz), d), "995DC9BBDF1939FA");
        // CRC-8 (poly 07)
        let c8 = CrcParams { width: 8, poly: 0x07, init: 0, xor_out: 0, refin: false, refout: false };
        assert_eq!(run(Algo::CustomCrc(c8), d), "F4");
    }

    #[test]
    fn hashes() {
        assert_eq!(run(Algo::Md5, b"abc"), "900150983CD24FB0D6963F7D28E17F72");
        assert_eq!(run(Algo::Md4, b"abc"), "A448017AAF21D8525FC10AE87AA6729D");
        assert_eq!(run(Algo::Md2, b"abc"), "DA853B0D3F88D99B30283A69E6DED6BB");
        assert_eq!(run(Algo::Sha1, b"abc"), "A9993E364706816ABA3E25717850C26C9CD0D89D");
        assert!(run(Algo::Sha256, b"abc").starts_with("BA7816BF"));
    }

    #[test]
    fn sums() {
        assert_eq!(run(Algo::Sum8, &[0xFF, 0x02]), "01");
        assert_eq!(run(Algo::Sum16, &[0xFF, 0x02]), "0101");
        let c = CustomSum { result_bits: 16, addend_bits: 16, big_endian: true };
        assert_eq!(run(Algo::CustomSum(c), &[0x12, 0x34, 0x00, 0x01, 0xAB]), "BD35"); // 1234+0001+AB00
    }
}

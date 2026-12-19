//! PNG image: signature, then chunks (length, type, data, CRC). IHDR and text chunks are decoded,
//! and each chunk's CRC is checked.

use super::{crc32, name_of, Node, P};

pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn chunk_desc(ty: &str) -> &'static str {
    match ty {
        "IHDR" => t!("그림 정보", "image header"),
        "PLTE" => t!("팔레트", "palette"),
        "IDAT" => t!("그림 데이터", "image data"),
        "IEND" => t!("끝", "end"),
        "tEXt" => t!("글", "text"),
        "zTXt" => t!("압축된 글", "compressed text"),
        "iTXt" => t!("국제 글", "international text"),
        "pHYs" => t!("픽셀 크기", "pixel size"),
        "gAMA" => t!("감마", "gamma"),
        "sRGB" => t!("sRGB 색 공간", "sRGB color space"),
        "iCCP" => t!("ICC 색 프로필", "ICC color profile"),
        "cHRM" => t!("색도", "chromaticity"),
        "tIME" => t!("수정 시각", "modification time"),
        "bKGD" => t!("배경색", "background color"),
        "tRNS" => t!("투명도", "transparency"),
        "eXIf" => "Exif",
        "acTL" => t!("애니메이션 정보", "animation control"),
        "fcTL" => t!("프레임 정보", "frame control"),
        "fdAT" => t!("프레임 데이터", "frame data"),
        _ => "",
    }
}

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    let mut root = p.group(t!("PNG 그림", "PNG image"), 0, len);
    p.be = true;
    let ok = p.bytes(0, 8) == SIGNATURE;
    root.push(p.raw(t!("서명", "Signature"), 0, 8).note(if ok { "✓" } else { t!("✗ PNG 서명이 아님", "✗ not a PNG signature") }).bad_if(!ok));
    let mut off = 8u64;
    let mut count = 0u64;
    while off + 12 <= len && !p.full() {
        let l = p.u32(off).unwrap_or(0);
        let ty = super::text_of(&p.bytes(off + 4, 4));
        let total = 12 + l;
        let mut c = p.group(format!("{} {ty}", t!("청크", "Chunk")), off, total.min(len - off)).with_value(chunk_desc(&ty));
        c.push(p.num(t!("길이", "Length"), off, 4).0);
        c.push(p.ascii(t!("종류", "Type"), off + 4, 4).0);
        let data = off + 8;
        if data + l + 4 > len {
            c.push(p.raw(t!("데이터 (잘림)", "Data (cut off)"), data, len.saturating_sub(data)).bad_if(true));
            root.push(c);
            off = len;
            break;
        }
        match ty.as_str() {
            "IHDR" if l >= 13 => {
                c.push(p.num(t!("가로", "Width"), data, 4).0);
                c.push(p.num(t!("세로", "Height"), data + 4, 4).0);
                c.push(p.num(t!("비트 깊이", "Bit depth"), data + 8, 1).0);
                let (n, v) = p.num(t!("색 형식", "Color type"), data + 9, 1);
                c.push(n.note(name_of(v, &[(0, t!("회색조", "grayscale")), (2, "RGB"), (3, t!("팔레트", "palette")), (4, t!("회색조+알파", "grayscale + alpha")), (6, "RGBA")])));
                c.push(p.num(t!("압축 방식", "Compression"), data + 10, 1).0);
                c.push(p.num(t!("필터 방식", "Filter"), data + 11, 1).0);
                let (n, v) = p.num(t!("인터레이스", "Interlace"), data + 12, 1);
                c.push(n.note(name_of(v, &[(0, t!("없음", "none")), (1, "Adam7")])));
            }
            "tEXt" | "iTXt" | "zTXt" => {
                let key = p.cstr(data, l.min(80));
                let kl = key.len() as u64 + 1;
                c.push(Node::leaf(t!("키워드", "Keyword"), data, kl.min(l), format!("\"{key}\"")));
                if ty == "tEXt" && l > kl {
                    let txt = super::text_of(&p.bytes(data + kl, (l - kl).min(400)));
                    c.push(Node::leaf(t!("글", "Text"), data + kl, l - kl, format!("\"{txt}\"")));
                } else if l > kl {
                    c.push(p.raw(t!("데이터", "Data"), data + kl, l - kl));
                }
                c.value = format!("{} — {key}", chunk_desc(&ty));
            }
            "pHYs" if l >= 9 => {
                c.push(p.num(t!("가로 단위당 픽셀", "Pixels per unit, X"), data, 4).0);
                c.push(p.num(t!("세로 단위당 픽셀", "Pixels per unit, Y"), data + 4, 4).0);
                let (n, v) = p.num(t!("단위", "Unit"), data + 8, 1);
                c.push(n.note(name_of(v, &[(0, t!("알 수 없음", "unknown")), (1, t!("미터", "metre"))])));
            }
            "tIME" if l >= 7 => {
                c.push(p.num(t!("연", "Year"), data, 2).0);
                for (i, n) in [t!("월", "Month"), t!("일", "Day"), t!("시", "Hour"), t!("분", "Minute"), t!("초", "Second")].into_iter().enumerate() {
                    c.push(p.num(n, data + 2 + i as u64, 1).0);
                }
            }
            "gAMA" if l >= 4 => {
                let (n, v) = p.num(t!("감마 × 100000", "Gamma × 100000"), data, 4);
                c.push(n.note(&format!("{:.5}", v as f64 / 100_000.0)));
            }
            _ => {
                if l > 0 {
                    c.push(p.raw(t!("데이터", "Data"), data, l));
                }
            }
        }
        let (mut crc, stored) = p.hex("CRC", data + l, 4);
        if l <= 16 << 20 {
            let calc = crc32(&p.bytes(off + 4, 4 + l));
            if calc as u64 == stored {
                crc = crc.note("✓");
            } else {
                crc = crc.note(&tf!("✗ 계산값 0x{calc:08X}", "✗ computed 0x{calc:08X}")).bad_if(true);
            }
        }
        c.push(crc);
        root.push(c);
        off += total;
        count += 1;
        if ty == "IEND" {
            break;
        }
    }
    if off < len {
        root.push(p.raw(t!("IEND 뒤의 데이터", "Data after IEND"), off, len - off));
    }
    root.value = tf!("청크 {count}개", "{count} chunks");
    root
}

#[cfg(test)]
pub fn sample() -> Vec<u8> {
    let mut v = SIGNATURE.to_vec();
    let mut chunk = |ty: &[u8], data: &[u8]| {
        v.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = ty.to_vec();
        body.extend_from_slice(data);
        v.extend_from_slice(&body);
        v.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    chunk(b"IHDR", &[0, 0, 3, 0x20, 0, 0, 2, 0x58, 8, 6, 0, 0, 0]);
    chunk(b"tEXt", b"Title\0rhex");
    chunk(b"IDAT", &[1, 2, 3]);
    chunk(b"IEND", &[]);
    v
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn png_fields_and_crc() {
        let mut v = super::sample();
        assert_eq!(Format::detect(&mut v), Some(Format::Png));
        let root = parse(Format::Png, &mut v);
        assert!(!root.bad, "{root:#?}");
        let ihdr = &root.children[1];
        assert_eq!(ihdr.name, "Chunk IHDR".replace("Chunk", t!("청크", "Chunk")));
        assert_eq!(ihdr.children[2].value, "800");
        assert_eq!(ihdr.children[3].value, "600");
        assert!(ihdr.children[5].value.contains("RGBA"));
        assert!(ihdr.children.last().unwrap().value.contains('✓'));
        // break one byte of the IDAT data: its CRC must be reported
        let idat = root.children[3].children[2].off;
        v[idat as usize] ^= 0xFF;
        let root = parse(Format::Png, &mut v);
        assert!(root.bad);
        assert!(root.children[3].bad);
    }
}

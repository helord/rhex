//! BMP image: file header, DIB header (core / info / V4 / V5), palette and pixel data.

use super::{name_of, size_text, Node, P, LIST_LIMIT};

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    let mut root = p.group(t!("BMP 그림", "BMP image"), 0, len);
    p.be = false;

    let mut fh = p.group(t!("파일 헤더", "File header"), 0, 14.min(len));
    let (n, sig) = p.ascii(t!("서명", "Signature"), 0, 2);
    fh.push(n.bad_if(sig != "BM"));
    let (n, size) = p.num(t!("파일 크기", "File size"), 2, 4);
    fh.push(if size == len { n.note("✓") } else { n.note(&tf!("실제 {len}", "actual {len}")) });
    fh.push(p.num(t!("예약 1", "Reserved 1"), 6, 2).0);
    fh.push(p.num(t!("예약 2", "Reserved 2"), 8, 2).0);
    let (n, pix_off) = p.hex(t!("픽셀 데이터 위치", "Pixel data offset"), 10, 4);
    fh.push(n);
    root.push(fh);

    let dib_size = p.u32(14).unwrap_or(0);
    let kind = match dib_size {
        12 => "BITMAPCOREHEADER",
        40 => "BITMAPINFOHEADER",
        52 => "BITMAPV2INFOHEADER",
        56 => "BITMAPV3INFOHEADER",
        64 => "OS22XBITMAPHEADER",
        108 => "BITMAPV4HEADER",
        124 => "BITMAPV5HEADER",
        _ => "?",
    };
    let mut dh = p.group(t!("DIB 헤더", "DIB header"), 14, dib_size).with_value(kind);
    dh.push(p.num(t!("헤더 크기", "Header size"), 14, 4).0);
    let (bits, compression, clr_used, width);
    if dib_size == 12 {
        let (n, w) = p.num(t!("가로", "Width"), 18, 2);
        dh.push(n);
        dh.push(p.num(t!("세로", "Height"), 20, 2).0);
        dh.push(p.num(t!("면 수", "Planes"), 22, 2).0);
        let (n, b) = p.num(t!("픽셀당 비트", "Bits per pixel"), 24, 2);
        dh.push(n);
        (bits, compression, clr_used, width) = (b, 0, 0, w as i64);
    } else {
        let (n, w) = p.int(t!("가로", "Width"), 18, 4);
        dh.push(n);
        let (n, h) = p.int(t!("세로", "Height"), 22, 4);
        dh.push(n.note(if h < 0 { t!("음수: 위에서 아래로", "negative: top-down") } else { t!("아래에서 위로", "bottom-up") }));
        dh.push(p.num(t!("면 수", "Planes"), 26, 2).0);
        let (n, b) = p.num(t!("픽셀당 비트", "Bits per pixel"), 28, 2);
        dh.push(n);
        let (n, c) = p.num(t!("압축", "Compression"), 30, 4);
        dh.push(n.note(name_of(c, &[(0, t!("BI_RGB (압축 안 함)", "BI_RGB (none)")), (1, "BI_RLE8"), (2, "BI_RLE4"), (3, "BI_BITFIELDS"), (4, "BI_JPEG"), (5, "BI_PNG"), (6, "BI_ALPHABITFIELDS")])));
        dh.push(p.num(t!("그림 데이터 크기", "Image size"), 34, 4).0);
        dh.push(p.int(t!("가로 해상도 (픽셀/m)", "X resolution (pixels/m)"), 38, 4).0);
        dh.push(p.int(t!("세로 해상도 (픽셀/m)", "Y resolution (pixels/m)"), 42, 4).0);
        let (n, cu) = p.num(t!("사용한 색 수", "Colors used"), 46, 4);
        dh.push(n);
        dh.push(p.num(t!("중요한 색 수", "Important colors"), 50, 4).0);
        if dib_size >= 52 {
            for (i, name) in [t!("빨강 마스크", "Red mask"), t!("초록 마스크", "Green mask"), t!("파랑 마스크", "Blue mask"), t!("알파 마스크", "Alpha mask")].into_iter().enumerate() {
                let at = 54 + i as u64 * 4;
                if at + 4 <= 14 + dib_size {
                    dh.push(p.hex(name, at, 4).0);
                }
            }
        }
        if dib_size >= 108 {
            dh.push(p.raw(t!("색 공간 정보", "Color space info"), 70, dib_size - 56));
        }
        (bits, compression, clr_used, width) = (b, c, cu, w);
    }
    root.push(dh);

    // 팔레트: 헤더 뒤부터 픽셀 데이터 앞까지
    let pal_start = 14 + dib_size + if compression == 3 && dib_size == 40 { 12 } else { 0 };
    let entry = if dib_size == 12 { 3 } else { 4 };
    let colors = if clr_used > 0 { clr_used } else if bits <= 8 { 1 << bits } else { 0 };
    let pal_end = pix_off.min(len);
    if colors > 0 && pal_end > pal_start {
        let n = colors.min((pal_end - pal_start) / entry);
        let mut pal = p.group(t!("팔레트", "Palette"), pal_start, n * entry).with_value(tf!("색 {n}개", "{n} colors"));
        for i in 0..n.min(LIST_LIMIT as u64) {
            if p.full() {
                break;
            }
            let at = pal_start + i * entry;
            let b = p.bytes(at, 3);
            if b.len() == 3 {
                pal.push(Node::leaf(format!("#{i}"), at, entry, format!("#{:02X}{:02X}{:02X}", b[2], b[1], b[0])));
            }
        }
        root.push(pal);
    }

    if pix_off < len {
        let row = ((width.unsigned_abs() * bits).div_ceil(32)) * 4;
        let mut px = p.raw(t!("픽셀 데이터", "Pixel data"), pix_off, len - pix_off);
        if row > 0 {
            px = px.note(&tf!("한 줄 {}", "{} per row", size_text(row)));
        }
        root.push(px);
    } else {
        root.push(Node::leaf(t!("픽셀 데이터", "Pixel data"), pix_off, 0, t!("✗ 파일 밖을 가리킴", "✗ points outside the file")).bad_if(true));
    }
    root.value = format!("{kind}, {bits} bpp");
    root
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn bmp_24bit() {
        // 2x2 24-bit image, rows padded to 8 bytes
        let mut v = Vec::new();
        v.extend_from_slice(b"BM");
        v.extend_from_slice(&(54u32 + 16).to_le_bytes());
        v.extend_from_slice(&[0; 4]);
        v.extend_from_slice(&54u32.to_le_bytes());
        v.extend_from_slice(&40u32.to_le_bytes());
        v.extend_from_slice(&2i32.to_le_bytes());
        v.extend_from_slice(&(-2i32).to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&24u16.to_le_bytes());
        v.extend_from_slice(&[0; 24]);
        v.extend_from_slice(&[0xAB; 16]);
        assert_eq!(Format::detect(&mut v), Some(Format::Bmp));
        let root = parse(Format::Bmp, &mut v);
        assert!(!root.bad, "{root:#?}");
        let dib = &root.children[1];
        assert_eq!(dib.children[1].value, "2");
        assert!(dib.children[2].value.starts_with("-2"));
        assert_eq!(root.children.last().unwrap().off, 54);
    }
}

//! WAV audio: RIFF header and chunks (fmt, data, LIST/INFO, others).

use super::{name_of, text_of, Node, P, LIST_LIMIT};

fn duration(bytes: u64, byte_rate: u64) -> String {
    if byte_rate == 0 {
        return String::new();
    }
    let ms = bytes as u128 * 1000 / byte_rate as u128;
    let (m, s, ms) = (ms / 60_000, ms / 1000 % 60, ms % 1000);
    tf!("길이 {m}:{s:02}.{ms:03}", "length {m}:{s:02}.{ms:03}")
}

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    let mut root = p.group(t!("WAV 소리", "WAV audio"), 0, len);
    p.be = false;
    let mut h = p.group(t!("RIFF 헤더", "RIFF header"), 0, 12.min(len));
    h.push(p.ascii(t!("서명", "Signature"), 0, 4).0);
    let (n, size) = p.num(t!("크기", "Size"), 4, 4);
    h.push(if size + 8 == len { n.note("✓") } else { n.note(&tf!("파일에 맞는 값 {}", "matching value {}", len.saturating_sub(8))) });
    h.push(p.ascii(t!("형식", "Format"), 8, 4).0);
    root.push(h);

    let mut off = 12u64;
    let mut byte_rate = 0;
    let mut summary = String::new();
    let mut count = 0;
    while off + 8 <= len && !p.full() && count < LIST_LIMIT {
        let id = text_of(&p.bytes(off, 4));
        let size = p.u32(off + 4).unwrap_or(0);
        let total = 8 + size + (size & 1);
        let mut c = p.group(format!("{} \"{id}\"", t!("청크", "Chunk")), off, total.min(len - off));
        c.push(p.ascii(t!("종류", "ID"), off, 4).0);
        c.push(p.num(t!("크기", "Size"), off + 4, 4).0);
        let d = off + 8;
        if d + size > len {
            c.push(p.raw(t!("데이터 (잘림)", "Data (cut off)"), d, len - d).bad_if(true));
            root.push(c);
            break;
        }
        match id.trim() {
            "fmt" if size >= 16 => {
                let (n, tag) = p.hex(t!("형식 태그", "Format tag"), d, 2);
                let tag_name = name_of(tag, &[(1, "PCM"), (2, "MS ADPCM"), (3, "IEEE float"), (6, "A-law"), (7, "µ-law"), (0x11, "IMA ADPCM"), (0x55, "MP3"), (0xFFFE, "WAVE_FORMAT_EXTENSIBLE")]);
                c.push(n.note(tag_name));
                let (n, ch) = p.num(t!("채널 수", "Channels"), d + 2, 2);
                c.push(n.note(match ch {
                    1 => t!("모노", "mono"),
                    2 => t!("스테레오", "stereo"),
                    _ => "",
                }));
                let (n, rate) = p.num(t!("샘플링 주파수 (Hz)", "Sample rate (Hz)"), d + 4, 4);
                c.push(n);
                let (n, br) = p.num(t!("초당 바이트", "Byte rate"), d + 8, 4);
                c.push(n);
                c.push(p.num(t!("블록 정렬", "Block align"), d + 12, 2).0);
                let (n, bits) = p.num(t!("샘플당 비트", "Bits per sample"), d + 14, 2);
                c.push(n);
                if size >= 18 {
                    let (n, cb) = p.num(t!("추가 정보 크기", "Extra size"), d + 16, 2);
                    c.push(n);
                    if tag == 0xFFFE && cb >= 22 && size >= 40 {
                        c.push(p.num(t!("유효 비트", "Valid bits"), d + 18, 2).0);
                        c.push(p.hex(t!("채널 마스크", "Channel mask"), d + 20, 4).0);
                        c.push(p.raw(t!("하위 형식 GUID", "Subformat GUID"), d + 24, 16));
                    } else if cb > 0 {
                        c.push(p.raw(t!("추가 정보", "Extra"), d + 18, cb.min(size - 18)));
                    }
                }
                byte_rate = br;
                summary = format!("{tag_name}, {rate} Hz, {bits} bit, {ch} ch");
                c.value = summary.clone();
            }
            "data" => {
                let dur = duration(size, byte_rate);
                c.push(p.raw(t!("소리 데이터", "Sample data"), d, size).note(&dur));
                c.value = dur;
            }
            "LIST" if size >= 4 => {
                let (n, kind) = p.ascii(t!("목록 종류", "List type"), d, 4);
                c.push(n);
                c.value = kind.clone();
                let mut s = d + 4;
                while s + 8 <= d + size && !p.full() {
                    let sid = text_of(&p.bytes(s, 4));
                    let sl = p.u32(s + 4).unwrap_or(0);
                    let txt = text_of(&p.bytes(s + 8, sl.min(200)));
                    let mut e = Node::group(sid.clone(), s, 8 + sl);
                    e.value = if kind == "INFO" { format!("\"{txt}\"") } else { String::new() };
                    e.push(p.ascii(t!("종류", "ID"), s, 4).0);
                    e.push(p.num(t!("크기", "Size"), s + 4, 4).0);
                    e.push(p.raw(t!("내용", "Contents"), s + 8, sl));
                    c.push(e);
                    s += 8 + sl + (sl & 1);
                }
            }
            _ => {
                if size > 0 {
                    c.push(p.raw(t!("데이터", "Data"), d, size));
                }
            }
        }
        if size & 1 == 1 && d + size < len {
            c.push(p.raw(t!("채움 바이트", "Pad byte"), d + size, 1));
        }
        root.push(c);
        off += total;
        count += 1;
    }
    root.value = summary;
    root
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn wav_pcm() {
        let data = vec![0u8; 44100 * 4]; // 1 second of 16-bit stereo
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        for x in [1u16, 2] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(&44100u32.to_le_bytes());
        v.extend_from_slice(&(44100u32 * 4).to_le_bytes());
        v.extend_from_slice(&4u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(&data);
        assert_eq!(Format::detect(&mut v), Some(Format::Wav));
        let root = parse(Format::Wav, &mut v);
        assert!(!root.bad, "{root:#?}");
        assert!(root.value.contains("PCM") && root.value.contains("44100"));
        assert!(root.children[2].value.contains("0:01.000"), "{:?}", root.children[2].value);
    }
}

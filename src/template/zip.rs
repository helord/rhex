//! ZIP archive: local file headers, central directory and end of central directory record.

use super::{name_of, Node, P, LIST_LIMIT};

const LOCAL: u64 = 0x0403_4B50;
const CENTRAL: u64 = 0x0201_4B50;
const EOCD: u64 = 0x0605_4B50;
const DESCRIPTOR: u64 = 0x0807_4B50;

fn method(m: u64) -> &'static str {
    name_of(m, &[(0, t!("저장 (압축 안 함)", "stored")), (1, "shrink"), (6, "implode"), (8, "deflate"), (9, "deflate64"), (12, "bzip2"), (14, "LZMA"), (93, "Zstandard"), (95, "XZ"), (98, "PPMd"), (99, "AES")])
}

/// MS-DOS date and time → "2024-05-01 12:34:56".
fn dos_time(date: u64, time: u64) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", 1980 + (date >> 9), (date >> 5) & 15, date & 31, time >> 11, (time >> 5) & 63, (time & 31) * 2)
}

/// Fields shared by local and central headers, starting at "version needed".
fn common(p: &mut P, e: &mut Node, at: u64) -> (u64, u64, u64) {
    e.push(p.num(t!("필요한 버전", "Version needed"), at, 2).0);
    let (n, fl) = p.hex(t!("플래그", "Flags"), at + 2, 2);
    e.push(n.note(&super::flags(fl, &[(1, t!("암호화", "encrypted")), (8, t!("데이터 설명자", "data descriptor")), (0x800, "UTF-8")])));
    let (n, m) = p.num(t!("압축 방식", "Compression"), at + 4, 2);
    e.push(n.note(method(m)));
    let time = p.u16(at + 6).unwrap_or(0);
    let date = p.u16(at + 8).unwrap_or(0);
    e.push(p.hex(t!("수정 시각", "Modification time"), at + 6, 2).0.note(&dos_time(date, time)));
    e.push(p.hex(t!("수정 날짜", "Modification date"), at + 8, 2).0);
    e.push(p.hex("CRC-32", at + 10, 4).0);
    let (n, csize) = p.num(t!("압축된 크기", "Compressed size"), at + 14, 4);
    e.push(n);
    e.push(p.num(t!("원래 크기", "Uncompressed size"), at + 18, 4).0);
    (fl, csize, m)
}

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    let mut root = p.group(t!("ZIP 압축 파일", "ZIP archive"), 0, len);
    p.be = false;

    // 로컬 파일 헤더: 앞에서부터 차례로
    let mut locals = p.group(t!("로컬 파일 헤더", "Local file headers"), 0, 0);
    let mut off = 0u64;
    let mut n_local = 0u64;
    while off + 30 <= len && p.u32(off) == Some(LOCAL) && !p.full() {
        if n_local >= LIST_LIMIT as u64 {
            n_local += 1;
            break;
        }
        let nl = p.u16(off + 26).unwrap_or(0);
        let xl = p.u16(off + 28).unwrap_or(0);
        let name = p.cstr(off + 30, nl);
        let mut e = p.group(name.clone(), off, 30 + nl + xl);
        e.push(p.hex(t!("서명", "Signature"), off, 4).0);
        let (fl, csize, m) = common(p, &mut e, off + 4);
        e.push(p.num(t!("이름 길이", "File name length"), off + 26, 2).0);
        e.push(p.num(t!("추가 필드 길이", "Extra field length"), off + 28, 2).0);
        e.push(p.ascii(t!("파일 이름", "File name"), off + 30, nl).0);
        if xl > 0 {
            e.push(p.raw(t!("추가 필드", "Extra field"), off + 30 + nl, xl));
        }
        let data = off + 30 + nl + xl;
        if fl & 8 != 0 && csize == 0 {
            // 크기가 뒤의 데이터 설명자에만 있다: 여기서부터는 중앙 디렉터리로만 본다
            e.push(Node::leaf(t!("데이터", "Data"), data, 0, t!("크기를 알 수 없음 (데이터 설명자 사용)", "size unknown (uses a data descriptor)")));
            locals.push(e);
            n_local += 1;
            break;
        }
        let csize = csize.min(len.saturating_sub(data));
        e.push(p.raw(t!("압축된 데이터", "Compressed data"), data, csize));
        e.value = format!("{}, {}", method(m), super::size_text(csize));
        e.size = 30 + nl + xl + csize;
        let mut next = data + csize;
        if fl & 8 != 0 {
            let dl = if p.u32(next) == Some(DESCRIPTOR) { 16 } else { 12 };
            e.push(p.raw(t!("데이터 설명자", "Data descriptor"), next, dl));
            next += dl;
            e.size += dl;
        }
        locals.push(e);
        n_local += 1;
        off = next;
    }
    locals.size = off;
    locals.value = tf!("{}개", "{} entries", n_local.min(LIST_LIMIT as u64));
    super::more(&mut locals, n_local);
    root.push(locals);

    // 중앙 디렉터리 끝 레코드: 끝에서 거꾸로 찾는다 (주석은 최대 65535바이트)
    let tail = 22 + 65_535u64;
    let start = len.saturating_sub(tail);
    let buf = p.bytes(start, len - start);
    let eocd = (0..buf.len().saturating_sub(21)).rev().find(|&i| buf[i..i + 4] == (EOCD as u32).to_le_bytes()).map(|i| start + i as u64);
    let Some(eo) = eocd else {
        root.push(Node::leaf(t!("중앙 디렉터리 끝", "End of central directory"), len, 0, t!("✗ 찾을 수 없음", "✗ not found")).bad_if(true));
        root.value = tf!("파일 {n_local}개", "{n_local} files");
        return root;
    };
    let total = p.u16(eo + 10).unwrap_or(0);
    let cd_size = p.u32(eo + 12).unwrap_or(0);
    let cd_off = p.u32(eo + 16).unwrap_or(0);

    let mut cd = p.group(t!("중앙 디렉터리", "Central directory"), cd_off, cd_size);
    let mut at = cd_off;
    let mut n = 0u64;
    while at + 46 <= len && p.u32(at) == Some(CENTRAL) && !p.full() {
        if n >= LIST_LIMIT as u64 {
            break;
        }
        let nl = p.u16(at + 28).unwrap_or(0);
        let xl = p.u16(at + 30).unwrap_or(0);
        let cl = p.u16(at + 32).unwrap_or(0);
        let name = p.cstr(at + 46, nl);
        let mut e = p.group(name, at, 46 + nl + xl + cl);
        e.push(p.hex(t!("서명", "Signature"), at, 4).0);
        e.push(p.hex(t!("만든 버전", "Version made by"), at + 4, 2).0);
        let (_, csize, m) = common(p, &mut e, at + 6);
        e.push(p.num(t!("이름 길이", "File name length"), at + 28, 2).0);
        e.push(p.num(t!("추가 필드 길이", "Extra field length"), at + 30, 2).0);
        e.push(p.num(t!("주석 길이", "Comment length"), at + 32, 2).0);
        e.push(p.num(t!("시작 디스크", "Disk number start"), at + 34, 2).0);
        e.push(p.hex(t!("내부 속성", "Internal attributes"), at + 36, 2).0);
        e.push(p.hex(t!("외부 속성", "External attributes"), at + 38, 4).0);
        let (ln, lo) = p.hex(t!("로컬 헤더 위치", "Local header offset"), at + 42, 4);
        e.push(ln.bad_if(p.u32(lo) != Some(LOCAL)));
        e.push(p.ascii(t!("파일 이름", "File name"), at + 46, nl).0);
        if xl > 0 {
            e.push(p.raw(t!("추가 필드", "Extra field"), at + 46 + nl, xl));
        }
        if cl > 0 {
            e.push(p.ascii(t!("주석", "Comment"), at + 46 + nl + xl, cl).0);
        }
        e.value = format!("{}, {}", method(m), super::size_text(csize));
        cd.push(e);
        at += 46 + nl + xl + cl;
        n += 1;
    }
    cd.value = tf!("{total}개", "{total} entries");
    super::more(&mut cd, total);
    root.push(cd);

    let cl = p.u16(eo + 20).unwrap_or(0);
    let mut end = p.group(t!("중앙 디렉터리 끝", "End of central directory"), eo, 22 + cl);
    end.push(p.hex(t!("서명", "Signature"), eo, 4).0);
    end.push(p.num(t!("이 디스크 번호", "Number of this disk"), eo + 4, 2).0);
    end.push(p.num(t!("중앙 디렉터리 디스크", "Disk with central directory"), eo + 6, 2).0);
    end.push(p.num(t!("이 디스크의 항목 수", "Entries on this disk"), eo + 8, 2).0);
    end.push(p.num(t!("전체 항목 수", "Total entries"), eo + 10, 2).0);
    end.push(p.num(t!("중앙 디렉터리 크기", "Central directory size"), eo + 12, 4).0);
    let (n2, _) = p.hex(t!("중앙 디렉터리 위치", "Central directory offset"), eo + 16, 4);
    end.push(n2.bad_if(cd_off != 0xFFFF_FFFF && p.u32(cd_off) != Some(CENTRAL) && total > 0));
    end.push(p.num(t!("주석 길이", "Comment length"), eo + 20, 2).0);
    if cl > 0 {
        end.push(p.ascii(t!("주석", "Comment"), eo + 22, cl).0);
    }
    root.push(end);
    root.value = tf!("파일 {total}개", "{total} files");
    root
}

#[cfg(test)]
pub fn sample() -> Vec<u8> {
    let mut v = Vec::new();
    let mut cd = Vec::new();
    for (name, data) in [("a.txt", &b"hello"[..]), ("dir/b.bin", &[1u8, 2, 3][..])] {
        let off = v.len() as u32;
        let crc = super::crc32(data);
        let hdr = |sig: u32, central: bool, out: &mut Vec<u8>| {
            out.extend_from_slice(&sig.to_le_bytes());
            if central {
                out.extend_from_slice(&20u16.to_le_bytes());
            }
            for x in [20u16, 0, 0, 0x6000, 0x58A1] {
                out.extend_from_slice(&x.to_le_bytes());
            }
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            if central {
                out.extend_from_slice(&[0; 10]);
                out.extend_from_slice(&off.to_le_bytes());
            }
            out.extend_from_slice(name.as_bytes());
        };
        hdr(LOCAL as u32, false, &mut v);
        v.extend_from_slice(data);
        hdr(CENTRAL as u32, true, &mut cd);
    }
    let cd_off = v.len() as u32;
    v.extend_from_slice(&cd);
    v.extend_from_slice(&(EOCD as u32).to_le_bytes());
    for x in [0u16, 0, 2, 2] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    v.extend_from_slice(&cd_off.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn zip_entries() {
        let mut v = super::sample();
        assert_eq!(Format::detect(&mut v), Some(Format::Zip));
        let root = parse(Format::Zip, &mut v);
        assert!(!root.bad, "{root:#?}");
        let locals = &root.children[0];
        assert_eq!(locals.children.len(), 2);
        assert_eq!(locals.children[1].name, "dir/b.bin");
        let cd = &root.children[1];
        assert_eq!(cd.children.len(), 2);
        assert_eq!(cd.children[0].name, "a.txt");
        assert!(cd.children[0].value.contains(t!("저장", "stored")));
        assert!(locals.children[0].children[4].value.contains("2024-05-01 12:00:00"), "{}", locals.children[0].children[4].value);
    }
}

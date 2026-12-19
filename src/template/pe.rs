//! PE executable (EXE, DLL, SYS): DOS header, COFF file header, optional header with data
//! directories, section table, imported and exported functions, and overlay data.

use super::{flags, name_of, size_text, unix_time, Node, P, LIST_LIMIT};

const DIR_NAMES: [&str; 16] = ["Export", "Import", "Resource", "Exception", "Security", "Base relocation", "Debug", "Architecture", "Global pointer", "TLS", "Load config", "Bound import", "IAT", "Delay import", "CLR (.NET)", "Reserved"];

struct Section {
    va: u64,
    vsize: u64,
    raw: u64,
    raw_size: u64,
}

/// Maps a relative virtual address to a file offset.
fn rva_to_off(secs: &[Section], headers: u64, rva: u64) -> Option<u64> {
    if rva < headers {
        return Some(rva);
    }
    secs.iter().find(|s| rva >= s.va && rva < s.va + s.vsize.max(s.raw_size)).map(|s| rva - s.va + s.raw)
}

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    p.be = false;
    let mut root = p.group(t!("PE 실행 파일", "PE executable"), 0, len);

    // DOS 헤더
    let mut dos = p.group(t!("DOS 헤더", "DOS header"), 0, 64);
    let (n, mz) = p.ascii("e_magic", 0, 2);
    dos.push(n.bad_if(mz != "MZ"));
    dos.push(p.num("e_cblp", 2, 2).0);
    dos.push(p.num("e_cp", 4, 2).0);
    dos.push(p.num("e_crlc", 6, 2).0);
    dos.push(p.num("e_cparhdr", 8, 2).0);
    dos.push(p.raw(t!("나머지 DOS 필드", "Other DOS fields"), 10, 50));
    let (n, lf) = p.hex("e_lfanew", 60, 4);
    dos.push(n.note(t!("PE 헤더 위치", "PE header offset")));
    root.push(dos);
    if lf > 64 {
        root.push(p.raw(t!("DOS 스텁", "DOS stub"), 64, lf - 64));
    }

    // NT 헤더
    let sig_ok = p.bytes(lf, 4) == b"PE\0\0";
    let mut nt = p.group(t!("NT 헤더", "NT headers"), lf, 24);
    nt.push(p.raw("Signature", lf, 4).note(if sig_ok { "\"PE\" ✓" } else { "✗" }).bad_if(!sig_ok));

    let fh = lf + 4;
    let mut file = p.group(t!("파일 헤더 (COFF)", "File header (COFF)"), fh, 20);
    let (n, machine) = p.hex("Machine", fh, 2);
    let machine_name = name_of(machine, &[(0x14C, "x86 (i386)"), (0x8664, "x64 (AMD64)"), (0xAA64, "ARM64"), (0x1C0, "ARM"), (0x1C4, "ARM Thumb-2"), (0x200, "IA-64"), (0xA641, "ARM64EC"), (0x5064, "RISC-V 64")]);
    file.push(n.note(machine_name));
    let (n, nsec) = p.num("NumberOfSections", fh + 2, 2);
    file.push(n);
    let (n, ts) = p.hex("TimeDateStamp", fh + 4, 4);
    file.push(n.note(&unix_time(ts)));
    file.push(p.hex("PointerToSymbolTable", fh + 8, 4).0);
    file.push(p.num("NumberOfSymbols", fh + 12, 4).0);
    let (n, opt_size) = p.num("SizeOfOptionalHeader", fh + 16, 2);
    file.push(n);
    let (n, ch) = p.hex("Characteristics", fh + 18, 2);
    let is_dll = ch & 0x2000 != 0;
    file.push(n.note(&flags(ch, &[(0x1, "RELOCS_STRIPPED"), (0x2, "EXECUTABLE_IMAGE"), (0x20, "LARGE_ADDRESS_AWARE"), (0x100, "32BIT_MACHINE"), (0x200, "DEBUG_STRIPPED"), (0x1000, "SYSTEM"), (0x2000, "DLL")])));
    nt.push(file);

    // 선택적 헤더
    let oh = fh + 20;
    let magic = p.u16(oh).unwrap_or(0);
    let plus = magic == 0x20B;
    let mut opt = p.group(t!("선택적 헤더", "Optional header"), oh, opt_size).with_value(if plus { "PE32+ (64-bit)" } else { "PE32 (32-bit)" });
    let (n, _) = p.hex("Magic", oh, 2);
    opt.push(n.note(match magic {
        0x10B => "PE32",
        0x20B => "PE32+",
        0x107 => "ROM",
        _ => "?",
    }).bad_if(!matches!(magic, 0x10B | 0x20B | 0x107)));
    opt.push(p.num("MajorLinkerVersion", oh + 2, 1).0);
    opt.push(p.num("MinorLinkerVersion", oh + 3, 1).0);
    opt.push(p.num("SizeOfCode", oh + 4, 4).0);
    opt.push(p.num("SizeOfInitializedData", oh + 8, 4).0);
    opt.push(p.num("SizeOfUninitializedData", oh + 12, 4).0);
    let (n, entry) = p.hex("AddressOfEntryPoint", oh + 16, 4);
    opt.push(n.note(t!("RVA", "RVA")));
    opt.push(p.hex("BaseOfCode", oh + 20, 4).0);
    let w: u8 = if plus { 8 } else { 4 };
    let mut base_at = oh + 24;
    if !plus {
        opt.push(p.hex("BaseOfData", base_at, 4).0);
        base_at += 4;
    }
    opt.push(p.hex("ImageBase", base_at, w).0);
    opt.push(p.hex("SectionAlignment", oh + 32, 4).0);
    opt.push(p.hex("FileAlignment", oh + 36, 4).0);
    for (i, name) in ["MajorOperatingSystemVersion", "MinorOperatingSystemVersion", "MajorImageVersion", "MinorImageVersion", "MajorSubsystemVersion", "MinorSubsystemVersion"].into_iter().enumerate() {
        opt.push(p.num(name, oh + 40 + i as u64 * 2, 2).0);
    }
    opt.push(p.num("Win32VersionValue", oh + 52, 4).0);
    opt.push(p.hex("SizeOfImage", oh + 56, 4).0);
    let (n, headers) = p.hex("SizeOfHeaders", oh + 60, 4);
    opt.push(n);
    opt.push(p.hex("CheckSum", oh + 64, 4).0);
    let (n, sub) = p.num("Subsystem", oh + 68, 2);
    let sub_name = name_of(sub, &[(1, t!("네이티브 (드라이버)", "native (driver)")), (2, t!("Windows 창 프로그램", "Windows GUI")), (3, t!("Windows 콘솔", "Windows console")), (5, "OS/2 console"), (7, "POSIX console"), (9, "Windows CE"), (10, "EFI application"), (11, "EFI boot driver"), (12, "EFI runtime driver"), (13, "EFI ROM"), (14, "Xbox"), (16, "Windows boot application")]);
    opt.push(n.note(sub_name));
    let (n, dc) = p.hex("DllCharacteristics", oh + 70, 2);
    opt.push(n.note(&flags(dc, &[(0x20, "HIGH_ENTROPY_VA"), (0x40, "DYNAMIC_BASE (ASLR)"), (0x80, "FORCE_INTEGRITY"), (0x100, "NX_COMPAT (DEP)"), (0x200, "NO_ISOLATION"), (0x400, "NO_SEH"), (0x800, "NO_BIND"), (0x1000, "APPCONTAINER"), (0x2000, "WDM_DRIVER"), (0x4000, "GUARD_CF"), (0x8000, "TERMINAL_SERVER_AWARE")])));
    let mut at = oh + 72;
    for name in ["SizeOfStackReserve", "SizeOfStackCommit", "SizeOfHeapReserve", "SizeOfHeapCommit"] {
        opt.push(p.hex(name, at, w).0);
        at += w as u64;
    }
    opt.push(p.hex("LoaderFlags", at, 4).0);
    let (n, ndirs) = p.num("NumberOfRvaAndSizes", at + 4, 4);
    opt.push(n);
    let dir_start = at + 8;
    let mut dirs = p.group(t!("데이터 디렉터리", "Data directories"), dir_start, ndirs.min(16) * 8);
    let mut dir = [(0u64, 0u64); 16];
    for i in 0..ndirs.min(16) as usize {
        let d = dir_start + i as u64 * 8;
        let rva = p.u32(d).unwrap_or(0);
        let size = p.u32(d + 4).unwrap_or(0);
        dir[i] = (rva, size);
        let mut g = p.group(DIR_NAMES[i], d, 8).with_value(if rva == 0 && size == 0 { "-".to_string() } else { format!("RVA 0x{rva:X}, {}", size_text(size)) });
        g.push(p.hex("VirtualAddress", d, 4).0);
        g.push(p.num("Size", d + 4, 4).0);
        dirs.push(g);
    }
    opt.push(dirs);
    nt.size = 24 + opt_size;
    nt.push(opt);
    root.push(nt);

    // 섹션 표
    let st = oh + opt_size;
    let mut secs = Vec::new();
    let mut table = p.group(t!("섹션 표", "Section table"), st, nsec * 40).with_value(tf!("섹션 {nsec}개", "{nsec} sections"));
    let mut last_raw_end = headers;
    for i in 0..nsec.min(96) {
        let s = st + i * 40;
        let (_, name) = p.ascii("Name", s, 8);
        let vsize = p.u32(s + 8).unwrap_or(0);
        let va = p.u32(s + 12).unwrap_or(0);
        let raw_size = p.u32(s + 16).unwrap_or(0);
        let raw = p.u32(s + 20).unwrap_or(0);
        let chr = p.u32(s + 36).unwrap_or(0);
        let mut g = p.group(name.clone(), s, 40).with_value(format!("RVA 0x{va:X}, {}", size_text(raw_size)));
        g.push(p.ascii("Name", s, 8).0);
        g.push(p.hex("VirtualSize", s + 8, 4).0);
        g.push(p.hex("VirtualAddress", s + 12, 4).0);
        g.push(p.hex("SizeOfRawData", s + 16, 4).0);
        g.push(p.hex("PointerToRawData", s + 20, 4).0);
        g.push(p.hex("PointerToRelocations", s + 24, 4).0);
        g.push(p.hex("PointerToLinenumbers", s + 28, 4).0);
        g.push(p.num("NumberOfRelocations", s + 32, 2).0);
        g.push(p.num("NumberOfLinenumbers", s + 34, 2).0);
        g.push(p.hex("Characteristics", s + 36, 4).0.note(&flags(chr, &[(0x20, "CODE"), (0x40, "INITIALIZED_DATA"), (0x80, "UNINITIALIZED_DATA"), (0x0200_0000, "DISCARDABLE"), (0x1000_0000, "SHARED"), (0x2000_0000, "EXECUTE"), (0x4000_0000, "READ"), (0x8000_0000, "WRITE")])));
        if raw_size > 0 {
            let cut = raw + raw_size > len;
            g.push(p.raw(t!("섹션 데이터", "Section data"), raw, raw_size.min(len.saturating_sub(raw))).bad_if(cut));
            last_raw_end = last_raw_end.max(raw + raw_size);
        }
        table.push(g);
        secs.push(Section { va, vsize, raw, raw_size });
    }
    root.push(table);

    // 진입점이 들어 있는 섹션
    if let Some(eo) = rva_to_off(&secs, headers, entry) {
        root.push(Node::leaf(t!("진입점", "Entry point"), eo, 1, format!("RVA 0x{entry:X} → {} 0x{eo:X}", t!("파일 위치", "file offset"))));
    }

    imports(p, &mut root, &secs, headers, dir[1], plus);
    exports(p, &mut root, &secs, headers, dir[0]);

    if dir[4].0 > 0 && dir[4].1 > 0 {
        // 보안 디렉터리는 RVA가 아니라 파일 위치
        root.push(p.raw(t!("디지털 서명 (인증서)", "Digital signature (certificate)"), dir[4].0, dir[4].1));
        last_raw_end = last_raw_end.max(dir[4].0 + dir[4].1);
    }
    if last_raw_end < len {
        root.push(p.raw(t!("오버레이 (섹션 뒤의 데이터)", "Overlay (data after the sections)"), last_raw_end, len - last_raw_end));
    }
    let kind = if is_dll { "DLL" } else if sub == 1 { t!("드라이버", "driver") } else { "EXE" };
    root.value = format!("{kind}, {machine_name}, {sub_name}");
    root
}

fn imports(p: &mut P, root: &mut Node, secs: &[Section], headers: u64, (rva, size): (u64, u64), plus: bool) {
    if rva == 0 || size == 0 {
        return;
    }
    let Some(start) = rva_to_off(secs, headers, rva) else { return };
    let mut g = p.group(t!("가져오는 함수 (Import)", "Imports"), start, size);
    let w: u64 = if plus { 8 } else { 4 };
    let ord_flag = if plus { 1u64 << 63 } else { 1u64 << 31 };
    let mut funcs = 0usize;
    let mut ndll = 0;
    for i in 0..1024u64 {
        let d = start + i * 20;
        let ilt = p.u32(d).unwrap_or(0);
        let name_rva = p.u32(d + 12).unwrap_or(0);
        let iat = p.u32(d + 16).unwrap_or(0);
        if (ilt == 0 && name_rva == 0 && iat == 0) || p.full() {
            break;
        }
        let dll = rva_to_off(secs, headers, name_rva).map(|o| p.cstr(o, 256)).unwrap_or_else(|| "?".into());
        let mut e = p.group(dll, d, 20);
        e.push(p.hex("OriginalFirstThunk", d, 4).0);
        e.push(p.hex("TimeDateStamp", d + 4, 4).0);
        e.push(p.hex("ForwarderChain", d + 8, 4).0);
        e.push(p.hex("Name", d + 12, 4).0);
        e.push(p.hex("FirstThunk", d + 16, 4).0);
        let thunks = if ilt != 0 { ilt } else { iat };
        let mut n = 0u64;
        if let Some(mut t) = rva_to_off(secs, headers, thunks) {
            loop {
                let Some(v) = p.uint(t, w as u8) else { break };
                if v == 0 || funcs >= LIST_LIMIT || p.full() {
                    break;
                }
                let name = if v & ord_flag != 0 {
                    tf!("서수 #{}", "ordinal #{}", v & 0xFFFF)
                } else {
                    rva_to_off(secs, headers, v & 0x7FFF_FFFF).map(|o| p.cstr(o + 2, 256)).unwrap_or_else(|| "?".into())
                };
                let (mut f, _) = p.hex(name, t, w as u8);
                f.value = format!("{} 0x{v:X}", if v & ord_flag != 0 { t!("서수", "ordinal") } else { t!("이름 RVA", "name RVA") });
                e.push(f);
                t += w;
                n += 1;
                funcs += 1;
            }
        }
        e.value = tf!("함수 {n}개", "{n} functions");
        g.push(e);
        ndll += 1;
    }
    g.value = tf!("DLL {ndll}개, 함수 {funcs}개", "{ndll} DLLs, {funcs} functions");
    root.push(g);
}

fn exports(p: &mut P, root: &mut Node, secs: &[Section], headers: u64, (rva, size): (u64, u64)) {
    if rva == 0 || size == 0 {
        return;
    }
    let Some(d) = rva_to_off(secs, headers, rva) else { return };
    let name = p.u32(d + 12).and_then(|r| rva_to_off(secs, headers, r)).map(|o| p.cstr(o, 256)).unwrap_or_default();
    let mut g = p.group(t!("내보내는 함수 (Export)", "Exports"), d, size);
    g.push(p.hex("Characteristics", d, 4).0);
    let (n, ts) = p.hex("TimeDateStamp", d + 4, 4);
    g.push(n.note(&unix_time(ts)));
    g.push(p.num("MajorVersion", d + 8, 2).0);
    g.push(p.num("MinorVersion", d + 10, 2).0);
    g.push(p.hex("Name", d + 12, 4).0.note(&name));
    let (n, base) = p.num("Base", d + 16, 4);
    g.push(n);
    let (n, nfunc) = p.num("NumberOfFunctions", d + 20, 4);
    g.push(n);
    let (n, nnames) = p.num("NumberOfNames", d + 24, 4);
    g.push(n);
    let (n, afunc) = p.hex("AddressOfFunctions", d + 28, 4);
    g.push(n);
    let (n, anames) = p.hex("AddressOfNames", d + 32, 4);
    g.push(n);
    let (n, aord) = p.hex("AddressOfNameOrdinals", d + 36, 4);
    g.push(n);
    let (fo, no, oo) = (rva_to_off(secs, headers, afunc), rva_to_off(secs, headers, anames), rva_to_off(secs, headers, aord));
    if let (Some(fo), Some(no), Some(oo)) = (fo, no, oo) {
        let mut list = p.group(t!("이름 목록", "Names"), no, nnames * 4);
        for i in 0..nnames.min(LIST_LIMIT as u64) {
            if p.full() {
                break;
            }
            let fname = p.u32(no + i * 4).and_then(|r| rva_to_off(secs, headers, r)).map(|o| p.cstr(o, 256)).unwrap_or_else(|| "?".into());
            let ord = p.u16(oo + i * 2).unwrap_or(0);
            let frva = p.u32(fo + ord * 4).unwrap_or(0);
            let forwarded = frva >= rva && frva < rva + size;
            let mut v = format!("{} {}, RVA 0x{frva:X}", t!("서수", "ordinal"), base + ord);
            if forwarded {
                let target = rva_to_off(secs, headers, frva).map(|o| p.cstr(o, 256)).unwrap_or_default();
                v += &format!(" → {target}");
            }
            list.push(Node::leaf(fname, no + i * 4, 4, v));
        }
        super::more(&mut list, nnames);
        g.push(list);
    }
    g.value = tf!("{name}, 함수 {nfunc}개", "{name}, {nfunc} functions");
    root.push(g);
}

#[cfg(test)]
mod tests {
    use super::super::*;

    /// Runs the template on rhex's own test executable (a real PE file).
    #[test]
    fn own_exe() {
        let mut v = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(Format::detect(&mut v), Some(Format::Pe));
        let root = parse(Format::Pe, &mut v);
        assert!(!root.bad, "a PE field was flagged as wrong");
        assert!(root.value.contains("EXE"), "{}", root.value);
        let has = |name: &str| root.children.iter().any(|c| c.name == name);
        assert!(has(t!("섹션 표", "Section table")));
        let imports = root.children.iter().find(|c| c.name == t!("가져오는 함수 (Import)", "Imports")).expect("no imports");
        let kernel = imports.children.iter().find(|d| d.name.eq_ignore_ascii_case("kernel32.dll")).expect("kernel32.dll not imported");
        assert!(kernel.children.iter().any(|f| f.name == "GetLastError" || f.name == "CloseHandle"));
    }
}

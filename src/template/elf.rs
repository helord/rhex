//! ELF executable / shared library / object file (Linux, BSD, Android …): ELF header,
//! program headers and section headers with their names. 32/64-bit, little and big endian.

use super::{flags, name_of, size_text, Node, P, LIST_LIMIT};

fn ph_type(t: u64) -> &'static str {
    name_of(t, &[(0, "NULL"), (1, "LOAD"), (2, "DYNAMIC"), (3, "INTERP"), (4, "NOTE"), (5, "SHLIB"), (6, "PHDR"), (7, "TLS"), (0x6474_E550, "GNU_EH_FRAME"), (0x6474_E551, "GNU_STACK"), (0x6474_E552, "GNU_RELRO"), (0x6474_E553, "GNU_PROPERTY")])
}

fn sh_type(t: u64) -> &'static str {
    name_of(t, &[(0, "NULL"), (1, "PROGBITS"), (2, "SYMTAB"), (3, "STRTAB"), (4, "RELA"), (5, "HASH"), (6, "DYNAMIC"), (7, "NOTE"), (8, "NOBITS"), (9, "REL"), (11, "DYNSYM"), (14, "INIT_ARRAY"), (15, "FINI_ARRAY"), (16, "PREINIT_ARRAY"), (17, "GROUP"), (0x6FFF_FFF6, "GNU_HASH"), (0x6FFF_FFFD, "VERDEF"), (0x6FFF_FFFE, "VERNEED"), (0x6FFF_FFFF, "VERSYM")])
}

pub fn parse(p: &mut P) -> Node {
    let len = p.len();
    let class = p.u8(4).unwrap_or(0);
    let data = p.u8(5).unwrap_or(0);
    let is64 = class == 2;
    p.be = data == 2;
    let mut root = p.group(t!("ELF 실행 파일", "ELF executable"), 0, len);

    let ehsize = if is64 { 64 } else { 52 };
    let mut eh = p.group(t!("ELF 헤더", "ELF header"), 0, ehsize);
    let mut id = p.group("e_ident", 0, 16);
    let ok = p.bytes(0, 4) == b"\x7FELF";
    id.push(p.raw(t!("서명", "Magic"), 0, 4).note(if ok { "\"\\x7FELF\" ✓" } else { "✗" }).bad_if(!ok));
    let (n, _) = p.num("EI_CLASS", 4, 1);
    id.push(n.note(match class {
        1 => "ELF32",
        2 => "ELF64",
        _ => "?",
    }).bad_if(!matches!(class, 1 | 2)));
    let (n, _) = p.num("EI_DATA", 5, 1);
    id.push(n.note(match data {
        1 => t!("리틀 엔디언", "little endian"),
        2 => t!("빅 엔디언", "big endian"),
        _ => "?",
    }));
    id.push(p.num("EI_VERSION", 6, 1).0);
    let (n, abi) = p.num("EI_OSABI", 7, 1);
    id.push(n.note(name_of(abi, &[(0, "System V"), (1, "HP-UX"), (2, "NetBSD"), (3, "Linux"), (6, "Solaris"), (9, "FreeBSD"), (12, "OpenBSD"), (97, "ARM"), (255, "standalone")])));
    id.push(p.num("EI_ABIVERSION", 8, 1).0);
    id.push(p.raw("EI_PAD", 9, 7));
    eh.push(id);

    let (n, ty) = p.num("e_type", 16, 2);
    let ty_name = name_of(ty, &[(0, "NONE"), (1, t!("REL (오브젝트 파일)", "REL (object file)")), (2, t!("EXEC (실행 파일)", "EXEC (executable)")), (3, t!("DYN (공유 라이브러리/PIE)", "DYN (shared object / PIE)")), (4, t!("CORE (코어 덤프)", "CORE (core dump)"))]);
    eh.push(n.note(ty_name));
    let (n, mach) = p.hex("e_machine", 18, 2);
    let mach_name = name_of(mach, &[(3, "x86"), (0x3E, "x86-64"), (0x28, "ARM"), (0xB7, "AArch64"), (0xF3, "RISC-V"), (8, "MIPS"), (0x14, "PowerPC"), (0x15, "PowerPC64"), (0x16, "S390"), (0x2B, "SPARC V9"), (0x102, "LoongArch")]);
    eh.push(n.note(mach_name));
    eh.push(p.num("e_version", 20, 4).0);
    let w: u8 = if is64 { 8 } else { 4 };
    let wl = w as u64;
    eh.push(p.hex("e_entry", 24, w).0);
    let (n, phoff) = p.hex("e_phoff", 24 + wl, w);
    eh.push(n);
    let (n, shoff) = p.hex("e_shoff", 24 + 2 * wl, w);
    eh.push(n);
    let b = 24 + 3 * wl;
    eh.push(p.hex("e_flags", b, 4).0);
    eh.push(p.num("e_ehsize", b + 4, 2).0);
    let (n, phentsize) = p.num("e_phentsize", b + 6, 2);
    eh.push(n);
    let (n, phnum) = p.num("e_phnum", b + 8, 2);
    eh.push(n);
    let (n, shentsize) = p.num("e_shentsize", b + 10, 2);
    eh.push(n);
    let (n, shnum) = p.num("e_shnum", b + 12, 2);
    eh.push(n);
    let (n, shstrndx) = p.num("e_shstrndx", b + 14, 2);
    eh.push(n);
    root.push(eh);

    // 프로그램 헤더
    if phoff > 0 && phnum > 0 && phentsize > 0 {
        let mut g = p.group(t!("프로그램 헤더", "Program headers"), phoff, phnum * phentsize).with_value(tf!("{phnum}개", "{phnum} entries"));
        for i in 0..phnum.min(LIST_LIMIT as u64) {
            if p.full() {
                break;
            }
            let h = phoff + i * phentsize;
            let t = p.u32(h).unwrap_or(0);
            let (fl_at, off_at) = if is64 { (h + 4, h + 8) } else { (h + 24, h + 4) };
            let fl = p.u32(fl_at).unwrap_or(0);
            let rwx = format!("{}{}{}", if fl & 4 != 0 { 'R' } else { '-' }, if fl & 2 != 0 { 'W' } else { '-' }, if fl & 1 != 0 { 'X' } else { '-' });
            let mut e = p.group(format!("{} {}", ph_type(t), i), h, phentsize).with_value(rwx.clone());
            e.push(p.hex("p_type", h, 4).0.note(ph_type(t)));
            let (offset, filesz);
            if is64 {
                e.push(p.hex("p_flags", fl_at, 4).0.note(&rwx));
                let (n, o) = p.hex("p_offset", off_at, 8);
                e.push(n);
                e.push(p.hex("p_vaddr", h + 16, 8).0);
                e.push(p.hex("p_paddr", h + 24, 8).0);
                let (n, fs) = p.hex("p_filesz", h + 32, 8);
                e.push(n);
                e.push(p.hex("p_memsz", h + 40, 8).0);
                e.push(p.hex("p_align", h + 48, 8).0);
                (offset, filesz) = (o, fs);
            } else {
                let (n, o) = p.hex("p_offset", off_at, 4);
                e.push(n);
                e.push(p.hex("p_vaddr", h + 8, 4).0);
                e.push(p.hex("p_paddr", h + 12, 4).0);
                let (n, fs) = p.hex("p_filesz", h + 16, 4);
                e.push(n);
                e.push(p.hex("p_memsz", h + 20, 4).0);
                e.push(p.hex("p_flags", fl_at, 4).0.note(&rwx));
                e.push(p.hex("p_align", h + 28, 4).0);
                (offset, filesz) = (o, fs);
            }
            if t == 3 {
                let interp = p.cstr(offset, filesz.min(256));
                e.value = format!("{rwx} {interp}");
                e.push(Node::leaf(t!("인터프리터", "Interpreter"), offset, filesz, format!("\"{interp}\"")));
            } else if filesz > 0 {
                e.push(p.raw(t!("내용", "Contents"), offset, filesz.min(len.saturating_sub(offset))).bad_if(offset + filesz > len));
            }
            g.push(e);
        }
        root.push(g);
    }

    // 섹션 헤더 (이름은 .shstrtab에서)
    if shoff > 0 && shnum > 0 && shentsize > 0 {
        let sh = |i: u64| shoff + i * shentsize;
        let strtab = if is64 { p.u64(sh(shstrndx) + 24) } else { p.u32(sh(shstrndx) + 16) }.unwrap_or(0);
        let mut g = p.group(t!("섹션 헤더", "Section headers"), shoff, shnum * shentsize).with_value(tf!("{shnum}개", "{shnum} entries"));
        for i in 0..shnum.min(LIST_LIMIT as u64) {
            if p.full() {
                break;
            }
            let h = sh(i);
            let name_off = p.u32(h).unwrap_or(0);
            let name = if strtab > 0 { p.cstr(strtab + name_off, 128) } else { String::new() };
            let t = p.u32(h + 4).unwrap_or(0);
            let label = if name.is_empty() { format!("[{i}]") } else { format!("[{i}] {name}") };
            let mut e = p.group(label, h, shentsize);
            e.push(p.hex("sh_name", h, 4).0.note(&name));
            e.push(p.hex("sh_type", h + 4, 4).0.note(sh_type(t)));
            let (offset, size);
            if is64 {
                let (n, fl) = p.hex("sh_flags", h + 8, 8);
                e.push(n.note(&flags(fl, &[(1, "WRITE"), (2, "ALLOC"), (4, "EXECINSTR"), (0x10, "MERGE"), (0x20, "STRINGS"), (0x400, "TLS")])));
                e.push(p.hex("sh_addr", h + 16, 8).0);
                let (n, o) = p.hex("sh_offset", h + 24, 8);
                e.push(n);
                let (n, s) = p.hex("sh_size", h + 32, 8);
                e.push(n);
                e.push(p.num("sh_link", h + 40, 4).0);
                e.push(p.num("sh_info", h + 44, 4).0);
                e.push(p.hex("sh_addralign", h + 48, 8).0);
                e.push(p.hex("sh_entsize", h + 56, 8).0);
                (offset, size) = (o, s);
            } else {
                let (n, fl) = p.hex("sh_flags", h + 8, 4);
                e.push(n.note(&flags(fl, &[(1, "WRITE"), (2, "ALLOC"), (4, "EXECINSTR"), (0x10, "MERGE"), (0x20, "STRINGS"), (0x400, "TLS")])));
                e.push(p.hex("sh_addr", h + 12, 4).0);
                let (n, o) = p.hex("sh_offset", h + 16, 4);
                e.push(n);
                let (n, s) = p.hex("sh_size", h + 20, 4);
                e.push(n);
                e.push(p.num("sh_link", h + 24, 4).0);
                e.push(p.num("sh_info", h + 28, 4).0);
                e.push(p.hex("sh_addralign", h + 32, 4).0);
                e.push(p.hex("sh_entsize", h + 36, 4).0);
                (offset, size) = (o, s);
            }
            e.value = format!("{}, {}", sh_type(t), size_text(size));
            if t != 8 && t != 0 && size > 0 {
                e.push(p.raw(t!("섹션 데이터", "Section data"), offset, size.min(len.saturating_sub(offset))).bad_if(offset + size > len));
            }
            g.push(e);
        }
        root.push(g);
    }
    root.value = format!("{}, {mach_name}, {ty_name}", if is64 { "ELF64" } else { "ELF32" });
    root
}

#[cfg(test)]
mod tests {
    use super::super::*;

    /// Minimal 64-bit little-endian ELF: header, one PT_INTERP program header,
    /// and two sections (null + .shstrtab).
    #[test]
    fn elf64_minimal() {
        let mut v = vec![0u8; 64];
        v[..4].copy_from_slice(b"\x7FELF");
        v[4] = 2;
        v[5] = 1;
        v[6] = 1;
        let put16 = |v: &mut Vec<u8>, at: usize, x: u16| v[at..at + 2].copy_from_slice(&x.to_le_bytes());
        let put32 = |v: &mut Vec<u8>, at: usize, x: u32| v[at..at + 4].copy_from_slice(&x.to_le_bytes());
        let put64 = |v: &mut Vec<u8>, at: usize, x: u64| v[at..at + 8].copy_from_slice(&x.to_le_bytes());
        put16(&mut v, 16, 3);
        put16(&mut v, 18, 0x3E);
        put32(&mut v, 20, 1);
        put64(&mut v, 24, 0x1000);
        put64(&mut v, 32, 64); // phoff
        put16(&mut v, 52, 64);
        put16(&mut v, 54, 56);
        put16(&mut v, 56, 1);
        put16(&mut v, 58, 64);
        put16(&mut v, 60, 2);
        put16(&mut v, 62, 1);
        // program header at 64
        v.resize(64 + 56, 0);
        let interp = b"/lib64/ld-linux-x86-64.so.2\0";
        let interp_at = 120u64;
        put32(&mut v, 64, 3);
        put32(&mut v, 68, 4);
        put64(&mut v, 72, interp_at);
        put64(&mut v, 96, interp.len() as u64);
        v.extend_from_slice(interp);
        let strtab_at = v.len() as u64;
        v.extend_from_slice(b"\0.shstrtab\0");
        let shoff = v.len() as u64;
        put64(&mut v, 40, shoff);
        v.resize(shoff as usize + 128, 0);
        let s1 = shoff as usize + 64;
        put32(&mut v, s1, 1);
        put32(&mut v, s1 + 4, 3);
        put64(&mut v, s1 + 24, strtab_at);
        put64(&mut v, s1 + 32, 11);

        assert_eq!(Format::detect(&mut v), Some(Format::Elf));
        let root = parse(Format::Elf, &mut v);
        assert!(!root.bad, "{root:#?}");
        assert!(root.value.contains("ELF64") && root.value.contains("x86-64"), "{}", root.value);
        let ph = &root.children[1];
        assert!(ph.children[0].value.contains("ld-linux"), "{}", ph.children[0].value);
        let sh = &root.children[2];
        assert_eq!(sh.children[1].name, "[1] .shstrtab");
    }
}

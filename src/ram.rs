//! RAM 편집기: 다른 프로세스의 가상 메모리를 데이터 소스로 연다.
//! 보호된 프로세스(PPL)·안티 치트로 막힌 프로세스는 다루지 않는다(커널 드라이버나 우회 없음).

use crate::source::DataSource;
use std::collections::{HashMap, HashSet};
use std::io;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows_sys::Win32::Security::{AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows_sys::Win32::System::Threading::*;

const PAGE: u64 = 4096;

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// 32 또는 64, 알 수 없으면 0
    pub bits: u8,
}

/// 메모리 영역 하나 (VirtualQueryEx 결과).
#[derive(Clone, Debug)]
pub struct Region {
    pub base: u64,
    pub size: u64,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
    pub module: String,
}

impl Region {
    pub fn readable(&self) -> bool {
        self.state == MEM_COMMIT && self.protect != 0 && self.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
    }
    pub fn state_name(&self) -> &'static str {
        match self.state {
            MEM_COMMIT => t!("커밋", "commit"),
            MEM_RESERVE => t!("예약", "reserve"),
            _ => t!("사용 안 함", "free"),
        }
    }
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            MEM_IMAGE => t!("이미지", "image"),
            MEM_MAPPED => t!("매핑", "mapped"),
            MEM_PRIVATE => t!("개인", "private"),
            _ => "",
        }
    }
    pub fn protect_name(&self) -> String {
        if self.state != MEM_COMMIT {
            return String::new();
        }
        let base = match self.protect & 0xFF {
            PAGE_NOACCESS => "---",
            PAGE_READONLY => "R--",
            PAGE_READWRITE => "RW-",
            PAGE_WRITECOPY => "RC-",
            PAGE_EXECUTE => "--X",
            PAGE_EXECUTE_READ => "R-X",
            PAGE_EXECUTE_READWRITE => "RWX",
            PAGE_EXECUTE_WRITECOPY => "RCX",
            _ => "?",
        };
        let mut s = base.to_string();
        if self.protect & PAGE_GUARD != 0 {
            s += t!(" 보호", " guard");
        }
        if self.protect & PAGE_NOCACHE != 0 {
            s += t!(" 캐시 없음", " no-cache");
        }
        s
    }
}

fn wide_to_string(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

fn is_wow64(h: HANDLE) -> Option<bool> {
    let mut w = 0;
    (unsafe { IsWow64Process(h, &mut w) } != 0).then_some(w != 0)
}

/// 실행 중인 프로세스 목록.
pub fn processes() -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let pid = e.th32ProcessID;
            let mut bits = 0;
            if pid != 0 {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !h.is_null() {
                    bits = match is_wow64(h) {
                        Some(true) => 32,
                        Some(false) => 64,
                        None => 0,
                    };
                    CloseHandle(h);
                }
            }
            out.push(ProcessInfo { pid, name: wide_to_string(&e.szExeFile), bits });
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

/// 관리자 권한일 때 SeDebugPrivilege를 켜서 다른 사용자의 프로세스도 열 수 있게 한다. 실패해도 무시.
pub fn enable_debug_privilege() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) == 0 {
            return false;
        }
        let name: Vec<u16> = "SeDebugPrivilege".encode_utf16().chain(Some(0)).collect();
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        let mut ok = LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) != 0;
        if ok {
            let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            ok = AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0
                && windows_sys::Win32::Foundation::GetLastError() == 0;
        }
        CloseHandle(token);
        ok
    }
}

pub struct RamSource {
    h: HANDLE,
    len: u64,
    regions: Vec<Region>,
    ranges: Vec<(u64, u64)>,
    writable: bool,
    /// 읽기 실패한 페이지 (영역 정보가 바뀐 경우)
    bad: HashSet<u64>,
}

unsafe impl Send for RamSource {}

impl Drop for RamSource {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.h) };
    }
}

impl RamSource {
    pub fn open(pid: u32) -> io::Result<Self> {
        let full = PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION | PROCESS_QUERY_INFORMATION;
        let mut writable = true;
        let mut h = unsafe { OpenProcess(full, 0, pid) };
        if h.is_null() {
            writable = false;
            h = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid) };
        }
        if h.is_null() {
            let e = io::Error::last_os_error();
            let hint = if e.raw_os_error() == Some(5) { t!(" (권한이 없거나 보호된 프로세스입니다. 관리자 권한으로 실행해 보세요.)", " (Access denied or protected process. Try running as administrator.)") } else { "" };
            return Err(io::Error::new(e.kind(), tf!("프로세스 {pid}를 열 수 없습니다: {e}{hint}", "Cannot open process {pid}: {e}{hint}")));
        }
        let wow = is_wow64(h).unwrap_or(false);
        let len = if wow || cfg!(target_pointer_width = "32") {
            1u64 << 32
        } else {
            let mut si: SYSTEM_INFO = unsafe { std::mem::zeroed() };
            unsafe { GetSystemInfo(&mut si) };
            (si.lpMaximumApplicationAddress as u64 + 1).next_multiple_of(0x10000)
        };
        let mut s = Self { h, len, regions: Vec::new(), ranges: Vec::new(), writable, bad: HashSet::new() };
        s.refresh();
        Ok(s)
    }

    pub fn writable(&self) -> bool {
        self.writable
    }

    /// 영역 지도를 다시 만든다.
    pub fn refresh(&mut self) {
        let mut regions = Vec::new();
        let mut names: HashMap<u64, String> = HashMap::new();
        let mut addr = 0u64;
        while addr < self.len {
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let n = unsafe { VirtualQueryEx(self.h, addr as *const _, &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
            if n == 0 {
                break;
            }
            let base = mbi.BaseAddress as u64;
            let size = mbi.RegionSize as u64;
            if size == 0 {
                break;
            }
            let mut module = String::new();
            if mbi.Type == MEM_IMAGE || mbi.Type == MEM_MAPPED {
                let ab = mbi.AllocationBase as u64;
                module = names
                    .entry(ab)
                    .or_insert_with(|| {
                        let mut buf = [0u16; 520];
                        let n = unsafe { K32GetMappedFileNameW(self.h, ab as *const _, buf.as_mut_ptr(), buf.len() as u32) };
                        let full = String::from_utf16_lossy(&buf[..n as usize]);
                        full.rsplit('\\').next().unwrap_or("").to_string()
                    })
                    .clone();
            }
            regions.push(Region { base, size: size.min(self.len - base), state: mbi.State, protect: mbi.Protect, kind: mbi.Type, module });
            addr = base + size;
        }
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for r in regions.iter().filter(|r| r.readable()) {
            match ranges.last_mut() {
                Some(l) if l.1 == r.base => l.1 = r.base + r.size,
                _ => ranges.push((r.base, r.base + r.size)),
            }
        }
        self.regions = regions;
        self.ranges = ranges;
        self.bad.clear();
    }

    fn read_raw(&self, addr: u64, buf: &mut [u8]) -> bool {
        let mut got = 0usize;
        unsafe { ReadProcessMemory(self.h, addr as *const _, buf.as_mut_ptr() as *mut _, buf.len(), &mut got) != 0 && got == buf.len() }
    }

    fn page_readable(&self, page: u64) -> bool {
        if self.bad.contains(&page) {
            return false;
        }
        let i = self.ranges.partition_point(|r| r.1 <= page * PAGE);
        self.ranges.get(i).is_some_and(|r| r.0 <= page * PAGE)
    }
}

impl DataSource for RamSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(self.len - offset) as usize;
        let buf = &mut buf[..n];
        buf.fill(0);
        let end = offset + n as u64;
        let mut i = self.ranges.partition_point(|r| r.1 <= offset);
        while i < self.ranges.len() && self.ranges[i].0 < end {
            let (rs, re) = self.ranges[i];
            let (a, b) = (rs.max(offset), re.min(end));
            let slice = &mut buf[(a - offset) as usize..(b - offset) as usize];
            if !self.read_raw(a, slice) {
                // 한꺼번에 실패하면 페이지 단위로
                let mut p = a;
                while p < b {
                    let q = ((p / PAGE + 1) * PAGE).min(b);
                    let s = &mut buf[(p - offset) as usize..(q - offset) as usize];
                    if !self.read_raw(p, s) {
                        s.fill(0);
                        self.bad.insert(p / PAGE);
                    }
                    p = q;
                }
            }
            i += 1;
        }
        Ok(n)
    }

    fn unreadable(&mut self, offset: u64, out: &mut [bool]) {
        let mut k = 0usize;
        while k < out.len() {
            let pos = offset + k as u64;
            let page = pos / PAGE;
            let next = ((page + 1) * PAGE - pos).min((out.len() - k) as u64) as usize;
            if !self.page_readable(page) {
                out[k..k + next].fill(true);
            }
            k += next;
        }
    }

    fn data_ranges(&self) -> Option<&[(u64, u64)]> {
        Some(&self.ranges)
    }

    fn fixed_size(&self) -> bool {
        true
    }

    fn read_only(&self) -> bool {
        !self.writable
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, t!("쓰기 권한 없이 열린 프로세스입니다.", "The process was opened without write access.")));
        }
        let mut written = 0usize;
        let ok = unsafe { WriteProcessMemory(self.h, offset as *const _, data.as_ptr() as *const _, data.len(), &mut written) != 0 && written == data.len() };
        if ok {
            return Ok(());
        }
        // 보호 속성 때문이면 잠깐 쓰기 가능으로 바꿨다가 되돌린다
        let mut old = 0u32;
        if unsafe { VirtualProtectEx(self.h, offset as *const _, data.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let ok = unsafe { WriteProcessMemory(self.h, offset as *const _, data.as_ptr() as *const _, data.len(), &mut written) != 0 && written == data.len() };
        let err = io::Error::last_os_error();
        let mut tmp = 0u32;
        unsafe { VirtualProtectEx(self.h, offset as *const _, data.len(), old, &mut tmp) };
        if ok { Ok(()) } else { Err(err) }
    }

    fn invalidate(&mut self) {
        self.refresh();
    }

    fn regions(&self) -> &[Region] {
        &self.regions
    }

    fn foldable(&self) -> Vec<(u64, u64)> {
        // 읽을 수 있는 구간 사이의 빈 곳
        let mut out = Vec::new();
        let mut pos = 0u64;
        for &(s, e) in &self.ranges {
            if s > pos {
                out.push((pos, s));
            }
            pos = e;
        }
        if pos < self.len {
            out.push((pos, self.len));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 자기 자신 프로세스를 열어서 알려진 버퍼를 읽고 써 본다.
    #[test]
    fn read_write_own_process() {
        let mut data = vec![0u8; 10000];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let addr = data.as_ptr() as u64;
        let pid = std::process::id();
        let mut src = RamSource::open(pid).unwrap();
        assert!(src.len() > addr);
        let mut buf = vec![0u8; 100];
        src.read_at(addr + 50, &mut buf).unwrap();
        assert_eq!(&buf[..], &data[50..150]);
        let mut un = vec![false; 100];
        src.unreadable(addr + 50, &mut un);
        assert!(un.iter().all(|x| !x));
        // 0번지 부근은 읽을 수 없다
        let mut un0 = vec![false; 16];
        src.unreadable(0, &mut un0);
        assert!(un0.iter().all(|x| *x));
        src.write_at(addr + 10, b"RHEX").unwrap();
        let data = std::hint::black_box(data);
        assert_eq!(&data[10..14], b"RHEX");
        assert!(src.regions().iter().any(|r| r.module.to_lowercase().ends_with(".exe")));
        assert!(processes().iter().any(|p| p.pid == pid));
    }

    /// 다른 프로세스 메모리: 이 시험이 띄운 ping.exe에 쓰고 되돌린 뒤 끈다.
    /// 관리자 권한으로 돌리면 디버그 권한 경로도 함께 확인한다. (`--ignored`로만 실행)
    #[test]
    #[ignore]
    fn read_write_other_process() {
        let admin = crate::disk::is_admin();
        if admin {
            assert!(enable_debug_privilege(), "디버그 권한을 켤 수 없음");
        }
        let mut child = std::process::Command::new("ping.exe").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().expect("ping 실행 실패");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let result = std::panic::catch_unwind(|| {
            let mut src = RamSource::open(child.id()).unwrap();
            assert!(src.writable(), "쓰기 권한으로 열리지 않음");
            assert!(src.regions().iter().any(|r| r.module.to_lowercase().ends_with("ping.exe")), "모듈 이름 없음");
            // 개인 RW 영역 하나에 써 보고 원래 값으로 되돌린다
            let r = src
                .regions()
                .iter()
                .find(|r| r.readable() && r.kind == MEM_PRIVATE && r.protect & 0xFF == PAGE_READWRITE && r.size >= 0x1000)
                .cloned()
                .expect("쓸 수 있는 영역 없음");
            let at = r.base + 0x100;
            let mut orig = [0u8; 8];
            src.read_at(at, &mut orig).unwrap();
            src.write_at(at, b"RHEXTEST").unwrap();
            let mut got = [0u8; 8];
            src.read_at(at, &mut got).unwrap();
            assert_eq!(&got, b"RHEXTEST");
            src.write_at(at, &orig).unwrap();
            src.read_at(at, &mut got).unwrap();
            assert_eq!(got, orig);
            println!("다른 프로세스 읽기/쓰기 OK (관리자: {admin}, 주소 {at:#x})");
        });
        let _ = child.kill();
        let _ = child.wait();
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
    }
}

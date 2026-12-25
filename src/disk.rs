//! 디스크 편집기: 논리 디스크(볼륨)·물리 디스크를 섹터 정렬 입출력으로 읽고 쓴다.
//! 쓰기 전에는 관련 볼륨을 잠그고 마운트 해제하며, Windows가 설치된 디스크에는 쓰지 않는다.

use crate::source::DataSource;
use std::collections::{HashMap, HashSet};
use std::io;
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::*;

const PAGE: u64 = 64 * 1024;
const MAX_PAGES: usize = 128;
const ALIGN: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskKind {
    Logical,
    Removable,
    Floppy,
    Optical,
    Physical,
}

impl DiskKind {
    pub fn label(self) -> &'static str {
        match self {
            DiskKind::Logical => t!("논리 디스크", "Logical disk"),
            DiskKind::Removable => t!("이동식 디스크", "Removable disk"),
            DiskKind::Floppy => t!("플로피 디스크", "Floppy disk"),
            DiskKind::Optical => t!("광 디스크", "Optical disk"),
            DiskKind::Physical => t!("물리 디스크", "Physical disk"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiskInfo {
    /// \\.\C: 또는 \\.\PhysicalDrive0
    pub path: String,
    /// 화면에 보일 이름
    pub name: String,
    pub kind: DiskKind,
    pub size: Option<u64>,
    /// 하드웨어 ID (제조사 제품명)
    pub hw: String,
    pub fs: String,
    /// Windows가 설치된 디스크(또는 그 볼륨)
    pub system: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_raw(path: &str, access: u32, flags: u32) -> io::Result<HANDLE> {
    let w = wide(path);
    let h = unsafe { CreateFileW(w.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, flags, std::ptr::null_mut()) };
    if h == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(h) }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn ioctl_out<T>(h: HANDLE, code: u32, input: &[u8], out: &mut T) -> bool {
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            code,
            if input.is_empty() { std::ptr::null() } else { input.as_ptr() as *const _ },
            input.len() as u32,
            out as *mut T as *mut _,
            std::mem::size_of::<T>() as u32,
            &mut ret,
            std::ptr::null_mut(),
        ) != 0
    }
}

fn ioctl_buf(h: HANDLE, code: u32, input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut ret = 0u32;
    let ok = unsafe {
        DeviceIoControl(h, code, if input.is_empty() { std::ptr::null() } else { input.as_ptr() as *const _ }, input.len() as u32, out.as_mut_ptr() as *mut _, out.len() as u32, &mut ret, std::ptr::null_mut()) != 0
    };
    ok.then_some(ret as usize)
}

fn geometry(h: HANDLE) -> Option<(u64, u32)> {
    let mut g: DISK_GEOMETRY_EX = unsafe { std::mem::zeroed() };
    ioctl_out(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut g).then(|| (g.DiskSize as u64, g.Geometry.BytesPerSector.max(1)))
}

fn length_info(h: HANDLE) -> Option<u64> {
    let mut l = GET_LENGTH_INFORMATION { Length: 0 };
    ioctl_out(h, IOCTL_DISK_GET_LENGTH_INFO, &[], &mut l).then_some(l.Length as u64)
}

/// 볼륨이 걸쳐 있는 물리 디스크 번호들.
fn volume_disks(h: HANDLE) -> Vec<u32> {
    let mut buf = vec![0u8; 1024];
    let Some(_) = ioctl_buf(h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut buf) else { return Vec::new() };
    let n = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    // DISK_EXTENT는 8바이트 정렬: 개수(4) + 여백(4) 다음부터 24바이트씩
    (0..n.min(40)).map(|i| u32::from_le_bytes(buf[8 + i * 24..12 + i * 24].try_into().unwrap())).collect()
}

fn hardware_id(h: HANDLE) -> String {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
    let input = unsafe { std::slice::from_raw_parts(&q as *const _ as *const u8, std::mem::size_of::<STORAGE_PROPERTY_QUERY>()) };
    let mut buf = vec![0u8; 1024];
    let Some(n) = ioctl_buf(h, IOCTL_STORAGE_QUERY_PROPERTY, input, &mut buf) else { return String::new() };
    let d = &buf[..n];
    let s_at = |off: usize| -> String {
        if off == 0 || off >= d.len() {
            return String::new();
        }
        let end = d[off..].iter().position(|&b| b == 0).map(|p| off + p).unwrap_or(d.len());
        String::from_utf8_lossy(&d[off..end]).trim().to_string()
    };
    let rd = |o: usize| u32::from_le_bytes(d.get(o..o + 4).map(|x| x.try_into().unwrap()).unwrap_or([0; 4])) as usize;
    let vendor = s_at(rd(12));
    let product = s_at(rd(16));
    [vendor, product].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Windows가 설치된 볼륨의 드라이브 문자 ("C:")와 그 물리 디스크 번호들.
pub fn system_volume() -> (String, Vec<u32>) {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    let disks = open_raw(&format!("\\\\.\\{sys}"), 0, 0).map(|h| {
        let h = Handle(h);
        volume_disks(h.0)
    });
    (sys, disks.unwrap_or_default())
}

/// 열 수 있는 디스크 목록 (관리자 권한이 없어도 이름·크기 정도는 알 수 있다).
pub fn list() -> Vec<DiskInfo> {
    let (sys_letter, sys_disks) = system_volume();
    let mut out = Vec::new();
    // 논리 디스크
    let mut buf = [0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    for root in String::from_utf16_lossy(&buf[..n.min(buf.len())]).split('\0').filter(|s| !s.is_empty()) {
        let letter = root.trim_end_matches('\\').to_uppercase();
        let wroot = wide(root);
        let ty = unsafe { GetDriveTypeW(wroot.as_ptr()) };
        let kind = match ty {
            2 if letter == "A:" || letter == "B:" => DiskKind::Floppy,
            2 => DiskKind::Removable,
            3 => DiskKind::Logical,
            5 => DiskKind::Optical,
            _ => continue, // 네트워크·RAM 디스크 등
        };
        let mut label = [0u16; 261];
        let mut fsname = [0u16; 261];
        let has_vol = unsafe {
            GetVolumeInformationW(wroot.as_ptr(), label.as_mut_ptr(), label.len() as u32, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), fsname.as_mut_ptr(), fsname.len() as u32)
        } != 0;
        let lab = if has_vol { String::from_utf16_lossy(&label[..label.iter().position(|&c| c == 0).unwrap_or(0)]) } else { String::new() };
        let fs = if has_vol { String::from_utf16_lossy(&fsname[..fsname.iter().position(|&c| c == 0).unwrap_or(0)]) } else { String::new() };
        let path = format!("\\\\.\\{letter}");
        let (mut size, mut hw) = (None, String::new());
        if let Ok(h) = open_raw(&path, 0, 0) {
            let h = Handle(h);
            size = length_info(h.0);
            hw = hardware_id(h.0);
        }
        if size.is_none() && has_vol {
            // 권한이 없으면 파일 시스템 크기로 대신 표시
            let mut total = 0u64;
            unsafe { GetDiskFreeSpaceExW(wroot.as_ptr(), std::ptr::null_mut(), &mut total, std::ptr::null_mut()) };
            if total > 0 {
                size = Some(total);
            }
        }
        let name = if lab.is_empty() { letter.clone() } else { format!("{letter} {lab}") };
        out.push(DiskInfo { path, name, kind, size, hw, fs, system: letter == sys_letter });
    }
    // 물리 디스크
    let mut misses = 0;
    for i in 0..64u32 {
        let path = format!("\\\\.\\PhysicalDrive{i}");
        match open_raw(&path, 0, 0) {
            Ok(h) => {
                misses = 0;
                let h = Handle(h);
                let size = geometry(h.0).map(|(s, _)| s);
                out.push(DiskInfo { name: tf!("디스크 {i}", "Disk {i}"), path, kind: DiskKind::Physical, size, hw: hardware_id(h.0), fs: String::new(), system: sys_disks.contains(&i) });
            }
            Err(_) => {
                misses += 1;
                if misses > 4 {
                    break;
                }
            }
        }
    }
    out
}

/// 섹터 정렬 버퍼 (FILE_FLAG_NO_BUFFERING 요구 사항).
struct AlignedBuf {
    v: Vec<u8>,
    off: usize,
    len: usize,
}

impl AlignedBuf {
    fn new(len: usize) -> Self {
        let v = vec![0u8; len + ALIGN];
        let off = (ALIGN - (v.as_ptr() as usize % ALIGN)) % ALIGN;
        Self { v, off, len }
    }
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.v[self.off..self.off + self.len]
    }
    fn as_ref(&self) -> &[u8] {
        &self.v[self.off..self.off + self.len]
    }
}

pub struct DiskSource {
    h: HANDLE,
    len: u64,
    sector: u32,
    /// 입출력 단위 (섹터 크기, 파일이면 4096)
    unit: u64,
    readonly: bool,
    is_volume: bool,
    disk_number: Option<u32>,
    system: bool,
    cache: HashMap<u64, (Box<[u8]>, u64)>,
    tick: u64,
    bad: HashSet<u64>,
    locks: Vec<HANDLE>,
}

unsafe impl Send for DiskSource {}

impl Drop for DiskSource {
    fn drop(&mut self) {
        self.end_write();
        unsafe { CloseHandle(self.h) };
    }
}

impl DiskSource {
    /// 디스크·볼륨(또는 테스트용 일반 파일)을 연다.
    pub fn open(path: &str, readonly: bool) -> io::Result<Self> {
        let access = if readonly { GENERIC_READ } else { GENERIC_READ | GENERIC_WRITE };
        let h = open_raw(path, access, FILE_FLAG_NO_BUFFERING).map_err(|e| {
            let hint = if e.raw_os_error() == Some(5) { t!(" (디스크를 열려면 관리자 권한이 필요합니다.)", " (Administrator rights are needed to open disks.)") } else { "" };
            io::Error::new(e.kind(), tf!("{path}을(를) 열 수 없습니다: {e}{hint}", "Cannot open {path}: {e}{hint}"))
        })?;
        let device = path.starts_with("\\\\.\\");
        let (len, sector) = if device {
            let g = geometry(h);
            let len = length_info(h).or(g.map(|x| x.0)).unwrap_or(0);
            (len, g.map(|x| x.1).unwrap_or(512))
        } else {
            let mut sz = 0i64;
            unsafe { GetFileSizeEx(h, &mut sz) };
            (sz as u64, 512)
        };
        let upper = path.to_uppercase();
        let is_volume = device && !upper.contains("PHYSICALDRIVE");
        let (sys_letter, sys_disks) = system_volume();
        let disk_number = if upper.contains("PHYSICALDRIVE") { upper.rsplit("PHYSICALDRIVE").next().and_then(|n| n.parse().ok()) } else { None };
        let system = (is_volume && upper.ends_with(&sys_letter)) || disk_number.is_some_and(|n| sys_disks.contains(&n));
        Ok(Self {
            h,
            len,
            sector,
            unit: if device { sector as u64 } else { ALIGN as u64 },
            readonly,
            is_volume,
            disk_number,
            system,
            cache: HashMap::new(),
            tick: 0,
            bad: HashSet::new(),
            locks: Vec::new(),
        })
    }

    #[cfg(test)]
    pub fn is_system(&self) -> bool {
        self.system
    }

    /// 정렬된 위치·길이로 직접 읽는다.
    fn raw_read(&self, pos: u64, buf: &mut [u8]) -> io::Result<usize> {
        unsafe {
            if SetFilePointerEx(self.h, pos as i64, std::ptr::null_mut(), FILE_BEGIN) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut got = 0u32;
            if ReadFile(self.h, buf.as_mut_ptr(), buf.len() as u32, &mut got, std::ptr::null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(got as usize)
        }
    }

    fn raw_write(&self, pos: u64, buf: &[u8]) -> io::Result<()> {
        unsafe {
            if SetFilePointerEx(self.h, pos as i64, std::ptr::null_mut(), FILE_BEGIN) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut put = 0u32;
            if WriteFile(self.h, buf.as_ptr(), buf.len() as u32, &mut put, std::ptr::null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            if put as usize != buf.len() {
                return Err(io::Error::new(io::ErrorKind::WriteZero, t!("일부만 써졌습니다.", "Only part of the data was written.")));
            }
            Ok(())
        }
    }

    fn page(&mut self, index: u64) -> &[u8] {
        self.tick += 1;
        let tick = self.tick;
        if !self.cache.contains_key(&index) {
            if self.cache.len() >= MAX_PAGES {
                if let Some(old) = self.cache.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k) {
                    self.cache.remove(&old);
                }
            }
            let start = index * PAGE;
            let want = PAGE.min(self.len - start);
            let io_len = want.next_multiple_of(self.unit) as usize;
            let mut ab = AlignedBuf::new(io_len);
            match self.raw_read(start, ab.as_mut()) {
                Ok(_) => {}
                Err(_) => {
                    // 섹터 단위로 다시 읽고 실패한 섹터는 읽을 수 없음으로 표시
                    let unit = self.unit as usize;
                    let mut one = AlignedBuf::new(unit);
                    for k in 0..io_len / unit {
                        let p = start + (k * unit) as u64;
                        match self.raw_read(p, one.as_mut()) {
                            Ok(_) => ab.as_mut()[k * unit..(k + 1) * unit].copy_from_slice(one.as_ref()),
                            Err(_) => {
                                ab.as_mut()[k * unit..(k + 1) * unit].fill(0);
                                self.bad.insert(p / self.unit);
                            }
                        }
                    }
                }
            }
            let data: Box<[u8]> = ab.as_ref()[..want as usize].into();
            self.cache.insert(index, (data, tick));
        }
        let e = self.cache.get_mut(&index).unwrap();
        e.1 = tick;
        &e.0
    }

    fn lock_volume(h: HANDLE) -> io::Result<()> {
        let mut ret = 0u32;
        let ctl = |code: u32, ret: &mut u32| unsafe { DeviceIoControl(h, code, std::ptr::null(), 0, std::ptr::null_mut(), 0, ret, std::ptr::null_mut()) != 0 };
        // 탐색기·색인 서비스 등이 잠깐 열고 있을 수 있으니 몇 번 다시 시도한다
        for _ in 0..10 {
            if ctl(FSCTL_LOCK_VOLUME, &mut ret) {
                ctl(FSCTL_DISMOUNT_VOLUME, &mut ret);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // 그래도 안 되면 강제로 마운트 해제(다른 핸들 무효화) 후 다시 잠근다
        ctl(FSCTL_DISMOUNT_VOLUME, &mut ret);
        if ctl(FSCTL_LOCK_VOLUME, &mut ret) {
            ctl(FSCTL_DISMOUNT_VOLUME, &mut ret);
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::ResourceBusy, tf!("볼륨을 잠글 수 없습니다. 열려 있는 파일이나 프로그램을 닫고 다시 시도하세요. ({})", "Cannot lock the volume. Close open files or programs and try again. ({})", io::Error::last_os_error())))
    }
}

impl DataSource for DiskSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset + done as u64;
            if pos >= self.len {
                break;
            }
            let within = (pos % PAGE) as usize;
            let page = self.page(pos / PAGE);
            if within >= page.len() {
                break;
            }
            let n = (page.len() - within).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&page[within..within + n]);
            done += n;
        }
        Ok(done)
    }

    fn unreadable(&mut self, offset: u64, out: &mut [bool]) {
        if self.bad.is_empty() {
            return;
        }
        for (k, o) in out.iter_mut().enumerate() {
            *o = self.bad.contains(&((offset + k as u64) / self.unit));
        }
    }

    fn fixed_size(&self) -> bool {
        true
    }

    fn sector_size(&self) -> Option<u32> {
        Some(self.sector)
    }

    fn read_only(&self) -> bool {
        self.readonly
    }

    fn begin_write(&mut self) -> io::Result<()> {
        if self.readonly {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, t!("읽기 전용으로 열린 디스크입니다.", "The disk was opened read-only.")));
        }
        if self.system {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, t!("Windows가 설치된 디스크(또는 볼륨)에는 쓸 수 없습니다.", "Cannot write to the disk (or volume) Windows is installed on.")));
        }
        if self.is_volume {
            Self::lock_volume(self.h)?;
        } else if let Some(n) = self.disk_number {
            // 이 물리 디스크에 있는 볼륨을 모두 잠근다
            let mut buf = [0u16; 512];
            let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
            for root in String::from_utf16_lossy(&buf[..len.min(buf.len())]).split('\0').filter(|s| !s.is_empty()) {
                let vpath = format!("\\\\.\\{}", root.trim_end_matches('\\'));
                let Ok(vh) = open_raw(&vpath, GENERIC_READ | GENERIC_WRITE, 0) else { continue };
                if volume_disks(vh).contains(&n) {
                    if let Err(e) = Self::lock_volume(vh) {
                        unsafe { CloseHandle(vh) };
                        self.end_write();
                        return Err(io::Error::new(e.kind(), format!("{vpath}: {e}")));
                    }
                    self.locks.push(vh);
                } else {
                    unsafe { CloseHandle(vh) };
                }
            }
        }
        Ok(())
    }

    fn end_write(&mut self) {
        let mut ret = 0u32;
        for h in self.locks.drain(..) {
            unsafe {
                DeviceIoControl(h, FSCTL_UNLOCK_VOLUME, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut());
                CloseHandle(h);
            }
        }
        if self.is_volume && !self.readonly {
            unsafe { DeviceIoControl(self.h, FSCTL_UNLOCK_VOLUME, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut()) };
        }
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        if self.readonly {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, t!("읽기 전용으로 열린 디스크입니다.", "The disk was opened read-only.")));
        }
        let end = offset + data.len() as u64;
        if end > self.len {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("디스크 끝을 넘어 쓸 수 없습니다.", "Cannot write past the end of the disk.")));
        }
        // 섹터 단위로 읽고-고치고-쓰기 (1 MiB씩)
        let a = offset / self.unit * self.unit;
        let b = end.next_multiple_of(self.unit);
        let step = ((1u64 << 20) / self.unit).max(1) * self.unit;
        let mut pos = a;
        while pos < b {
            let n = step.min(b - pos) as usize;
            let mut ab = AlignedBuf::new(n);
            let got = self.raw_read(pos, ab.as_mut())?;
            if got < n && pos + (got as u64) < self.len.min(pos + n as u64) {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, t!("섹터를 읽을 수 없습니다.", "Cannot read the sector.")));
            }
            // 이 조각에 들어갈 새 데이터
            let (cs, ce) = (pos.max(offset), (pos + n as u64).min(end));
            ab.as_mut()[(cs - pos) as usize..(ce - pos) as usize].copy_from_slice(&data[(cs - offset) as usize..(ce - offset) as usize]);
            self.raw_write(pos, ab.as_ref())?;
            pos += n as u64;
        }
        unsafe { FlushFileBuffers(self.h) };
        for idx in a / PAGE..=(b - 1) / PAGE {
            self.cache.remove(&idx);
        }
        Ok(())
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        self.bad.clear();
    }

    fn path(&self) -> Option<&std::path::Path> {
        None
    }
}

/// 관리자 권한으로 실행 중인지.
pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// 같은 프로그램을 관리자 권한으로 다시 실행한다 (UAC 확인 창이 뜬다). 성공하면 true.
pub fn restart_elevated(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    // 지금 창이 닫히기 전에 새 창이 뜨므로, 파일을 지금 창에 넘기지 말고 새로 열게 한다
    let params: String = std::iter::once("--new-instance").chain(args.iter().map(|a| a.as_str())).map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
    let verb = wide("runas");
    let file = wide(&exe.display().to_string());
    let p = wide(&params);
    let r = unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), p.as_ptr(), std::ptr::null(), 1) };
    r as isize > 32
}

/// 디스크 복제: 원본(디스크·이미지 파일)을 대상(디스크·파일)으로 통째로 복사한다.
pub struct CloneJob {
    src: DiskSource,
    dst_disk: Option<DiskSource>,
    dst_file: Option<crate::outfile::OutFile>,
    pub dst_name: String,
    pos: u64,
    total: u64,
}

impl CloneJob {
    pub fn new(src_path: &str, dst_path: &str) -> io::Result<Self> {
        let src = DiskSource::open(src_path, true)?;
        let total = src.len();
        let (dst_disk, dst_file) = if dst_path.starts_with("\\\\.\\") {
            let mut d = DiskSource::open(dst_path, false)?;
            if d.len() < total {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, tf!("대상({} 바이트)이 원본({} 바이트)보다 작습니다.", "The target ({} bytes) is smaller than the source ({} bytes).", d.len(), total)));
            }
            d.begin_write()?;
            (Some(d), None)
        } else {
            (None, Some(crate::outfile::OutFile::create(std::path::Path::new(dst_path))?))
        };
        Ok(Self { src, dst_disk, dst_file, dst_name: dst_path.to_string(), pos: 0, total })
    }

    pub fn progress(&self) -> f32 {
        if self.total == 0 { 1.0 } else { self.pos as f32 / self.total as f32 }
    }

    /// 조금 진행한다. 끝나면 Ok(true).
    pub fn step(&mut self, budget: u64) -> io::Result<bool> {
        use std::io::Write;
        let mut used = 0;
        let mut buf = vec![0u8; 4 << 20];
        while used < budget && self.pos < self.total {
            let n = (buf.len() as u64).min(self.total - self.pos) as usize;
            let got = self.src.read_at(self.pos, &mut buf[..n])?;
            if got == 0 {
                break;
            }
            match (&mut self.dst_disk, &mut self.dst_file) {
                (Some(d), _) => d.write_at(self.pos, &buf[..got])?,
                (_, Some(f)) => f.write_all(&buf[..got])?,
                _ => {}
            }
            self.pos += got as u64;
            used += got as u64;
        }
        if self.pos >= self.total {
            if let Some(f) = self.dst_file.take() {
                f.commit()?;
            }
            if let Some(d) = &mut self.dst_disk {
                d.end_write();
            }
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 일반 파일을 같은 경로(정렬 입출력, 읽고-고치고-쓰기)로 열어 검증한다.
    #[test]
    fn aligned_io_on_file() {
        let dir = std::env::temp_dir().join(format!("rhex-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("img.bin");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 256) as u8).collect();
        std::fs::write(&p, &data).unwrap();
        let ps = p.display().to_string();
        {
            let mut d = DiskSource::open(&ps, false).unwrap();
            assert_eq!(d.len(), data.len() as u64);
            let mut b = vec![0u8; 5000];
            d.read_at(65_000, &mut b).unwrap();
            assert_eq!(&b[..], &data[65_000..70_000]);
            // 섹터 경계에 걸친 쓰기
            d.begin_write().unwrap();
            d.write_at(4090, b"0123456789ABCDEF").unwrap();
            d.end_write();
            let mut c = vec![0u8; 16];
            d.read_at(4090, &mut c).unwrap();
            assert_eq!(&c, b"0123456789ABCDEF");
            let mut tail = vec![0u8; 100];
            let n = d.read_at(data.len() as u64 - 50, &mut tail).unwrap();
            assert_eq!(n, 50);
        }
        let back = std::fs::read(&p).unwrap();
        assert_eq!(&back[4090..4106], b"0123456789ABCDEF");
        assert_eq!(&back[..4090], &data[..4090]);
        assert_eq!(&back[4106..], &data[4106..]);
        // 읽기 전용은 쓰기 거부
        let mut r = DiskSource::open(&ps, true).unwrap();
        assert!(r.begin_write().is_err());
        drop(r);
        // 복제 (파일 → 파일)
        let out = dir.join("clone.bin");
        let mut job = CloneJob::new(&ps, &out.display().to_string()).unwrap();
        while !job.step(1 << 30).unwrap() {}
        drop(job);
        assert_eq!(std::fs::read(&out).unwrap(), back);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Where two buffers differ: count, first and last offset (for test failure messages).
    fn diff_report(got: &[u8], want: &[u8], base: u64) -> String {
        let bad: Vec<usize> = got.iter().zip(want).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
        match (bad.first(), bad.last()) {
            (Some(&f), Some(&l)) => format!("{} 바이트 다름, {:#x}..={:#x} (처음: {:02X} 기대 {:02X})", bad.len(), base + f as u64, base + l as u64, got[f], want[f]),
            _ => "일치".into(),
        }
    }

    /// 실제 디스크 쓰기 시험. 관리자 권한 + 임시 VHD에서만 돌린다:
    /// RHEX_TEST_DISK=\\.\PhysicalDriveN, RHEX_TEST_VOL=\\.\X: (그 VHD의 볼륨)
    /// 안전장치: 128 MB 이하의 가상 디스크가 아니면 아무것도 쓰지 않고 실패한다.
    #[test]
    #[ignore]
    fn vhd_write() {
        use crate::document::Document;
        let path = std::env::var("RHEX_TEST_DISK").expect("RHEX_TEST_DISK 없음");
        let vol = std::env::var("RHEX_TEST_VOL").ok();
        assert!(is_admin(), "관리자 권한 필요");
        let info = list().into_iter().find(|d| d.path.eq_ignore_ascii_case(&path)).expect("목록에 없는 디스크");
        println!("대상: {} {:?} {} {:?}", info.path, info.size, info.hw, info.kind);
        assert_eq!(info.kind, DiskKind::Physical);
        assert!(!info.system, "시스템 디스크");
        assert!(info.size.unwrap_or(u64::MAX) <= 128 << 20, "128MB보다 큼");
        assert!(info.hw.to_lowercase().contains("virtual"), "가상 디스크가 아님: {}", info.hw);

        // 0. 볼륨(논리 디스크) 쓰기: 볼륨 자체 잠금 (파일 시스템이 멀쩡할 때 먼저)
        if let Some(v) = &vol {
            let mut d = DiskSource::open(v, false).unwrap();
            assert!(!d.is_system());
            d.begin_write().expect("볼륨 잠금 실패");
            let at = 0x300_0003; // 빈 데이터 영역
            d.write_at(at, b"VOLUME-WRITE").unwrap();
            d.end_write();
            // 앱과 같은 방식: 같은 핸들로 캐시를 비우고 다시 읽기
            d.invalidate();
            let mut b = [0u8; 12];
            d.read_at(at, &mut b).unwrap();
            assert_eq!(&b, b"VOLUME-WRITE");
            drop(d);
            // 다시 열기 (마운트 해제 뒤 Windows가 다시 마운트할 때까지 기다림)
            let mut reopened = None;
            for i in 0..30 {
                match DiskSource::open(v, true) {
                    Ok(r) => {
                        println!("   다시 열기 성공 ({}ms 후)", i * 100);
                        reopened = Some(r);
                        break;
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
                }
            }
            let mut r = reopened.expect("3초 안에 볼륨을 다시 열 수 없음");
            let mut b = [0u8; 12];
            r.read_at(at, &mut b).unwrap();
            assert_eq!(&b, b"VOLUME-WRITE");
            println!("0. 볼륨 쓰기 OK ({v})");
        }

        // 1. 물리 디스크: 섹터 경계에 걸친 작은 쓰기 + 1MiB 단위를 넘는 큰 쓰기
        let small = b"RHEX-SECTOR-CROSS";
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 31 % 253) as u8).collect();
        // Empty FAT32 data area (40..43 MiB): at 2 MiB the write overlapped the FAT and root
        // directory, which Windows may rewrite when it remounts the volume after unlock
        let big_at: u64 = 40 << 20;
        {
            let mut d = DiskSource::open(&path, false).unwrap();
            println!("크기 {} 섹터 {}", d.len(), d.sector_size().unwrap());
            d.begin_write().expect("잠금 실패");
            println!("잠근 볼륨 수: {}", d.locks.len());
            d.write_at(0x400 - 7, small).unwrap();
            d.write_at(big_at, &big).unwrap();
            // Read back while the volumes are still locked: this checks the write itself,
            // before the file system is mounted again
            d.invalidate();
            let mut b = vec![0u8; big.len()];
            d.read_at(big_at, &mut b).unwrap();
            assert!(b == big, "잠금 중 큰 쓰기 불일치: {}", diff_report(&b, &big, big_at));
            println!("   잠금 중 다시 읽기: 일치");
            d.end_write();
        }
        {
            let mut d = DiskSource::open(&path, true).unwrap();
            let mut b = vec![0u8; small.len()];
            d.read_at(0x400 - 7, &mut b).unwrap();
            assert_eq!(&b, small);
            let mut b = vec![0u8; big.len()];
            d.read_at(big_at, &mut b).unwrap();
            assert!(b == big, "큰 쓰기 불일치: {}", diff_report(&b, &big, big_at));
        }
        println!("1. 물리 디스크 쓰기 OK");

        // 2. 문서 저장 경로 (편집 → save_device)
        {
            let src = DiskSource::open(&path, false).unwrap();
            let mut doc = Document::open_device(Box::new(src), path.clone(), "vhd".into());
            assert!(doc.fixed());
            doc.overwrite_range(0x600, b"DOCSAVE");
            doc.insert_at(0x10, b"XX"); // 크기 고정이라 무시되어야 함
            assert!(doc.is_modified());
            doc.save_device().unwrap();
            assert!(!doc.is_modified());
            let got = doc.read_range(0x600, 0x607).unwrap();
            assert_eq!(&got, b"DOCSAVE");
        }
        {
            let mut d = DiskSource::open(&path, true).unwrap();
            let mut b = [0u8; 7];
            d.read_at(0x600, &mut b).unwrap();
            assert_eq!(&b, b"DOCSAVE");
        }
        println!("2. 문서 저장 OK");

        // 3. Save, undo past the save, save again: only those bytes may be written, not the whole
        // disk, and the bytes on the disk follow each step
        {
            let on_disk = |at: u64| {
                let mut b = [0u8; 7];
                DiskSource::open(&path, true).unwrap().read_at(at, &mut b).unwrap();
                b
            };
            let before = on_disk(0x900);
            let src = DiskSource::open(&path, false).unwrap();
            let mut doc = Document::open_device(Box::new(src), path.clone(), "vhd".into());
            doc.overwrite_range(0x900, b"UNDOSAV");
            doc.save_device().unwrap();
            assert_eq!(&on_disk(0x900), b"UNDOSAV");
            doc.undo();
            assert_eq!(doc.buf.changed_runs(), vec![(0x900, 7)]);
            doc.save_device().unwrap();
            assert!(!doc.is_modified());
            assert_eq!(on_disk(0x900), before);
            doc.redo();
            assert_eq!(doc.buf.changed_runs(), vec![(0x900, 7)]);
            doc.save_device().unwrap();
            assert_eq!(&on_disk(0x900), b"UNDOSAV");
        }
        println!("3. 저장 → 되돌리기 → 저장 OK");

        // 4. 복제: 디스크 → 이미지 → (한 바이트 바꿔서) 디스크
        let img = std::env::temp_dir().join(format!("rhex-vhd-clone-{}.img", std::process::id()));
        let ims = img.display().to_string();
        let mut job = CloneJob::new(&path, &ims).unwrap();
        while !job.step(64 << 20).unwrap() {}
        drop(job);
        let mut data = std::fs::read(&img).unwrap();
        assert_eq!(&data[0x600..0x607], b"DOCSAVE");
        data[0x700] = 0xA5;
        std::fs::write(&img, &data).unwrap();
        let mut job = CloneJob::new(&ims, &path).unwrap();
        while !job.step(64 << 20).unwrap() {}
        drop(job);
        let mut d = DiskSource::open(&path, true).unwrap();
        let mut b = [0u8; 1];
        d.read_at(0x700, &mut b).unwrap();
        assert_eq!(b[0], 0xA5);
        drop(d);
        std::fs::remove_file(&img).unwrap();
        println!("4. 복제 왕복 OK");

        // 4b. 디스크 → 디스크 복제 (두 번째 VHD가 있을 때만: RHEX_TEST_DISK2)
        if let Ok(path2) = std::env::var("RHEX_TEST_DISK2") {
            let info2 = list().into_iter().find(|d| d.path.eq_ignore_ascii_case(&path2)).expect("목록에 없는 두 번째 디스크");
            assert_eq!(info2.kind, DiskKind::Physical);
            assert!(!info2.system, "두 번째 디스크가 시스템 디스크");
            assert!(info2.size.unwrap_or(u64::MAX) <= 128 << 20, "두 번째 디스크가 128MB보다 큼");
            assert!(info2.hw.to_lowercase().contains("virtual"), "두 번째 디스크가 가상 디스크가 아님");
            assert!(!path2.eq_ignore_ascii_case(&path));
            let mut job = CloneJob::new(&path, &path2).unwrap();
            while !job.step(64 << 20).unwrap() {}
            drop(job);
            let mut a = DiskSource::open(&path, true).unwrap();
            let mut b = DiskSource::open(&path2, true).unwrap();
            let n = a.len().min(b.len());
            let mut off = 0u64;
            let mut ba = vec![0u8; 4 << 20];
            let mut bb = vec![0u8; 4 << 20];
            while off < n {
                let k = ((n - off) as usize).min(ba.len());
                a.read_at(off, &mut ba[..k]).unwrap();
                b.read_at(off, &mut bb[..k]).unwrap();
                assert!(ba[..k] == bb[..k], "디스크 → 디스크 복제 불일치 (오프셋 {off:#x})");
                off += k as u64;
            }
            println!("4b. 디스크 → 디스크 복제 OK ({n} 바이트 일치)");
        }

        // 5. 시스템 디스크는 쓰기 거부 (아무것도 쓰지 않는다)
        let (_, sys) = system_volume();
        if let Some(n) = sys.first() {
            let mut s = DiskSource::open(&format!("\\\\.\\PhysicalDrive{n}"), false).unwrap();
            assert!(s.is_system());
            assert!(s.begin_write().is_err());
            println!("5. 시스템 디스크 쓰기 거부 OK");
        }
    }

    #[test]
    fn listing_works_without_admin() {
        let l = list();
        assert!(l.iter().any(|d| d.system && d.kind == DiskKind::Logical));
    }
}

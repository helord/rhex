//! 데이터 소스: 편집기가 읽어 들이는 원본(파일, 나중에 디스크·프로세스 메모리).
//! 편집 내용은 여기 기록하지 않고 `PieceTable`이 따로 보관한다.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub trait DataSource {
    fn len(&self) -> u64;
    /// `offset`부터 `buf.len()`바이트를 읽는다. 끝을 넘으면 읽은 만큼만 돌려준다.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
    fn path(&self) -> Option<&Path> {
        None
    }
    /// 열린 핸들을 닫아서 다른 프로그램이 파일을 쓸 수 있게 한다.
    fn release(&mut self) {}
    /// 한동안 쓰지 않은 핸들을 닫는다(파일 소스만; 다시 읽을 때 저절로 열린다).
    fn release_idle(&mut self, _after: std::time::Duration) {}
    /// 캐시를 비운다(원본이 바깥에서 바뀌었거나 저장 직후).
    fn invalidate(&mut self) {}

    /// `offset`부터 `out.len()`바이트 중 읽을 수 없는 바이트를 true로 표시한다(`out`은 false로 채워져 온다).
    fn unreadable(&mut self, _offset: u64, _out: &mut [bool]) {}
    /// 읽을 수 있는 구간 목록 (정렬됨). None이면 전체를 읽을 수 있다. 검색이 빈 곳을 건너뛰는 데 쓴다.
    fn data_ranges(&self) -> Option<&[(u64, u64)]> {
        None
    }
    /// 크기를 바꿀 수 없는 소스(디스크, 프로세스 메모리): 덮어쓰기만 가능.
    fn fixed_size(&self) -> bool {
        false
    }
    /// 섹터 단위로 보여 줄 때의 섹터 크기 (디스크·디스크 이미지).
    fn sector_size(&self) -> Option<u32> {
        None
    }
    /// 원본에 직접 쓴다(크기 고정 소스의 저장).
    fn write_at(&mut self, _offset: u64, _data: &[u8]) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, t!("이 데이터 소스에는 쓸 수 없습니다.", "This data source cannot be written.")))
    }
    /// 쓰기 전에 준비(볼륨 잠금 등), 쓰기 후 정리.
    fn begin_write(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn end_write(&mut self) {}
    /// 지금까지 쓴 내용을 저장 장치까지 내려보낸다.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// 기본적으로 읽기 전용으로 열어야 하는지(디스크 설정).
    fn read_only(&self) -> bool {
        false
    }
    /// RAM 편집기의 섹션 목록.
    fn regions(&self) -> &[crate::ram::Region] {
        &[]
    }
    /// 접어 둘 수 있는(접근할 수 없는) 구간.
    fn foldable(&self) -> Vec<(u64, u64)> {
        Vec::new()
    }
}

/// 아무 데이터도 없는 소스(새 파일).
pub struct EmptySource;

impl DataSource for EmptySource {
    fn len(&self) -> u64 {
        0
    }
    fn read_at(&mut self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

const PAGE: u64 = 64 * 1024;
const MAX_PAGES: usize = 256; // 16 MiB

/// 파일 소스. 필요한 64KiB 페이지만 읽어서 캐시하고, 핸들은 필요할 때만 연다.
pub struct FileSource {
    path: PathBuf,
    len: u64,
    file: Option<File>,
    /// 직접 쓰기(바로 쓰기 채우기) 중에만 열리는 쓰기 핸들
    writer: Option<File>,
    last_use: std::time::Instant,
    cache: HashMap<u64, (Box<[u8]>, u64)>,
    tick: u64,
    /// 디스크 이미지로 열었을 때의 섹터 크기
    sector: Option<u32>,
}

impl FileSource {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            path: path.to_path_buf(),
            len,
            file: Some(file),
            writer: None,
            last_use: std::time::Instant::now(),
            cache: HashMap::new(),
            tick: 0,
            sector: None,
        })
    }

    /// Like `open`, but the file is only opened on the first read: for a file that another
    /// program (a virus scanner, an indexer) holds for a moment right after it was written.
    pub fn open_later(path: &Path) -> io::Result<Self> {
        let len = std::fs::metadata(path)?.len();
        Ok(Self { path: path.to_path_buf(), len, file: None, writer: None, last_use: std::time::Instant::now(), cache: HashMap::new(), tick: 0, sector: None })
    }

    /// 디스크 이미지: 섹터 단위 탐색 도구 모음이 붙는 파일.
    pub fn open_image(path: &Path, sector: u32) -> io::Result<Self> {
        let mut f = Self::open(path)?;
        f.sector = Some(sector.max(1));
        Ok(f)
    }

    fn handle(&mut self) -> io::Result<&mut File> {
        self.last_use = std::time::Instant::now();
        if self.file.is_none() {
            self.file = Some(File::open(&self.path)?);
        }
        Ok(self.file.as_mut().unwrap())
    }

    fn page(&mut self, index: u64) -> io::Result<&[u8]> {
        self.tick += 1;
        let tick = self.tick;
        if !self.cache.contains_key(&index) {
            if self.cache.len() >= MAX_PAGES {
                // 가장 오래 안 쓴 페이지 제거
                if let Some(old) = self.cache.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k) {
                    self.cache.remove(&old);
                }
            }
            let start = index * PAGE;
            let size = PAGE.min(self.len.saturating_sub(start)) as usize;
            let mut data = vec![0u8; size];
            let f = self.handle()?;
            f.seek(SeekFrom::Start(start))?;
            let mut got = 0;
            while got < size {
                let n = f.read(&mut data[got..])?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            data.truncate(got);
            self.cache.insert(index, (data.into_boxed_slice(), tick));
        }
        let entry = self.cache.get_mut(&index).unwrap();
        entry.1 = tick;
        Ok(&entry.0)
    }
}

impl DataSource for FileSource {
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
            let index = pos / PAGE;
            let within = (pos % PAGE) as usize;
            let page = self.page(index)?;
            if within >= page.len() {
                break;
            }
            let n = (page.len() - within).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&page[within..within + n]);
            done += n;
        }
        Ok(done)
    }

    fn path(&self) -> Option<&Path> {
        Some(&self.path)
    }

    fn release(&mut self) {
        self.file = None;
    }

    fn release_idle(&mut self, after: std::time::Duration) {
        if self.file.is_some() && self.last_use.elapsed() >= after {
            self.file = None;
        }
    }

    fn sector_size(&self) -> Option<u32> {
        self.sector
    }

    fn begin_write(&mut self) -> io::Result<()> {
        self.writer = Some(std::fs::OpenOptions::new().write(true).open(&self.path)?);
        Ok(())
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        if offset + data.len() as u64 > self.len {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("파일 끝을 넘어서 쓸 수 없습니다.", "Cannot write past the end of the file.")));
        }
        let w = self.writer.as_mut().ok_or_else(|| io::Error::other("begin_write was not called"))?;
        w.seek(SeekFrom::Start(offset))?;
        w.write_all(data)?;
        // 캐시된 페이지는 더 이상 맞지 않는다
        let (first, last) = (offset / PAGE, (offset + data.len() as u64).saturating_sub(1) / PAGE);
        self.cache.retain(|k, _| *k < first || *k > last);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.writer.as_mut() {
            Some(w) => w.sync_data(),
            None => Ok(()),
        }
    }

    fn end_write(&mut self) {
        if let Some(w) = self.writer.take() {
            let _ = w.sync_data();
        }
        self.cache.clear();
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        self.file = None;
        if let Ok(m) = std::fs::metadata(&self.path) {
            self.len = m.len();
        }
    }
}

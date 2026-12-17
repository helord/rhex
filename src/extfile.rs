//! Temporary files holding large clipboard data. Pieces of a document can point into them
//! (`Kind::Ext`), so copying and pasting gigabytes needs no memory. The file is deleted when the
//! last reference (clipboard or a document's undo history) goes away: it is opened with
//! FILE_FLAG_DELETE_ON_CLOSE, so Windows removes it even if the program is killed.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const FILE_SHARE_READ: u32 = 1;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const ACCESS: u32 = 0x8000_0000 | 0x4000_0000 | 0x0001_0000; // GENERIC_READ | GENERIC_WRITE | DELETE
const PREFIX: &str = "rhex-clip-";

pub struct ExtFile {
    file: File,
    #[cfg_attr(not(test), allow(dead_code))]
    path: PathBuf,
    len: u64,
}

impl ExtFile {
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let n = self.file.seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                buf[done..].fill(0);
                break;
            }
            done += n;
        }
        Ok(())
    }
}

/// Builds an ExtFile by appending chunks.
pub struct ExtWriter {
    file: Option<File>,
    path: PathBuf,
    len: u64,
}

impl ExtWriter {
    pub fn create() -> io::Result<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{PREFIX}{}-{n}.bin", std::process::id()));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .access_mode(ACCESS)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(&path)?;
        Ok(Self { file: Some(file), path, len: 0 })
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.file.as_mut().unwrap().write_all(data)?;
        self.len += data.len() as u64;
        Ok(())
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn finish(mut self) -> io::Result<ExtFile> {
        let mut file = self.file.take().unwrap();
        file.flush()?;
        Ok(ExtFile { file, path: std::mem::take(&mut self.path), len: self.len })
    }
}


/// Deletes clipboard files left behind (normally none: they delete themselves on close).
/// Files of running instances are open without delete sharing and stay.
pub fn cleanup_stale() {
    cleanup_in(&std::env::temp_dir());
}

fn cleanup_in(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PREFIX) && name.ends_with(".bin") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext_file_roundtrip_and_cleanup() {
        let mut w = ExtWriter::create().unwrap();
        w.write(b"hello ").unwrap();
        w.write(b"world").unwrap();
        let f = w.finish().unwrap();
        let path = f.path.clone();
        assert_eq!(f.len(), 11);
        let mut b = [0u8; 5];
        f.read_at(6, &mut b).unwrap();
        assert_eq!(&b, b"world");
        // 열려 있는 동안에는 정리로 지워지지 않는다
        cleanup_stale();
        assert!(path.exists());
        drop(f);
        assert!(!path.exists());
    }
}

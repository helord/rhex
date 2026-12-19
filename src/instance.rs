//! Single instance: when running several copies is turned off, a second launch hands its files to
//! the running rhex through a named pipe (per user and session) and exits.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Files to open, from the command line or from another launch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRequest {
    pub files: Vec<PathBuf>,
    pub readonly: bool,
    /// `--new-instance`: never hand the files to a running rhex (used by "Restart as administrator")
    pub new_instance: bool,
}

impl OpenRequest {
    /// `--readonly` (or `/readonly`) opens every listed file read-only.
    pub fn from_args(args: impl Iterator<Item = std::ffi::OsString>) -> Self {
        let mut r = OpenRequest::default();
        for a in args {
            match a.to_str() {
                Some("--readonly" | "/readonly" | "-r") => r.readonly = true,
                Some("--new-instance") => r.new_instance = true,
                _ => r.files.push(PathBuf::from(a)),
            }
        }
        r
    }

    fn encode(&self) -> String {
        let mut s = String::from(if self.readonly { "R\n" } else { "W\n" });
        for f in &self.files {
            s += &f.display().to_string();
            s.push('\n');
        }
        s
    }

    fn decode(s: &str) -> Self {
        let mut lines = s.lines();
        let readonly = lines.next() == Some("R");
        OpenRequest { files: lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect(), readonly, new_instance: false }
    }
}

fn pipe_name() -> String {
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let user = std::env::var("USERNAME").unwrap_or_default().replace(['\\', '/'], "_");
    format!(r"\\.\pipe\rhex-open-{session}-{user}")
}

/// Hands the request to a running rhex. Ok(true) = handed over (this launch should exit).
pub fn forward(req: &OpenRequest) -> io::Result<bool> {
    let name = pipe_name();
    let mut f = std::fs::OpenOptions::new().write(true).open(&name);
    // 받는 쪽이 이전 연결을 정리하는 동안은 잠깐 바쁘다 (ERROR_PIPE_BUSY)
    for _ in 0..20 {
        match &f {
            Err(e) if e.raw_os_error() == Some(231) => {
                std::thread::sleep(std::time::Duration::from_millis(50));
                f = std::fs::OpenOptions::new().write(true).open(&name);
            }
            _ => break,
        }
    }
    match f {
        Ok(mut f) => {
            // 받는 쪽이 자기 창을 앞으로 가져올 수 있게
            unsafe { AllowSetForegroundWindow(u32::MAX) };
            f.write_all(req.encode().as_bytes())?;
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

/// Listens for requests from later launches. `notify` wakes the UI.
pub fn listen(tx: Sender<OpenRequest>, notify: impl Fn() + Send + 'static) {
    let name: Vec<u16> = pipe_name().encode_utf16().chain(std::iter::once(0)).collect();
    std::thread::spawn(move || {
        let mut first = true;
        let mut tries = 0;
        loop {
            let flags = PIPE_ACCESS_INBOUND | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
            let h = unsafe { CreateNamedPipeW(name.as_ptr(), flags, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 0, 64 * 1024, 0, std::ptr::null()) };
            if h == INVALID_HANDLE_VALUE {
                // 다른 rhex가 이미 듣고 있다. "관리자 권한으로 다시 시작"이면 이전 창이 곧 닫히므로 몇 초 기다려 본다.
                // 그래도 안 되면 이 창은 듣지 않는다(여러 개 실행 허용 중이던 경우 등).
                if first && tries < 50 {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                return;
            }
            first = false;
            let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            if ok {
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let mut n = 0u32;
                    let r = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
                    if r == 0 || n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n as usize]);
                    if data.len() > 1 << 20 {
                        break;
                    }
                }
                let req = OpenRequest::decode(&String::from_utf8_lossy(&data));
                if tx.send(req).is_err() {
                    unsafe { CloseHandle(h) };
                    return;
                }
                notify();
            }
            unsafe {
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_and_encoding() {
        let r = OpenRequest::from_args(["--readonly", r"C:\a b\x.bin", "y.bin"].iter().map(std::ffi::OsString::from));
        assert!(r.readonly);
        assert_eq!(r.files.len(), 2);
        assert_eq!(OpenRequest::decode(&r.encode()), r);
        let n = OpenRequest::from_args(["--new-instance", "z.bin"].iter().map(std::ffi::OsString::from));
        assert!(n.new_instance && !n.readonly && n.files.len() == 1);
    }
}

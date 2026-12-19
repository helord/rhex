//! Puts the icon, the version information and the application manifest into rhex.exe.
//! Needs rc.exe from the Windows SDK (installed with the Visual Studio C++ build tools);
//! without it rhex still builds, only without those resources.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/rhex.ico");
    println!("cargo:rerun-if-changed=assets/rhex.manifest");
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    if env("CARGO_CFG_TARGET_OS") != "windows" || env("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let Some(rc) = find_rc(&env("CARGO_CFG_TARGET_ARCH")) else {
        println!("cargo:warning=rc.exe (Windows SDK) not found: rhex.exe is built without its icon and version information");
        return;
    };
    let dir = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(env("OUT_DIR"));
    let path = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let (major, minor, patch) = (env("CARGO_PKG_VERSION_MAJOR"), env("CARGO_PKG_VERSION_MINOR"), env("CARGO_PKG_VERSION_PATCH"));
    let version = env("CARGO_PKG_VERSION");
    let script = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3F
FILEFLAGS 0
FILEOS 0x40004
FILETYPE 1
FILESUBTYPE 0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "rhex hex editor"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "rhex"
      VALUE "LegalCopyright", "Copyright (c) 2026 rhex contributors. MIT or Apache-2.0."
      VALUE "OriginalFilename", "rhex.exe"
      VALUE "ProductName", "rhex"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = path(&dir.join("assets").join("rhex.ico")),
        manifest = path(&dir.join("assets").join("rhex.manifest")),
    );
    let rc_file = out.join("rhex.rc");
    let res = out.join("rhex.res");
    std::fs::write(&rc_file, script).expect("write rhex.rc");
    let status = Command::new(&rc).arg("/nologo").arg("/fo").arg(&res).arg(&rc_file).status().expect("run rc.exe");
    assert!(status.success(), "rc.exe failed");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// rc.exe from PATH (a Visual Studio developer prompt), else the newest Windows 10/11 SDK.
fn find_rc(target_arch: &str) -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok_and(|o| o.status.success()) {
        return Some(PathBuf::from("rc.exe"));
    }
    let host = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    let _ = target_arch; // rc.exe output does not depend on the target architecture
    let kits = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)")).join(r"Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&kits).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join(host).join("rc.exe").is_file()).collect();
    versions.sort();
    versions.pop().map(|p| p.join(host).join("rc.exe"))
}
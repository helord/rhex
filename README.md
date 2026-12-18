# rhex — fast hex editor, disk editor and RAM editor for Windows (Rust)

**rhex** is a free, open-source **hex editor** for Windows written in **Rust**.
It is a **binary file editor**, a raw **disk editor / sector editor** and a **RAM editor** for process memory, all in one small native program.

It is built as a modern open-source **HxD alternative**: the goal is to cover the full feature set of the classic HxD 2.5 freeware hex editor first, then improve on it.
See [FEATURES.md](FEATURES.md) for the complete checklist and current status.

> rhex is an independent project. It is not affiliated with or endorsed by the author of HxD.

## Why rhex

- **Huge files, instantly.** Open multi-gigabyte files (over 4 GB) in an instant; only the visible part is read.
- **Edit raw disks and partitions.** Open physical drives, volumes, USB sticks, SD cards and disk images (`.img`, `.iso`, `.bin`, `.dd`, `.raw`).
- **Edit live process memory.** A RAM editor for 32- and 64-bit Windows processes with a memory map and section list.
- **Safe by default.** Disks open read-only by default, the Windows system disk can never be written, and every write to a disk asks first.
- **Native and portable.** One `.exe`, no runtime, no installer needed.

## Features

### Hex editor
- Offset / hexadecimal / text columns, insert and overwrite mode, nibble editing
- Unlimited undo / redo, modified bytes highlighted, ghost caret, bookmarks
- Bytes per row, byte grouping, hex / decimal / octal offsets
- Character sets: Windows ANSI, DOS OEM, Macintosh, EBCDIC
- Copy as **C / C# / Java / Pascal / VB.NET / PureBasic** arrays, HTML, RTF, TeX

### Search and replace
- Find and replace **text, hex byte patterns, integers (8–64 bit) and floating-point values**
- Little / big endian, UTF-16, case sensitivity, forward / backward, "find all"
- Replace all is fast even with millions of matches

### Data inspector
- View and edit the bytes at the cursor as Int8…Int64, LEB128, float, double, Real48, 80-bit extended, DOS date/time, FILETIME, OLE time, `time_t`, GUID, UTF-8, ANSI / wide chars, binary
- Built-in **x86 / x86-64 disassembly** of the bytes at the cursor
- Follow integers as pointers (absolute or relative)
- **Plugins:** loads data inspector plugins written for the HxD plugin framework (64-bit DLLs in a `Plugins` folder next to `rhex.exe`)

### Analysis
- **Checksums and hashes:** CRC-16, CRC-16/CCITT, CRC-32, CRC-32C, custom CRC, Checksum-8/16/32/64, **MD2, MD4, MD5, SHA-1, SHA-256, SHA-384, SHA-512**
- **Byte statistics** histogram
- **File compare** with jump to next / previous difference

### Import and export
- Import and export **Intel HEX** (16/20/32-bit) and **Motorola S-Record** (S19/S28/S37) — sparse firmware images with gaps are handled correctly
- Export as source code, HTML, RTF, TeX, hex values or plain text
- Print with page range and selection

### Disk editor
- Logical volumes, physical disks, removable and optical drives, with hardware ID and size
- Sector-aligned raw read/write, sector toolbar (first / previous / next / last / go to sector)
- Volumes are locked and dismounted automatically when saving
- **Disk cloning** and imaging: disk → image file, image file → disk, disk → disk

### RAM editor (process memory)
- Process list with PID and 32/64-bit, search and sort
- Read and write virtual memory; unreadable pages are shown as `??`
- Inaccessible address ranges are folded away; memory section panel with protection flags and module names

### Workspace
- Standard and format **toolbars**, with customizable buttons
- **MDI layouts:** tabs (maximized), cascade, tile horizontally / vertically
- **Dockable panels:** data inspector, results and memory sections dock left, right, bottom or float
- **Explorer context menu:** "Open with rhex" and "Open with rhex (read-only)"
- Single instance (files open in the running rhex) or multiple instances

### File tools
- **File splitter** and **file concatenation**
- **File shredder** (secure delete: zeros, DoD 5220.22-M, random passes)

## Download and build

There are no prebuilt releases yet. To build from source you need a recent Rust toolchain (edition 2024) on Windows:

```powershell
git clone https://github.com/helord/rhex.git
cd rhex
cargo build --release
```

The program is `target\release\rhex.exe`. You can pass files on the command line: `rhex.exe file.bin`, or `rhex.exe --readonly file.bin` to open them read-only.

Settings are stored in `%APPDATA%\rhex\settings.ini`. To run in portable mode, tick "Store settings in rhex.ini next to rhex.exe" in Options, or put an empty `rhex.ini` next to `rhex.exe`.

## Administrator rights

Opening physical disks, volumes and memory of other users' processes needs administrator rights.
rhex runs as a normal user and offers a **Restart as administrator** button when needed.

Protected processes (PPL) and games with anti-cheat protection are intentionally not supported: rhex has no kernel driver and does not bypass any protection.

## Language

The user interface is available in **English** and **Korean**. rhex follows the Windows display language by default; switch it any time in **View → Language**.

## Tests

```powershell
cargo test
```

The disk write test runs only on a temporary virtual disk (VHD) with administrator rights and refuses to touch any disk larger than 128 MB or any non-virtual disk. It is skipped by default (`cargo test -- --ignored vhd_write`).

## Built with

[Rust](https://www.rust-lang.org/), [egui / eframe](https://github.com/emilk/egui), [windows-sys](https://github.com/microsoft/windows-rs), [iced-x86](https://github.com/icedland/iced), [RustCrypto hashes](https://github.com/RustCrypto/hashes), [rfd](https://github.com/PolyMeilex/rfd), [arboard](https://github.com/1Password/arboard).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

---

*Keywords: hex editor, binary editor, hex viewer, disk editor, sector editor, raw disk, RAM editor, memory editor, process memory, Windows, Rust, egui, HxD alternative, open source, free, Intel HEX, Motorola S-Record, checksum, CRC32, SHA-256, MD5, data inspector, disassembler, file compare, disk clone, disk image, file shredder, reverse engineering, forensics, firmware.*

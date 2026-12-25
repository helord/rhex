# rhex — fast hex editor, disk editor and RAM editor for Windows (Rust)

**rhex** is a free, open-source **hex editor** for Windows written in **Rust**.
It is a **binary file editor**, a raw **disk editor / sector editor** and a **RAM editor** for process memory, all in one small native program.

It is built as a modern open-source **HxD alternative**: the goal is to cover the full feature set of the classic HxD 2.5 freeware hex editor first, then improve on it.
See [FEATURES.md](FEATURES.md) for the complete checklist and current status.

> rhex is an independent project. It is not affiliated with or endorsed by the author of HxD.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
  <img alt="rhex hex editor on Windows: hex view of a PE executable with its headers tinted, the structure view (DOS header, NT headers, section table, imports) and the data inspector" src="docs/screenshot.png">
</picture>

**[Download rhex for Windows](https://github.com/helord/rhex/releases/latest)** — one portable `.exe`, free and open source.

## Why rhex exists

HxD is a great hex editor, but its official site was unreachable when I needed it, and I did not want to download a program that edits disks and memory from a random mirror. So I wanted a hex editor whose download can be checked: the source is public, you can build it yourself, and releases can be verified (see [Verify a download](#verify-a-download)).

## Why rhex

- **Huge files, instantly.** Open multi-gigabyte files (over 4 GB) in an instant; only the visible part is read.
- **Undo even after saving.** Save as often as you like and still undo back to the file as you opened it. HxD clears its undo history on every save; rhex keeps it.
- **Saves you can trust.** A save that fails (disk full, file locked by another program) leaves both the original file and your edits untouched, and rhex notices when another program changes the open file. See [Saving and undo](#saving-and-undo).
- **Edit raw disks and partitions.** Open physical drives, volumes, USB sticks, SD cards and disk images (`.img`, `.iso`, `.bin`, `.dd`, `.raw`).
- **Edit live process memory.** A RAM editor for 32- and 64-bit Windows processes with a memory map and section list.
- **See inside file formats.** A structure view (binary templates) decodes **PE / EXE / DLL**, **ELF**, **PNG**, **BMP**, **WAV** and **ZIP** headers into a tree of named fields — something HxD does not have.
- **Safe by default.** Disks open read-only by default, the Windows system disk can never be written, and every write to a disk asks first.
- **Native and portable.** One `.exe`, no runtime, no installer needed.

## Features

### Hex editor
- Offset / hexadecimal / text columns, insert and overwrite mode, nibble editing
- Unlimited undo / redo that survives saving, modified bytes highlighted, ghost caret, bookmarks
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

### Structure view (file format templates)
- Recognises the file format automatically and shows its headers and fields as a tree: **PE executables (EXE, DLL, SYS)** with sections, **imported and exported functions**, data directories, digital signature and overlay; **ELF** (Linux/Android executables and shared libraries, 32/64-bit, both byte orders) with program and section headers; **PNG** chunks with **CRC check**; **BMP** headers and palette; **WAV** format and duration; **ZIP** local headers and central directory
- Click a field to select its bytes in the hex view; double-click a number to edit it in place
- The parts of the file are tinted in the hex view, and **By row** lists the fields of every row right beside it
- Damaged or suspicious values (bad CRC, wrong signature, data cut off) are shown in red — handy for repairing broken files
- **Your own templates:** describe any binary format — game save files, firmware headers, network packets, proprietary formats — in a small C-like struct language, try it with **Apply** in the built-in template editor and save it

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-rows-dark.png">
  <img alt="rhex structure view, By row: PE header fields such as AddressOfEntryPoint and ImageBase listed beside the hex rows they are stored in" src="docs/screenshot-rows.png">
</picture>

#### Writing a template

```c
// my-save.rtpl
extensions sav, dat;          // used automatically for these file extensions
magic "SAVE";                 // ...and/or when the file starts with these bytes

enum Kind : u8 { Warrior = 1, Mage, Archer }

struct Item {
    u16 id;
    u8  count;
}

struct Save {
    char magic[4];
    u32  version;
    char name[16];             // text
    Kind kind;                 // shown as "2 (Mage)"
    be u32 gold;               // big endian for this field (or "be;" / "le;" for the rest)
    u16  item_count;
    Item items[item_count];    // array length taken from a field read before
    u32  checksum @ size - 4;  // read at an absolute offset
}
```

- Types: `u8 u16 u32 u64`, `i8 i16 i32 i64`, `f32 f64`, `char` (text), `char16` (UTF-16 text), your own `enum`s and `struct`s
- Expressions in array lengths and `@` offsets: numbers (`0x` for hex), earlier fields (`header.count` for a field of a nested struct), `offset` (current position), `size` (data length), `+ - * / % & | ^ << >>` and parentheses
- Without a placement line such as `Save save @ 0;` the last struct is placed at offset 0
- Templates are `.rtpl` files in `%APPDATA%\rhex\templates` (in portable mode, next to `rhex.exe`) or in a `Templates` folder next to `rhex.exe`. Examples are in the [templates](templates) folder (GIF, TGA).
- Errors are reported with their line number; a template that reads past the end of the file or loops is stopped safely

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
- **Dockable panels:** data inspector, structure view, results and memory sections dock left, right, bottom or float; drag their edges to resize them, and they rearrange themselves when the window gets narrow
- **Explorer context menu:** "Open with rhex" and "Open with rhex (read-only)"
- Single instance (files open in the running rhex) or multiple instances

### File tools
- **File splitter** and **file concatenation**
- **File shredder** (secure delete: zeros, DoD 5220.22-M, random passes)

## Saving and undo

rhex never puts your data at risk to save it, and saving does not end your undo history.

- **Same length:** when you only overwrite bytes, just the changed bytes are written in place. The bytes they replace are kept (in memory, or in a temporary file for large changes) so undo can still go back past the save.
- **Length changed** (bytes inserted or deleted): the new content is first written next to the file as `<name>.rhex-tmp`, then swapped in with the Windows ReplaceFile function. The file keeps its creation time, attributes and permissions; a file with several hard links is overwritten in place so every name sees the new data.
- **Undo across saves:** after a length-changing save, the previous version stays beside the file as a hidden `<name>.rhex-undo-<process>-<number>` file, so undo can read it. Windows deletes it when you close the tab or rhex exits, even if rhex crashes. These copies are kept only while all of them together stay under 2 GB for that document and the disk has room to spare (twice the file size plus 1 GB). After that, or after 100 saves, the undo history starts again at the latest save.
- **When a save fails:** the original file is left as it was, your edits stay on screen, and you can try again. If a save stops part way (for example a removed drive), the message names the file that holds the complete data.
- **Changed by another program:** rhex checks the open file every two seconds and before saving. Without edits it reloads the file; with edits it asks whether to reload or keep yours.
- **Backups:** with "Create backup (.bak) when saving" on (Options), each save first copies the file to `<name>.bak`. The copy is written under a temporary name, so a backup that fails never replaces the previous good one.

If rhex is stopped in the middle of a save (power loss, killed in Task Manager), a `.rhex-tmp` or `.rhex-undo-…` file may be left next to the file. `.rhex-undo-…` is the version from before that save; both are safe to delete.

## Download and build

### Download

Get `rhex-<version>-windows-x64.zip` from the [Releases](https://github.com/helord/rhex/releases) page, unzip it anywhere and run `rhex.exe`. There is nothing to install: rhex is a single portable `.exe` for 64-bit Windows 10 and 11, with no runtime to install and no network access. `SHA256SUMS.txt` on the release page lets you check the download.

rhex is not code-signed yet, so Windows SmartScreen may say it "protected your PC" the first time; choose **More info → Run anyway**.

### Verify a download

Only download rhex from [github.com/helord/rhex](https://github.com/helord/rhex/releases).

**Checksum.** Compare the output with `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash rhex-*-windows-x64.zip
```

**Build provenance.** Releases after 1.0.0 are built from the public source by [GitHub Actions](.github/workflows/build.yml), which signs a statement of the exact commit each file was built from. With the [GitHub CLI](https://cli.github.com/):

```powershell
gh attestation verify (Get-Item rhex-*-windows-x64.zip) --repo helord/rhex
```

Version 1.0.0 was built on the developer's own PC and has a checksum only.

### Build from source

You need a recent Rust toolchain (edition 2024) and the Visual Studio C++ build tools with the Windows SDK (its `rc.exe` puts the icon and version information into the program):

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

An elevated rhex and a normal rhex do not share files with each other: Windows keeps programs with different rights apart, so opening a file from a normal Explorer window while an elevated rhex is running starts a second, normal rhex window. This is deliberate, so that unelevated programs cannot drive an elevated editor.

Protected processes (PPL) and games with anti-cheat protection are intentionally not supported: rhex has no kernel driver and does not bypass any protection.

## Language

The user interface is available in **English** and **Korean**. rhex follows the Windows display language by default; switch it any time in **View → Language**.

## Tests

```powershell
cargo test
```

The disk write test runs only on a temporary virtual disk (VHD) with administrator rights and refuses to touch any disk larger than 128 MB or any non-virtual disk. It is skipped by default (`cargo test -- --ignored vhd_write`). Set `RHEX_TEST_DISK2` to a second temporary VHD to also test disk → disk cloning. `cargo test -- --ignored read_write_other_process` edits the memory of a short-lived `ping.exe` that the test starts itself.

## Built with

[Rust](https://www.rust-lang.org/), [egui / eframe](https://github.com/emilk/egui), [windows-sys](https://github.com/microsoft/windows-rs), [iced-x86](https://github.com/icedland/iced), [RustCrypto hashes](https://github.com/RustCrypto/hashes), [rfd](https://github.com/PolyMeilex/rfd), [arboard](https://github.com/1Password/arboard).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

---

*Keywords: hex editor, binary editor, hex viewer, disk editor, sector editor, raw disk, RAM editor, memory editor, process memory, Windows, Rust, egui, HxD alternative, open source, free, Intel HEX, Motorola S-Record, checksum, CRC32, SHA-256, MD5, data inspector, binary templates, 010 Editor templates alternative, ImHex pattern alternative, struct viewer, file format parser, PE viewer, ELF viewer, PE header, import table, PNG chunk, ZIP structure, disassembler, file compare, disk clone, disk image, file shredder, reverse engineering, forensics, firmware.*

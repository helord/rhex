# Feature checklist

rhex aims to cover the complete feature set of the classic freeware hex editor HxD 2.5 first, and only then add new ideas.
This file tracks that goal.

Legend: `[x]` done · `[~]` done differently or partly (reason given) · `[ ]` not yet

---

## Progress

- Phase 1 – core hex editor: done
- Phase 2 – find & replace, data inspector, checksums, statistics, file compare: done
- Phase 3 – import/export, copy as code, printing, file split/concatenate/shred: done
- Phase 4 – disk editor, disk images, disk cloning, RAM (process memory) editor: done (disk writes verified on a temporary VHD)
- Phase 5 – English UI, options dialog, filtered-text handling, remaining editor behaviors: done
- Beyond HxD – structure view with built-in templates (PE, ELF, PNG, BMP, WAV, ZIP): done

## A. Core hex editor

- [x] Offset / hex / text columns
- [x] Opens files of any size instantly (over 4 GB, reads only what is shown)
- [x] Shares files safely with other programs  (opened with read/write/delete sharing, handle released on save and after a few seconds idle)
- [x] Overwrite / insert mode (Insert key)
- [x] Nibble-wise hex input, character input in the text column
- [x] Unlimited undo / redo (Ctrl+Z / Ctrl+Shift+Z), also across saves (HxD clears its history on save)  (previous versions kept as hidden `.rhex-undo-…` files beside the file until the tab closes, at most 2 GB per document)
- [x] Modified bytes highlighted
- [x] Alternating hex column colors (configurable in Options → Format)
- [x] Ghost caret in the inactive column
- [x] Mouse, Shift and keyboard selection, select all (Ctrl+A)
- [x] Undefined sections (from Intel Hex / S-Record gaps): shown, auto-folded, deleted, overwritten, with undo; Refresh keeps the imported data  (saved to binary as zeros)
- [x] Unreadable bytes shown as `??`
- [x] Horizontal scrolling: horizontal scrollbar when rows are wider than the window, horizontal wheel / Shift+wheel / touchpad pan, caret kept in view
- [x] Fast, flicker-free drawing
- [x] Bookmarks: Ctrl+Shift+0…9 to set, Ctrl+0…9 to jump

## B. File menu

- [x] New (Ctrl+N)
- [x] Open (Ctrl+O), recent files, recent disk images
- [x] Open disk (Ctrl+Shift+D)
- [x] Open disk image (choose sector size)
- [x] Open main memory / RAM (Ctrl+Shift+M)
- [x] Save (Ctrl+S), Save as, Save all
- [x] Save selection only
- [x] Safe saving: changed bytes written in place when the length is the same; otherwise a temporary file swapped in with ReplaceFile (creation time, attributes, permissions and hard links kept). A failed or interrupted save never loses the original or the edits; backups and new output files (export, split, join, disk image) are written under a temporary name first
- [x] Notices changes to the open file by other programs (reload, or keep your edits)
- [x] Close (Ctrl+F4), Close all
- [x] Import: Intel Hex, Motorola S-Record, extended Tektronix (gaps become undefined sections)
- [x] Export (see F)
- [~] Print (Ctrl+P): all / selection / page range  (up to 16 MB per print job)
- [x] Exit

## C. Edit menu

- [x] Cut (Ctrl+X), Copy (Ctrl+C)
- [x] Paste insert (Ctrl+V), Paste overwrite (Ctrl+B)
- [x] Delete (Del)
- [x] Copy as: Pascal, C, C#, Java, VB.NET, PureBasic, editor view, HTML, RTF, TeX
- [x] Copy current offset
- [x] Select block (Ctrl+E): start + end or length, hex/dec/oct
- [x] Insert bytes: count + fill pattern
- [x] Fill selection: list of passes (hex pattern or random bytes in a range), DoD and zero-byte presets, "write directly" that writes every pass straight to the file / disk / memory with a flush after each pass (no size limit, no undo)
- [x] Large copy and paste without a size limit: selections over 16 MB are copied to a temporary file in the background and pasted by reference, so gigabytes need no RAM (the file deletes itself, even after a crash)
- [x] Idle file handles are closed after a few seconds, so other programs can change or delete the file

## D. Search menu

- [x] Find (Ctrl+F): text / hex values / integers / floating point
  - Text: code page, UTF-16 LE, case sensitivity
  - Integers: 8/16/24/32/64-bit or "any", signed/unsigned, byte order
  - Floats: Single, Double, Real48, Extended (80-bit)
  - Direction: forward / backward / from start, "Find all" result list
- [x] Find next (F3), find previous (Shift+F3)
- [x] Replace (Ctrl+R) with prompt, Replace all (fast even for millions of hits)
- [x] Go to (Ctrl+G): hex/dec/oct, from start / current / end, unfolds folded ranges

## E. View menu

- [x] Hex and text / hex only / text only
- [x] Copying text keeps control characters; NUL becomes U+FFFD on the Windows clipboard, with an optional warning (HxD's own character filter menu is hidden in HxD 2.5, so it is not reproduced)
- [x] Bytes per row, fit to window width
- [x] Byte grouping 1 / 2 / 4 / 8 / 16
- [x] Character sets: Windows (ANSI), DOS/IBM-ASCII (OEM), Macintosh, EBCDIC
- [x] Offset base: hex / dec / oct
- [x] Refresh (F5)
- [x] Tool panels: data inspector, checksums, search results, memory sections
- [x] Cycle tool windows (Alt+F7 / Alt+Shift+F7): data inspector, results and memory sections get the keyboard (arrows, Enter to edit / jump, Esc back to the editor)
- [x] Toolbars: Standard (file, edit, find, devices) and Format (bytes per row, grouping, display mode, character set, offset base)
- [x] Toolbar customization: choose buttons and their order (View > Toolbars > Customize)
- [~] Toolbar lock  (toolbars are fixed below the menu and cannot be dragged, so there is nothing to lock)

## F. Export formats

- [x] Source code: Pascal, C, C#, Java, Visual Basic .NET, PureBasic (bytes per line or max columns)
- [x] Formatted: editor view (plain text), HTML, RTF, TeX
- [x] Motorola S19 / S28 / S37 (up to 250 bytes per record)
- [x] Intel Hex 16 / 20 / 32-bit (up to 255 bytes per record)
- [x] Raw data, hex values, decoded text
- [x] Undefined / unreadable ranges are skipped (sparse Hex / S-Record output)

## G. Analysis menu

- [x] Checksums & hashes: Checksum-8/16/32/64, custom checksum, CRC-16, CRC-16/CCITT-FALSE, CRC-32, CRC-32C, custom CRC, SHA-1, SHA-256, SHA-384, SHA-512, MD2, MD4, MD5
  - Whole file or selection, compare with an expected value
  - Result panel: copy, copy details, remove, refresh
- [x] Custom checksum: result width, word width, byte order
- [x] Custom CRC: width, polynomial, init, final XOR, reflect in/out
- [x] Statistics: byte value histogram, "hide maximum"
- [x] File compare (Ctrl+K): next difference (F6), previous difference (Shift+F6)

## H. Data inspector

- [x] Types: binary, Int8/UInt8, Int16/UInt16, Int24/UInt24, Int32/UInt32, Int64/UInt64, LEB128/ULEB128, Single, Double, Real48, Extended (80-bit), DOS date, DOS time, DOS date-time, FILETIME, OLE time, time_t (32/64), ANSI char, wide char, UTF-8 code point, GUID, x86-16/32/64 disassembly
- [x] Edit values in place, with clear error messages
- [x] Little / big endian
- [x] Integers as hex (signed hex supported)
- [x] Pointer links: "go to" next to integer rows (signed = relative, unsigned = absolute)
- [x] Array navigation: first / previous / next / last element
- [x] Settings: choose, reorder and rename types
- [x] Data inspector plugins: HxD plugin framework compatible DLLs in a `Plugins` folder next to rhex.exe (64-bit DLLs; reload button in the inspector)

## I. Disk editor

- [x] Open disk dialog: logical volumes, physical disks, optical and floppy drives, with hardware ID, size and type
- [x] Open read-only option (default configurable); the Windows system disk is always read-only
- [x] Raw sector-aligned read and write
- [x] Locks and dismounts the affected volumes when saving (retries, then forces a dismount)
- [x] Sector toolbar: first / previous / next / last sector, jump to sector, sector count
- [x] Sector size setting for disk images
- [x] Volume size covers the whole volume, not just the file system
- [x] Disk clone / restore (disk ↔ disk, disk ↔ image file)  (verified on two VHDs and disk ↔ image)

## J. RAM editor (process memory)

- [x] Process list: PID, name, 32/64-bit, sortable, searchable
- [x] Read and write virtual memory of 32- and 64-bit processes
- [x] Data folding: inaccessible ranges hidden by default (optional)
- [x] Memory section panel: regions with protection, type and module name

Protected processes (PPL) and anti-cheat protected games are out of scope: no kernel driver, no bypasses.

## K. Tools menu

- [x] File split: piece size (with presets), naming pattern
- [x] File concatenate: ordered file list, output file
- [x] File shredder: zero pass, DoD method, random passes; closes open documents first
- [x] Disk clone
- [x] Options dialog (see L)

## L. Options

- [x] General: notifications (disk write access, file size change, filtered text warnings), theme, language
- [x] Safety: open disks read-only by default, make .bak backup files
- [x] Explorer context menu integration: "Open with rhex" and "Open with rhex (read-only)" (per user, no admin rights needed)
- [x] Misc: main window position, size and maximized state remembered (always brought back on screen), first editor window maximized or cascaded, single instance (files open in the running rhex) or multiple instances, settings in %APPDATA% or portable rhex.ini next to rhex.exe
- [x] Formatting: per-element colors (offset, data, odd columns, selection, modified data) for light and dark themes, bold / italic / underline for modified data, any installed fixed-width font, live preview
- [x] View settings: bytes per row, fit to window, byte grouping, character set, offset base, hex letter case
- [x] Data inspector settings: choose, reorder and rename the shown data types
- [x] Export settings

## M. Application

- [x] MDI layouts: maximized (tabs), cascade, tile horizontally / vertically (Window menu)
- [x] Dockable panels: data inspector, results and memory sections dock left / right / bottom or float
- [~] Elevation when needed  ("Restart as administrator" button; you confirm the UAC prompt)
- [x] Open files from the command line (`--readonly` opens them read-only)
- [x] Multiple languages: English and Korean (follows the Windows UI language, switch in View → Language)
- [~] Portable package: one `.exe` in a zip, settings optionally next to it (`rhex.ini`)  (no installer: rhex needs nothing installed)
- [~] Update check  (left out on purpose: rhex never connects to the network; new versions are on the GitHub Releases page)
- [x] About dialog

## N. Beyond HxD

- [x] Structure view: automatic format detection and field tree for PE (EXE/DLL/SYS, imports, exports), ELF, PNG (CRC check), BMP, WAV, ZIP; click to select, double-click to edit numbers
- [x] User-defined templates: C-like struct language (structs, enums, arrays sized by fields, byte order, absolute offsets), template editor with Apply / Save, automatic use by extension or magic bytes

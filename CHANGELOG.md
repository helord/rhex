# Changelog

## Unreleased

- Fixed: rhex kept redrawing its window all the time and used about a quarter of a processor core while idle. Now it draws only when something changes

## 1.1.3

- Fixed: when saving over an existing file, the question whether to replace it could stay invisible, so the save window seemed to hang (and used a full processor core)
- The export window opens in the folder of the file being exported

## 1.1.2

- Fixed: undoing past a save and saving again treated the whole document as changed. With process memory rhex stopped responding and filled the drive with a temporary file; a disk was rewritten in full. Now only the bytes that differ are written
- Fixed: in rare cases such a save could write wrong bytes to a file larger than 1 MB (when bytes had been inserted and deleted before the save)
- Fixed: after undoing past a save, bytes that cannot be read were shown as 00 instead of ??
- Fixed: the columns of the memory section list were not lined up and long rows lost the start of their address
- File dialogs now belong to the rhex window: they stay in front of it and open on the same monitor

## 1.1.1

- Fixed: with two files side by side (compare or tiled), a click in a dialog lying over the other file switched to that file, so Find and Replace could work on the wrong one
- Fixed: while comparing, no other tab could be shown; now it can, and the comparison is back when one of the two files is chosen again
- Fixed: opening another tab while comparing could move the panels below the hex views
- Fixed: closing a tab to the left of the current one switched to another file

## 1.1.0

- Structure view: opens by itself for recognised file formats, tints the parts of the file in the hex view (View menu to turn off), and can list the fields of each row beside that row (**By row**)
- Data inspector: integers in one signed / unsigned table; date and time, instruction and less common types are folded away until opened
- Window layout follows the window size: panels sit side by side, then stacked, then below the hex view, so the hex and text columns stay visible
- Panel sizes, open panels and the chosen view are remembered; double-click a panel edge for its default size
- Selecting a field shows its value in the data inspector
- Compare and two windows side by side: the panels make room so that both text columns stay visible
- Fixed: title cut off in tiled windows, long status text drawn over the buttons at the right

## 1.0.1

No changes to the program itself; this release changes how it is built.

- `rhex.exe` and the zip are now built from the public source on GitHub Actions, with a signed build provenance attestation. See [Verify a download](README.md#verify-a-download).
- README: screenshots, why rhex exists, and how to verify a download.

## 1.0.0

First release of **rhex**, a free, open-source hex editor, disk editor and RAM editor for Windows written in Rust, covering the full feature set of the classic HxD 2.5 hex editor.

**Hex editor**
- Files of any size (over 4 GB) open instantly; insert and overwrite mode; nibble editing; bookmarks; MDI tabs with tile / cascade layouts
- Unlimited undo and redo that survive saving (HxD clears its history on save)
- Safe saving: changed bytes written in place, or a temporary file swapped in with ReplaceFile; a save that fails (disk full, file locked, removed drive) never loses the original file or your edits
- Notices when another program changes the open file
- Find and replace text, hex patterns, integers and floating-point numbers, find all, fast replace all
- Data inspector with x86 / x86-64 disassembly and HxD-compatible data inspector plugins
- Structure view for PE, ELF, PNG, BMP, WAV and ZIP files, plus your own templates in a small C-like struct language
- Checksums (8–64-bit sums, custom sums, CRC-16 / CRC-32 variants) and hashes (MD2, MD4, MD5, SHA-1, SHA-2), byte statistics, file compare
- Export to Intel HEX, Motorola S-Record, C / C# / Java / Pascal / VB.NET / PureBasic arrays, HTML, RTF, TeX and text; import Intel HEX, S-Record and extended Tektronix
- File tools: split, concatenate, secure shred

**Disk editor**
- Physical drives, volumes, USB sticks, SD cards and disk images, opened read-only by default; the Windows system disk can never be written
- Sector view, disk clone (disk ↔ disk ↔ image)

**RAM editor**
- Edit the memory of running 32- and 64-bit processes, with memory map and section list

**Everything else**
- English and Korean user interface, light and dark theme, configurable colors and fonts
- Explorer context menu, single instance, portable mode, printing
- One portable `.exe`, no runtime, no installer, no network access
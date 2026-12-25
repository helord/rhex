//! Debug builds only: open one dialog, save a screenshot of the window, then exit.
//! Run with RHEX_SHOT=<name> and RHEX_SHOT_OUT=<file.bmp>; used to check every dialog's layout
//! in both languages and themes without driving the desktop.
//! RHEX_SHOT_PPP=1.5 and RHEX_SHOT_SIZE=1280x720 imitate another display scale and window size
//! (the size is in logical points, as on a screen with that scale).

use super::*;

pub struct Shot {
    name: String,
    out: std::path::PathBuf,
    frame: u32,
    opened: Option<std::time::Instant>,
    asked: bool,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    script: std::collections::VecDeque<Step>,
}

/// One frame of RHEX_SHOT=script.
enum Step {
    Wait,
    Input(Vec<egui::Event>),
    Size(egui::Vec2),
    Scene(String),
    Shot(std::path::PathBuf),
}

/// RHEX_SHOT_SCRIPT: commands separated by `;`: `click X Y`, `dbl X Y`, `drag X Y X2 Y2`, `text ABC`,
/// `wheel X Y DY`, `scene NAME` (another RHEX_SHOT), `key Enter`, `ctrl Z`, `size W H`, `wait N`, `shot FILE`.
fn parse_script(s: &str) -> std::collections::VecDeque<Step> {
    use egui::{Event, Key, Modifiers, PointerButton};
    let mut out = std::collections::VecDeque::new();
    let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for cmd in s.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (name, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
        let n: Vec<f32> = arg.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        match (name, n.as_slice()) {
            ("click" | "dbl", &[x, y]) => {
                let p = egui::pos2(x, y);
                out.push_back(Step::Input(vec![Event::PointerMoved(p)]));
                out.push_back(Step::Wait);
                for _ in 0..if name == "dbl" { 2 } else { 1 } {
                    out.push_back(Step::Input(vec![press(p, true)]));
                    out.push_back(Step::Input(vec![press(p, false)]));
                }
            }
            ("drag", &[x, y, x2, y2]) => {
                let (a, b) = (egui::pos2(x, y), egui::pos2(x2, y2));
                out.push_back(Step::Input(vec![Event::PointerMoved(a)]));
                out.push_back(Step::Wait);
                out.push_back(Step::Input(vec![press(a, true)]));
                for i in 1..=8 {
                    out.push_back(Step::Input(vec![Event::PointerMoved(a.lerp(b, i as f32 / 8.0))]));
                }
                out.push_back(Step::Input(vec![press(b, false)]));
            }
            ("wheel", &[x, y, dy]) => {
                out.push_back(Step::Input(vec![Event::PointerMoved(egui::pos2(x, y))]));
                out.push_back(Step::Wait);
                out.push_back(Step::Input(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE }]));
                (0..20).for_each(|_| out.push_back(Step::Wait));
            }
            ("scene", _) => out.push_back(Step::Scene(arg.into())),
            ("size", &[w, h]) => out.push_back(Step::Size(egui::vec2(w, h))),
            ("wait", &[n]) => (0..n as usize).for_each(|_| out.push_back(Step::Wait)),
            ("text", _) => out.push_back(Step::Input(vec![Event::Text(arg.to_string())])),
            ("key" | "ctrl", _) => {
                let Some(key) = Key::from_name(arg) else { panic!("unknown key {arg}") };
                let modifiers = if name == "ctrl" { Modifiers::COMMAND | Modifiers::CTRL } else { Modifiers::NONE };
                for pressed in [true, false] {
                    out.push_back(Step::Input(vec![Event::ModifiersChanged(modifiers), Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]));
                }
                out.push_back(Step::Input(vec![Event::ModifiersChanged(Modifiers::NONE)]));
            }
            ("shot", _) => {
                (0..20).for_each(|_| out.push_back(Step::Wait));
                out.push_back(Step::Shot(arg.into()));
                (0..10).for_each(|_| out.push_back(Step::Wait));
            }
            _ => panic!("bad script command: {cmd}"),
        }
        (0..4).for_each(|_| out.push_back(Step::Wait));
    }
    out
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let name = std::env::var("RHEX_SHOT").ok()?;
        let out = std::env::var_os("RHEX_SHOT_OUT")?.into();
        let script = std::env::var("RHEX_SHOT_SCRIPT").map(|s| parse_script(&s)).unwrap_or_default();
        Some(Self { script, name, out, frame: 0, opened: None, asked: false, done: Default::default() })
    }
}

pub const NAMES: &[&str] = &[
    "go", "block", "bpr", "insert", "about", "message", "filter_note", "unsaved", "disk_change", "disk_deleted",
    "disk", "write_warn", "sector", "ram", "clone", "clone_confirm", "split", "concat", "shred", "shred_confirm",
    "export_settings", "fill", "options", "template_editor", "toolbar", "find", "replace", "replace_prompt",
    "checksum", "stats", "compare", "readme",
];

impl App {
    fn shot_open(&mut self, name: &str) {
        let sample = self.docs.first().and_then(|d| d.path.clone()).unwrap_or_default();
        match name {
            // The main window alone
            "main" | "script" => {}
            // The main window with the structure view open, for the README
            "readme" => {
                self.cfg.show_structure = true;
                if let Some(d) = self.docs.first_mut() {
                    d.select(0x3C, 0x40);
                    d.anchor = Some(0x40);
                    d.caret = 0x3C;
                }
            }
            "go" => {
                self.goto.open = true;
                self.goto.focus = true;
            }
            "block" => self.open_block_dlg(),
            "bpr" => {
                self.bpr.text = self.cfg.view.bytes_per_row.to_string();
                self.bpr.open = true;
            }
            "insert" => self.insert.open = true,
            "about" => self.about = true,
            "message" => {
                self.message = Some(t!(
                    "파일을 저장할 수 없습니다: 다른 프로세스가 파일을 사용 중이기 때문에 프로세스가 액세스할 수 없습니다. (os error 32)",
                    "Cannot save the file: The process cannot access the file because it is being used by another process. (os error 32)"
                )
                .into())
            }
            "filter_note" => self.filter_note = Some(true),
            "unsaved" => {
                if let Some(d) = self.docs.first_mut() {
                    d.overwrite_range(0, b"X");
                }
                self.pending = Some(Pending::Close(0));
            }
            "disk_change" | "disk_deleted" => {
                if let Some(d) = self.docs.first_mut() {
                    d.overwrite_range(0, b"X");
                    let change = if name == "disk_change" { crate::document::DiskChange::Changed } else { crate::document::DiskChange::Gone };
                    self.disk_prompt = Some((d.uid, change, true, false));
                }
            }
            "disk" => self.open_disk_dialog(),
            "write_warn" => self.tools.dev.write_warn = Some((r"\\.\PhysicalDrive1".into(), t!("디스크 1 - Samsung SSD 870 EVO 1TB", "Disk 1 - Samsung SSD 870 EVO 1TB").into())),
            "sector" => {
                self.tools.dev.sector.path = Some(sample);
                self.tools.dev.sector.open = true;
            }
            "ram" => self.open_ram_dialog(),
            "clone" => self.open_clone_dialog(),
            "clone_confirm" => {
                self.open_clone_dialog();
                let c = &mut self.tools.dev.clone;
                c.src = None;
                c.dst = None;
                c.src_file = sample.display().to_string();
                c.dst_file = r"\\.\PhysicalDrive1".into();
                c.confirm = true;
            }
            "split" => self.open_split(),
            "concat" => {
                self.tools.io.concat.files = vec![sample.clone(), sample.with_extension("002")];
                self.tools.io.concat.open = true;
            }
            "shred" => {
                self.tools.io.shred.files = vec![sample];
                self.tools.io.shred.open = true;
            }
            "shred_confirm" => {
                self.tools.io.shred.files = vec![sample];
                self.tools.io.shred.open = true;
                self.tools.io.shred.confirm = true;
            }
            "export_settings" => self.tools.io.export_settings = true,
            "fill" => {
                if let Some(d) = self.docs.first_mut() {
                    d.select(0, 0x40);
                }
                self.fill.open = true;
            }
            "options" => self.open_options(None),
            "template_editor" => self.tools.structure.open_editor(None),
            "toolbar" => self.open_toolbar_customize(),
            "find" => self.open_search(false),
            "replace" => self.open_search(true),
            "replace_prompt" => {
                let version = self.docs.first().map(|d| d.buf.version()).unwrap_or(0);
                self.tools.prompt = Some(tools::ReplacePrompt {
                    doc: 0,
                    matches: vec![(0x40, 4), (0x80, 4), (0x120, 4)],
                    idx: 1,
                    accepted: Vec::new(),
                    repl: ("ABCD".into(), crate::search::Params::default()),
                    version,
                });
            }
            "checksum" => self.tools.checksum.open = true,
            "stats" => self.start_stats(),
            "compare" => self.open_compare(),
            // Not dialogs: real commands, to see what the user gets
            "export" => {
                let out = std::path::PathBuf::from(std::env::var_os("RHEX_SHOT_EXPORT").unwrap_or_default());
                self.export_to_path(crate::export::Format::S37, out);
            }
            // RHEX_SHOT_PRINT=<pdf>, optional RHEX_SHOT_PRINT_SEL=<start>-<end> (hex) and RHEX_SHOT_PRINT_PAGES=<from>-<to>
            "print" => {
                let out = std::path::PathBuf::from(std::env::var_os("RHEX_SHOT_PRINT").unwrap_or_default());
                let pair = |k: &str, radix: u32| std::env::var(k).ok().and_then(|v| v.split_once('-').and_then(|(a, b)| Some((u64::from_str_radix(a, radix).ok()?, u64::from_str_radix(b, radix).ok()?))));
                let sel = pair("RHEX_SHOT_PRINT_SEL", 16);
                if let (Some((a, b)), Some(d)) = (sel, self.docs.first_mut()) {
                    d.select(a, b);
                }
                let pages = pair("RHEX_SHOT_PRINT_PAGES", 10).map(|(a, b)| (a as u32, b as u32));
                match crate::print::pdf(&out, sel.is_some(), pages) {
                    Ok(p) => self.print_with(p),
                    Err(e) => self.message = Some(e),
                }
            }
            "save_insert" | "save_overwrite" => {
                if let Some(d) = self.docs.first_mut() {
                    if name == "save_insert" {
                        d.insert_at(0, b"INSERTED");
                    } else {
                        d.overwrite_range(0, b"OVERWROTE");
                    }
                }
                self.save(0);
            }
            other => eprintln!("unknown RHEX_SHOT: {other} (known: {})", NAMES.join(", ")),
        }
    }

    /// Feeds the next step of a script to the app as if it came from the mouse or keyboard.
    pub(super) fn shot_script_input(&mut self, raw: &mut egui::RawInput) {
        let Some(s) = self.shot.as_mut().filter(|s| s.name == "script") else { return };
        // the real mouse must not disturb the script
        raw.events.clear();
        raw.focused = true;
        if s.frame > 6 && matches!(s.script.front(), Some(Step::Input(_) | Step::Wait)) {
            if let Some(Step::Input(ev)) = s.script.pop_front() {
                raw.events = ev;
            }
        }
    }

    /// Called at the start of every frame while a shot is pending.
    pub(super) fn shot_frame(&mut self, ctx: &egui::Context) {
        let Some(s) = self.shot.as_mut() else { return };
        s.frame += 1;
        let frame = s.frame;
        if frame == 1 {
            if let Some(ppp) = std::env::var("RHEX_SHOT_PPP").ok().and_then(|v| v.parse::<f32>().ok()) {
                ctx.set_pixels_per_point(ppp);
            }
            if let Some((w, h)) = std::env::var("RHEX_SHOT_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            }
        }
        // Give the window time to take the new size before opening anything
        if frame < 3 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        if frame == 3 {
            let name = s.name.clone();
            self.shot_open(&name);
            if let Some(s) = self.shot.as_mut() {
                s.opened = Some(std::time::Instant::now());
            }
        }
        let Some(s) = self.shot.as_mut() else { return };
        if s.name == "soak" {
            if frame >= 3 {
                let out = s.out.clone();
                self.soak_frame(ctx, frame - 3, &out);
            }
            return;
        }
        if s.name == "script" && !s.script.is_empty() {
            match s.script.front() {
                Some(Step::Size(v)) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(*v));
                    s.script.pop_front();
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                Some(Step::Scene(n)) => {
                    let n = n.clone();
                    s.script.pop_front();
                    self.shot_open(&n);
                }
                Some(Step::Shot(p)) => {
                    let p = p.clone();
                    s.script.pop_front();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                        let _ = write_bmp(&p, &img);
                    })));
                }
                _ => {}
            }
            ctx.request_repaint();
            return;
        }
        // Wait out the fade-in animation
        if s.opened.is_some_and(|t| t.elapsed().as_millis() > 1000) && !s.asked {
            s.asked = true;
            let (out, done, c) = (s.out.clone(), s.done.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                if let Err(e) = write_bmp(&out, &img) {
                    eprintln!("shot: {e}");
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                c.request_repaint();
            })));
        }
        if s.done.load(std::sync::atomic::Ordering::SeqCst) {
            self.shot = None;
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

/// Process memory (private bytes), handles, and GDI and USER objects.
fn usage() -> (u64, u32, u32, u32) {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount};
    let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut h = 0u32;
    unsafe {
        GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
        GetProcessHandleCount(GetCurrentProcess(), &mut h);
        (m.PrivateUsage as u64, h, GetGuiResources(GetCurrentProcess(), 0), GetGuiResources(GetCurrentProcess(), 1))
    }
}

impl App {
    /// RHEX_SHOT=soak: a long session in the real window. Every frame one random edit, a jump
    /// to a random place, often a save, now and then undo and redo across saves; every 400
    /// frames a second file is opened, edited, saved and closed. A line of process usage goes to
    /// RHEX_SHOT_OUT every 500 frames. RHEX_SOAK_FRAMES sets the length (default 6000) and
    /// RHEX_SOAK_SECOND names the second file.
    fn soak_frame(&mut self, ctx: &egui::Context, i: u32, out: &std::path::Path) {
        use std::io::Write;
        let total: u32 = std::env::var("RHEX_SOAK_FRAMES").ok().and_then(|s| s.parse().ok()).unwrap_or(6000);
        let mut seed = 0x2545_F491_4F6C_DD1Du64 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let log = |line: String| {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(out) {
                let _ = writeln!(f, "{line}");
            }
        };
        let line = |i: u32, app: &App| {
            let (m, h, g, u) = usage();
            let len = app.docs.first().map(|d| d.len()).unwrap_or(0);
            format!("{i:6}  private {:7.1} MB  handles {h:5}  gdi {g:4}  user {u:4}  tabs {}  len {len}  status: {}", m as f64 / 1048576.0, app.docs.len(), app.status)
        };
        if i == 0 {
            log(format!("soak start, {total} frames"));
        }
        if i >= total || self.docs.is_empty() {
            log(line(i, self));
            // Save, compare the file with what the tab shows, close everything
            if !self.docs.is_empty() {
                self.save(0);
                let d = &mut self.docs[0];
                let shown = d.read_range(0, d.len()).unwrap_or_default();
                let path = d.path.clone().unwrap_or_default();
                let on_disk = std::fs::read(&path).unwrap_or_default();
                log(format!("file matches the tab: {}", shown == on_disk));
            }
            while !self.docs.is_empty() {
                self.close_now(0);
            }
            log(format!("after closing all tabs: {}", line(i, self)));
            self.shot = None;
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // A second file now and then: open, edit, save, close
        if i % 400 == 200 {
            if let Some(p) = std::env::var_os("RHEX_SOAK_SECOND") {
                self.open_path(std::path::PathBuf::from(p));
                let n = self.docs.len() - 1;
                self.docs[n].insert_at(0, b"SECOND");
                self.save(n);
                self.docs[n].undo();
                self.save(n);
                self.close_now(n);
            }
        }
        let d = &mut self.docs[0];
        let len = d.len();
        let pos = rnd() % (len + 1);
        match rnd() % 10 {
            0..=3 => {
                let n = (1 + rnd() % 4096).min(len - pos.min(len)) as usize;
                if n > 0 {
                    let data: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                    d.overwrite_range(pos, &data);
                }
            }
            4..=6 => {
                let n = if rnd() % 40 == 0 { 3 << 20 } else { 1 + rnd() as usize % 2048 };
                let data: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                d.insert_at(pos, &data);
            }
            _ => {
                let n = (1 + rnd() % 8192).min(len - pos.min(len));
                if n > 0 {
                    d.select(pos, pos + n);
                    d.delete_selection();
                }
            }
        }
        // Jump somewhere, like scrolling or Go to
        let bpr = self.cfg.view.bytes_per_row.max(1) as u64;
        d.caret = rnd() % (d.len() + 1);
        d.top_row = d.caret / bpr;
        if i % 5 == 0 {
            let k = rnd() % 4;
            for _ in 0..k {
                d.undo();
            }
            for _ in 0..k {
                d.redo();
            }
        }
        if rnd() % 3 == 0 {
            self.save(0);
        }
        if i % 500 == 0 {
            log(line(i, self));
        }
        ctx.request_repaint();
    }
}

fn write_bmp(path: &std::path::Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let [w, h] = img.resolution();
    let row = (w * 3).next_multiple_of(4);
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            let c = img.pixels()[y * w + x];
            out.extend_from_slice(&[c.b(), c.g(), c.r()]);
        }
        out.resize(start + row, 0);
    }
    std::fs::write(path, out)
}

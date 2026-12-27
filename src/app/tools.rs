//! 2단계 기능의 화면: 찾기·바꾸기, 데이터 변환기, 체크섬, 통계, 파일 비교, 결과 패널, 백그라운드 작업.

use super::{insp, App};
use crate::checksum::{Algo, CrcParams, CustomSum, Hasher};
use crate::document::Document;
use crate::hexview;
use crate::inspector::{self, Opts, Ty};
use crate::search::{self, FloatType, IntWidth, Kind, Params, Pattern, SearchJob, TextEnc};
use egui::{Button, Key, RichText, Ui};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    All,
}

#[derive(Default)]
pub struct SearchUi {
    pub open: bool,
    pub replace: bool,
    pub focus: bool,
    pub params: Params,
    pub text: String,
    pub repl: String,
    pub dir: Direction,
    pub prompt: bool,
    pub error: Option<String>,
    /// F3용 마지막 검색 (패턴, 매개변수 사본)
    pub last: Option<(Vec<Pattern>, String, Params)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ResultsTab {
    #[default]
    Checksums,
    Search,
}

pub struct ChecksumUi {
    pub open: bool,
    pub selected: [bool; 17],
    pub custom_sum: CustomSum,
    pub custom_crc: CrcParams,
    pub crc_text: [String; 3],
    pub selection_only: bool,
    pub compare: bool,
    pub expected: String,
    pub error: Option<String>,
}

impl Default for ChecksumUi {
    fn default() -> Self {
        let mut selected = [false; 17];
        selected[7] = true; // CRC-32
        selected[16] = true; // MD5
        let c = CrcParams::CRC32;
        Self {
            open: false,
            selected,
            custom_sum: CustomSum::default(),
            custom_crc: c,
            crc_text: [format!("{:X}", c.poly), format!("{:X}", c.init), format!("{:X}", c.xor_out)],
            selection_only: false,
            compare: false,
            expected: String::new(),
            error: None,
        }
    }
}

#[derive(Default)]
pub struct StatsUi {
    pub open: bool,
    pub counts: Option<Box<[u64; 256]>>,
    pub total: u64,
    pub range: (u64, u64),
    pub hide_max: bool,
    pub title: String,
}

#[derive(Default)]
pub struct CompareUi {
    pub open: bool,
    pub a: usize,
    pub b: usize,
    pub vertical: bool,
    /// 비교 중인 두 문서
    pub active: Option<(usize, usize)>,
    /// Top rows of the two views after the last frame (they scroll together)
    pub tops: Option<(u64, u64)>,
}

pub struct ReplacePrompt {
    pub doc: usize,
    pub matches: Vec<(u64, usize)>,
    pub idx: usize,
    pub accepted: Vec<(u64, u64)>,
    pub repl: (String, Params),
    /// Document version when the matches were found; an edit meanwhile cancels the prompt
    pub version: u64,
}

pub enum Job {
    Find { doc: usize, job: SearchJob },
    FindAll { doc: usize, job: SearchJob, replace: Option<(String, Params)>, prompt: bool },
    Checksum { doc: usize, hashers: Vec<Hasher>, pos: u64, start: u64, end: u64, expected: Option<String> },
    Stats { doc: usize, counts: Box<[u64; 256]>, pos: u64, start: u64, end: u64 },
    Compare { a: usize, b: usize, pos: u64, start: u64, forward: bool },
    Export(Box<super::fileio::ExportJob>),
    FileOp(Box<crate::fileops::FileOp>),
    Clone(Box<crate::disk::CloneJob>),
    DirectFill(Box<crate::fill::DirectFill>),
    ClipCopy(Box<ClipCopy>),
}

impl Job {
    /// The document a job reads, for jobs whose result depends on its content staying the same.
    fn doc(&self) -> Option<usize> {
        match self {
            Job::Find { doc, .. } | Job::FindAll { doc, .. } | Job::Checksum { doc, .. } | Job::Stats { doc, .. } => Some(*doc),
            Job::Export(j) => Some(j.doc),
            _ => None,
        }
    }
}

/// Copies a large selection into a temporary file (internal clipboard).
pub struct ClipCopy {
    pub doc: usize,
    pub start: u64,
    pub pos: u64,
    pub end: u64,
    /// Document version when the copy started; an edit meanwhile cancels the copy
    pub version: u64,
    pub writer: crate::extfile::ExtWriter,
    pub cut: bool,
}

pub struct Tools {
    pub search: SearchUi,
    pub job: Option<Job>,
    /// Version of the job's document when it started (see `App::start_job`)
    pub job_version: Option<u64>,
    pub results: Vec<(u64, usize)>,
    pub results_doc: Option<usize>,
    pub show_results: bool,
    pub results_tab: ResultsTab,
    pub insp: Opts,
    pub insp_sel: Option<Ty>,
    pub insp_edit: Option<(Ty, String)>,
    pub insp_error: Option<String>,
    pub checksum: ChecksumUi,
    pub checksum_results: Vec<(String, String, Option<bool>)>,
    pub last_checksum: Option<(Vec<Algo>, bool, Option<String>)>,
    pub stats: StatsUi,
    pub compare: CompareUi,
    pub prompt: Option<ReplacePrompt>,
    pub io: super::fileio::FileIoUi,
    pub dev: super::devices::DevicesUi,
    pub opts: super::options::OptionsUi,
    pub tb_custom: super::toolbar::CustomizeUi,
    /// Data inspector plugins (loaded the first time the inspector is shown)
    pub plugins: Option<Vec<crate::plugin::Converter>>,
    pub plugin_errors: Vec<(String, String)>,
    pub plugin_sel: Option<usize>,
    pub plugin_edit: Option<(usize, String)>,
    /// Tool window that has the keyboard (Alt+F7); None = the editor
    pub active_tool: Option<super::toolwin::ToolWin>,
    pub results_sel: Option<usize>,
    pub results_scroll: bool,
    pub insp_edit_request: bool,
    /// Unfold the section of the selected type (it was chosen with the keyboard)
    pub insp_reveal: bool,
    pub structure: super::structure::StructureUi,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            search: SearchUi::default(),
            job: None,
            job_version: None,
            results: Vec::new(),
            results_doc: None,
            show_results: false,
            results_tab: ResultsTab::Checksums,
            insp: Opts { big_endian: false, ints_hex: false },
            insp_sel: None,
            insp_edit: None,
            insp_error: None,
            checksum: ChecksumUi::default(),
            checksum_results: Vec::new(),
            last_checksum: None,
            stats: StatsUi::default(),
            compare: CompareUi::default(),
            prompt: None,
            io: Default::default(),
            dev: Default::default(),
            opts: Default::default(),
            tb_custom: Default::default(),
            plugins: None,
            plugin_errors: Vec::new(),
            plugin_sel: None,
            plugin_edit: None,
            active_tool: None,
            results_sel: None,
            results_scroll: false,
            insp_edit_request: false,
            insp_reveal: false,
            structure: Default::default(),
        }
    }
}

impl Tools {
    pub fn any_dialog_open(&self) -> bool {
        self.search.open || self.checksum.open || self.compare.open || self.prompt.is_some() || self.insp_edit.is_some() || self.io.split.open || self.io.concat.open || self.io.shred.open || self.io.export_settings || self.dev.any_open() || self.opts.is_open() || self.tb_custom.items.is_some()
    }

    /// 문서가 닫힐 때 그 문서를 가리키는 상태를 정리한다.
    /// A document was closed: stop only what works on it, and shift the indexes of later documents.
    /// File operations and disk clones keep running (they do not use a document).
    pub fn on_doc_closed(&mut self, idx: usize) {
        // false: the job used the closed document
        fn remap(d: &mut usize, idx: usize) -> bool {
            if *d == idx {
                return false;
            }
            if *d > idx {
                *d -= 1;
            }
            true
        }
        let keep = match &mut self.job {
            Some(Job::Find { doc, .. } | Job::FindAll { doc, .. } | Job::Checksum { doc, .. } | Job::Stats { doc, .. }) => remap(doc, idx),
            Some(Job::Compare { a, b, .. }) => remap(a, idx) & remap(b, idx),
            Some(Job::Export(j)) => remap(&mut j.doc, idx),
            Some(Job::ClipCopy(j)) => remap(&mut j.doc, idx),
            Some(Job::DirectFill(j)) => remap(&mut j.doc, idx),
            Some(Job::FileOp(_) | Job::Clone(_)) | None => true,
        };
        if !keep {
            self.job = None;
        }
        if let Some(p) = &mut self.prompt {
            if !remap(&mut p.doc, idx) {
                self.prompt = None;
            }
        }
        if let Some((a, b)) = &mut self.compare.active {
            if !(remap(a, idx) & remap(b, idx)) {
                self.compare.active = None;
            }
        }
        match self.results_doc {
            Some(d) if d == idx => {
                self.results.clear();
                self.results_doc = None;
            }
            Some(d) if d > idx => self.results_doc = Some(d - 1),
            _ => {}
        }
    }
}

const BUDGET: Duration = Duration::from_millis(12);

impl App {
    // ── 단축키 ──────────────────────────────────────────

    pub(super) fn tools_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{KeyboardShortcut, Modifiers};
        let sc = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if self.docs.is_empty() {
            return;
        }
        if sc(Modifiers::COMMAND, Key::F) {
            self.open_search(false);
        }
        if sc(Modifiers::COMMAND, Key::R) {
            self.open_search(true);
        }
        if sc(Modifiers::SHIFT, Key::F3) {
            self.find_again(false);
        } else if sc(Modifiers::NONE, Key::F3) {
            self.find_again(true);
        }
        if sc(Modifiers::COMMAND, Key::P) {
            self.print_doc();
        }
        if sc(Modifiers::COMMAND, Key::K) {
            self.open_compare();
        }
        if sc(Modifiers::SHIFT, Key::F6) {
            self.compare_step(false);
        } else if sc(Modifiers::NONE, Key::F6) {
            self.compare_step(true);
        }
    }

    // ── 찾기 ──────────────────────────────────────────

    pub(super) fn open_search(&mut self, replace: bool) {
        let s = &mut self.tools.search;
        s.open = true;
        s.replace = replace;
        s.focus = true;
        s.error = None;
        // 선택 영역이 짧으면 검색어로 채운다
        if let Some(d) = self.docs.get_mut(self.active) {
            if let Some((a, b)) = d.selection() {
                if b - a <= 64 {
                    if let Ok(bytes) = d.read_range(a, b) {
                        s.text = match s.params.kind {
                            Kind::Hex => bytes.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" "),
                            Kind::Text => {
                                let (t, filtered) = self.table.to_text(&bytes);
                                if filtered && self.cfg.warn_filtered_sel {
                                    self.filter_note = Some(false);
                                }
                                t
                            }
                            _ => s.text.clone(),
                        };
                    }
                }
            }
        }
    }

    fn build_patterns(&self) -> Result<Vec<Pattern>, String> {
        search::build_patterns(&self.tools.search.text, &self.tools.search.params, &self.table, self.table_enc)
    }

    /// 검색 시작 위치: 앞으로 = 선택 시작 + 1(선택이 있을 때), 뒤로 = 선택 시작 또는 캐럿.
    fn search_start(d: &Document, forward: bool) -> u64 {
        match (d.selection(), forward) {
            (Some((s, _)), true) => s + 1,
            (Some((s, _)), false) => s,
            (None, _) => d.caret,
        }
    }

    pub(super) fn start_find(&mut self, forward: bool, from_start: bool) {
        let pats = match self.build_patterns() {
            Ok(p) => p,
            Err(e) => {
                self.tools.search.error = Some(e);
                return;
            }
        };
        let Some(d) = self.docs.get(self.active) else { return };
        let start = if from_start { 0 } else { Self::search_start(d, forward) };
        let s = &mut self.tools.search;
        s.last = Some((pats.clone(), s.text.clone(), s.params.clone()));
        self.start_job(Job::Find { doc: self.active, job: SearchJob::new(pats, start, forward, false) });
    }

    pub(super) fn find_again(&mut self, forward: bool) {
        match self.tools.search.last.clone() {
            Some((pats, _, _)) => {
                let Some(d) = self.docs.get(self.active) else { return };
                let start = Self::search_start(d, forward);
                self.start_job(Job::Find { doc: self.active, job: SearchJob::new(pats, start, forward, false) });
            }
            None => self.open_search(false),
        }
    }

    fn start_find_all(&mut self, replace: Option<(String, Params)>, prompt: bool) {
        let pats = match self.build_patterns() {
            Ok(p) => p,
            Err(e) => {
                self.tools.search.error = Some(e);
                return;
            }
        };
        let Some(d) = self.docs.get(self.active) else { return };
        let start = match self.tools.search.dir {
            Direction::All => 0,
            Direction::Forward => d.selection().map(|s| s.0).unwrap_or(d.caret),
            Direction::Backward => 0,
        };
        let s = &mut self.tools.search;
        s.last = Some((pats.clone(), s.text.clone(), s.params.clone()));
        self.start_job(Job::FindAll { doc: self.active, job: SearchJob::new(pats, start, true, true), replace, prompt });
    }

    fn fixed_len_error(len: usize) -> String {
        tf!(
            "크기가 고정된 문서(디스크·메모리)에서는 찾은 값과 같은 길이({len}바이트)로만 바꿀 수 있습니다.",
            "In a fixed-size document (disk or memory) the replacement must have the same length as the match ({len} bytes)."
        )
    }

    /// 현재 선택 영역이 검색어와 일치하면 바꾸고 다음을 찾는다.
    fn replace_current(&mut self) {
        let pats = match self.build_patterns() {
            Ok(p) => p,
            Err(e) => {
                self.tools.search.error = Some(e);
                return;
            }
        };
        let (repl, params) = (self.tools.search.repl.clone(), self.tools.search.params.clone());
        let (table, enc) = (&self.table, self.table_enc);
        if let Some(d) = self.docs.get_mut(self.active) {
            if let Some((s, e)) = d.selection() {
                let len = (e - s) as usize;
                if let Ok(bytes) = d.read_range(s, e) {
                    let mut job = SearchJob::new(pats.clone(), 0, true, false);
                    let mut tmp = crate::buffer::PieceTable::new(Box::new(MemSource(bytes)));
                    job.step(&mut tmp, u64::MAX);
                    if job.found == Some((0, len)) {
                        match search::build_replacement(&repl, &params, table, enc, len) {
                            Ok(data) => {
                                if !d.can_edit() {
                                    return;
                                }
                                if d.fixed() && data.len() != len {
                                    self.tools.search.error = Some(Self::fixed_len_error(len));
                                    return;
                                }
                                d.buf.replace(s, e - s, &data, d.caret, s + data.len() as u64);
                                d.set_caret(s + data.len() as u64, false);
                            }
                            Err(err) => {
                                self.tools.search.error = Some(err);
                                return;
                            }
                        }
                    }
                }
            }
        }
        let forward = self.tools.search.dir != Direction::Backward;
        self.start_find(forward, false);
    }

    // ── 체크섬·통계·비교 시작 ─────────────────────────────

    fn start_checksum(&mut self, algos: Vec<Algo>, selection_only: bool, expected: Option<String>) {
        let Some(d) = self.docs.get(self.active) else { return };
        let (start, end) = if selection_only { d.selection().unwrap_or((0, 0)) } else { (0, d.len()) };
        if algos.is_empty() {
            return;
        }
        self.tools.last_checksum = Some((algos.clone(), selection_only, expected.clone()));
        self.start_job(Job::Checksum {
            doc: self.active,
            hashers: algos.into_iter().map(Hasher::new).collect(),
            pos: start,
            start,
            end,
            expected: expected.map(|e| e.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_uppercase()),
        });
    }

    pub(super) fn start_stats(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let (start, end) = d.selection().unwrap_or((0, d.len()));
        self.tools.stats.open = true;
        self.tools.stats.counts = None;
        self.tools.stats.range = (start, end);
        self.tools.stats.title = d.title.clone();
        self.start_job(Job::Stats { doc: self.active, counts: Box::new([0; 256]), pos: start, start, end });
    }

    pub(super) fn open_compare(&mut self) {
        let c = &mut self.tools.compare;
        c.open = true;
        c.a = self.active.min(self.docs.len().saturating_sub(1));
        c.b = if self.docs.len() > 1 { (self.active + 1) % self.docs.len() } else { c.a };
    }

    pub(super) fn compare_step(&mut self, forward: bool) {
        let Some((a, b)) = self.tools.compare.active else {
            self.open_compare();
            return;
        };
        if a >= self.docs.len() || b >= self.docs.len() {
            self.tools.compare.active = None;
            return;
        }
        if self.active != a && self.active != b {
            self.active = a;
        }
        let da = &self.docs[a];
        // 현재 차이 영역 다음부터 / 앞에서
        let start = if forward { da.selection().map(|s| s.1).unwrap_or(da.caret) } else { da.selection().map(|s| s.0).unwrap_or(da.caret) };
        self.tools.job = Some(Job::Compare { a, b, pos: start, start, forward });
    }

    // ── 작업 진행 ──────────────────────────────────────

    /// Starts a job that reads one document; remembers the document's version so that an edit
    /// while the job runs stops it (its offsets and partial results would no longer be right).
    pub(super) fn start_job(&mut self, job: Job) {
        self.tools.job_version = job.doc().and_then(|d| self.docs.get(d)).map(|d| d.buf.version());
        self.tools.job = Some(job);
    }

    pub(super) fn run_job(&mut self, ctx: &egui::Context) {
        let Some(mut job) = self.tools.job.take() else { return };
        if let Some(d) = job.doc() {
            let now = self.docs.get(d).map(|d| d.buf.version());
            if self.tools.job_version.is_some() && now != self.tools.job_version {
                self.status = t!("작업 중에 문서가 바뀌어 작업을 멈췄습니다. 다시 실행하세요.", "The document changed while the task was running, so it was stopped. Run it again.").into();
                if matches!(job, Job::Export(_)) {
                    self.message = Some(self.status.clone());
                }
                return;
            }
        }
        let t0 = Instant::now();
        let mut finished = false;
        while !finished && t0.elapsed() < BUDGET {
            finished = match &mut job {
                Job::Find { doc, job, .. } | Job::FindAll { doc, job, .. } => match self.docs.get_mut(*doc) {
                    Some(d) => {
                        job.step(&mut d.buf, 8 << 20);
                        job.done
                    }
                    None => true,
                },
                Job::Checksum { doc, hashers, pos, end, .. } => match self.docs.get_mut(*doc) {
                    Some(d) => {
                        let n = (4u64 << 20).min(*end - *pos);
                        if n == 0 {
                            true
                        } else {
                            match d.buf.read_vec(*pos, n) {
                                Ok(data) if !data.is_empty() => {
                                    for h in hashers.iter_mut() {
                                        h.update(&data);
                                    }
                                    *pos += data.len() as u64;
                                    *pos >= *end
                                }
                                _ => true,
                            }
                        }
                    }
                    None => true,
                },
                Job::Stats { doc, counts, pos, end, .. } => match self.docs.get_mut(*doc) {
                    Some(d) => {
                        let n = (8u64 << 20).min(*end - *pos);
                        if n == 0 {
                            true
                        } else {
                            match d.buf.read_vec(*pos, n) {
                                Ok(data) if !data.is_empty() => {
                                    for &b in &data {
                                        counts[b as usize] += 1;
                                    }
                                    *pos += data.len() as u64;
                                    *pos >= *end
                                }
                                _ => true,
                            }
                        }
                    }
                    None => true,
                },
                Job::Compare { a, b, pos, forward, .. } => self.compare_chunk(*a, *b, pos, *forward),
                Job::Export(j) => self.step_export(j),
                Job::Clone(j) => match j.step(16 << 20) {
                    Ok(true) => {
                        self.message = Some(tf!("디스크 복제를 마쳤습니다: {}", "Disk clone finished: {}", j.dst_name));
                        true
                    }
                    Ok(false) => false,
                    Err(e) => {
                        self.message = Some(tf!("디스크 복제 실패: {e}", "Disk clone failed: {e}"));
                        true
                    }
                },
                Job::DirectFill(j) => match self.docs.get_mut(j.doc) {
                    Some(d) => match j.step(&mut *d.buf.source, 16 << 20) {
                        Ok(true) => {
                            d.buf.source.invalidate();
                            d.buf.reset_to_source();
                            d.remember_disk();
                            let n = j.passes();
                            let pw = if n == 1 { "pass" } else { "passes" };
                            self.status = tf!("패스 {n}개를 곧바로 썼습니다.", "Wrote {n} {pw} directly.");
                            true
                        }
                        Ok(false) => false,
                        Err(e) => {
                            d.buf.source.invalidate();
                            d.buf.reset_to_source();
                            d.remember_disk();
                            self.message = Some(tf!("바로 쓰기 실패: {e}", "Direct write failed: {e}"));
                            true
                        }
                    },
                    None => true,
                },
                Job::ClipCopy(j) => match self.docs.get_mut(j.doc) {
                    Some(d) if d.buf.version() == j.version => {
                        let n = (8u64 << 20).min(j.end - j.pos);
                        let r = d.buf.read_vec(j.pos, n).and_then(|data| {
                            j.writer.write(&data)?;
                            Ok(data.len() as u64)
                        });
                        match r {
                            Ok(got) if got > 0 => {
                                j.pos += got;
                                j.pos >= j.end
                            }
                            Ok(_) => true,
                            Err(e) => {
                                self.message = Some(tf!("복사 실패: {e}", "Copy failed: {e}"));
                                j.pos = 0;
                                j.end = 1;
                                true
                            }
                        }
                    }
                    _ => {
                        self.message = Some(t!("복사하는 동안 문서가 바뀌어 복사를 취소했습니다.", "The document changed during the copy, so the copy was cancelled.").into());
                        j.pos = 0;
                        j.end = 1;
                        true
                    }
                },
                Job::FileOp(op) => match op.step(8 << 20) {
                    Ok(Some(msg)) => {
                        self.finish_fileop(op, msg);
                        true
                    }
                    Ok(None) => false,
                    Err(e) => {
                        self.message = Some(tf!("{} 실패: {e}", "{} failed: {e}", op.label()));
                        true
                    }
                },
            };
        }
        if finished {
            self.finish_job(job);
        } else {
            self.tools.job = Some(job);
        }
        // More to do, or the result to lay out
        ctx.request_repaint();
    }

    /// 두 문서를 한 덩어리 비교한다. 차이를 찾았거나 끝나면 true.
    fn compare_chunk(&mut self, a: usize, b: usize, pos: &mut u64, forward: bool) -> bool {
        use crate::compare::Step;
        if a >= self.docs.len() || b >= self.docs.len() {
            return true;
        }
        if a == b {
            *pos = u64::MAX; // the same document: nothing differs
            return true;
        }
        // Two documents mutably at once
        let (da, db) = if a < b {
            let (l, r) = self.docs.split_at_mut(b);
            (&mut l[a], &mut r[0])
        } else {
            let (l, r) = self.docs.split_at_mut(a);
            (&mut r[0], &mut l[b])
        };
        match crate::compare::step(&mut da.buf, &mut db.buf, *pos, forward) {
            Step::More(p) => {
                *pos = p;
                false
            }
            Step::Found(s, e) => {
                self.select_diff(a, b, s, e);
                true
            }
            Step::Done => {
                *pos = u64::MAX;
                true
            }
            Step::Unreadable(o, in_b) => {
                let title = &self.docs[if in_b { b } else { a }].title;
                self.message = Some(tf!(
                    "\"{title}\"의 오프셋 {o:X}h를 읽을 수 없어 비교를 멈췄습니다. 그 뒤의 차이는 확인하지 못했습니다.",
                    "Stopped comparing: offset {o:X}h of \"{title}\" cannot be read. Differences after it were not checked."
                ));
                true
            }
        }
    }
    fn select_diff(&mut self, a: usize, b: usize, s: u64, e: u64) {
        for i in [a, b] {
            let d = &mut self.docs[i];
            let len = d.len();
            if s >= len {
                d.set_caret(len, false);
            } else {
                d.select(s, e.min(len));
            }
        }
        self.status = tf!("차이: {:X} - {:X} ({} 바이트)", "Difference: {:X} - {:X} ({} bytes)", s, e - 1, e - s);
    }

    fn finish_job(&mut self, job: Job) {
        match job {
            Job::Find { doc, job } => match job.found {
                Some((off, len)) => {
                    if let Some(d) = self.docs.get_mut(doc) {
                        d.select(off, off + len as u64);
                    }
                    self.tools.search.open = false;
                }
                None => {
                    let msg = t!("검색 결과가 없습니다.", "No matches found.").to_string();
                    if self.tools.search.open {
                        self.tools.search.error = Some(msg);
                    } else {
                        self.message = Some(msg);
                    }
                }
            },
            Job::FindAll { doc, job, replace, prompt } => {
                let found = job.results;
                match replace {
                    None => {
                        self.status = tf!("{}개 찾음", "{} found", found.len());
                        self.tools.results = found;
                        self.tools.results_doc = Some(doc);
                        self.tools.show_results = true;
                        self.tools.results_tab = ResultsTab::Search;
                        self.tools.search.open = false;
                    }
                    Some(repl) => {
                        if found.is_empty() {
                            self.tools.search.error = Some(t!("검색 결과가 없습니다.", "No matches found.").into());
                        } else if prompt {
                            let version = self.docs.get(doc).map(|d| d.buf.version()).unwrap_or(0);
                            self.tools.prompt = Some(ReplacePrompt { doc, matches: found, idx: 0, accepted: Vec::new(), repl, version });
                            self.tools.search.open = false;
                        } else {
                            let ranges: Vec<(u64, u64)> = found.iter().map(|&(o, l)| (o, l as u64)).collect();
                            self.apply_replace_all(doc, &ranges, repl);
                        }
                    }
                }
            }
            Job::Checksum { pos, end, .. } if pos < end => {
                // 중간에 읽지 못했다: 일부만 계산한 값을 결과로 보이면 안 된다
                self.message = Some(tf!("오프셋 {pos:X}h를 읽지 못해 체크섬을 계산하지 못했습니다.", "Could not read offset {pos:X}h, so the checksums were not calculated."));
            }
            Job::Stats { pos, end, .. } if pos < end => {
                self.message = Some(tf!("오프셋 {pos:X}h를 읽지 못해 통계를 계산하지 못했습니다.", "Could not read offset {pos:X}h, so the statistics were not calculated."));
            }
            Job::Checksum { doc, hashers, expected, start, end, .. } => {
                let _ = doc;
                self.tools.checksum_results = hashers
                    .into_iter()
                    .map(|h| {
                        let name = h.algo.name();
                        let v = h.finish();
                        let m = expected.as_ref().filter(|e| !e.is_empty()).map(|e| *e == v);
                        (name, v, m)
                    })
                    .collect();
                self.status = tf!("체크섬 계산 완료 ({} 바이트)", "Checksums calculated ({} bytes)", end - start);
                self.tools.show_results = true;
                self.tools.results_tab = ResultsTab::Checksums;
            }
            Job::Stats { counts, start, end, .. } => {
                self.tools.stats.counts = Some(counts);
                self.tools.stats.total = end - start;
            }
            Job::ClipCopy(j) => {
                // pos < end: 실패 또는 취소
                if j.pos >= j.end && j.end > j.start {
                    let j = *j;
                    match j.writer.finish() {
                        Ok(ext) => {
                            self.set_clip_ext(ext);
                            self.status = tf!("{} 바이트를 복사했습니다.", "Copied {} bytes.", j.end - j.start);
                            if j.cut {
                                if let Some(d) = self.docs.get_mut(j.doc) {
                                    d.select(j.start, j.end);
                                    d.delete_selection();
                                }
                            }
                        }
                        Err(e) => self.message = Some(tf!("복사 실패: {e}", "Copy failed: {e}")),
                    }
                }
            }
            Job::Export(_) | Job::FileOp(_) | Job::Clone(_) | Job::DirectFill(_) => {}
            Job::Compare { pos, start, a, forward, .. } => {
                if pos == u64::MAX {
                    // 차이 없음: 캐럿을 마지막으로 비교한 위치로
                    let _ = (start, a);
                    self.message = Some(if forward { t!("더 이상 차이가 없습니다.", "No more differences.") } else { t!("앞쪽에 차이가 없습니다.", "No differences before this point.") }.into());
                }
            }
        }
    }

    fn apply_replace_all(&mut self, doc: usize, ranges: &[(u64, u64)], repl: (String, Params)) {
        let (text, params) = repl;
        // 길이별 바꿀 데이터를 미리 검증
        let mut lens: Vec<u64> = ranges.iter().map(|r| r.1).collect();
        lens.sort_unstable();
        lens.dedup();
        let fixed = self.docs.get(doc).is_some_and(|d| d.fixed());
        for &l in &lens {
            match search::build_replacement(&text, &params, &self.table, self.table_enc, l as usize) {
                Err(e) => {
                    self.tools.search.error = Some(e);
                    return;
                }
                // 디스크·메모리는 크기를 바꿀 수 없다: 길이가 다르면 뒤의 데이터가 밀린 채 저장된다
                Ok(data) if fixed && data.len() as u64 != l => {
                    self.tools.search.error = Some(Self::fixed_len_error(l as usize));
                    return;
                }
                Ok(_) => {}
            }
        }
        let (table, enc) = (&self.table, self.table_enc);
        if let Some(d) = self.docs.get_mut(doc) {
            if !d.can_edit() {
                return;
            }
            let caret = d.caret;
            d.buf.replace_many(ranges, |l| search::build_replacement(&text, &params, table, enc, l as usize).unwrap_or_default(), caret, caret);
            d.anchor = None;
            d.caret = d.caret.min(d.len());
            self.status = tf!("{}개 바꿈", "{} replaced", ranges.len());
        }
        self.tools.search.open = false;
    }

    // ── 패널 ──────────────────────────────────────────

    pub(super) fn inspector_panel(&mut self, ui: &mut Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            ui.label(t!("열린 문서가 없습니다.", "No open document."));
            return;
        };
        let t = &mut self.tools;
        if t.plugins.is_none() {
            let (p, e) = crate::plugin::load_all();
            t.plugins = Some(p);
            t.plugin_errors = e;
        }
        let mut nav: Option<u8> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            crate::theme::segmented(ui, &mut t.insp.big_endian, &[(false, t!("리틀", "Little")), (true, t!("빅", "Big"))]);
            let hex = Button::new(t!("16진", "Hex")).selected(t.insp.ints_hex).frame_when_inactive(t.insp.ints_hex).min_size(egui::vec2(0.0, 26.0));
            if ui.add(hex).on_hover_text(t!("정수를 16진수로 표시", "Show integers as hex")).clicked() {
                t.insp.ints_hex = !t.insp.ints_hex;
            }
            // 배열 탐색 (선택한 형식의 크기만큼 이동)
            let en = t.insp_sel.is_some();
            ui.spacing_mut().item_spacing.x = 0.0;
            for (n, g, tip) in [
                (0, "\u{E892}", t!("배열의 첫 번째 원소", "First element of the array")),
                (1, "\u{E76B}", t!("이전 원소", "Previous element")),
                (2, "\u{E76C}", t!("다음 원소", "Next element")),
                (3, "\u{E893}", t!("배열의 마지막 원소", "Last element of the array")),
            ] {
                let r = ui.add_enabled(en, crate::theme::icon_button(g, 11.0).min_size(egui::vec2(21.0, 26.0)));
                if r.on_hover_text(tip).on_disabled_hover_text(t!("형식을 고르면 그 크기만큼 앞뒤로 이동합니다", "Pick a type to step through an array of it")).clicked() {
                    nav = Some(n);
                }
            }
        });
        ui.add_space(2.0);

        let caret = d.caret;
        let bytes = d.read_range(caret, caret + 16).unwrap_or_default();
        let len = d.len();
        let mut write: Option<Vec<u8>> = None;
        let mut goto: Option<u64> = None;
        let can_edit = d.can_edit();
        let opts = t.insp;
        let table = &self.table;
        let items = &self.cfg.insp_items;
        let shown = |ty: Ty| items.iter().any(|i| i.ty == ty && i.show);
        let decode = |ty: Ty| inspector::decode(ty, &bytes, opts, table, caret);
        if std::mem::take(&mut t.insp_edit_request) {
            if let Some(ty) = t.insp_sel.filter(|ty| !ty.read_only() && can_edit && shown(*ty)) {
                t.insp_edit = Some((ty, decode(ty).unwrap_or_default()));
            }
        }
        let sel = t.insp_sel;
        let reveal = std::mem::take(&mut t.insp_reveal);
        let mut act: Option<(Ty, insp::Act)> = None;
        let mut plugin_act: Option<(usize, insp::Act)> = None;

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // 오른쪽 스크롤바와 선택 바탕이 놓일 자리
            ui.set_max_width(ui.available_width() - 8.0);
            let edit = &mut t.insp_edit;
            type Edit = Option<(Ty, String)>;
            type Did = Option<(Ty, insp::Act)>;
            let one = |ui: &mut Ui, edit: &mut Edit, act: &mut Did, ty: Ty, label: &str| {
                let val = decode(ty);
                let editing = edit.as_mut().filter(|e| e.0 == ty).map(|e| &mut e.1);
                let c = insp::Cell { id: egui::Id::unique(("insp", ty as u8)), val: &val, selected: sel == Some(ty), can_edit: can_edit && !ty.read_only(), editing, title: ty.name() };
                if let Some(a) = insp::row(ui, label, c) {
                    *act = Some((ty, a));
                }
            };
            if !insp::grouped(items) {
                for i in items.iter().filter(|i| i.show) {
                    one(ui, edit, &mut act, i.ty, i.label());
                }
            } else {
                // 정수: 부호 있음·없음을 한 줄에. 64비트는 자릿수가 많아 두 줄로
                if insp::INTS.iter().any(|&(_, s, u)| shown(s) || shown(u)) {
                    insp::int_head(ui);
                }
                for (bits, s, u) in insp::INTS {
                    let label = tf!("{bits}비트", "{bits}-bit");
                    if bits == 64 {
                        if shown(s) {
                            one(ui, edit, &mut act, s, &label);
                        }
                        if shown(u) {
                            one(ui, edit, &mut act, u, if shown(s) { t!("부호 없음", "unsigned") } else { &label });
                        }
                        continue;
                    }
                    if !shown(s) && !shown(u) {
                        continue;
                    }
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), insp::ROW_H), egui::Sense::hover());
                    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), ui.visuals().weak_text_color());
                    let (l, mid) = insp::int_columns(rect);
                    for (ty, x) in [(s, l..=mid), (u, mid + 14.0..=rect.right())] {
                        if shown(ty) {
                            let val = decode(ty);
                            let editing = edit.as_mut().filter(|e| e.0 == ty).map(|e| &mut e.1);
                            let c = insp::Cell { id: egui::Id::unique(("insp", ty as u8)), val: &val, selected: sel == Some(ty), can_edit, editing, title: ty.name() };
                            if let Some(a) = insp::cell(ui, egui::Rect::from_x_y_ranges(x, rect.y_range()), c) {
                                act = Some((ty, a));
                            }
                        }
                    }
                }
            }
            // 정수 = 포인터로도 쓸 수 있다: 부호 없음은 절대, 부호 있음은 상대 오프셋. 고른 정수(없으면 UInt32)로 이동
            let ptr = sel.filter(|t| t.is_int()).unwrap_or(Ty::UInt32);
            let target = inspector::decode(ptr, &bytes, Opts { ints_hex: false, ..opts }, table, caret).ok().and_then(|v| v.parse::<i128>().ok()).map(|x| if ptr.is_signed() { caret as i128 + x } else { x });
            if insp::INTS.iter().any(|&(_, s, u)| shown(s) || shown(u)) {
                let ok = target.filter(|&x| x >= 0 && x <= len as i128);
                let text = match ok {
                    Some(x) => tf!("0x{x:X} 위치로 이동", "Go to 0x{x:X}"),
                    None => t!("파일 밖을 가리키는 값", "Points outside the file").to_string(),
                };
                let rt = RichText::new(text).size(13.0);
                let accent = ui.visuals().hyperlink_color;
                let weak = ui.visuals().weak_text_color();
                ui.add_space(2.0);
                match ok {
                    Some(x) => {
                        let r = ui.add(Button::new(rt.color(accent)).frame_when_inactive(false)).on_hover_text(tf!("{}을(를) {}로 읽은 위치", "{} read as {}", ptr.name(), if ptr.is_signed() { t!("커서에서 떨어진 거리", "a distance from the caret") } else { t!("파일 안의 주소", "an offset in the file") }));
                        if r.clicked() {
                            goto = Some(x as u64);
                        }
                    }
                    None => {
                        ui.add_enabled(false, Button::new(rt.color(weak)).frame_when_inactive(false));
                    }
                }
            }
            if insp::grouped(items) {
                for (title, list) in [(t!("비트와 문자", "Bits and text"), &insp::TEXT[..]), (t!("실수", "Floating point"), &insp::FLOAT[..])] {
                    if list.iter().any(|&t| shown(t)) {
                        insp::heading(ui, title);
                        for &ty in list.iter().filter(|&&t| shown(t)) {
                            one(ui, edit, &mut act, ty, insp::short_label(ty));
                        }
                    }
                }
                ui.add_space(8.0);
                for (title, list) in [(t!("날짜와 시간", "Date and time"), &insp::TIME[..]), (t!("명령어 (x86)", "Instructions (x86)"), &insp::CODE[..]), (t!("그 밖의 형식", "Other types"), &insp::OTHER[..])] {
                    if list.iter().any(|&t| shown(t)) {
                        let open = (reveal && sel.is_some_and(|s| list.contains(&s))).then_some(true);
                        egui::CollapsingHeader::new(RichText::new(title).size(13.0)).id_salt(title).open(open).show_unindented(ui, |ui| {
                            for &ty in list.iter().filter(|&&t| shown(t)) {
                                one(ui, edit, &mut act, ty, insp::short_label(ty));
                            }
                        });
                    }
                }
            }
            // 플러그인 형식
            let plugins = t.plugins.as_deref().unwrap_or(&[]);
            if !plugins.is_empty() {
                insp::heading(ui, t!("플러그인", "Plugins"));
            }
            for (pi, c) in plugins.iter().enumerate() {
                let pbytes = d.read_range(caret, (caret + c.max_size as u64).min(len)).unwrap_or_default();
                let val = c.decode(&pbytes, opts.big_endian, opts.ints_hex);
                let editing = t.plugin_edit.as_mut().filter(|e| e.0 == pi).map(|e| &mut e.1);
                let title = tf!("{} (플러그인: {})", "{} (plugin: {})", c.friendly_name, c.dll);
                let cell = insp::Cell { id: egui::Id::unique(("insp_plugin", pi)), val: &val, selected: t.plugin_sel == Some(pi), can_edit: can_edit && c.can_edit, editing, title: &title };
                if let Some(a) = insp::row(ui, &c.friendly_name, cell) {
                    plugin_act = Some((pi, a));
                }
            }
            match act.take() {
                Some((ty, insp::Act::Select)) => {
                    t.insp_sel = Some(ty);
                    t.plugin_sel = None;
                }
                Some((ty, insp::Act::Edit)) => t.insp_edit = Some((ty, decode(ty).unwrap_or_default())),
                Some((ty, insp::Act::Commit(text))) => {
                    match inspector::encode(ty, &text, opts, table) {
                        Ok(b) => {
                            write = Some(b);
                            t.insp_error = None;
                        }
                        Err(e) => t.insp_error = Some(format!("{}: {e}", ty.name())),
                    }
                    t.insp_edit = None;
                }
                Some((_, insp::Act::Cancel)) => t.insp_edit = None,
                None => {}
            }
            match plugin_act.take() {
                Some((pi, insp::Act::Select)) => {
                    t.plugin_sel = Some(pi);
                    t.insp_sel = None;
                }
                Some((pi, insp::Act::Edit)) => {
                    let c = &plugins[pi];
                    let pbytes = d.read_range(caret, (caret + c.max_size as u64).min(len)).unwrap_or_default();
                    t.plugin_edit = Some((pi, c.decode(&pbytes, opts.big_endian, opts.ints_hex).unwrap_or_default()));
                }
                Some((pi, insp::Act::Commit(text))) => {
                    let c = &plugins[pi];
                    match c.encode(&text, opts.big_endian, opts.ints_hex) {
                        Ok(b) => {
                            write = Some(b);
                            t.insp_error = None;
                        }
                        Err(e) => t.insp_error = Some(format!("{}: {e}", c.friendly_name)),
                    }
                    t.plugin_edit = None;
                }
                Some((_, insp::Act::Cancel)) => t.plugin_edit = None,
                None => {}
            }
            for (f, e) in &t.plugin_errors {
                ui.colored_label(ui.visuals().warn_fg_color, tf!("플러그인 {f}: {e}", "Plugin {f}: {e}"));
            }
            if t.plugins.as_ref().is_some_and(|p| !p.is_empty()) || !t.plugin_errors.is_empty() {
                if ui.small_button(t!("플러그인 다시 불러오기", "Reload plugins")).clicked() {
                    t.plugin_edit = None;
                    t.plugin_sel = None;
                    t.plugins = None;
                }
            }
            if let Some(e) = &t.insp_error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });

        if let Some(b) = write {
            if d.fixed() && caret + b.len() as u64 > d.len() {
                // 디스크·메모리 끝에 걸리면 값의 앞부분만 써지므로 쓰지 않는다
                t.insp_error = Some(tf!("값이 {}바이트라 문서 끝을 넘습니다.", "The value is {} bytes long and runs past the end of the document.", b.len()));
            } else if d.can_edit() {
                d.overwrite_range(caret, &b);
            }
        }
        if let Some(g) = goto {
            d.set_caret(g, false);
        }
        if let (Some(n), Some(ty)) = (nav, t.insp_sel) {
            let w = ty.width();
            match n {
                0 => {
                    if let Some(w) = w {
                        d.set_caret(caret % w as u64, false)
                    } else if ty == Ty::Utf8 {
                        d.set_caret(0, false)
                    }
                }
                1 => {
                    if let Some(w) = w {
                        if caret >= w as u64 {
                            d.set_caret(caret - w as u64, false)
                        }
                    } else if ty == Ty::Utf8 && caret > 0 {
                        // UTF-8은 자기 동기화: 연속 바이트(10xxxxxx)를 건너뛰며 뒤로
                        let back = d.read_range(caret.saturating_sub(4), caret).unwrap_or_default();
                        let mut k = back.len();
                        while k > 0 {
                            k -= 1;
                            if back[k] & 0xC0 != 0x80 {
                                break;
                            }
                        }
                        d.set_caret(caret - (back.len() - k) as u64, false);
                    }
                }
                2 => {
                    if let Some(n) = inspector::length_at(ty, &bytes) {
                        d.set_caret((caret + n as u64).min(len), false)
                    }
                }
                _ => {
                    if let Some(w) = w {
                        let w = w as u64;
                        if len >= w {
                            let last = (len - w) - ((len - w) % w) + caret % w;
                            let last = if last + w > len { last.saturating_sub(w) } else { last };
                            d.set_caret(last, false);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn results_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tools.results_tab, ResultsTab::Checksums, t!("체크섬", "Checksums"));
            ui.selectable_value(&mut self.tools.results_tab, ResultsTab::Search, tf!("검색 결과 ({})", "Search results ({})", self.tools.results.len()));
        });
        ui.separator();
        match self.tools.results_tab {
            ResultsTab::Checksums => {
                let mut delete = None;
                let mut copy_all = false;
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.tools.last_checksum.is_some(), Button::new(t!("새로 고침", "Refresh"))).clicked() {
                        if let Some((a, s, e)) = self.tools.last_checksum.clone() {
                            self.start_checksum(a, s, e);
                        }
                    }
                    if ui.add_enabled(!self.tools.checksum_results.is_empty(), Button::new(t!("자세히 복사", "Copy details"))).clicked() {
                        copy_all = true;
                    }
                });
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("cs").num_columns(4).striped(true).show(ui, |ui| {
                        ui.strong(t!("알고리즘", "Algorithm"));
                        ui.strong(t!("체크섬", "Checksums"));
                        ui.strong(t!("비교", "Compare"));
                        ui.label("");
                        ui.end_row();
                        for (i, (name, v, m)) in self.tools.checksum_results.iter().enumerate() {
                            ui.label(name);
                            ui.label(RichText::new(v).monospace());
                            match m {
                                Some(true) => ui.colored_label(super::ok_color(ui.visuals()), t!("일치", "match")),
                                Some(false) => ui.colored_label(ui.visuals().error_fg_color, t!("불일치", "mismatch")),
                                None => ui.label(""),
                            };
                            ui.horizontal(|ui| {
                                if ui.small_button(t!("복사", "Copy")).clicked() {
                                    ui.ctx().copy_text(v.clone());
                                }
                                if ui.small_button(t!("삭제", "Delete")).clicked() {
                                    delete = Some(i);
                                }
                            });
                            ui.end_row();
                        }
                    });
                });
                if let Some(i) = delete {
                    self.tools.checksum_results.remove(i);
                }
                if copy_all {
                    let s: String = self.tools.checksum_results.iter().map(|(n, v, _)| format!("{n}: {v}\r\n")).collect();
                    ui.ctx().copy_text(s);
                }
            }
            ResultsTab::Search => {
                let Some(doc) = self.tools.results_doc.filter(|&d| d < self.docs.len()) else {
                    ui.label(t!("검색 결과가 없습니다. 찾기 창에서 '모두 찾기'를 누르세요.", "No search results. Press 'Find all' in the Find dialog."));
                    return;
                };
                let n = self.tools.results.len();
                let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
                let mut clicked = None;
                egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h, n, |ui, range| {
                    for i in range {
                        let (off, l) = self.tools.results[i];
                        let preview = self.docs[doc].read_range(off, off + (l as u64).min(16)).unwrap_or_default();
                        let hex: String = preview.iter().map(|b| format!("{b:02X} ")).collect();
                        let txt: String = preview.iter().map(|&b| self.table.display(b)).collect();
                        let label = format!("{:016X}   {:<48} {}", off, hex, txt);
                        let is_sel = self.tools.results_sel == Some(i);
                        let r = ui.selectable_label(is_sel, RichText::new(label).monospace());
                        if is_sel && std::mem::take(&mut self.tools.results_scroll) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            clicked = Some((off, l));
                            self.tools.results_sel = Some(i);
                        }
                    }
                });
                if let Some((off, l)) = clicked {
                    self.active = doc;
                    self.docs[doc].select(off, off + l as u64);
                }
            }
        }
    }

    /// The two compared documents, while one of them is the active tab. Another tab shows as usual
    /// and the comparison is back as soon as one of the two is chosen again.
    pub(super) fn compare_shown(&self) -> Option<(usize, usize)> {
        let (a, b) = self.tools.compare.active?;
        (a != b && a.max(b) < self.docs.len() && (self.active == a || self.active == b)).then_some((a, b))
    }

    /// 비교 중이면 두 문서를 나란히 그린다. 그렸으면 true.
    pub(super) fn compare_view(&mut self, ui: &mut Ui, focused: bool) -> Option<Vec<hexview::ViewAction>> {
        let (a, b) = self.compare_shown()?;
        let full = ui.available_rect_before_wrap();
        let vertical = self.tools.compare.vertical;
        let (r1, r2) = if vertical {
            let mid = full.center().y;
            (egui::Rect::from_min_max(full.min, egui::pos2(full.max.x, mid - 2.0)), egui::Rect::from_min_max(egui::pos2(full.min.x, mid + 2.0), full.max))
        } else {
            let mid = full.center().x;
            (egui::Rect::from_min_max(full.min, egui::pos2(mid - 2.0, full.max.y)), egui::Rect::from_min_max(egui::pos2(mid + 2.0, full.min.y), full.max))
        };
        // 클릭한 쪽이 키보드를 받는다
        if let Some(p) = super::press_in(ui) {
            if r1.contains(p) {
                self.active = a;
            } else if r2.contains(p) {
                self.active = b;
            }
        }
        let fidx = usize::from(self.active == b);
        let mut out = Vec::new();
        let (len_a, len_b) = (self.docs[a].len(), self.docs[b].len());
        for (k, (rect, idx)) in [(r1, a), (r2, b)].into_iter().enumerate() {
            let title = self.docs[idx].title.clone();
            let header = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 18.0));
            let body = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.min.y + 20.0), rect.max);
            ui.painter().text(header.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} {}", if k == fidx { "▶" } else { " " }, title), egui::FontId::proportional(13.0), ui.visuals().text_color());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("cmp", k)));
            self.docs[idx].scroll_len = len_a.max(len_b);
            let acts = hexview::show(&mut child, &mut self.docs[idx], &self.cfg.view, self.cfg.palette(), &self.table, focused && k == fidx, None);
            self.docs[idx].scroll_len = 0;
            if k == fidx {
                out = acts;
            }
        }
        ui.allocate_rect(full, egui::Sense::hover());
        // Both views show the same offsets; after a jump of both the shorter one leads,
        // so that a difference starting at its end comes into view where it starts
        let prefer_b = if len_a == len_b { self.active == b } else { len_b < len_a };
        if let Ok([da, db]) = self.docs.get_disjoint_mut([a, b]) {
            if hexview::sync_scroll(da, db, &mut self.tools.compare.tops, prefer_b) {
                ui.ctx().request_repaint();
            }
        }
        Some(out)
    }

    // ── 대화상자 ──────────────────────────────────────

    pub(super) fn tool_dialogs(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.tools.search.open = false;
            self.tools.checksum.open = false;
            self.tools.compare.open = false;
            self.tools.stats.open = false;
            self.tools.io.split.open = false;
            self.tools.io.concat.open = false;
            self.tools.io.shred.open = false;
            self.tools.io.export_settings = false;
            self.tools.dev.close_all();
        }
        self.search_dialog(ctx);
        self.checksum_dialog(ctx);
        self.stats_window(ctx);
        self.compare_dialog(ctx);
        self.replace_prompt(ctx);
    }

    fn search_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.search.open {
            return;
        }
        let mut open = true;
        let mut action: Option<u8> = None; // 0 찾기, 1 모두 찾기, 2 바꾸기, 3 모두 바꾸기
        let enc_label = self.table_enc.label();
        let busy = self.tools.job.is_some();
        let title = if self.tools.search.replace { t!("바꾸기", "Replace") } else { t!("찾기", "Find") };
        crate::theme::dialog(title).id(egui::Id::unique("search_dlg")).open(&mut open).min_width(460.0).show(ctx, |ui| {
            let s = &mut self.tools.search;
            crate::theme::segmented(ui, &mut s.replace, &[(false, t!("찾기", "Find")), (true, t!("바꾸기", "Replace"))]);
            ui.add_space(4.0);
            crate::theme::form(ui, "sgrid", |ui| {
                crate::theme::label(ui, t!("찾을 내용", "Find"));
                let hint = match s.params.kind {
                    Kind::Hex => t!("예: 4D 5A 90 00", "e.g. 4D 5A 90 00"),
                    Kind::Int => t!("예: -5, 4000000000, 0x1F", "e.g. -5, 4000000000, 0x1F"),
                    Kind::Float => t!("예: 3.14", "e.g. 3.14"),
                    Kind::Text => "",
                };
                let r = ui.add(crate::theme::field(&mut s.text).desired_width(340.0).hint_text(hint));
                if std::mem::take(&mut s.focus) {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    action = Some(if s.replace { 2 } else { 0 });
                }
                ui.end_row();
                if s.replace {
                    crate::theme::label(ui, t!("바꿀 내용", "Replace with"));
                    ui.add(crate::theme::field(&mut s.repl).desired_width(340.0));
                    ui.end_row();
                }
                crate::theme::label(ui, t!("형식", "Type"));
                crate::theme::segmented(ui, &mut s.params.kind, &[(Kind::Text, t!("텍스트", "Text")), (Kind::Hex, t!("16진", "Hex")), (Kind::Int, t!("정수", "Integer")), (Kind::Float, t!("실수", "Float"))]);
                ui.end_row();
                match s.params.kind {
                    Kind::Text => {
                        crate::theme::label(ui, t!("인코딩", "Encoding"));
                        crate::theme::segmented(ui, &mut s.params.text_enc, &[(TextEnc::Current, enc_label), (TextEnc::Utf16Le, "UTF-16 LE")]);
                        ui.end_row();
                        ui.label("");
                        crate::theme::tick(ui, &mut s.params.case_sensitive, t!("대소문자 구분", "Case sensitive"));
                        ui.end_row();
                    }
                    Kind::Hex => {}
                    Kind::Int => {
                        crate::theme::label(ui, t!("크기", "Width"));
                        let items: Vec<(IntWidth, &str)> = IntWidth::ALL.iter().map(|w| (*w, w.label())).collect();
                        crate::theme::segmented(ui, &mut s.params.int_width, &items);
                        ui.end_row();
                        crate::theme::label(ui, t!("바이트 순서", "Byte order"));
                        crate::theme::segmented(ui, &mut s.params.big_endian, &[(false, t!("리틀 엔디언", "Little endian")), (true, t!("빅 엔디언", "Big endian"))]);
                        ui.end_row();
                    }
                    Kind::Float => {
                        crate::theme::label(ui, t!("크기", "Width"));
                        let items: Vec<(FloatType, &str)> = FloatType::ALL.iter().map(|f| (*f, f.label())).collect();
                        crate::theme::segmented(ui, &mut s.params.float_type, &items);
                        ui.end_row();
                        crate::theme::label(ui, t!("바이트 순서", "Byte order"));
                        crate::theme::segmented(ui, &mut s.params.big_endian, &[(false, t!("리틀 엔디언", "Little endian")), (true, t!("빅 엔디언", "Big endian"))]);
                        ui.end_row();
                    }
                }
                crate::theme::label(ui, t!("방향", "Direction"));
                crate::theme::segmented(ui, &mut s.dir, &[(Direction::Forward, t!("앞으로", "Forward")), (Direction::Backward, t!("뒤로", "Backward")), (Direction::All, t!("처음부터 전체", "Whole file"))]);
                ui.end_row();
                if s.replace {
                    ui.label("");
                    crate::theme::tick(ui, &mut s.prompt, t!("바꿀 때마다 확인", "Prompt on each replace"));
                    ui.end_row();
                }
            });
            crate::theme::error_line(ui, s.error.as_deref());
            ui.add_enabled_ui(!busy, |ui| {
                crate::theme::footer(ui, |ui| {
                    if s.replace {
                        if ui.add(crate::theme::primary(ui, t!("다음 찾기", "Find next"))).clicked() {
                            action = Some(0);
                        }
                        if ui.add(crate::theme::secondary(t!("바꾸기", "Replace"))).clicked() {
                            action = Some(2);
                        }
                        if ui.add(crate::theme::secondary(t!("모두 바꾸기", "Replace all"))).clicked() {
                            action = Some(3);
                        }
                    } else {
                        if ui.add(crate::theme::primary(ui, t!("찾기", "Find"))).clicked() {
                            action = Some(0);
                        }
                        if ui.add(crate::theme::secondary(t!("모두 찾기", "Find all"))).clicked() {
                            action = Some(1);
                        }
                    }
                });
            });
        });        self.tools.search.open &= open;
        if let Some(a) = action {
            self.tools.search.error = None;
            let dir = self.tools.search.dir;
            match a {
                0 => self.start_find(dir != Direction::Backward, dir == Direction::All),
                1 => self.start_find_all(None, false),
                2 => self.replace_current(),
                _ => {
                    let repl = (self.tools.search.repl.clone(), self.tools.search.params.clone());
                    let prompt = self.tools.search.prompt;
                    self.start_find_all(Some(repl), prompt);
                }
            }
            // "전체"로 한 번 찾은 뒤에는 이어서 앞으로 찾는다
            if dir == Direction::All && a == 0 {
                self.tools.search.dir = Direction::Forward;
            }
        }
    }

    fn replace_prompt(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.tools.prompt else { return };
        if p.doc >= self.docs.len() {
            self.tools.prompt = None;
            return;
        }
        if self.docs[p.doc].buf.version() != p.version {
            // 찾은 위치가 더 이상 맞지 않는다
            self.tools.prompt = None;
            self.status = t!("문서가 바뀌어 바꾸기를 멈췄습니다. 다시 실행하세요.", "The document changed, so replacing was stopped. Run it again.").into();
            return;
        }
        if p.idx >= p.matches.len() {
            let p = self.tools.prompt.take().unwrap();
            let accepted = p.accepted;
            if !accepted.is_empty() {
                self.apply_replace_all(p.doc, &accepted, p.repl);
            }
            return;
        }
        let (off, l) = p.matches[p.idx];
        {
            let d = &mut self.docs[p.doc];
            if d.selection() != Some((off, off + l as u64)) {
                d.select(off, off + l as u64);
            }
        }
        let mut choice = None;
        let (cur, total) = (p.idx + 1, p.matches.len());
        crate::theme::dialog(t!("바꾸기 확인", "Confirm replace")).min_width(300.0).anchor(egui::Align2::RIGHT_TOP, [-20.0, 60.0]).show(ctx, |ui| {
            ui.label(tf!("오프셋 {off:X}h의 항목을 바꿀까요?", "Replace the match at offset {off:X}h?"));
            crate::theme::note(ui, &tf!("{cur} / {total}번째", "{cur} of {total}"));
            crate::theme::footer(ui, |ui| {
                if ui.add(crate::theme::primary(ui, t!("바꾸기", "Replace"))).clicked() {
                    choice = Some(0);
                }
                if ui.add(crate::theme::secondary(t!("건너뛰기", "Skip"))).clicked() {
                    choice = Some(1);
                }
                if ui.add(crate::theme::secondary(t!("모두 바꾸기", "Replace all"))).clicked() {
                    choice = Some(2);
                }
                if ui.add(crate::theme::secondary(t!("그만", "Stop"))).clicked() {
                    choice = Some(3);
                }
            });
        });
        let p = self.tools.prompt.as_mut().unwrap();
        match choice {
            Some(0) => {
                p.accepted.push((off, l as u64));
                p.idx += 1;
            }
            Some(1) => p.idx += 1,
            Some(2) => {
                for &(o, l) in &p.matches[p.idx..] {
                    p.accepted.push((o, l as u64));
                }
                p.idx = p.matches.len();
            }
            Some(_) => {
                // 지금까지 승인한 것만 바꾼다
                p.matches.truncate(p.idx);
            }
            None => {}
        }
    }

    fn checksum_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.checksum.open {
            return;
        }
        let has_sel = self.docs.get(self.active).and_then(|d| d.selection()).is_some();
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        crate::theme::dialog(t!("체크섬 생성", "Generate checksums")).open(&mut open).min_width(440.0).show(ctx, |ui| {
            let c = &mut self.tools.checksum;
            crate::theme::section(ui, t!("알고리즘", "Algorithms"));
            egui::Grid::new("algos").num_columns(3).spacing([24.0, 6.0]).show(ui, |ui| {
                for (i, a) in Algo::LIST.iter().enumerate() {
                    crate::theme::tick(ui, &mut c.selected[i], a.short_name());
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
            if c.selected[4] {
                crate::theme::section(ui, t!("사용자 설정 체크섬", "Custom checksum"));
                crate::theme::form(ui, "csum_form", |ui| {
                    let bits = [(8u32, "8"), (16, "16"), (32, "32"), (64, "64")];
                    crate::theme::label(ui, t!("결과 비트", "Result bits"));
                    crate::theme::segmented(ui, &mut c.custom_sum.result_bits, &bits);
                    ui.end_row();
                    crate::theme::label(ui, t!("더하는 단위 비트", "Word bits"));
                    crate::theme::segmented(ui, &mut c.custom_sum.addend_bits, &bits);
                    ui.end_row();
                    crate::theme::label(ui, t!("바이트 순서", "Byte order"));
                    crate::theme::segmented(ui, &mut c.custom_sum.big_endian, &[(false, t!("리틀 엔디언", "Little endian")), (true, t!("빅 엔디언", "Big endian"))]);
                    ui.end_row();
                });
            }
            if c.selected[9] {
                crate::theme::section(ui, t!("사용자 설정 CRC", "Custom CRC"));
                crate::theme::form(ui, "crcp", |ui| {
                    crate::theme::label(ui, t!("비트 폭", "Width"));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut c.custom_crc.width).range(8..=64));
                        if ui.button(t!("CRC-32 값으로", "Use CRC-32")).clicked() {
                            c.custom_crc = CrcParams::CRC32;
                            c.crc_text = [format!("{:X}", c.custom_crc.poly), format!("{:X}", c.custom_crc.init), format!("{:X}", c.custom_crc.xor_out)];
                        }
                    });
                    ui.end_row();
                    for (label, i) in [(t!("다항식 (16진)", "Polynomial (hex)"), 0), (t!("초기값 (16진)", "Initial (hex)"), 1), (t!("최종 XOR (16진)", "Final XOR (hex)"), 2)] {
                        crate::theme::label(ui, label);
                        ui.add(crate::theme::field(&mut c.crc_text[i]).desired_width(180.0));
                        ui.end_row();
                    }
                    crate::theme::label(ui, t!("비트 반사", "Reflect"));
                    ui.horizontal(|ui| {
                        crate::theme::tick(ui, &mut c.custom_crc.refin, t!("입력", "Input"));
                        crate::theme::tick(ui, &mut c.custom_crc.refout, t!("출력", "Output"));
                    });
                    ui.end_row();
                });
            }
            ui.add_space(4.0);
            crate::theme::form(ui, "csum_range", |ui| {
                crate::theme::label(ui, t!("범위", "Range"));
                if !has_sel {
                    c.selection_only = false;
                }
                ui.add_enabled_ui(has_sel, |ui| crate::theme::segmented(ui, &mut c.selection_only, &[(false, t!("전체", "Whole file")), (true, t!("선택 영역", "Selection"))]));
                ui.end_row();
                crate::theme::label(ui, t!("비교할 값", "Expected"));
                ui.horizontal(|ui| {
                    crate::theme::tick(ui, &mut c.compare, "");
                    ui.add_enabled(c.compare, crate::theme::field(&mut c.expected).desired_width(260.0).hint_text(t!("알고 있는 체크섬", "Known checksum")));
                });
                ui.end_row();
            });
            crate::theme::error_line(ui, c.error.as_deref());
            crate::theme::footer(ui, |ui| {
                go = ui.add(crate::theme::primary(ui, t!("계산", "Calculate"))).clicked();
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
            });
        });
        self.tools.checksum.open &= open && !cancel;
        if go {
            let c = &mut self.tools.checksum;
            let parse = |s: &str| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
            let (poly, init, xo) = (parse(&c.crc_text[0]), parse(&c.crc_text[1]), parse(&c.crc_text[2]));
            if c.selected[9] && (poly.is_none() || init.is_none() || xo.is_none()) {
                c.error = Some(t!("CRC 매개변수가 올바른 16진수가 아닙니다.", "The CRC parameters are not valid hex numbers.").into());
                return;
            }
            c.custom_crc.poly = poly.unwrap_or(0);
            c.custom_crc.init = init.unwrap_or(0);
            c.custom_crc.xor_out = xo.unwrap_or(0);
            let algos: Vec<Algo> = Algo::LIST
                .iter()
                .enumerate()
                .filter(|(i, _)| c.selected[*i])
                .map(|(_, a)| match a {
                    Algo::CustomSum(_) => Algo::CustomSum(c.custom_sum),
                    Algo::CustomCrc(_) => Algo::CustomCrc(c.custom_crc),
                    x => *x,
                })
                .collect();
            if algos.is_empty() {
                c.error = Some(t!("알고리즘을 하나 이상 고르세요.", "Choose at least one algorithm.").into());
                return;
            }
            c.error = None;
            let expected = c.compare.then(|| c.expected.clone());
            let sel = c.selection_only && has_sel;
            c.open = false;
            self.start_checksum(algos, sel, expected);
        }
    }

    fn stats_window(&mut self, ctx: &egui::Context) {
        if !self.tools.stats.open {
            return;
        }
        let mut open = true;
        let mut refresh = false;
        let st = &mut self.tools.stats;
        crate::theme::dialog(tf!("통계 - {}", "Statistics - {}", st.title)).open(&mut open).default_size([640.0, 360.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::theme::note(ui, &tf!("범위 {:X}h – {:X}h ({} 바이트)", "Range {:X}h – {:X}h ({} bytes)", st.range.0, st.range.1.saturating_sub(1), st.range.1 - st.range.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(crate::theme::secondary(t!("새로 고침", "Refresh"))).clicked() {
                        refresh = true;
                    }
                    crate::theme::tick(ui, &mut st.hide_max, t!("가장 큰 값 빼고 보기", "Ignore the maximum"));
                });
            });
            let Some(counts) = &st.counts else {
                ui.spinner();
                return;
            };
            let (resp, painter) = ui.allocate_painter(ui.available_size().max(egui::vec2(256.0, 160.0)), egui::Sense::hover());
            let rect = resp.rect;
            painter.rect_filled(rect, 6.0, ui.visuals().extreme_bg_color);
            let mut sorted: Vec<u64> = counts.to_vec();
            sorted.sort_unstable();
            let max = if st.hide_max { sorted[254].max(1) } else { sorted[255].max(1) };
            let bw = rect.width() / 256.0;
            for (i, &c) in counts.iter().enumerate() {
                let h = (c as f32 / max as f32).min(1.0) * (rect.height() - 4.0);
                let x = rect.min.x + i as f32 * bw;
                let tk = crate::theme::tokens(ui.visuals().dark_mode);
            let col = if c as f32 > max as f32 { tk.error } else { tk.accent };
                painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x, rect.max.y - h), egui::pos2(x + bw.max(1.0), rect.max.y)), 0.0, col);
            }
            if let Some(p) = resp.hover_pos() {
                let i = (((p.x - rect.min.x) / bw) as usize).min(255);
                let c = counts[i];
                let pct = if st.total > 0 { c as f64 * 100.0 / st.total as f64 } else { 0.0 };
                resp.on_hover_text(format!("{i:02X}h ({i}): {c} ({pct:.3}%)"));
            }
        });
        self.tools.stats.open &= open;
        if refresh {
            self.start_stats();
        }
    }

    fn compare_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.compare.open {
            return;
        }
        let mut open = true;
        let mut ok = false;
        let mut browse: Option<usize> = None;
        let mut cancel = false;
        let titles: Vec<String> = self.docs.iter().map(|d| d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| d.title.clone())).collect();
        crate::theme::dialog(t!("비교", "Compare")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            let c = &mut self.tools.compare;
            crate::theme::form(ui, "cmp_form", |ui| {
                for (k, label) in [t!("첫째 파일", "First"), t!("둘째 파일", "Second")].iter().enumerate() {
                    crate::theme::label(ui, label);
                    ui.horizontal(|ui| {
                        let v = if k == 0 { &mut c.a } else { &mut c.b };
                        egui::ComboBox::from_id_salt(("cmpsel", k)).width(340.0).selected_text(titles.get(*v).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, t) in titles.iter().enumerate() {
                                ui.selectable_value(v, i, t);
                            }
                        });
                        if ui.add(egui::Button::new(t!("찾아보기", "Browse")).min_size(egui::vec2(0.0, 26.0))).on_hover_text(t!("다른 파일 열기", "Open another file")).clicked() {
                            browse = Some(k);
                        }
                    });
                    ui.end_row();
                }
                crate::theme::label(ui, t!("배치", "Layout"));
                crate::theme::segmented(ui, &mut c.vertical, &[(false, t!("좌우", "Side by side")), (true, t!("위아래", "Stacked"))]);
                ui.end_row();
            });
            crate::theme::error_line(ui, (c.a == c.b).then_some(t!("서로 다른 두 파일을 고르세요.", "Choose two different files.")));
            let diff = c.a != c.b;
            crate::theme::footer(ui, |ui| {
                ok = ui.add_enabled(diff, crate::theme::primary(ui, t!("비교", "Compare"))).clicked();
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
            });
        });
        self.tools.compare.open &= open && !cancel;
        if let Some(k) = browse {
            if let Some(p) = crate::filedlg::new().set_title(t!("비교할 파일", "File to compare")).pick_file() {
                let before = self.active;
                self.open_path(p);
                let idx = self.active;
                self.active = before;
                if k == 0 {
                    self.tools.compare.a = idx;
                } else {
                    self.tools.compare.b = idx;
                }
            }
        }
        if ok {
            let (a, b) = (self.tools.compare.a, self.tools.compare.b);
            self.tools.compare.open = false;
            self.tools.compare.active = Some((a, b));
            self.tools.compare.tops = None;
            self.active = a;
            for i in [a, b] {
                self.docs[i].set_caret(0, false);
            }
            self.tools.job = Some(Job::Compare { a, b, pos: 0, start: 0, forward: true });
        }
    }

    /// 상태 표시줄의 작업 진행률과 취소 버튼.
    pub(super) fn job_status(&mut self, ui: &mut Ui) {
        let Some(job) = &self.tools.job else { return };
        let (label, frac) = match job {
            Job::Find { doc, job, .. } | Job::FindAll { doc, job, .. } => (t!("검색 중", "Searching"), self.docs.get(*doc).map(|d| job.progress(d.len())).unwrap_or(1.0)),
            Job::Checksum { pos, start, end, .. } => (t!("체크섬 계산 중", "Calculating checksums"), (*pos - *start) as f32 / (*end - *start).max(1) as f32),
            Job::Stats { pos, start, end, .. } => (t!("통계 계산 중", "Calculating statistics"), (*pos - *start) as f32 / (*end - *start).max(1) as f32),
            Job::Compare { a, pos, start, forward, .. } => {
                let len = self.docs.get(*a).map(|d| d.len()).unwrap_or(1).max(1);
                (t!("비교 중", "Comparing"), if *forward { (*pos - (*start).min(*pos)) as f32 / len as f32 } else { 1.0 - *pos as f32 / len as f32 })
            }
            Job::Export(j) => (if j.out.is_some() { t!("내보내는 중", "Exporting") } else { t!("복사하는 중", "Copying") }, j.exp.progress()),
            Job::FileOp(op) => (op.label(), op.progress()),
            Job::Clone(j) => (t!("디스크 복제 중", "Cloning disk"), j.progress()),
            Job::DirectFill(j) => (t!("바로 쓰는 중", "Writing directly"), j.progress()),
            Job::ClipCopy(j) => (t!("복사하는 중", "Copying"), (j.pos - j.start.min(j.pos)) as f32 / (j.end - j.start).max(1) as f32),
        };
        ui.separator();
        ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).desired_width(160.0).text(label));
        if ui.small_button(t!("취소", "Cancel")).clicked() {
            self.cancel_job();
        }
    }

    /// Stops the running job. A direct fill that stops half way still reloads the written data.
    pub(super) fn cancel_job(&mut self) {
        if let Some(Job::DirectFill(j)) = self.tools.job.take() {
            if let Some(d) = self.docs.get_mut(j.doc) {
                d.buf.source.end_write();
                d.buf.source.invalidate();
                d.buf.reset_to_source();
            }
            self.status = t!("바로 쓰기를 중간에 멈췄습니다. 이미 쓴 패스는 되돌릴 수 없습니다.", "Direct write stopped part way. Passes already written cannot be undone.").into();
        }
    }
}

/// 메모리 바이트를 DataSource로 (선택 영역 일치 확인용).
struct MemSource(Vec<u8>);

impl crate::source::DataSource for MemSource {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let o = offset as usize;
        let n = buf.len().min(self.0.len().saturating_sub(o));
        buf[..n].copy_from_slice(&self.0[o..o + n]);
        Ok(n)
    }
}

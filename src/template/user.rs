//! User-defined templates: a small C-like language for describing binary structures.
//!
//! ```text
//! // GIF header
//! extensions gif;
//! magic "GIF";
//!
//! enum Disposal : u8 { None = 0, Keep, Background, Previous }
//!
//! struct Screen {
//!     u16 width;
//!     u16 height;
//!     u8  flags;
//!     u8  background;
//!     u8  aspect;
//! }
//!
//! struct Gif {
//!     char   signature[3];
//!     char   version[3];
//!     Screen screen;
//!     u8     palette[3 * (1 << ((screen.flags & 7) + 1))];   // expressions may use earlier fields
//! }
//!
//! Gif gif @ 0;          // placement; without one, the last struct is placed at offset 0
//! ```
//!
//! Types: u8 u16 u32 u64, i8 i16 i32 i64, f32 f64, char (text), char16 (UTF-16 text), enums and
//! structs. `be;` / `le;` switch the byte order for the following fields, or prefix one field
//! (`be u32 size;`). `type name[count];` makes an array, `type name @ offset;` reads at an absolute
//! offset. Expressions: numbers (decimal or 0x hex), earlier field names (`header.count` for
//! fields of a nested struct), `+ - * / % & | ^ << >>`, parentheses, and `offset` (the current
//! position) and `size` (the data length).

use super::{Node, P, Src, LIST_LIMIT};
use std::collections::HashMap;

// ── 낱말 나누기 ──────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Num(i128),
    Str(Vec<u8>),
    Sym(&'static str),
}

const SYMS: [&str; 22] = ["<<", ">>", "{", "}", "[", "]", ";", ",", "=", "@", ":", "(", ")", "+", "-", "*", "/", "%", "&", "|", "^", "."];

type Err = (usize, String);

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, Err> {
    let b: Vec<char> = src.chars().collect();
    let (mut i, mut line) = (0usize, 1usize);
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            let start = line;
            i += 2;
            while i < b.len() && !(b[i] == '*' && b.get(i + 1) == Some(&'/')) {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            if i >= b.len() {
                return Err((start, t!("주석이 닫히지 않았습니다 (*/ 없음).", "Comment is not closed (missing */).").into()));
            }
            i += 2;
        } else if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let text: String = b[s..i].iter().filter(|c| **c != '_').collect();
            let v = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                Some(h) => i128::from_str_radix(h, 16),
                None => text.parse(),
            };
            out.push((Tok::Num(v.map_err(|_| (line, tf!("잘못된 숫자: {text}", "Bad number: {text}")))?), line));
        } else if c.is_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push((Tok::Ident(b[s..i].iter().collect()), line));
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut bytes = Vec::new();
            loop {
                let Some(&ch) = b.get(i) else { return Err((line, t!("문자열이 닫히지 않았습니다.", "String is not closed.").into())) };
                i += 1;
                match ch {
                    '"' => break,
                    '\n' => return Err((line, t!("문자열이 닫히지 않았습니다.", "String is not closed.").into())),
                    '\\' => {
                        bytes.extend_from_slice(s.as_bytes());
                        s.clear();
                        match b.get(i) {
                            Some('n') => bytes.push(b'\n'),
                            Some('r') => bytes.push(b'\r'),
                            Some('t') => bytes.push(b'\t'),
                            Some('0') => bytes.push(0),
                            Some('x') => {
                                let h: String = b.get(i + 1..i + 3).map(|x| x.iter().collect()).unwrap_or_default();
                                bytes.push(u8::from_str_radix(&h, 16).map_err(|_| (line, t!("\\x 뒤에는 16진수 두 자리가 와야 합니다.", "\\x must be followed by two hex digits.").to_string()))?);
                                i += 2;
                            }
                            Some(&o) => bytes.extend_from_slice(o.to_string().as_bytes()),
                            None => {}
                        }
                        i += 1;
                    }
                    _ => s.push(ch),
                }
            }
            bytes.extend_from_slice(s.as_bytes());
            out.push((Tok::Str(bytes), line));
        } else if let Some(sym) = SYMS.iter().find(|s| b[i..].iter().take(s.len()).copied().eq(s.chars())) {
            out.push((Tok::Sym(sym), line));
            i += sym.len();
        } else {
            return Err((line, tf!("알 수 없는 글자: {c}", "Unexpected character: {c}")));
        }
    }
    Ok(out)
}

// ── 문법 ──────────────────────────────────────

#[derive(Clone, Debug)]
enum Expr {
    Num(i128),
    Var(String),
    Neg(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug)]
enum Member {
    Order(bool),
    Field { ty: String, name: String, count: Option<Expr>, at: Option<Expr>, be: Option<bool>, line: usize },
}

#[derive(Clone, Debug)]
struct EnumDef {
    base: String,
    names: Vec<(i128, String)>,
}

#[derive(Clone, Debug)]
struct Place {
    ty: String,
    name: String,
    at: Expr,
    line: usize,
}

/// A compiled user template.
#[derive(Clone, Debug, Default)]
pub struct Template {
    pub name: String,
    structs: HashMap<String, Vec<Member>>,
    enums: HashMap<String, EnumDef>,
    places: Vec<Place>,
    /// File extensions (without the dot, lower case) this template is picked for automatically
    pub extensions: Vec<String>,
    /// Bytes the data must start with for automatic use
    pub magic: Vec<u8>,
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
}

impl Parser {
    fn line(&self) -> usize {
        self.toks.get(self.pos).or(self.toks.last()).map(|t| t.1).unwrap_or(1)
    }
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.0)
    }
    fn is(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }
    fn eat(&mut self, s: &str) -> bool {
        let y = self.is(s);
        if y {
            self.pos += 1;
        }
        y
    }
    fn err<T>(&self, msg: String) -> Result<T, Err> {
        Err((self.line(), msg))
    }
    fn expect(&mut self, s: &str) -> Result<(), Err> {
        if self.eat(s) {
            Ok(())
        } else {
            let got = self.describe();
            self.err(tf!("'{s}'가 와야 하는데 {got}이(가) 있습니다.", "Expected '{s}' but found {got}."))
        }
    }
    fn describe(&self) -> String {
        match self.peek() {
            None => t!("파일 끝", "end of file").into(),
            Some(Tok::Ident(s)) => format!("'{s}'"),
            Some(Tok::Num(n)) => format!("'{n}'"),
            Some(Tok::Str(_)) => t!("문자열", "a string").into(),
            Some(Tok::Sym(s)) => format!("'{s}'"),
        }
    }
    fn ident(&mut self) -> Result<String, Err> {
        match self.peek() {
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                self.pos += 1;
                Ok(s)
            }
            _ => {
                let got = self.describe();
                self.err(tf!("이름이 와야 하는데 {got}이(가) 있습니다.", "Expected a name but found {got}."))
            }
        }
    }
    fn kw(&self, k: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(s)) if s == k)
    }

    // 우선순위: | ^ & << >> + - * / % 단항 -
    fn expr(&mut self) -> Result<Expr, Err> {
        self.bin(0)
    }
    fn bin(&mut self, level: usize) -> Result<Expr, Err> {
        const LEVELS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut l = self.bin(level + 1)?;
        while let Some(op) = LEVELS[level].iter().find(|o| self.is(o)) {
            self.pos += 1;
            let r = self.bin(level + 1)?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Expr, Err> {
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let e = self.expr()?;
            self.expect(")")?;
            return Ok(e);
        }
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                Ok(Expr::Num(n))
            }
            Some(Tok::Ident(_)) => {
                let mut name = self.ident()?;
                while self.eat(".") {
                    name += ".";
                    name += &self.ident()?;
                }
                Ok(Expr::Var(name))
            }
            _ => {
                let got = self.describe();
                self.err(tf!("값이 와야 하는데 {got}이(가) 있습니다.", "Expected a value but found {got}."))
            }
        }
    }
}

const PRIMS: [&str; 12] = ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64", "char", "char16"];

fn prim_size(ty: &str) -> Option<u8> {
    Some(match ty {
        "u8" | "i8" | "char" => 1,
        "u16" | "i16" | "char16" => 2,
        "u32" | "i32" | "f32" => 4,
        "u64" | "i64" | "f64" => 8,
        _ => return None,
    })
}

/// Compiles template source. Errors carry the line number.
pub fn compile(name: &str, src: &str) -> Result<Template, Err> {
    let mut p = Parser { toks: lex(src)?, pos: 0 };
    let mut t = Template { name: name.to_string(), ..Default::default() };
    let mut last_struct = None;
    while p.peek().is_some() {
        if p.eat(";") {
            continue;
        }
        if p.kw("struct") {
            p.pos += 1;
            let line = p.line();
            let sname = p.ident()?;
            if t.structs.contains_key(&sname) || t.enums.contains_key(&sname) || prim_size(&sname).is_some() {
                return Err((line, tf!("'{sname}' 이름이 이미 쓰였습니다.", "The name '{sname}' is already used.")));
            }
            p.expect("{")?;
            let mut members = Vec::new();
            while !p.eat("}") {
                if p.peek().is_none() {
                    return p.err(t!("'}'가 빠졌습니다.", "Missing '}'.").into());
                }
                let mut be = None;
                if p.kw("be") || p.kw("le") {
                    let b = p.kw("be");
                    p.pos += 1;
                    if p.eat(";") {
                        members.push(Member::Order(b));
                        continue;
                    }
                    be = Some(b);
                }
                let line = p.line();
                let ty = p.ident()?;
                let fname = p.ident()?;
                let count = if p.eat("[") {
                    let e = p.expr()?;
                    p.expect("]")?;
                    Some(e)
                } else {
                    None
                };
                let at = if p.eat("@") { Some(p.expr()?) } else { None };
                p.expect(";")?;
                members.push(Member::Field { ty, name: fname, count, at, be, line });
            }
            t.structs.insert(sname.clone(), members);
            last_struct = Some((sname, line));
        } else if p.kw("enum") {
            p.pos += 1;
            let line = p.line();
            let ename = p.ident()?;
            p.expect(":")?;
            let base = p.ident()?;
            if !matches!(base.as_str(), "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64") {
                return Err((line, tf!("열거형의 바탕 형식은 정수여야 합니다: {base}", "An enum's base type must be an integer type: {base}")));
            }
            p.expect("{")?;
            let mut names = Vec::new();
            let mut next = 0i128;
            while !p.eat("}") {
                let n = p.ident()?;
                if p.eat("=") {
                    next = eval(&p.expr()?, &[], 0, 0).map_err(|e| (p.line(), e))?;
                }
                names.push((next, n));
                next += 1;
                if !p.eat(",") {
                    p.expect("}")?;
                    break;
                }
            }
            t.enums.insert(ename, EnumDef { base, names });
        } else if p.kw("extensions") {
            p.pos += 1;
            loop {
                match p.peek().cloned() {
                    Some(Tok::Ident(s)) => t.extensions.push(s.to_lowercase()),
                    Some(Tok::Str(s)) => t.extensions.push(String::from_utf8_lossy(&s).trim_start_matches('.').to_lowercase()),
                    Some(Tok::Num(n)) => t.extensions.push(n.to_string()),
                    _ => return p.err(t!("확장자가 와야 합니다.", "Expected a file extension.").into()),
                }
                p.pos += 1;
                if !p.eat(",") {
                    break;
                }
            }
            p.expect(";")?;
        } else if p.kw("magic") {
            p.pos += 1;
            while !p.eat(";") {
                match p.peek().cloned() {
                    Some(Tok::Str(s)) => t.magic.extend_from_slice(&s),
                    Some(Tok::Num(n)) if (0..=255).contains(&n) => t.magic.push(n as u8),
                    _ => return p.err(t!("magic에는 문자열이나 0~255 숫자만 쓸 수 있습니다.", "magic takes strings and numbers 0–255.").into()),
                }
                p.pos += 1;
            }
        } else {
            // 배치: Type [name] @ expr ;
            let line = p.line();
            let ty = p.ident()?;
            let name = if matches!(p.peek(), Some(Tok::Ident(_))) { p.ident()? } else { ty.clone() };
            p.expect("@")?;
            let at = p.expr()?;
            p.expect(";")?;
            t.places.push(Place { ty, name, at, line });
        }
    }
    // 형식 이름 확인
    for members in t.structs.values() {
        for m in members {
            if let Member::Field { ty, line, .. } = m {
                if prim_size(ty).is_none() && !t.structs.contains_key(ty) && !t.enums.contains_key(ty) {
                    return Err((*line, tf!("알 수 없는 형식: {ty} (쓸 수 있는 기본 형식: {})", "Unknown type: {ty} (built-in types: {})", PRIMS.join(" "))));
                }
            }
        }
    }
    for pl in &t.places {
        if !t.structs.contains_key(&pl.ty) {
            return Err((pl.line, tf!("배치할 구조체가 없습니다: {}", "No such struct to place: {}", pl.ty)));
        }
    }
    if t.places.is_empty() {
        let Some((s, line)) = last_struct else { return Err((1, t!("struct가 하나도 없습니다.", "There is no struct.").into())) };
        t.places.push(Place { ty: s.clone(), name: s, at: Expr::Num(0), line });
    }
    Ok(t)
}

// ── 실행 ──────────────────────────────────────

type Scope = HashMap<String, i128>;

fn eval(e: &Expr, scopes: &[Scope], offset: u64, size: u64) -> Result<i128, String> {
    Ok(match e {
        Expr::Num(n) => *n,
        Expr::Var(v) => match scopes.iter().rev().find_map(|s| s.get(v)) {
            Some(x) => *x,
            None if v == "offset" => offset as i128,
            None if v == "size" => size as i128,
            None => return Err(tf!("앞에서 읽은 필드 중에 '{v}'가 없습니다.", "No field named '{v}' has been read before this point.")),
        },
        Expr::Neg(x) => eval(x, scopes, offset, size)?.saturating_neg(),
        Expr::Bin(op, a, b) => {
            let (a, b) = (eval(a, scopes, offset, size)?, eval(b, scopes, offset, size)?);
            let shift = || u32::try_from(b).ok().filter(|&s| s < 127).ok_or_else(|| t!("시프트 값이 범위를 벗어났습니다.", "Shift amount out of range.").to_string());
            match *op {
                "+" => a.saturating_add(b),
                "-" => a.saturating_sub(b),
                "*" => a.saturating_mul(b),
                "/" | "%" if b == 0 => return Err(t!("0으로 나눌 수 없습니다.", "Division by zero.").into()),
                "/" => a.saturating_div(b),
                "%" => a.checked_rem(b).unwrap_or(0),
                "&" => a & b,
                "|" => a | b,
                "^" => a ^ b,
                "<<" => a.checked_shl(shift()?).unwrap_or(0),
                ">>" => a >> shift()?,
                _ => unreachable!(),
            }
        }
    })
}

struct Run<'t> {
    t: &'t Template,
    len: u64,
    /// Set when parsing cannot continue (unknown end of an array, error)
    stop: bool,
    /// Field values of the struct that was read last (for `name.field` in expressions)
    last_inner: Option<Scope>,
}

fn error_node(name: &str, off: u64, line: usize, msg: &str) -> Node {
    Node::leaf(name, off, 0, tf!("✗ {line}번째 줄: {msg}", "✗ line {line}: {msg}")).bad_if(true)
}

impl Run<'_> {
    /// Reads one value of a primitive (or enum) type and records it in the scope.
    fn value(&self, p: &mut P, ty: &str, name: &str, off: u64) -> (Node, i128) {
        let (base, en) = match self.t.enums.get(ty) {
            Some(e) => (e.base.as_str(), Some(e)),
            None => (ty, None),
        };
        let size = prim_size(base).unwrap_or(1);
        let (mut n, v) = match base {
            "i8" | "i16" | "i32" | "i64" => {
                let (n, v) = p.int(name, off, size);
                (n, v as i128)
            }
            "f32" | "f64" => {
                let (n, v) = p.float(name, off, size);
                (n, v as i128)
            }
            "char" => {
                let b = p.bytes(off, 1);
                let c = b.first().copied().unwrap_or(0);
                let (mut n, _) = p.num(name, off, 1);
                if (0x20..0x7F).contains(&c) {
                    n = n.note(&format!("'{}'", c as char));
                }
                (n, c as i128)
            }
            _ => {
                let (n, v) = p.num(name, off, size);
                (n, v as i128)
            }
        };
        if let Some(e) = en {
            let label = e.names.iter().find(|(k, _)| *k == v).map(|(_, s)| s.as_str()).unwrap_or("?");
            n = n.note(label);
        }
        (n, v)
    }

    fn structure(&mut self, p: &mut P, ty: &str, name: &str, off: u64, scopes: &mut Vec<Scope>, depth: usize) -> (Node, u64) {
        let mut node = p.group(name, off, 0).with_value(ty);
        if depth > 48 {
            node.push(error_node(name, off, 0, t!("구조체가 너무 깊게 겹쳐 있습니다 (자기 자신을 포함?).", "Structs are nested too deeply (does one contain itself?).")));
            self.stop = true;
            return (node, off);
        }
        let members = self.t.structs.get(ty).cloned().unwrap_or_default();
        let saved_be = p.be;
        let mut cur = off;
        scopes.push(Scope::new());
        for m in &members {
            if self.stop || p.full() {
                break;
            }
            let (fty, fname, count, at, be, line) = match m {
                Member::Order(b) => {
                    p.be = *b;
                    continue;
                }
                Member::Field { ty, name, count, at, be, line } => (ty, name, count, at, be, *line),
            };
            if let Some(at) = at {
                match eval(at, scopes, cur, self.len) {
                    Ok(v) if v >= 0 => cur = u64::try_from(v).unwrap_or(u64::MAX),
                    Ok(_) => {
                        node.push(error_node(fname, cur, line, t!("위치가 음수입니다.", "The offset is negative.")));
                        self.stop = true;
                        break;
                    }
                    Err(e) => {
                        node.push(error_node(fname, cur, line, &e));
                        self.stop = true;
                        break;
                    }
                }
            }
            let n = match count.as_ref().map(|c| eval(c, scopes, cur, self.len)) {
                None => None,
                Some(Ok(v)) if v >= 0 => Some(u64::try_from(v).unwrap_or(u64::MAX)),
                Some(Ok(_)) => {
                    node.push(error_node(fname, cur, line, t!("배열 길이가 음수입니다.", "The array length is negative.")));
                    self.stop = true;
                    break;
                }
                Some(Err(e)) => {
                    node.push(error_node(fname, cur, line, &e));
                    self.stop = true;
                    break;
                }
            };
            let outer_be = p.be;
            if let Some(b) = be {
                p.be = *b;
            }
            let base = self.t.enums.get(fty.as_str()).map(|e| e.base.as_str()).unwrap_or(fty.as_str());
            if let Some(esize) = prim_size(base) {
                let esize = esize as u64;
                match n {
                    None => {
                        let (child, v) = self.value(p, fty, fname, cur);
                        scopes.last_mut().unwrap().insert(fname.clone(), v);
                        node.push(child);
                        cur = cur.saturating_add(esize);
                    }
                    Some(count) => {
                        let total = count.saturating_mul(esize);
                        let room = self.len.saturating_sub(cur);
                        let cut = total > room;
                        let shown = total.min(room);
                        let child = match base {
                            "char" => p.ascii(fname, cur, shown).0,
                            "char16" => {
                                let b = p.bytes(cur, shown);
                                let units: Vec<u16> = b.chunks_exact(2).map(|c| if p.be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
                                let s: String = String::from_utf16_lossy(&units).chars().take_while(|c| *c != '\0').map(|c| if c.is_control() { '.' } else { c }).collect();
                                Node::leaf(fname.clone(), cur, shown, format!("\"{s}\""))
                            }
                            "u8" | "i8" => p.raw(fname, cur, shown),
                            _ => {
                                let mut g = p.group(format!("{fname}[{count}]"), cur, shown).with_value(format!("{fty}[{count}]"));
                                for i in 0..(shown / esize).min(LIST_LIMIT as u64) {
                                    if p.full() {
                                        break;
                                    }
                                    g.push(self.value(p, fty, &format!("[{i}]"), cur + i * esize).0);
                                }
                                super::more(&mut g, shown / esize);
                                g
                            }
                        };
                        node.push(child.bad_if(cut));
                        cur = cur.saturating_add(total);
                        if cut {
                            self.stop = true;
                        }
                    }
                }
            } else {
                // 구조체
                match n {
                    None => {
                        let (child, end) = self.structure(p, fty, fname, cur, scopes, depth + 1);
                        node.push(child);
                        cur = end;
                    }
                    Some(count) => {
                        let mut g = p.group(format!("{fname}[{count}]"), cur, 0).with_value(format!("{fty}[{count}]"));
                        let start = cur;
                        for i in 0..count.min(LIST_LIMIT as u64) {
                            if self.stop || p.full() || cur >= self.len {
                                break;
                            }
                            let (child, end) = self.structure(p, fty, &format!("[{i}]"), cur, scopes, depth + 1);
                            g.push(child);
                            if end == cur {
                                break; // 크기 0인 구조체: 무한 반복 방지
                            }
                            cur = end;
                        }
                        g.size = cur - start;
                        if count > LIST_LIMIT as u64 {
                            super::more(&mut g, count);
                            self.stop = true; // 남은 원소의 끝을 모르므로 여기서 멈춘다
                        }
                        node.push(g);
                    }
                }
                // 안쪽 구조체의 값을 "이름.필드"로 바깥에서 쓸 수 있게
                if n.is_none() {
                    if let Some(inner) = self.last_inner.take() {
                        let s = scopes.last_mut().unwrap();
                        for (k, v) in inner {
                            s.insert(format!("{fname}.{k}"), v);
                        }
                    }
                }
            }
            p.be = outer_be;
            if cur > self.len {
                self.stop = true;
            }
        }
        p.be = saved_be;
        node.size = cur.saturating_sub(off);
        self.last_inner = scopes.pop();
        (node, cur)
    }
}

/// Runs a compiled template on the data.
pub fn run(t: &Template, s: &mut dyn Src) -> Node {
    let mut p = P::new(s);
    let len = p.len();
    let mut root = p.group(t.name.clone(), 0, len);
    let mut r = Run { t, len, stop: false, last_inner: None };
    for pl in &t.places {
        r.stop = false;
        let off = match eval(&pl.at, &[], 0, len) {
            Ok(v) if v >= 0 => v as u64,
            Ok(_) => {
                root.push(error_node(&pl.name, 0, pl.line, t!("위치가 음수입니다.", "The offset is negative.")));
                continue;
            }
            Err(e) => {
                root.push(error_node(&pl.name, 0, pl.line, &e));
                continue;
            }
        };
        let mut scopes = Vec::new();
        let (n, _) = r.structure(&mut p, &pl.ty, &pl.name, off, &mut scopes, 0);
        root.push(n);
    }
    if p.full() {
        root.children.push(Node::leaf(t!("(항목이 너무 많아 나머지는 생략했습니다)", "(too many items; the rest is not shown)"), 0, 0, ""));
    }
    root
}

impl Template {
    /// Whether this template should be used automatically for the given file.
    pub fn matches(&self, ext: Option<&str>, head: &[u8]) -> bool {
        let ext_ok = ext.is_some_and(|e| self.extensions.iter().any(|x| x.eq_ignore_ascii_case(e)));
        let magic_ok = !self.magic.is_empty() && head.starts_with(&self.magic);
        if !self.magic.is_empty() && !self.extensions.is_empty() {
            ext_ok && magic_ok
        } else {
            ext_ok || magic_ok
        }
    }
}

/// Code shown when the user starts a new template.
pub fn example() -> &'static str {
    t!(
        r#"// rhex 템플릿 — 구조를 C처럼 적습니다.
// 기본 형식: u8 u16 u32 u64 i8 i16 i32 i64 f32 f64 char char16
// be; / le; 로 바이트 순서를 바꾸고, 배열 길이에는 앞에서 읽은 필드를 쓸 수 있습니다.

extensions sav, dat;      // 이 확장자의 파일에 자동으로 씁니다
// magic "SAVE";          // 파일이 이 바이트로 시작해야 할 때

enum Kind : u8 { Warrior = 1, Mage, Archer }

struct Item {
    u16  id;
    u8   count;
}

struct Save {
    char magic[4];
    u32  version;
    char name[16];
    Kind kind;
    u32  hp;
    u32  gold;
    u16  item_count;
    Item items[item_count];
}
"#,
        r#"// rhex template — describe the structure like C.
// Built-in types: u8 u16 u32 u64 i8 i16 i32 i64 f32 f64 char char16
// Use be; / le; to switch byte order; array lengths may use fields read earlier.

extensions sav, dat;      // used automatically for files with these extensions
// magic "SAVE";          // when the file must start with these bytes

enum Kind : u8 { Warrior = 1, Mage, Archer }

struct Item {
    u16  id;
    u8   count;
}

struct Save {
    char magic[4];
    u32  version;
    char name[16];
    Kind kind;
    u32  hp;
    u32  gold;
    u16  item_count;
    Item items[item_count];
}
"#
    )
}

// ── 템플릿 폴더 ──────────────────────────────

/// File extension of template files.
pub const EXT: &str = "rtpl";

/// A template file from a templates folder.
pub struct UserTpl {
    pub name: String,
    pub src: String,
    pub compiled: Result<Template, (usize, String)>,
}

/// Folder for the user's own templates: `templates` next to the settings file
/// (%APPDATA%\rhex\templates, or next to rhex.exe in portable mode).
pub fn user_folder() -> Option<std::path::PathBuf> {
    crate::config::location().and_then(|p| p.parent().map(|d| d.join("templates")))
}

/// Template folders, the user's own first, then `Templates` next to rhex.exe.
pub fn folders() -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = user_folder().into_iter().collect();
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("Templates"))) {
        if !v.iter().any(|x| x.to_string_lossy().eq_ignore_ascii_case(&d.to_string_lossy())) {
            v.push(d);
        }
    }
    v
}

/// Loads and compiles every *.rtpl file. A name found in the user's folder wins.
pub fn load_all() -> Vec<UserTpl> {
    let mut out: Vec<UserTpl> = Vec::new();
    for dir in folders() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT))).collect();
        files.sort();
        for path in files {
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if out.iter().any(|t| t.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let src = match std::fs::read(&path) {
                Ok(b) => String::from_utf8_lossy(&b).to_string(),
                Err(_) => continue,
            };
            let compiled = compile(&name, &src);
            out.push(UserTpl { name, src, compiled });
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    fn le16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_le_bytes());
    }

    /// The example template from the editor, run on a matching save file.
    /// Extreme values in counts and offsets must not overflow (debug build would panic).
    #[test]
    fn extreme_counts_and_offsets() {
        let src = r#"
struct T {
    u64 a;
    u32 big[a * a * a];
    u32 after;
    u8  far @ a;
    u16 also;
    u8  neg[0 - (0 - a) * a / (0 - 1)];
    u8  mod[a % (a - a + 1)];
}
"#;
        let t = compile("t", src).expect("compiles");
        for v in [u64::MAX, 0x8000_0000_0000_0000, 1, 0] {
            let mut data = v.to_le_bytes().to_vec();
            data.extend_from_slice(&[0xAB; 32]);
            let _ = run(&t, &mut data);
        }
    }

    #[test]
    fn example_template() {
        let t = compile("save", example()).expect("example must compile");
        assert_eq!(t.extensions, vec!["sav", "dat"]);
        let mut v = b"SAVE".to_vec();
        v.extend_from_slice(&3u32.to_le_bytes());
        let mut name = b"Hero".to_vec();
        name.resize(16, 0);
        v.extend_from_slice(&name);
        v.push(2); // Mage
        v.extend_from_slice(&100u32.to_le_bytes());
        v.extend_from_slice(&5000u32.to_le_bytes());
        le16(&mut v, 2);
        for (id, n) in [(7u16, 1u8), (9, 3)] {
            le16(&mut v, id);
            v.push(n);
        }
        assert!(t.matches(Some("SAV"), &v));
        assert!(!t.matches(Some("bin"), &v));
        let root = run(&t, &mut v);
        assert!(!root.bad, "{root:#?}");
        let save = &root.children[0];
        assert_eq!(save.size, 4 + 4 + 16 + 1 + 4 + 4 + 2 + 6);
        assert_eq!(save.children[2].value, "\"Hero\"");
        assert!(save.children[3].value.contains("Mage"));
        let items = &save.children[7];
        assert_eq!(items.children.len(), 2);
        assert_eq!(items.children[1].children[0].value, "9");
        assert_eq!(items.children[1].off, 35 + 3);
    }

    #[test]
    fn nested_fields_byte_order_and_placement() {
        let src = r#"
            magic 0x89 "TST";
            struct Head { be; u16 count; le; u16 skip; }
            struct File {
                char sig[4];
                Head head;
                u32  values[head.count] @ 8 + head.skip;
                be u32 tail;
            }
            File f @ 0;
        "#;
        let t = compile("t", src).unwrap();
        let mut v = vec![0x89, b'T', b'S', b'T', 0, 2, 4, 0];
        v.extend_from_slice(&[0xEE; 4]); // skipped
        v.extend_from_slice(&10u32.to_le_bytes());
        v.extend_from_slice(&20u32.to_le_bytes());
        v.extend_from_slice(&0x0102_0304u32.to_be_bytes());
        assert!(t.matches(None, &v));
        let root = run(&t, &mut v);
        assert!(!root.bad, "{root:#?}");
        let f = &root.children[0];
        assert_eq!(f.children[1].children[0].value, "2");
        let vals = &f.children[2];
        assert_eq!(vals.off, 12);
        assert_eq!(vals.children[1].value, "20");
        assert_eq!(f.children[3].value, "16909060");
        assert_eq!(f.children[3].num, Some(crate::template::Num { size: 4, signed: false, be: true }));
    }

    #[test]
    fn errors_have_line_numbers() {
        let e = compile("t", "struct A {\n  u32 a;\n  u33 b;\n}").unwrap_err();
        assert_eq!(e.0, 3);
        let e = compile("t", "struct A {\n  u32 a\n}").unwrap_err();
        assert_eq!(e.0, 3, "{}", e.1);
        assert!(compile("t", "// nothing").is_err());
        assert!(compile("t", "struct A { u8 x; } struct A { u8 y; }").is_err());
        // unknown field in a length: reported in the tree, not a crash
        let t = compile("t", "struct A {\n u8 a;\n u8 b[nope];\n}").unwrap();
        let mut v = vec![1u8, 2, 3];
        let root = run(&t, &mut v);
        assert!(root.bad);
        assert!(root.children[0].children[1].value.contains('3'), "{}", root.children[0].children[1].value);
    }

    #[test]
    fn hostile_templates_stop() {
        // self-containing struct, huge arrays, zero-size array elements
        let t = compile("t", "struct A { u8 x; A again; }").unwrap();
        let mut v = vec![0u8; 100];
        assert!(run(&t, &mut v).bad);
        let t = compile("t", "struct E { } struct A { E many[1000000000]; }").unwrap();
        run(&t, &mut v); // must finish quickly
        let t = compile("t", "struct A { u32 big[0xFFFFFFFFFFFF]; }").unwrap();
        assert!(run(&t, &mut v).bad);
        let t = compile("t", "struct A { u8 n; u8 d[n / (n - n)]; }").unwrap();
        assert!(run(&t, &mut v).bad);
    }

    /// The example templates shipped in the repository's `templates` folder.
    #[test]
    fn shipped_examples() {
        let gif = compile("gif", include_str!("../../templates/gif.rtpl")).expect("gif.rtpl");
        // GIF89a, 2x1, global color table with 2 colors (flags 0x80)
        let mut v = b"GIF89a".to_vec();
        v.extend_from_slice(&[2, 0, 1, 0, 0x80, 0, 0]);
        v.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        v.push(0x3B);
        assert!(gif.matches(Some("gif"), &v));
        let root = run(&gif, &mut v);
        assert!(!root.bad, "{root:#?}");
        let g = &root.children[0];
        assert_eq!(g.children[1].value, "\"89a\"");
        let pal = &g.children[3];
        assert_eq!(pal.children.len(), 2);
        assert_eq!(pal.children[1].children[2].value, "255");

        let tga = compile("tga", include_str!("../../templates/tga.rtpl")).expect("tga.rtpl");
        let mut v = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 24, 0x20];
        v.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert!(tga.matches(Some("TGA"), &v));
        let root = run(&tga, &mut v);
        assert!(!root.bad, "{root:#?}");
        let t = &root.children[0];
        assert!(t.children[2].value.contains("TrueColor"));
        assert_eq!(t.children.last().unwrap().size, 6);
        assert_eq!(t.size, 24);
    }

    /// The template shown in README.md must compile.
    #[test]
    fn readme_example() {
        let readme = include_str!("../../README.md");
        let start = readme.find("// my-save.rtpl").expect("example in README");
        let code = &readme[start..start + readme[start..].find("```").unwrap()];
        compile("readme", code).expect("README example");
    }
}
//! The assembler's pass over its source: the symbol table, what an expression can see, and
//! `Pass`, which turns each line into bytes.

use super::*;

pub(crate) struct Symbols {
    pub(crate) map: BTreeMap<String, Symbol>,
    /// The most recent global label, which scopes `.NAME` locals.
    pub(crate) scope: String,
    /// Every symbol's value at the end of the previous lenient pass, for reading one that
    /// this pass has not reached yet. Empty on the first.
    pub(crate) guess: BTreeMap<String, i64>,
}

impl Symbols {
    fn qualify(&self, name: &str) -> String {
        if name.starts_with('.') || name.starts_with('@') {
            format!("{}{}", self.scope, name)
        } else {
            name.to_string()
        }
    }
}

pub(crate) struct EvalCtx<'a> {
    pub(crate) syms: &'a mut Symbols,
    pub(crate) pc: u16,
    pub(crate) lenient: bool,
}

impl Ctx for EvalCtx<'_> {
    fn lookup(&mut self, name: &str) -> Option<i64> {
        let key = self.syms.qualify(name);
        match self.syms.map.get_mut(&key) {
            Some(s) => {
                s.refs += 1;
                Some(s.value)
            }
            // A symbol defined further down, read in a lenient pass: last pass's value, which
            // is what lets a forward `EQU` settle. Never in pass two, where every symbol is
            // in the map and anything else is an error.
            None if self.lenient => self.syms.guess.get(&key).copied(),
            None => None,
        }
    }
    fn here(&self) -> u16 {
        self.pc
    }
    fn lenient(&self) -> bool {
        self.lenient
    }
}

/// Directives that take no label and produce no bytes.
const IGNORED: &[&str] = &["TITLE", "PAGE", "SUBTTL", "PSECT", "NAME", "LIST", "NOLIST"];

/// Whether the first word on a line, `word`, is a label: written before a `:`, or at the left
/// margin and neither a directive nor a mnemonic. `TITLE`, `NAME`, `LIST` and the rest of
/// [`IGNORED`] take no label, but at the margin ahead of an instruction or a directive,
/// `next`, they are one: `NAME EQU 1` defines NAME. The assembler and the highlighter both
/// ask this, so they cannot disagree.
pub(crate) fn is_label(
    word: &str,
    at_margin: bool,
    colon_follows: bool,
    next: Option<&str>,
) -> bool {
    if colon_follows {
        return true;
    }
    if !at_margin {
        return false;
    }
    let ignored = IGNORED.contains(&word.trim_start_matches('.').to_ascii_uppercase().as_str());
    let code_follows = next.is_some_and(|n| inst::is_mnemonic(n) || is_directive(n));
    let known = (is_directive(word) && !(ignored && code_follows)) || inst::is_mnemonic(word);
    !known
}

pub(crate) fn is_directive(name: &str) -> bool {
    let u = name.trim_start_matches('.').to_ascii_uppercase();
    matches!(
        u.as_str(),
        "ORG"
            | "EQU"
            | "DB"
            | "DEFB"
            | "DM"
            | "DEFM"
            | "DW"
            | "DEFW"
            | "DS"
            | "DEFS"
            | "END"
            | "ALIGN"
            | "INCLUDE"
    ) || IGNORED.contains(&u.as_str())
}

pub(crate) struct Pass {
    pub(crate) pc: u16,
    pub(crate) started: bool,
    pub(crate) lenient: bool,
    pub(crate) segments: Vec<Segment>,
    pub(crate) entry: Option<u16>,
    pub(crate) listing: String,
    pub(crate) warnings: Vec<Diagnostic>,
    pub(crate) line_pc: BTreeMap<usize, u16>,
    pub(crate) line_addr: Vec<LineAddr>,
    pub(crate) done: bool,
    /// The segment being emitted has run past FFFF. It stops growing there.
    pub(crate) wrapped: bool,
    /// The line being assembled, as its index into the spliced lines.
    pub(crate) current: usize,
    /// For each segment, the line that wrote its first byte.
    pub(crate) segment_lines: Vec<usize>,
}

impl Pass {
    pub(crate) fn new(origin: u16, lenient: bool) -> Pass {
        Pass {
            pc: origin,

            started: false,
            lenient,
            segments: Vec::new(),
            entry: None,
            listing: String::new(),
            warnings: Vec::new(),
            line_pc: BTreeMap::new(),
            line_addr: Vec::new(),
            done: false,
            wrapped: false,
            current: 0,
            segment_lines: Vec::new(),
        }
    }

    pub(crate) fn emit(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if !self.started {
            self.segments.push(Segment {
                org: self.pc,
                bytes: Vec::new(),
            });
            self.segment_lines.push(self.current);
            self.started = true;
        }
        let seg = self.segments.last_mut().unwrap();
        // A segment holds the address space at most once. Past that it would land on itself,
        // and left to grow it took a further 64K a `DS` line, on both passes.
        let room = 0x10000 - seg.bytes.len();
        if bytes.len() > room {
            self.wrapped = true;
        }
        seg.bytes.extend_from_slice(&bytes[..bytes.len().min(room)]);
        self.pc = self.pc.wrapping_add(bytes.len() as u16);
    }

    pub(crate) fn set_org(&mut self, addr: u16) {
        self.pc = addr;
        self.started = false;
        self.wrapped = false;
    }

    /// Assemble one line, and refuse it if it ran the segment past FFFF: said once, on the
    /// line that did it.
    pub(crate) fn line(&mut self, l: &SrcLine, syms: &mut Symbols) -> Result<(), AsmError> {
        let was = self.wrapped;
        self.current = l.index;
        self.line_body(l, syms)?;
        if self.wrapped && !was {
            return Err(AsmError::from(
                "this runs past FFFF and would wrap round to 0000; start the rest with its own ORG",
            ));
        }
        Ok(())
    }

    pub(crate) fn line_body(&mut self, l: &SrcLine, syms: &mut Symbols) -> Result<(), AsmError> {
        if self.done || l.toks.is_empty() {
            self.record(l, &[]);
            return Ok(());
        }
        self.line_pc.insert(l.index, self.pc);

        let mut p = Parser::new(&l.toks);
        let mut label: Option<String> = None;

        // A label is an identifier in column zero, or any identifier followed by `:`.
        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            let col0 = l.toks[0].col == 0;
            let colon = matches!(l.toks.get(1).map(|s| &s.tok), Some(Tok::Punct(':')));
            let next = match l.toks.get(1).map(|s| &s.tok) {
                Some(Tok::Ident(n)) => Some(n.as_str()),
                _ => None,
            };
            if is_label(&name, col0, colon, next) {
                p.pos += 1;
                if colon {
                    p.pos += 1;
                }
                label = Some(name);
            }
        }

        // `LABEL EQU value` defines a constant rather than an address.
        let is_equ = matches!(p.peek(), Some(Tok::Ident(s))
            if s.trim_start_matches('.').eq_ignore_ascii_case("EQU"));

        if let Some(name) = &label {
            if !name.starts_with('.') && !name.starts_with('@') {
                syms.scope = name.clone();
            }
            if !is_equ {
                self.define(syms, name, self.pc as i64, true)?;
            }
        }

        if p.at_end() {
            self.record(l, &[]);
            return Ok(());
        }

        let Some(Tok::Ident(word)) = p.peek().cloned() else {
            return Err(match p.peek() {
                Some(t) => about_token(t, format!("expected an instruction, found {t}")),
                None => "expected an instruction".into(),
            });
        };
        p.pos += 1;

        if is_directive(&word) {
            let bytes = self.directive(&word, &mut p, syms, label.as_deref())?;
            // The instruction path has always checked this; the directive path did
            // not, so `DB 1 2 3` assembled as `DB 1` and dropped the rest, and
            // `ORG 100h JUNK` was accepted — shifting every address after it.
            if !p.at_end() {
                return Err("trailing text after the operands".into());
            }
            self.record(l, &bytes);
            return Ok(());
        }

        let start = self.pc;
        let branch = inst::takes_condition(&word);
        let (a, b, c) = self.operands(&mut p, syms, branch)?;
        if !p.at_end() {
            return Err("trailing text after the operands".into());
        }
        let enc = inst::encode(&word, &a, &b, &c, start, !self.lenient)?;
        self.emit(&enc.bytes);
        self.record(l, &enc.bytes);
        Ok(())
    }

    pub(crate) fn define(
        &mut self,
        syms: &mut Symbols,
        name: &str,
        value: i64,
        is_address: bool,
    ) -> Result<(), AsmError> {
        let key = syms.qualify(name);
        match syms.map.get_mut(&key) {
            Some(existing) if self.lenient => {
                return Err(AsmError::about(
                    name,
                    format!(
                        "{name} is defined twice (first as {})",
                        hex_or_decimal(existing.value)
                    ),
                ));
            }
            // Pass two: a value that differs from the one pass one settled on, for a symbol
            // already used above this line, means those uses were encoded with the wrong one.
            // The first pass runs until no value moves, so this is a definition that never
            // settles, such as two `EQU`s defined in terms of each other.
            Some(existing) if existing.value != value && existing.refs > 0 => {
                return Err(AsmError::about(
                    name,
                    format!(
                        "{name} changed value between passes ({}, then {}); \
                         it is defined in terms of something that depends on it",
                        hex_or_decimal(existing.value),
                        hex_or_decimal(value)
                    ),
                ));
            }
            Some(existing) => {
                existing.value = value;
            }
            None => {
                syms.map.insert(
                    key.clone(),
                    Symbol {
                        name: key,
                        value,
                        refs: 0,
                        is_address,
                    },
                );
            }
        }
        Ok(())
    }

    pub(crate) fn directive(
        &mut self,
        word: &str,
        p: &mut Parser,
        syms: &mut Symbols,
        label: Option<&str>,
    ) -> Result<Vec<u8>, AsmError> {
        let u = word.trim_start_matches('.').to_ascii_uppercase();
        if IGNORED.contains(&u.as_str()) {
            // These take a listing-control operand we do not interpret — a title
            // string, a page width, a section name. Consume it, or the trailing-text
            // check the caller now makes would reject every one of them.
            p.pos = p.slice().len();
            return Ok(Vec::new());
        }
        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };

        match u.as_str() {
            "ORG" => {
                let v = p.expr(&mut ctx)?;
                self.set_org(inst::imm16(v)?);
                Ok(Vec::new())
            }
            "EQU" => {
                let name = label.ok_or("EQU needs a label")?.to_string();
                let v = p.expr(&mut ctx)?;
                self.define(syms, &name, v.0, false)?;
                Ok(Vec::new())
            }
            "DB" | "DEFB" | "DM" | "DEFM" => {
                let mut bytes = Vec::new();
                loop {
                    if let Some(Tok::Str(s)) = p.peek().cloned() {
                        // A string literal is characters, however long — `DB 'AB'` is
                        // two bytes. It only becomes a number when an operator
                        // follows, so `DB 'A'+1` still works.
                        let operand_ends = matches!(
                            p.slice().get(p.pos + 1).map(|t| &t.tok),
                            None | Some(Tok::Punct(','))
                        );
                        if operand_ends {
                            p.pos += 1;
                            bytes.extend_from_slice(&s);
                        } else {
                            bytes.push(inst::imm8(p.expr(&mut ctx)?)?);
                        }
                    } else {
                        bytes.push(inst::imm8(p.expr(&mut ctx)?)?);
                    }
                    if !p.eat_punct(',') {
                        break;
                    }
                }
                self.emit(&bytes);
                Ok(bytes)
            }
            "DW" | "DEFW" => {
                let mut bytes = Vec::new();
                loop {
                    let v = p.expr(&mut ctx)?;
                    bytes.extend_from_slice(&inst::imm16(v)?.to_le_bytes());
                    if !p.eat_punct(',') {
                        break;
                    }
                }
                self.emit(&bytes);
                Ok(bytes)
            }
            "DS" | "DEFS" => {
                let n = p.expr(&mut ctx)?.0;
                // FFFF at most: a line's byte count is 16 bits, and a 10000h block took the
                // whole address space while leaving the address where it was.
                if !(0..=0xFFFF).contains(&n) {
                    return Err(format!("DS size must be 0 to 65535; got {n}").into());
                }
                let fill = if p.eat_punct(',') {
                    inst::imm8(p.expr(&mut ctx)?)?
                } else {
                    0
                };
                let bytes = alloc::vec![fill; n as usize];
                self.emit(&bytes);
                Ok(bytes)
            }
            "ALIGN" => {
                // Range-check before narrowing, the way DS does above. `.max(1)` on the
                // i64 does not survive `as u16`: any multiple of 65536 lands on 0, and
                // the remainder below then divides by zero.
                let n = p.expr(&mut ctx)?.0;
                // A lenient pass reads a forward symbol as a placeholder zero; the pass
                // that encodes has the real alignment, and checks it.
                let n = if n == 0 && self.lenient { 1 } else { n };
                if !(1..=0xFFFF).contains(&n) {
                    return Err(format!("ALIGN must be 1 to 65535; got {n}").into());
                }
                let n = n as u16;
                let pad = (n - (self.pc % n)) % n;
                let bytes = alloc::vec![0u8; pad as usize];
                self.emit(&bytes);
                Ok(bytes)
            }
            "END" => {
                if !p.at_end() {
                    let v = p.expr(&mut ctx)?;
                    self.entry = Some(inst::imm16(v)?);
                }
                self.done = true;
                Ok(Vec::new())
            }
            // A quoted name is spliced in before any line reaches here, so this is one
            // without quotes, which would otherwise read as an unknown directive.
            "INCLUDE" => Err(AsmError::about(
                "INCLUDE",
                "INCLUDE needs a quoted file name, e.g. INCLUDE \"lib.asm\"",
            )),
            other => Err(AsmError::about(other, format!("unknown directive {other}"))),
        }
    }
}

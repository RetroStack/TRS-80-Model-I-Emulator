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

    /// Parse up to three comma-separated operands. The third exists only for the
    /// undocumented indexed `CB` forms, `SET 3,(IY-1),C`.
    ///
    /// `branch` marks the four instructions whose first operand may be a condition
    /// code, which is the only way to tell the `C` in `JR C,nn` (carry) from the `C`
    /// in `LD A,C` (register).
    pub(crate) fn operands(
        &mut self,
        p: &mut Parser,
        syms: &mut Symbols,
        branch: bool,
    ) -> Result<(Op, Op, Op), AsmError> {
        let a = self.operand(p, syms, branch)?;
        let mut b = Op::None;
        let mut c = Op::None;
        if p.eat_punct(',') {
            b = self.operand(p, syms, false)?;
            if p.eat_punct(',') {
                c = self.operand(p, syms, false)?;
            }
        }
        Ok((a, b, c))
    }

    pub(crate) fn operand(
        &mut self,
        p: &mut Parser,
        syms: &mut Symbols,
        prefer_cond: bool,
    ) -> Result<Op, AsmError> {
        if p.at_end() {
            return Ok(Op::None);
        }
        // A parenthesised operand is a memory or port reference only when the whole
        // operand is bracketed. `LD BC,(1+2)*3` is arithmetic, and that is the one
        // genuine ambiguity every Z80 assembler has.
        if p.peek() == Some(&Tok::Punct('(')) && self.bracketed_operand(p) {
            p.pos += 1;
            let inner = self.paren_body(p, syms)?;
            if !p.eat_punct(')') {
                return Err("expected a closing parenthesis".into());
            }
            return Ok(inner);
        }

        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            // On a branch, a bare condition name wins over the register of the same
            // spelling: `JR C,nn` tests carry, it does not name register C.
            if prefer_cond {
                if let Some(c) = inst::cond(&name) {
                    let next = p.toks_at(p.pos + 1);
                    if matches!(next, Some(Tok::Punct(','))) || p.slice().len() == p.pos + 1 {
                        p.pos += 1;
                        return Ok(Op::Cond(c));
                    }
                }
            }
            if let Some(r) = inst::reg8(&name) {
                p.pos += 1;
                return Ok(r);
            }
            if let Some(r) = inst::reg16(&name) {
                p.pos += 1;
                return Ok(Op::R16(r));
            }
            if name.eq_ignore_ascii_case("I") {
                p.pos += 1;
                return Ok(Op::I);
            }
            if name.eq_ignore_ascii_case("R") {
                p.pos += 1;
                return Ok(Op::R);
            }
            // A condition code, but only when it is the whole operand: `C` is also
            // a register and `NC` could in principle be a label.
            if let Some(c) = inst::cond(&name) {
                let next = p.toks_at(p.pos + 1);
                if matches!(next, None | Some(Tok::Punct(','))) {
                    p.pos += 1;
                    return Ok(Op::Cond(c));
                }
            }
        }

        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };
        Ok(Op::Imm(p.expr(&mut ctx)?))
    }

    /// Contents of a bracketed operand: a register, an indexed reference, or an
    /// address.
    pub(crate) fn paren_body(
        &mut self,
        p: &mut Parser,
        syms: &mut Symbols,
    ) -> Result<Op, AsmError> {
        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            let after = p.toks_at(p.pos + 1);
            let ends = matches!(after, Some(Tok::Punct(')')));
            if let Some(r) = inst::reg16(&name) {
                if ends {
                    p.pos += 1;
                    return Ok(Op::MemR16(r));
                }
                // (IX+d) / (IX-d)
                if matches!(r, Reg16::Ix | Reg16::Iy) {
                    p.pos += 1;
                    let prefix = if r == Reg16::Ix { 0xDD } else { 0xFD };
                    let pc = self.pc;
                    let lenient = self.lenient;
                    let mut ctx = EvalCtx { syms, pc, lenient };
                    let d = p.expr(&mut ctx)?;
                    return Ok(Op::MemIdx(prefix, d));
                }
            }
            if name.eq_ignore_ascii_case("C") && ends {
                p.pos += 1;
                return Ok(Op::PortC);
            }
        }
        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };
        let v = p.expr(&mut ctx)?;
        Ok(Op::Mem(v))
    }

    /// True when the `(` at the cursor closes at the end of this operand, which is
    /// what distinguishes `(nn)` from `(1+2)*3`.
    pub(crate) fn bracketed_operand(&self, p: &Parser) -> bool {
        let mut depth = 0i32;
        let mut i = p.pos;
        while let Some(tok) = p.toks_at(i) {
            match tok {
                Tok::Punct('(') => depth += 1,
                Tok::Punct(')') => {
                    depth -= 1;
                    if depth == 0 {
                        // The operand ends here only if a comma or the line follows.
                        return matches!(p.toks_at(i + 1), None | Some(Tok::Punct(',')));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    pub(crate) fn record(&mut self, l: &SrcLine, bytes: &[u8]) {
        if self.lenient {
            return;
        }
        let addr = self.line_pc.get(&l.index).copied().unwrap_or(self.pc);
        // The same address and the same count the listing is about to print, kept as
        // numbers rather than only as text. `record` is the one choke point every emitting
        // line passes through, and it runs on the second pass only — `lenient` returned
        // above — so this is pass 2's answer, in source order, with no duplicates.
        if !bytes.is_empty() && l.file.is_none() {
            self.line_addr.push(LineAddr {
                line: l.number,
                pc: addr,
                // A `DB` line's string has no length limit; a count past 16 bits is pinned
                // rather than wrapped to a length the map documents as never 0.
                len: u16::try_from(bytes.len()).unwrap_or(u16::MAX),
            });
        }
        let mut hex = String::new();
        for (i, b) in bytes.iter().take(4).enumerate() {
            if i > 0 {
                hex.push(' ');
            }
            hex.push_str(&format!("{b:02X}"));
        }
        if bytes.is_empty() {
            self.listing
                .push_str(&format!("{:<18}{}\n", "", l.text.trim_end()));
        } else {
            self.listing
                .push_str(&format!("{addr:04X}  {hex:<12}{}\n", l.text.trim_end()));
            for chunk in bytes.chunks(4).skip(1) {
                let mut more = String::new();
                for (i, b) in chunk.iter().enumerate() {
                    if i > 0 {
                        more.push(' ');
                    }
                    more.push_str(&format!("{b:02X}"));
                }
                self.listing.push_str(&format!("      {more}\n"));
            }
        }
    }
}

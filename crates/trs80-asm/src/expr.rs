//! Expression evaluation: precedence climbing over `i64`.
//!
//! Values are kept wide and only range-checked where they are used, so `-1` is a
//! legal `DB` operand meaning `FFh` and `LD A,-1` assembles.

use crate::lex::{Spanned, Tok};
use alloc::format;

/// A resolved expression value.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Value(pub i64);

/// How deeply one expression may nest. Real assembly never comes close; the limit is
/// there so a hostile source file cannot overflow the stack.
const MAX_DEPTH: usize = 32;

/// What an expression can refer to.
pub trait Ctx {
    /// Look up a symbol. `None` means undefined.
    fn lookup(&mut self, name: &str) -> Option<i64>;
    /// The address of the instruction being assembled, for `$`.
    fn here(&self) -> u16;
    /// True during the first pass, when an undefined symbol is not yet an error.
    fn lenient(&self) -> bool;
}

pub struct Parser<'a> {
    toks: &'a [Spanned],
    pub pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(toks: &'a [Spanned]) -> Self {
        Parser {
            toks,
            pos: 0,
            depth: 0,
        }
    }

    pub fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|s| &s.tok)
    }

    /// The whole token slice, for lookahead past the cursor.
    pub fn slice(&self) -> &[Spanned] {
        self.toks
    }

    /// The token at `i`, anywhere in the slice.
    pub(crate) fn toks_at(&self, i: usize) -> Option<&Tok> {
        self.slice().get(i).map(|s| &s.tok)
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.toks.len()
    }

    pub fn eat_punct(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Punct(c)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    pub fn eat_ident(&mut self, name: &str) -> bool {
        if let Some(Tok::Ident(s)) = self.peek() {
            if s.eq_ignore_ascii_case(name) {
                self.pos += 1;
                return true;
            }
        }
        false
    }

    pub fn expr(&mut self, ctx: &mut dyn Ctx) -> Result<Value, crate::AsmError> {
        self.binary(ctx, 0)
    }

    fn binary(&mut self, ctx: &mut dyn Ctx, min: u8) -> Result<Value, crate::AsmError> {
        let mut lhs = self.unary(ctx)?;
        while let Some((op, prec)) = self.peek_operator() {
            if prec < min {
                break;
            }
            self.pos += op.width;
            let rhs = self.binary(ctx, prec + 1)?;
            lhs = Value(apply(op.kind, lhs.0, rhs.0, ctx.lenient())?);
        }
        Ok(lhs)
    }

    fn peek_operator(&self) -> Option<(OpTok, u8)> {
        let two = |kind, prec| Some((OpTok { kind, width: 2 }, prec));
        let one = |kind, prec| Some((OpTok { kind, width: 1 }, prec));
        match self.peek()? {
            Tok::Ident(s) => {
                let u = s.to_ascii_uppercase();
                match u.as_str() {
                    "OR" => one(Kind::Or, 1),
                    "XOR" => one(Kind::Xor, 2),
                    "AND" => one(Kind::And, 3),
                    "MOD" => one(Kind::Mod, 7),
                    "SHL" => one(Kind::Shl, 5),
                    "SHR" => one(Kind::Shr, 5),
                    _ => None,
                }
            }
            Tok::Punct('|') => one(Kind::Or, 1),
            Tok::Punct('^') => one(Kind::Xor, 2),
            Tok::Punct('&') => one(Kind::And, 3),
            Tok::Punct('=') => one(Kind::Eq, 4),
            Tok::Punct('<') => match self.toks_at(self.pos + 1) {
                Some(Tok::Punct('<')) => two(Kind::Shl, 5),
                Some(Tok::Punct('>')) => two(Kind::Ne, 4),
                Some(Tok::Punct('=')) => two(Kind::Le, 4),
                _ => one(Kind::Lt, 4),
            },
            Tok::Punct('>') => match self.toks_at(self.pos + 1) {
                Some(Tok::Punct('>')) => two(Kind::Shr, 5),
                Some(Tok::Punct('=')) => two(Kind::Ge, 4),
                _ => one(Kind::Gt, 4),
            },
            Tok::Punct('+') => one(Kind::Add, 6),
            Tok::Punct('-') => one(Kind::Sub, 6),
            Tok::Punct('*') => one(Kind::Mul, 7),
            Tok::Punct('/') => one(Kind::Div, 7),
            _ => None,
        }
    }

    fn unary(&mut self, ctx: &mut dyn Ctx) -> Result<Value, crate::AsmError> {
        // Each prefix operator and each open bracket costs a stack frame, and a
        // source line can carry as many as it likes. INCLUDE has had a nesting cap
        // since it was written; expressions need the same, because overflowing the
        // stack is a SIGSEGV no caller can catch.
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err("expression nested too deeply".into());
        }
        let r = self.unary_inner(ctx);
        self.depth -= 1;
        r
    }

    fn unary_inner(&mut self, ctx: &mut dyn Ctx) -> Result<Value, crate::AsmError> {
        if self.eat_punct('-') {
            // -i64::MIN has no i64 result, and `1 SHL 63` reaches i64::MIN.
            let v = self.unary(ctx)?.0;
            return Ok(Value(v.checked_neg().ok_or("negation overflows")?));
        }
        if self.eat_punct('+') {
            return self.unary(ctx);
        }
        if self.eat_punct('~') || self.eat_ident("NOT") {
            return Ok(Value(!self.unary(ctx)?.0));
        }
        if self.eat_ident("LOW") {
            return Ok(Value(self.unary(ctx)?.0 & 0xFF));
        }
        if self.eat_ident("HIGH") {
            return Ok(Value((self.unary(ctx)?.0 >> 8) & 0xFF));
        }
        self.primary(ctx)
    }

    fn primary(&mut self, ctx: &mut dyn Ctx) -> Result<Value, crate::AsmError> {
        let Some(tok) = self.peek().cloned() else {
            return Err("expression ended early".into());
        };
        match tok {
            Tok::Num(n) => {
                self.pos += 1;
                Ok(Value(n))
            }
            Tok::Here => {
                self.pos += 1;
                Ok(Value(ctx.here() as i64))
            }
            Tok::Str(s) => {
                self.pos += 1;
                match s.len() {
                    1 => Ok(Value(s[0] as i64)),
                    // Two characters make a word, which is how `DW 'AB'` works.
                    2 => Ok(Value(s[0] as i64 | (s[1] as i64) << 8)),
                    n => Err(format!("a {n}-character string is not a number").into()),
                }
            }
            Tok::Punct('(') => {
                self.pos += 1;
                let v = self.expr(ctx)?;
                if !self.eat_punct(')') {
                    return Err("expected a closing parenthesis".into());
                }
                Ok(v)
            }
            Tok::Ident(name) => {
                self.pos += 1;
                match ctx.lookup(&name) {
                    Some(v) => Ok(Value(v)),
                    None if ctx.lenient() => Ok(Value(0)),
                    None => Err(crate::AsmError::about(
                        name.clone(),
                        format!("{name} is not defined"),
                    )),
                }
            }
            other => Err(crate::about_token(
                &other,
                format!("{other} cannot start an expression"),
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct OpTok {
    kind: Kind,
    width: usize,
}

#[derive(Clone, Copy)]
enum Kind {
    Or,
    Xor,
    And,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

/// `lenient` is a pass that may read a forward symbol as a placeholder zero, so dividing by
/// zero there yields a placeholder too: the pass that encodes has the real divisor, and
/// says so if it really is zero.
fn apply(k: Kind, a: i64, b: i64, lenient: bool) -> Result<i64, crate::AsmError> {
    Ok(match k {
        Kind::Or => a | b,
        Kind::Xor => a ^ b,
        Kind::And => a & b,
        Kind::Eq => -((a == b) as i64),
        Kind::Ne => -((a != b) as i64),
        Kind::Lt => -((a < b) as i64),
        Kind::Gt => -((a > b) as i64),
        Kind::Le => -((a <= b) as i64),
        Kind::Ge => -((a >= b) as i64),
        Kind::Shl => a.wrapping_shl(b as u32),
        Kind::Shr => a.wrapping_shr(b as u32),
        Kind::Add => a.wrapping_add(b),
        Kind::Sub => a.wrapping_sub(b),
        Kind::Mul => a.wrapping_mul(b),
        // Everything above wraps deliberately, but division is the one operator that
        // panics in release as well as debug: i64::MIN / -1 has no i64 result. That
        // is reachable, because `1 SHL 63` above produces i64::MIN.
        Kind::Div => {
            if b == 0 && lenient {
                return Ok(0);
            }
            if b == 0 {
                return Err("division by zero".into());
            }
            a.checked_div(b).ok_or("division overflows")?
        }
        Kind::Mod => {
            if b == 0 && lenient {
                return Ok(0);
            }
            if b == 0 {
                return Err("division by zero".into());
            }
            a.checked_rem(b).ok_or("division overflows")?
        }
    })
}

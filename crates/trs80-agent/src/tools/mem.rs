//! `trs80_mem`: reading, writing, finding and disassembling memory.

use super::*;

impl Agent {
    pub(super) fn mem(&mut self, r: MemReq) -> Result<Response, ToolError> {
        let addr = encode::addr("addr", &r.addr)?;

        // A search from `addr`, through `len` bytes or the whole space, in the syntax the
        // window's and the phones' Find boxes take. The search existed; no tool reached it.
        if let Some(what) = &r.find {
            let needle = crate::browse::Needle::parse(what).ok_or_else(|| {
                bad("find takes \"TEXT\" in quotes, =WORD for a 16-bit value, or hex bytes")
            })?;
            let to = match r.len {
                Some(0) => return Err(bad("len 0 searches nothing")),
                Some(n) => addr.wrapping_add(n - 1),
                None => addr.wrapping_sub(1),
            };
            const MOST: usize = 32;
            let hits = self.session.with(move |ctx| {
                crate::browse::find(&needle, addr, to, MOST + 1, |a| ctx.machine.peek(a))
            });
            let shown: Vec<String> = hits.iter().take(MOST).map(|a| format!("{a:04X}")).collect();
            let text = if shown.is_empty() {
                format!("not found in {addr:04X}-{to:04X}")
            } else if hits.len() > MOST {
                format!("found at {} and more; narrow addr and len", shown.join(" "))
            } else {
                format!("found at {}", shown.join(" "))
            };
            return Ok(self.reply("", Body::Text(text)));
        }

        if let Some(hex) = &r.data {
            let bytes = encode::parse_hex(hex)
                .ok_or_else(|| bad("data must be an even number of hex digits"))?;
            let n = bytes.len();
            // Read back in the same turn: ROM, and RAM the machine does not have, keep nothing
            // of a write, and `wrote=N` alone read as success.
            let lost = self.session.with(move |ctx| {
                ctx.machine.write_bytes(addr, &bytes);
                let back = ctx.machine.read_bytes(addr, bytes.len());
                encode::differing_ranges(addr, &bytes, &back)
            });
            let note = if lost.is_empty() {
                format!("wrote={n}")
            } else {
                format!("wrote={n} not_stored={lost}")
            };
            return Ok(self.reply(&note, Body::Empty));
        }

        // Capped so one call cannot return the whole address space by accident.
        let len = r.len.unwrap_or(16).min(4096);
        let data = self
            .session
            .with(move |ctx| ctx.machine.read_bytes(addr, len as usize));

        let text = match r.format.as_deref().unwrap_or("hex") {
            "hex" => encode::hex_dump(addr, &data),
            "rle" => encode::hex_rle(addr, &data),
            "b64" | "base64" => encode::base64(&data),
            "u16" => data
                .chunks(2)
                .map(|c| {
                    format!(
                        "{:04X}",
                        u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
            "text" => data
                .iter()
                .map(|&b| encode::byte_char(b).unwrap_or('.'))
                .collect(),
            "disasm" | "dis" => {
                // Three bytes past the range as well: an instruction that starts inside
                // it can run to four bytes, and decoding its last operands from zeros
                // turned `JP 0674h` into a plausible, wrong `JP 0074h`.
                let d = self
                    .session
                    .with(move |ctx| ctx.machine.read_bytes(addr, len as usize + 3));
                encode::disassemble(
                    addr,
                    len,
                    move |a| d.get(a.wrapping_sub(addr) as usize).copied().unwrap_or(0),
                    Some(&self.symbols),
                )
            }
            other => return Err(unknown("format", other, &MEM_FORMATS)),
        };

        let note = self
            .symbols
            .lookup(addr)
            .map(|n| format!("({n})"))
            .unwrap_or_default();
        Ok(self.reply(&note, Body::Text(text)))
    }
}

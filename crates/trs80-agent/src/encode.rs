//! Screen and memory encodings, chosen for how they tokenise rather than how they
//! compress.
//!
//! Measured densities on a byte-pair tokeniser, which is what drives every choice
//! here:
//!
//! | payload | tokens per character |
//! |---|---|
//! | a run of spaces | 0.01 |
//! | dense ASCII text | 0.04 |
//! | ASCII art `.#` | 0.50 |
//! | base64 | 0.67 |
//! | braille, varied patterns | **2.97** |
//!
//! Two things follow. First, run-length encoding a screen full of blanks is pointless
//! — the tokeniser already merges space runs an order of magnitude better than an
//! explicit `~30` would, which costs *more* tokens than the spaces it replaces.
//! Second, braille is the worst possible per-character encoding despite packing the
//! most pixels per character; it only looks good if you count pixels and forget to
//! count tokens.
//!
//! What actually saves tokens, in descending order: not reading the screen at all
//! (run-until predicates), reading a region instead of the whole thing, reading only
//! what changed, and returning a PNG rather than pixel art when real pixels are
//! wanted — an image of the entire 384x192 screen costs about as much as two text
//! reads.

use trs80_core::video::{Bitmap, CellRect, TextEncoding, Video, ROWS};

/// Base64, written out rather than pulled in, since it is twenty lines and this
/// crate has no other use for a dependency.
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Group digits in threes. Cycle counts are the one number here big enough to be hard
/// to read at a glance, and comparing two of them is the whole point of reporting them.
pub fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Where `got` differs from `want`, both read from `addr` on, as ranges such as
/// `9000-9003,9010`; empty when every byte matches. What a write to ROM, or to memory the
/// machine does not have, leaves behind.
pub fn differing_ranges(addr: u16, want: &[u8], got: &[u8]) -> String {
    let shown = |(from, to): (u16, u16)| {
        if from == to {
            format!("{from:04X}")
        } else {
            format!("{from:04X}-{to:04X}")
        }
    };
    let mut out: Vec<String> = Vec::new();
    let mut run: Option<(u16, u16)> = None;
    for (i, (w, g)) in want.iter().zip(got).enumerate() {
        let at = addr.wrapping_add(i as u16);
        match (w != g, run) {
            (true, Some((from, to))) if to.wrapping_add(1) == at => run = Some((from, at)),
            (true, open) => {
                out.extend(open.map(shown));
                run = Some((at, at));
            }
            (false, open) => {
                out.extend(open.map(shown));
                run = None;
            }
        }
    }
    out.extend(run.map(shown));
    out.join(",")
}

/// Decode a hex string, tolerating spaces and commas between bytes.
pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '$')
        .collect();
    let cleaned = cleaned.strip_prefix("0x").unwrap_or(&cleaned);
    // Every character a hex digit before any pairing: they are paired by byte, and a
    // character wider than a byte used to be cut in half there, which panics.
    if cleaned.len() % 2 != 0 || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..cleaned.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&cleaned[i..i + 2], 16).ok())
        .collect()
}

/// Read a 16-bit address, refusing one above FFFF rather than cutting it down.
///
/// [`parse_addr`] answers 32 bits, and every caller cast that to 16: `break 0x17D00`
/// armed 7D00 and `addr 0x13C00` read 3C00, both reported as success. The refusals were
/// worded six ways, one of them splicing the input into its examples (`0x0xZZ`). `what`
/// names the value, as the person or model wrote it: the argument or the flag.
pub fn addr(what: &str, s: &str) -> Result<u16, crate::ToolError> {
    let bad = |m: String| crate::ToolError::Bad(m);
    let n = parse_addr(s).ok_or_else(|| {
        bad(format!(
            "{what} {s:?} is not an address: hex needs a marker, as in 0x7D00, 7D00h or \
             $7D00, or give decimal"
        ))
    })?;
    u16::try_from(n).map_err(|_| bad(format!("{what} {s:?} is beyond 0xFFFF, the last address")))
}

/// Parse an address the way a TRS-80 user would write one: decimal, `0x3C00`,
/// `&H3C00`, `3C00h` or `$3C00`.
pub fn parse_addr(s: &str) -> Option<u32> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    if let Some(h) = lower
        .strip_prefix("0x")
        .or_else(|| lower.strip_prefix("&h"))
        .or_else(|| lower.strip_prefix('$'))
    {
        return u32::from_str_radix(h, 16).ok();
    }
    if let Some(h) = lower.strip_suffix('h') {
        return u32::from_str_radix(h, 16).ok();
    }
    s.parse().ok()
}

/// How a pixel region should be rendered.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PixelStyle {
    /// A PNG image. By far the cheapest way to send real pixels: an image costs
    /// roughly `width * height / 750` tokens, so the whole screen at 2x is under 400
    /// — against roughly 3,000 for ASCII art and 27,000 for full-resolution braille.
    #[default]
    Png,
    /// ASCII art. Legible in a transcript and greppable, at about half a token per
    /// character.
    Ascii,
    /// Braille, packing 2x4 dots per character. Compact in characters and expensive
    /// in tokens; useful only when a client cannot take an image and the region is
    /// small.
    Braille,
}

/// Render a bitmap as braille, packing 2x4 dots into each character.
pub fn braille(bmp: &Bitmap) -> String {
    // Braille dot numbering is not raster order: dots 1-3 and 7 run down the left
    // column, 4-6 and 8 down the right.
    const DOT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    let mut out = String::new();
    for y in (0..bmp.h).step_by(4) {
        for x in (0..bmp.w).step_by(2) {
            let mut bits = 0u8;
            for (dy, row) in DOT.iter().enumerate() {
                for (dx, mask) in row.iter().enumerate() {
                    if bmp.get(x + dx, y + dy) {
                        bits |= mask;
                    }
                }
            }
            out.push(char::from_u32(0x2800 + bits as u32).unwrap());
        }
        out.push('\n');
    }
    out
}

/// Encode already-coloured pixels as an RGB PNG.
///
/// The window uses this for its screenshots, where the picture has been through the
/// phosphor colour and the scanline dimming and is no longer one bit per dot. `png`
/// above stays greyscale and stays the agent's: its output is measured in tokens, and a
/// third channel would treble that to say the same thing.
///
/// `rgb` is three bytes per pixel, row by row, and must be `w * h * 3` long.
pub fn png_rgb(w: u32, h: u32, rgb: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    debug_assert_eq!(rgb.len(), (w * h * 3) as usize);
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        enc.write_header()?.write_image_data(rgb)?;
    }
    Ok(out)
}

/// Encode a bitmap as a greyscale PNG, scaled by an integer factor with
/// nearest-neighbour so pixel edges stay hard.
pub fn png(bmp: &Bitmap, scale: u32) -> Result<Vec<u8>, png::EncodingError> {
    let scale = scale.clamp(1, 4);
    let w = bmp.w as u32 * scale;
    let h = bmp.h as u32 * scale;
    let mut raw = vec![0u8; (w * h) as usize];
    for y in 0..h {
        let sy = (y / scale) as usize;
        for x in 0..w {
            // A green-tinted phosphor would be prettier, but grey keeps the file to
            // one channel and the token cost is set by dimensions, not content.
            raw[(y * w + x) as usize] = if bmp.get((x / scale) as usize, sy) {
                0xFF
            } else {
                0x00
            };
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        enc.write_header()?.write_image_data(&raw)?;
    }
    Ok(out)
}

/// A screen read, either whole or as the rows that changed.
pub struct ScreenText {
    pub text: String,
    /// Rows that differed, when this was a delta read.
    pub changed_rows: Option<u16>,
}

/// Decode a region to text, optionally as a delta against previously seen row hashes.
///
/// A delta prefixes each line with its row number. That is the one place row numbers
/// earn their tokens — on a full read they cost more than the blank space they
/// displace, which is why `trim` alone is the default.
pub fn screen_text(
    video: &Video,
    rect: CellRect,
    enc: TextEncoding,
    trim: bool,
    since: Option<&[u32; ROWS]>,
) -> ScreenText {
    let changed = since.map(|h| video.changed_rows(h));
    let mut text = String::new();

    for row in rect.row..rect.row + rect.h {
        if let Some(mask) = changed {
            if mask & (1 << row) == 0 {
                continue;
            }
            text.push_str(&format!("{row}:"));
        }
        let mut line = String::with_capacity(rect.w as usize);
        let cols = rect.col as usize..(rect.col + rect.w) as usize;
        for code in video.text_codes(row as usize, cols) {
            line.push(trs80_core::video::code_to_char(code, enc));
        }
        if trim {
            line.truncate(line.trim_end().len());
        }
        text.push_str(&line);
        text.push('\n');
    }

    if changed == Some(0) {
        // One token, and it is unambiguous: nothing moved.
        text = "=\n".into();
    }
    ScreenText {
        text,
        changed_rows: changed,
    }
}

/// Format memory as hex, sixteen bytes to a line with the address in front.
pub fn hex_dump(addr: u16, data: &[u8]) -> String {
    let mut out = String::new();
    for (i, chunk) in data.chunks(16).enumerate() {
        out.push_str(&format!("{:04X}:", addr.wrapping_add((i * 16) as u16)));
        for b in chunk {
            out.push_str(&format!(" {b:02X}"));
        }
        out.push('\n');
    }
    out
}

/// Hex with runs collapsed.
///
/// Unlike blank runs in text, this genuinely pays: unused RAM is thousands of
/// identical bytes, and `4000: 00 *16384` is three tokens where the expansion is
/// several thousand.
pub fn hex_rle(addr: u16, data: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut n = 1;
        while i + n < data.len() && data[i + n] == b {
            n += 1;
        }
        out.push_str(&format!("{:04X}: {b:02X}", addr.wrapping_add(i as u16)));
        if n > 1 {
            out.push_str(&format!(" *{n}"));
        }
        out.push('\n');
        i += n;
    }
    out
}

/// Walk instruction boundaries from `addr`, stopping at the end of the range or at the
/// top of memory — whichever comes first.
///
/// Deliberately *clamping*, where [`disassemble`] below deliberately wraps. A listing
/// that runs `FFF0…FFFF,0000…` is fine to read but no longer re-assembles, because the
/// `ORG` at the top no longer describes where the later lines go. Callers that want a
/// re-assemblable listing want this one.
///
/// The walk terminates on every input: `pc` only ever increases, and the one way to
/// leave the range without exceeding `end` — a multi-byte instruction straddling
/// `FFFF` — is what the `checked_add` guard catches.
pub fn walk(addr: u16, len: u16, read: impl Fn(u16) -> u8) -> Vec<(u16, trs80_core::disasm::Insn)> {
    let end = addr.saturating_add(len);
    let mut out = Vec::new();
    let mut pc = addr;
    while pc < end {
        let insn = trs80_core::disasm::disassemble(pc, &read);
        let step = insn.len.max(1) as u16;
        out.push((pc, insn));
        if pc.checked_add(step).is_none() {
            break;
        }
        pc = pc.wrapping_add(step);
    }
    out
}

/// Disassemble a range, annotating known addresses — ROM entry points, system
/// variables, and any labels the caller has assembled. `None` for no annotation.
pub fn disassemble(
    addr: u16,
    len: u16,
    read: impl Fn(u16) -> u8,
    symbols: Option<&crate::symbols::Overlay>,
) -> String {
    let mut out = String::new();
    let mut pc = addr;
    let end = addr.wrapping_add(len);
    while pc < end || (end < addr && pc >= addr) {
        let insn = trs80_core::disasm::disassemble(pc, &read);
        let bytes: String = (0..insn.len)
            .map(|i| format!("{:02X} ", read(pc.wrapping_add(i as u16))))
            .collect();
        out.push_str(&format!("{pc:04X}  {bytes:<12}{}", insn.text));
        if let Some(syms) = symbols {
            if let Some(target) = insn.target {
                if let Some(name) = syms.lookup(target) {
                    out.push_str(&format!("   ; {name}"));
                }
            }
        }
        out.push('\n');
        let step = insn.len.max(1) as u16;
        if pc.checked_add(step).is_none() {
            break;
        }
        pc = pc.wrapping_add(step);
    }
    out
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    /// The walk must terminate for every start address. `save asm` used to advance
    /// with `wrapping_add` against a `saturating_add` bound, so an instruction that
    /// carried `pc` past `FFFF` wrapped to `0000` and the range test was true again —
    /// building an unbounded Vec of formatted strings while holding the machine lock.
    #[test]
    fn the_walk_stops_at_the_top_of_memory() {
        // C3 is JP nn: three bytes, so from FFFE it straddles the end of memory.
        let read = |_a: u16| 0xC3u8;
        let insns = walk(0xFFF0, 64, read);
        assert!(!insns.is_empty());
        let last = insns.last().unwrap().0;
        assert!(last >= 0xFFF0, "walked backwards to {last:04X}");
        // Every address is inside the range and strictly increasing.
        for pair in insns.windows(2) {
            assert!(
                pair[1].0 > pair[0].0,
                "{:04X} then {:04X}",
                pair[0].0,
                pair[1].0
            );
        }
    }

    #[test]
    fn the_walk_covers_the_range_it_was_given() {
        let read = |_a: u16| 0x00u8; // NOP, one byte
        assert_eq!(walk(0x4000, 8, read).len(), 8);
        assert_eq!(walk(0x4000, 0, read).len(), 0);
    }
}

/// A byte as ASCII, when it is printable ASCII: what the memory tool's `as:"text"` and an
/// editor's value tip show. Not the machine's display codes, which
/// [`browse`](crate::browse) draws with `code_to_char`: a block-graphics byte is a shape on the
/// screen and a dot in this text, and which of the two the tool and the tip should show is a
/// question of its own.
pub fn byte_char(b: u8) -> Option<char> {
    (0x20..0x7F).contains(&b).then_some(b as char)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which bytes read as ASCII, for the memory tool's text and an editor's tip: one rule, beside
    /// the display codes the memory browser draws, where each wrote it out.
    #[test]
    fn a_byte_reads_as_ascii_only_when_it_is_printable() {
        assert_eq!(byte_char(0x41), Some('A'));
        assert_eq!(byte_char(0x5B), Some('['));
        assert_eq!(byte_char(0x7F), None);
        assert_eq!(byte_char(0x80), None);
        assert_eq!(byte_char(0x1F), None);
    }
    use trs80_core::video::COLS;
    use trs80_core::VideoConfig;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn addresses_parse_in_every_notation_a_trs80_user_writes() {
        assert_eq!(parse_addr("15360"), Some(15360));
        assert_eq!(parse_addr("0x3C00"), Some(0x3C00));
        assert_eq!(parse_addr("&H3C00"), Some(0x3C00));
        assert_eq!(parse_addr("3C00h"), Some(0x3C00));
        assert_eq!(parse_addr("$3C00"), Some(0x3C00));
        assert_eq!(parse_addr("nonsense"), None);
    }

    #[test]
    fn hex_parses_with_or_without_separators() {
        assert_eq!(parse_hex("41 42 43"), Some(vec![0x41, 0x42, 0x43]));
        assert_eq!(parse_hex("414243"), Some(vec![0x41, 0x42, 0x43]));
        assert_eq!(parse_hex("41,42"), Some(vec![0x41, 0x42]));
        assert_eq!(parse_hex("4"), None, "odd length is an error");
    }

    /// Anything but hex digits is refused, not sliced through.
    ///
    /// The digits were paired by byte offset after checking only that the byte count was
    /// even, so a character wider than one byte was cut in half and the slice panicked:
    /// "Aé1" or a smart-quoted search typed into a Find box took the window down, and on
    /// Android the whole app.
    #[test]
    fn hex_with_wide_characters_is_refused_not_a_panic() {
        assert_eq!(parse_hex("Aé1"), None);
        assert_eq!(parse_hex("“HI”"), None);
        assert_eq!(parse_hex("1Ａ"), None);
        assert_eq!(parse_hex("0x4142"), Some(vec![0x41, 0x42]));
        assert_eq!(parse_hex("$41 $42"), Some(vec![0x41, 0x42]));
        assert!(crate::browse::Needle::parse("1Ａ").is_none());
    }

    /// A screen cleared to spaces, as the ROM leaves it, with `text` in the corner.
    ///
    /// Power-on video RAM is all zeros, and zero displays as `@` once D6 is
    /// regenerated — so a test that skipped the clear would be reading a screen full
    /// of at-signs, which is authentic but not the point here.
    fn screen_with(text: &str) -> Video {
        let mut v = Video::new(VideoConfig::default(), false);
        for i in 0..trs80_core::VRAM_LEN {
            v.write(i, b' ', 0);
        }
        for (i, c) in text.bytes().enumerate() {
            v.write(i, c, 0);
        }
        v
    }

    /// On a 32-column screen the model reads each character once, as it reads on the
    /// glass, not doubled across the two columns it fills.
    #[test]
    fn a_wide_screen_is_read_once_per_character() {
        let mut v = screen_with("HXEXLXLXOX");
        v.wide = true;
        let row = CellRect::new(0, 0, 64, 1).unwrap();
        let read = screen_text(&v, row, TextEncoding::Ascii, true, None);
        assert_eq!(read.text, "HELLO\n");
    }

    #[test]
    fn trimming_removes_the_padding_that_dominates_a_screen_read() {
        let v = screen_with("READY");
        let full = screen_text(&v, CellRect::FULL, TextEncoding::Ascii, false, None);
        let trimmed = screen_text(&v, CellRect::FULL, TextEncoding::Ascii, true, None);
        assert_eq!(full.text.len(), (COLS + 1) * ROWS);
        assert!(trimmed.text.len() < 30, "{:?}", trimmed.text);
        assert!(trimmed.text.starts_with("READY\n"));
    }

    #[test]
    fn an_unchanged_delta_read_is_a_single_character() {
        let mut v = screen_with("READY");
        let hashes = *v.row_hashes();
        let same = screen_text(&v, CellRect::FULL, TextEncoding::Ascii, true, Some(&hashes));
        assert_eq!(same.text, "=\n");
        assert_eq!(same.changed_rows, Some(0));

        v.write(COLS * 3 + 2, b'X', 0);
        let delta = screen_text(&v, CellRect::FULL, TextEncoding::Ascii, true, Some(&hashes));
        assert_eq!(delta.changed_rows, Some(1 << 3));
        assert_eq!(
            delta.text, "3:  X\n",
            "only the changed row, with its number"
        );
    }

    #[test]
    fn a_region_read_costs_only_the_region() {
        let v = screen_with("HELLO WORLD");
        let r = CellRect::new(0, 0, 5, 1).unwrap();
        let t = screen_text(&v, r, TextEncoding::Ascii, true, None);
        assert_eq!(t.text, "HELLO\n");
    }

    #[test]
    fn braille_packs_two_by_four_dots_per_character() {
        let mut b = Bitmap::new(2, 4);
        b.set(0, 0, true); // dot 1
        assert_eq!(braille(&b).trim_end(), "\u{2801}");
        let mut all = Bitmap::new(2, 4);
        for y in 0..4 {
            for x in 0..2 {
                all.set(x, y, true);
            }
        }
        assert_eq!(braille(&all).trim_end(), "\u{28FF}");
    }

    #[test]
    fn png_round_trips_through_a_decoder() {
        let mut b = Bitmap::new(6, 12);
        b.set(1, 1, true);
        let bytes = png(&b, 2).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let mut reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (12, 24));
        let mut buf = vec![
            0;
            reader
                .output_buffer_size()
                .expect("a frame that fits in memory")
        ];
        let info = reader.next_frame(&mut buf).unwrap();
        // The lit pixel became a 2x2 block of white.
        assert_eq!(buf[(2 * info.width + 2) as usize], 0xFF);
        assert_eq!(buf[0], 0x00);
    }

    #[test]
    fn a_png_of_the_whole_screen_stays_small() {
        let v = screen_with("READY");
        let gen = trs80_core::CharGen::new(&trs80_core::Roms::embedded()).unwrap();
        let bmp = v.render(&gen, CellRect::FULL);
        let bytes = png(&bmp, 2).unwrap();
        // The token cost of an image is set by its dimensions, but keeping the file
        // small matters for the JSON payload that carries it.
        assert!(bytes.len() < 8000, "{} bytes", bytes.len());
    }

    #[test]
    fn run_length_hex_collapses_empty_memory() {
        let data = vec![0u8; 4096];
        let rle = hex_rle(0x4000, &data);
        assert_eq!(rle, "4000: 00 *4096\n");
        assert!(rle.len() * 200 < hex_dump(0x4000, &data).len());
    }

    #[test]
    fn disassembly_annotates_known_rom_addresses() {
        // CALL 0033h — the ROM's video output entry point.
        let code = [0xCDu8, 0x33, 0x00];
        let out = disassemble(
            0x4000,
            3,
            |a| code[(a - 0x4000) as usize],
            Some(&Default::default()),
        );
        assert!(out.contains("CALL 0033h"), "{out}");
        assert!(out.contains("DSP"), "should name the entry point: {out}");
    }
}

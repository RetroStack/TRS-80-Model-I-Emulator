//! Video RAM semantics and the character generator.
//!
//! # The seven-bit video RAM
//!
//! A stock Model I stores only seven bits per screen cell: `D0`–`D5` and `D7`. There
//! is no memory for `D6`; instead the video board drives that line from a NOR gate
//! fed by `D5` and `D7`, so `D6 = !(D5 | D7)`. The regenerated bit is what both the
//! character generator *and* a CPU read-back see, which makes the round trip look
//! transparent even though a bit really was thrown away:
//!
//! | written | stored | read back / displayed | shows |
//! |---|---|---|---|
//! | `41` `A` | `01` | `41` | `A` |
//! | `01`     | `01` | `41` | `A` |
//! | `20` space | `20` | `20` | space |
//! | `60`     | `20` | `20` | space — no lowercase on a stock machine |
//! | `C1`     | `81` | `81` | a block graphic, *not* a space |
//!
//! The reachable non-graphic display codes are therefore exactly `20–5F`: the 64
//! glyph positions a stock character generator holds. This is also why the ROM's
//! video driver folds `40–5F` and `60–7F` down to `00–1F` before storing — it is
//! working within six bits plus the graphics bit.
//!
//! The lowercase modification adds the missing RAM bit and a character generator that
//! decodes it, at which point the NOR gate is bypassed and `60–7F` render as real
//! lowercase.
//!
//! # Geometry
//!
//! 64 x 16 characters in a 6 x 12 dot cell, so 384 x 192 pixels. The character ROM
//! supplies 5 dots across (bit 4 is the leftmost) and 8 rows, top-aligned in the
//! cell; the sixth column and the bottom four scanlines are the inter-character gap.
//! Pixels are not square — the grid is 2:1 — so a renderer should apply an aspect
//! correction at display time.
//!
//! # Two generators
//!
//! A stock machine has one character generator. The Japanese Model I has two, `Z37`
//! holding katakana and `Z38` ASCII, with a 74LS74 selecting between them from port
//! `FF` bit 7 — see [`CharGen`] and [`crate::config::CharGenJumper`].
//!
//! Only *pixels* change. Codes with D7 set still bypass the generator entirely (the
//! video board synthesises those blocks from bits 0-5, and does not decode D6 at all,
//! so `C0–FF` draw the same six blocks as `80–BF`), and [`code_to_char`] is a fixed
//! display-code to Unicode mapping rather than a readout of whatever glyphs are
//! installed, so the text view of a screen is the same either way.

use crate::config::{CharGenJumper, ConfigError, VideoConfig};
use crate::roms::Roms;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

pub const COLS: usize = 64;
pub const ROWS: usize = 16;
pub const VRAM_LEN: usize = COLS * ROWS;
pub const VRAM_BASE: u16 = 0x3C00;

/// Dots across one character cell.
pub const CELL_W: usize = 6;
/// Scanlines down one character cell.
pub const CELL_H: usize = 12;
pub const SCREEN_W: usize = COLS * CELL_W; // 384
pub const SCREEN_H: usize = ROWS * CELL_H; // 192

/// The horizontal squeeze of a real Model I dot: every front end draws the screen with it.
///
/// Derived from the video timing rather than guessed: the machine draws 384 active
/// dots inside a 112-character line and 192 active scanlines inside a 264-line frame,
/// so the lit area covers about 57% of the width and 73% of the height of a 4:3 tube.
/// That works out at roughly 2.28 by 2.19 units — very nearly square — which makes
/// each dot about half as wide as it is tall. Rendering the framebuffer with square
/// pixels would stretch everything horizontally against a photograph of the real
/// machine. The phones' copies are held to this by their contract tests.
pub const PIXEL_ASPECT: f32 = 0.52;

/// Width in pixels of the glyphs the character ROM actually holds.
pub const GLYPH_W: usize = 5;
/// Scanlines per glyph in the character ROM.
pub const GLYPH_H: usize = 8;

/// The block-graphics grid: each cell splits into 2 x 3 sub-blocks of 3 x 4 dots.
pub const GFX_W: usize = COLS * 2; // 128
pub const GFX_H: usize = ROWS * 3; // 48

/// Regenerate `D6` and produce the code the character generator sees.
///
/// `D6 = NOR(D5, D7)`, i.e. set only when both are clear. With the lowercase mod
/// fitted the bit is really stored and the gate is out of circuit.
#[inline]
pub const fn effective_code(stored: u8, lowercase_mod: bool) -> u8 {
    if lowercase_mod {
        stored
    } else if stored & 0xA0 == 0 {
        stored | 0x40
    } else {
        stored
    }
}

/// Mask a byte on its way into video RAM. Without the lowercase mod there is no
/// storage for `D6`, so it is simply lost.
#[inline]
pub const fn store_mask(v: u8, lowercase_mod: bool) -> u8 {
    if lowercase_mod {
        v
    } else {
        v & 0xBF
    }
}

/// The 1K character generator: 128 glyphs of 8 rows, 5 dots wide.
#[derive(Clone, PartialEq, Eq)]
pub struct CharRom {
    rows: [u8; 1024],
}

impl core::fmt::Debug for CharRom {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("CharRom(1024 bytes)")
    }
}

/// The character generator (or generators) a machine is fitted with.
///
/// A stock Model I has one, wired permanently to the video board. The Japanese machine
/// has two — an ASCII generator and a katakana one — with a 74LS74 choosing between
/// them; see [`CharGenJumper`] and [`Video::alt_charset`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CharGen {
    a: CharRom,
    b: Option<CharRom>,
}

impl CharGen {
    /// Build from a machine's ROM set. Refused, saying which image and how big it is, if
    /// either is not 1024 bytes.
    pub fn new(roms: &Roms) -> Result<Self, ConfigError> {
        let a = CharRom::new(&roms.charset)?;
        let b = match &roms.charset_alt {
            Some(bytes) => {
                Some(CharRom::new(bytes).map_err(|_| ConfigError::AltCharRomSize(bytes.len()))?)
            }
            None => None,
        };
        Ok(CharGen { a, b })
    }

    #[cfg(test)]
    /// A machine with a single generator.
    pub fn single(a: CharRom) -> Self {
        CharGen { a, b: None }
    }

    /// The generator currently enabled. Falls back to A when the flip-flop selects a
    /// second generator that is not fitted, which is what an empty socket does.
    pub fn select(&self, alt: bool) -> &CharRom {
        match (alt, &self.b) {
            (true, Some(b)) => b,
            _ => &self.a,
        }
    }

    pub fn has_alt(&self) -> bool {
        self.b.is_some()
    }
}

impl CharRom {
    /// One generator's image, refused with its size unless it is 1024 bytes.
    pub fn new(bytes: &[u8]) -> Result<Self, ConfigError> {
        let rows: [u8; 1024] = bytes
            .try_into()
            .map_err(|_| ConfigError::CharRomSize(bytes.len()))?;
        Ok(CharRom { rows })
    }

    /// One scanline of a glyph, as five pixels in bits 4..0.
    #[inline]
    pub fn row(&self, code: u8, row: usize) -> u8 {
        self.rows[((code & 0x7F) as usize) * GLYPH_H + row]
    }

    /// Whether the dot at `x` (0 = leftmost) of a glyph scanline is lit.
    #[inline]
    pub fn pixel(byte: u8, x: usize) -> bool {
        x < GLYPH_W && (byte >> (4 - x)) & 1 != 0
    }
}

/// A rectangle of character cells. Always clamped to the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CellRect {
    pub col: u8,
    pub row: u8,
    pub w: u8,
    pub h: u8,
}

impl CellRect {
    pub const FULL: CellRect = CellRect {
        col: 0,
        row: 0,
        w: COLS as u8,
        h: ROWS as u8,
    };

    /// Build a rectangle, clamping it to the screen. Returns `None` if it lies
    /// entirely off-screen or has no area.
    pub fn new(col: i32, row: i32, w: i32, h: i32) -> Option<CellRect> {
        let x0 = col.max(0);
        let y0 = row.max(0);
        // Saturating: these arrive from the wire as raw `i32`s, so `col + w` can
        // overflow before `min` ever sees it — a panic in debug, a wrapped negative
        // in release, which then reads as an empty rectangle instead of a clamped one.
        let x1 = col.saturating_add(w).min(COLS as i32);
        let y1 = row.saturating_add(h).min(ROWS as i32);
        (x1 > x0 && y1 > y0).then(|| CellRect {
            col: x0 as u8,
            row: y0 as u8,
            w: (x1 - x0) as u8,
            h: (y1 - y0) as u8,
        })
    }

    /// A box of the given size centred on a cell, slid (not clipped) to stay
    /// on-screen so the caller reliably gets the size it asked for.
    pub fn around(col: u8, row: u8, w: u8, h: u8) -> CellRect {
        let w = w.clamp(1, COLS as u8);
        let h = h.clamp(1, ROWS as u8);
        let x = (col as i32 - w as i32 / 2).clamp(0, COLS as i32 - w as i32);
        let y = (row as i32 - h as i32 / 2).clamp(0, ROWS as i32 - h as i32);
        CellRect {
            col: x as u8,
            row: y as u8,
            w,
            h,
        }
    }

    /// Snap a pixel rectangle outward to whole character cells.
    pub fn from_pixels(x: i32, y: i32, w: i32, h: i32) -> Option<CellRect> {
        let c0 = x.div_euclid(CELL_W as i32);
        let r0 = y.div_euclid(CELL_H as i32);
        // Saturating for the same reason as `new`: `x` and `w` are wire values, and
        // the rounding term pushes the sum further towards the edge before any
        // clamping happens.
        let c1 = x
            .saturating_add(w)
            .saturating_add(CELL_W as i32 - 1)
            .div_euclid(CELL_W as i32);
        let r1 = y
            .saturating_add(h)
            .saturating_add(CELL_H as i32 - 1)
            .div_euclid(CELL_H as i32);
        CellRect::new(c0, r0, c1.saturating_sub(c0), r1.saturating_sub(r0))
    }

    pub fn cells(&self) -> impl Iterator<Item = (u8, u8)> + '_ {
        let (c0, r0, w, h) = (self.col, self.row, self.w, self.h);
        (0..h).flat_map(move |dy| (0..w).map(move |dx| (c0 + dx, r0 + dy)))
    }
}

/// A packed one-bit-per-pixel image, rows padded to whole bytes, MSB first.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub stride: usize,
    pub bits: Vec<u8>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize) -> Self {
        let stride = w.div_ceil(8);
        Bitmap {
            w,
            h,
            stride,
            bits: vec![0; stride * h],
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.w || y >= self.h {
            return false;
        }
        self.bits[y * self.stride + (x >> 3)] & (0x80 >> (x & 7)) != 0
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, on: bool) {
        if x >= self.w || y >= self.h {
            return;
        }
        let byte = &mut self.bits[y * self.stride + (x >> 3)];
        let mask = 0x80 >> (x & 7);
        if on {
            *byte |= mask;
        } else {
            *byte &= !mask;
        }
    }

    /// Render as ASCII art, one character per pixel. Useful in tests and as a
    /// last-resort encoding for clients that cannot display images.
    pub fn to_ascii(&self, on: char, off: char) -> String {
        let mut s = String::with_capacity((self.w + 1) * self.h);
        for y in 0..self.h {
            for x in 0..self.w {
                s.push(if self.get(x, y) { on } else { off });
            }
            s.push('\n');
        }
        s
    }
}

/// The screen: 1K of video RAM plus the bookkeeping that lets observers ask "what
/// changed?" without keeping a full copy.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Video {
    #[serde(with = "crate::serde_bytes_1k")]
    ram: [u8; VRAM_LEN],
    /// Bumped on every write that actually changes a byte. Observers compare this
    /// instead of diffing 1K.
    version: u64,
    /// Per-row FNV hashes, updated incrementally, so a delta read costs 16
    /// comparisons rather than a rescan.
    row_hash: [u32; ROWS],
    /// Cycle of the most recent write, for "has the screen gone quiet?" predicates.
    pub last_write_cycle: u64,
    /// Port `FF` bit 3: 32 double-width columns.
    pub wide: bool,
    /// Port `FF` bit 7: the second character generator is selected.
    ///
    /// Established at power-on and then only by a port `FF` write. Unlike [`wide`], a
    /// reset does *not* clear it: the 74LS74 that holds it has both asynchronous inputs
    /// tied idle in the switchable jumper position, so nothing on the board can put it
    /// back. Real hardware comes up in whichever state it feels like and settles on the
    /// ROM's first `OUT (0FFh)`; starting from generator A is this emulator's
    /// deterministic stand-in for that.
    ///
    /// [`wide`]: Video::wide
    pub alt_charset: bool,
    pub lowercase_mod: bool,
    pub cfg: VideoConfig,
}

impl Video {
    pub fn new(cfg: VideoConfig, lowercase_mod: bool) -> Self {
        let mut v = Video {
            ram: [0; VRAM_LEN],
            version: 1,
            row_hash: [0; ROWS],
            last_write_cycle: 0,
            wide: false,
            alt_charset: cfg.chargen == CharGenJumper::GeneratorB,
            lowercase_mod,
            cfg,
        };
        v.rehash_all();
        v
    }

    #[inline]
    pub fn version(&self) -> u64 {
        self.version
    }

    #[inline]
    pub fn row_hashes(&self) -> &[u32; ROWS] {
        &self.row_hash
    }

    pub fn ram(&self) -> &[u8; VRAM_LEN] {
        &self.ram
    }

    /// What the CPU sees when it reads video RAM: the stored seven bits with `D6`
    /// regenerated by the NOR gate.
    #[inline]
    pub fn read(&self, offset: usize) -> u8 {
        effective_code(self.ram[offset], self.lowercase_mod)
    }

    /// Store a byte, dropping `D6` unless the lowercase mod is fitted.
    #[inline]
    pub fn write(&mut self, offset: usize, value: u8, cycle: u64) {
        let masked = store_mask(value, self.lowercase_mod);
        self.last_write_cycle = cycle;
        if self.ram[offset] == masked {
            return;
        }
        self.ram[offset] = masked;
        self.version += 1;
        self.rehash_row(offset / COLS);
    }

    fn rehash_row(&mut self, row: usize) {
        let base = row * COLS;
        let mut h: u32 = 0x811C_9DC5;
        for &b in &self.ram[base..base + COLS] {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        self.row_hash[row] = h;
    }

    /// Blank the screen, as a power cycle does — video RAM is DRAM like the rest, and
    /// it comes up holding nothing.
    pub fn power_on(&mut self, cycle: u64) {
        self.ram = [0; VRAM_LEN];
        self.rehash_all();
        self.version += 1;
        self.last_write_cycle = cycle;
    }

    fn rehash_all(&mut self) {
        for r in 0..ROWS {
            self.rehash_row(r);
        }
    }

    /// Bitmask of rows whose contents differ from a previously captured hash set.
    pub fn changed_rows(&self, since: &[u32; ROWS]) -> u16 {
        let mut mask = 0u16;
        for (r, (now, then)) in self.row_hash.iter().zip(since).enumerate() {
            if now != then {
                mask |= 1 << r;
            }
        }
        mask
    }

    /// Which video RAM cell is currently displayed at character column `col`.
    ///
    /// In 32-column mode the hardware shows only the even cells, each stretched to
    /// double width; the odd cells keep whatever stale content they held and
    /// reappear when the mode is switched back.
    #[inline]
    fn source_col(&self, col: usize) -> usize {
        if self.wide && self.cfg.allow_wide {
            col & !1
        } else {
            col
        }
    }

    /// The display code at a screen position, after `D6` regeneration and the
    /// 32-column fold.
    #[inline]
    pub fn display_code(&self, col: usize, row: usize) -> u8 {
        effective_code(
            self.ram[row * COLS + self.source_col(col)],
            self.lowercase_mod,
        )
    }

    /// The display codes along `cols` of one row, as text reads them: each character on
    /// screen once.
    ///
    /// In 32-column mode a character fills two columns, and reading both spelled every
    /// word twice. So the right-hand column of each is skipped, unless the range starts
    /// there, when that half is all of the character the range covers. Pixels still go
    /// through [`display_code`](Self::display_code), which answers for every column.
    pub fn text_codes(
        &self,
        row: usize,
        cols: core::ops::Range<usize>,
    ) -> impl Iterator<Item = u8> + '_ {
        let wide = self.wide && self.cfg.allow_wide;
        let first = cols.start;
        cols.filter(move |&c| !(wide && c % 2 == 1 && c > first))
            .map(move |c| self.display_code(c, row))
    }

    /// Rasterise a rectangle of cells at full 6 x 12 dot resolution.
    ///
    /// Takes the whole generator set rather than one ROM, since which of the two is
    /// enabled is machine state this type already holds.
    pub fn render(&self, gen: &CharGen, rect: CellRect) -> Bitmap {
        render_ram(
            &self.ram,
            self.wide && self.cfg.allow_wide,
            self.lowercase_mod,
            &self.cfg,
            gen.select(self.alt_charset),
            rect,
        )
    }

    /// Extract the block-graphics layer at its native 128 x 48 resolution.
    ///
    /// This is the grid `SET`, `RESET` and `POINT` address, and it is the only pixel
    /// view that carries information the text view does not. Cells holding text read
    /// as blank here, matching what `POINT` returns for them.
    pub fn render_blocks(&self, rect: CellRect) -> Bitmap {
        let mut bmp = Bitmap::new(rect.w as usize * 2, rect.h as usize * 3);
        for (i, (col, row)) in rect.cells().enumerate() {
            let code = self.display_code(col as usize, row as usize);
            if code & 0x80 == 0 {
                continue;
            }
            let ox = (i % rect.w as usize) * 2;
            let oy = (i / rect.w as usize) * 3;
            for by in 0..3 {
                for bx in 0..2 {
                    if code & (1 << (by * 2 + bx)) != 0 {
                        bmp.set(ox + bx, oy + by, true);
                    }
                }
            }
        }
        bmp
    }

    /// The pixel state at a block-graphics coordinate, the way `POINT(x,y)` sees it.
    pub fn point(&self, x: usize, y: usize) -> bool {
        if x >= GFX_W || y >= GFX_H {
            return false;
        }
        let code = self.ram[(y / 3) * COLS + (x / 2)];
        code & 0x80 != 0 && code & (1 << ((y % 3) * 2 + (x % 2))) != 0
    }
}

/// Whether one dot of a character cell is lit.
///
/// `sub_x` is 0..6 and `sub_y` 0..12 within the cell. Codes with bit 7 set bypass the
/// character generator entirely: the video board synthesises a 2 x 3 block straight
/// from bits 0-5.
#[inline]
pub fn cell_pixel(cfg: &VideoConfig, rom: &CharRom, code: u8, sub_x: usize, sub_y: usize) -> bool {
    if code & 0x80 != 0 {
        let bx = sub_x / (CELL_W / 2);
        let by = sub_y / (CELL_H / 3);
        return code & (1 << (by * 2 + bx)) != 0;
    }
    let first = cfg.glyph_first_line as usize;
    if sub_y < first || sub_y >= first + GLYPH_H {
        return false;
    }
    CharRom::pixel(rom.row(code, sub_y - first), sub_x)
}

/// Rasterise a rectangle of cells from a bare copy of video RAM.
///
/// Kept as a free function so the desktop window, which only has the snapshot the
/// machine thread publishes, renders through exactly the same code as the agent and
/// the tests. Two renderers would drift.
pub fn render_ram(
    ram: &[u8; VRAM_LEN],
    wide: bool,
    lowercase_mod: bool,
    cfg: &VideoConfig,
    rom: &CharRom,
    rect: CellRect,
) -> Bitmap {
    let wide = wide && cfg.allow_wide;
    let cell_w = if wide { CELL_W * 2 } else { CELL_W };
    let mut bmp = Bitmap::new(rect.w as usize * CELL_W, rect.h as usize * CELL_H);

    for dy in 0..bmp.h {
        let screen_y = rect.row as usize * CELL_H + dy;
        let row = screen_y / CELL_H;
        let sub_y = screen_y % CELL_H;
        for dx in 0..bmp.w {
            let screen_x = rect.col as usize * CELL_W + dx;
            // In wide mode a cell spans 12 dots, so each stored dot is doubled.
            let (col, sub_x) = if wide {
                ((screen_x / cell_w) * 2, (screen_x % cell_w) / 2)
            } else {
                (screen_x / cell_w, screen_x % cell_w)
            };
            let code = effective_code(ram[row * COLS + col], lowercase_mod);
            if cell_pixel(cfg, rom, code, sub_x, sub_y) {
                bmp.set(dx, dy, true);
            }
        }
    }
    bmp
}

/// How to turn display codes into text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TextEncoding {
    /// Plain ASCII, with the four arrow glyphs kept as arrows and block graphics
    /// rendered as Unicode sextants, whose 2 x 3 bit layout happens to match the
    /// TRS-80's exactly.
    #[default]
    Unicode,
    /// Strict 7-bit ASCII: arrows become `^ v < >` and any block graphic becomes `#`
    /// (or a space when empty). For transports that cannot carry UTF-8.
    Ascii,
}

/// Convert a display code to a character.
///
/// The `5B`–`5F` positions are arrows and an underscore in this character set, not
/// the `[ \ ] ^ _` an ASCII table would suggest — the ROM's own key table agrees,
/// returning `5B` for the up-arrow key.
pub fn code_to_char(code: u8, enc: TextEncoding) -> char {
    // 00–1F share glyphs with 40–5F, the arrows and the underscore included; on a machine
    // whose D6 is regenerated they are unreachable, but a lowercase-modded machine can store
    // them directly.
    let code = if code < 0x20 { code | 0x40 } else { code };
    match code {
        // D7 alone selects graphics; D6 is not decoded, so C0-FF draw the same blocks
        // as 80-BF. On a stock machine `store_mask` clears D6 before anything gets
        // here, but with the lowercase mod fitted the mask is the identity and these
        // codes are storable — and they were reading back as blanks while the pixel
        // paths drew them, which also made Stop::ScreenContains unable to see them.
        0x80..=0xFF => return block_char(code & 0x3F, enc),
        0x5B => {
            return if enc == TextEncoding::Ascii {
                '^'
            } else {
                '↑'
            }
        }
        0x5C => {
            return if enc == TextEncoding::Ascii {
                'v'
            } else {
                '↓'
            }
        }
        0x5D => {
            return if enc == TextEncoding::Ascii {
                '<'
            } else {
                '←'
            }
        }
        0x5E => {
            return if enc == TextEncoding::Ascii {
                '>'
            } else {
                '→'
            }
        }
        0x5F => return '_',
        _ => {}
    }
    match code {
        0x20..=0x5A => code as char,
        0x60 => {
            if enc == TextEncoding::Ascii {
                '#'
            } else {
                '£'
            }
        }
        0x61..=0x7A => code as char,
        0x7B => '{',
        0x7C => '|',
        0x7D => '}',
        0x7E => {
            if enc == TextEncoding::Ascii {
                '~'
            } else {
                '¥'
            }
        }
        0x7F => {
            if enc == TextEncoding::Ascii {
                '#'
            } else {
                '▒'
            }
        }
        _ => ' ',
    }
}

/// Map a 6-bit block-graphics pattern to a character.
///
/// Unicode's "Symbols for Legacy Computing" sextants use precisely the TRS-80's bit
/// order — bit 0 top-left through bit 5 bottom-right — so the mapping is a direct
/// index, with the four patterns that already had characters (empty, full, left half,
/// right half) skipped in the block and substituted here.
fn block_char(mask: u8, enc: TextEncoding) -> char {
    if enc == TextEncoding::Ascii {
        return if mask == 0 { ' ' } else { '#' };
    }
    match mask {
        0 => ' ',
        21 => '▌',
        42 => '▐',
        63 => '█',
        m => {
            let skips = (m > 21) as u32 + (m > 42) as u32;
            char::from_u32(0x1FB00 + m as u32 - 1 - skips).unwrap_or('?')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generator of the wrong size says which one and how big it was. The constructors gave
    /// only `None`, so each caller made up a message: the agent's named no size, and the
    /// phones' blamed a build with no generator at all.
    #[test]
    fn a_wrong_sized_generator_says_which_and_how_big() {
        let roms = |charset: usize, alt: Option<usize>| Roms {
            system: vec![0; crate::roms::SYSTEM_ROM_LEN],
            charset: vec![0; charset],
            charset_alt: alt.map(|n| vec![0; n]),
        };
        assert_eq!(
            CharGen::new(&roms(10, None)),
            Err(crate::config::ConfigError::CharRomSize(10))
        );
        assert_eq!(
            CharGen::new(&roms(1024, Some(10))),
            Err(crate::config::ConfigError::AltCharRomSize(10))
        );
        assert!(CharGen::new(&roms(1024, Some(1024))).is_ok());
        assert_eq!(
            CharRom::new(&[0; 3]),
            Err(crate::config::ConfigError::CharRomSize(3))
        );
    }

    /// `1B`-`1F` are the arrows and the underscore on a lowercase-modded machine, as `5B`-`5F`
    /// are. The fold to `40`-`5F` came after the arrows were matched, so they read as spaces.
    #[test]
    fn the_low_codes_read_as_the_arrows_they_draw() {
        assert_eq!(code_to_char(0x1B, TextEncoding::Unicode), '↑');
        assert_eq!(code_to_char(0x1E, TextEncoding::Ascii), '>');
        assert_eq!(code_to_char(0x1F, TextEncoding::Unicode), '_');
        assert_eq!(code_to_char(0x01, TextEncoding::Unicode), 'A');
    }

    /// Both constructors take raw `i32`s straight off the wire — `RegionSpec::Cells`
    /// and `RegionSpec::Px` in the agent's request types hand them over unchecked — and
    /// both used to add before they clamped. `i32::MAX + 1` is a panic in a debug build
    /// and a wrapped negative in a release one, where it reads as an empty rectangle
    /// rather than the whole screen the caller asked for.
    #[test]
    fn a_rectangle_that_overflows_i32_clamps_instead_of_wrapping() {
        assert_eq!(
            CellRect::new(1, 1, i32::MAX, i32::MAX),
            CellRect::new(1, 1, COLS as i32, ROWS as i32),
            "an absurdly wide rectangle clamps to the screen edge"
        );
        assert_eq!(
            CellRect::new(i32::MAX, i32::MAX, 1, 1),
            None,
            "and one starting past the edge is nothing at all"
        );
        assert_eq!(
            CellRect::from_pixels(1, 1, i32::MAX, i32::MAX),
            CellRect::new(0, 0, COLS as i32, ROWS as i32)
        );
        assert_eq!(CellRect::from_pixels(i32::MIN, i32::MIN, 1, 1), None);
        // The ordinary cases are unchanged.
        assert_eq!(CellRect::new(-5, -5, 10, 10), CellRect::new(0, 0, 5, 5));
    }

    fn rom() -> CharRom {
        CharRom::new(include_bytes!("../../../roms/char/character_set_16.bin")).unwrap()
    }

    fn gen() -> CharGen {
        CharGen::single(rom())
    }

    #[test]
    fn d6_is_regenerated_by_a_nor_of_d5_and_d7() {
        // Letters survive the round trip even though the bit was never stored.
        assert_eq!(store_mask(0x41, false), 0x01);
        assert_eq!(effective_code(0x01, false), 0x41);
        // Punctuation and digits have D5 set, so D6 stays clear.
        assert_eq!(effective_code(store_mask(0x20, false), false), 0x20);
        assert_eq!(effective_code(store_mask(0x30, false), false), 0x30);
        // Lowercase folds onto punctuation on a stock machine.
        assert_eq!(effective_code(store_mask(0x61, false), false), 0x21);
        // Graphics have D7 set, so D6 stays clear and they stay in 80–BF.
        assert_eq!(effective_code(store_mask(0xC1, false), false), 0x81);
        assert_eq!(effective_code(store_mask(0xBF, false), false), 0xBF);
        // With the lowercase mod every bit is stored and nothing is regenerated.
        assert_eq!(store_mask(0x61, true), 0x61);
        assert_eq!(effective_code(0x61, true), 0x61);
    }

    #[test]
    fn every_stock_text_code_lands_in_the_64_glyph_set() {
        for stored in 0u8..=0xFF {
            let code = effective_code(store_mask(stored, false), false);
            if code & 0x80 == 0 {
                assert!(
                    (0x20..=0x5F).contains(&code),
                    "stored {stored:#04X} displayed as {code:#04X}, outside the stock glyph set"
                );
            }
        }
    }

    #[test]
    fn character_rom_bit_order_puts_bit_4_on_the_left() {
        let rom = rom();
        // 'J' hangs on the right until its hook, which only reads correctly one way.
        let j: Vec<String> = (0..GLYPH_H)
            .map(|r| {
                (0..GLYPH_W)
                    .map(|x| {
                        if CharRom::pixel(rom.row(0x4A, r), x) {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            j,
            ["....#", "....#", "....#", "....#", "....#", "#...#", ".###.", "....."]
        );
    }

    #[test]
    fn control_code_glyphs_duplicate_the_uppercase_ones() {
        let rom = rom();
        for code in 0x00u8..0x20 {
            for r in 0..GLYPH_H {
                assert_eq!(
                    rom.row(code, r),
                    rom.row(code | 0x40, r),
                    "code {code:#04X}"
                );
            }
        }
    }

    #[test]
    fn text_renders_at_six_by_twelve_with_the_glyph_top_aligned() {
        let mut v = Video::new(VideoConfig::default(), false);
        v.write(0, 0x41, 0); // 'A'
        let bmp = v.render(&gen(), CellRect::new(0, 0, 1, 1).unwrap());
        assert_eq!((bmp.w, bmp.h), (CELL_W, CELL_H));
        assert_eq!(
            bmp.to_ascii('#', '.'),
            "..#...\n\
             .#.#..\n\
             #...#.\n\
             #...#.\n\
             #####.\n\
             #...#.\n\
             #...#.\n\
             ......\n\
             ......\n\
             ......\n\
             ......\n\
             ......\n"
        );
    }

    #[test]
    fn block_graphics_split_the_cell_into_two_by_three() {
        let mut v = Video::new(VideoConfig::default(), false);
        v.write(0, 0x80 | 0x01, 0); // top-left sub-block only
        let bmp = v.render(&gen(), CellRect::new(0, 0, 1, 1).unwrap());
        for y in 0..CELL_H {
            for x in 0..CELL_W {
                assert_eq!(bmp.get(x, y), x < 3 && y < 4, "pixel {x},{y}");
            }
        }
        // A solid cell fills all 72 dots.
        v.write(0, 0xBF, 0);
        let bmp = v.render(&gen(), CellRect::new(0, 0, 1, 1).unwrap());
        assert!((0..CELL_H).all(|y| (0..CELL_W).all(|x| bmp.get(x, y))));
    }

    #[test]
    fn point_matches_the_roms_own_set_reset_addressing() {
        let mut v = Video::new(VideoConfig::default(), false);
        // The ROM computes addr = 3C00 + (y/3)*64 + x/2, bit = 1 << (2*(y%3) + x%2).
        for (x, y) in [(0usize, 0usize), (1, 2), (127, 47), (64, 25)] {
            let mut fresh = Video::new(VideoConfig::default(), false);
            let off = (y / 3) * COLS + x / 2;
            let bit = 1u8 << ((y % 3) * 2 + (x % 2));
            fresh.write(off, 0x80 | bit, 0);
            assert!(fresh.point(x, y), "SET({x},{y}) should read back set");
            assert!(!fresh.point(x, (y + 1) % GFX_H) || (y + 1) % GFX_H == y);
        }
        assert!(!v.point(0, 0));
        v.write(0, 0x41, 0); // text, not graphics
        assert!(!v.point(0, 0), "a letter must not read as a lit pixel");
    }

    #[test]
    fn wide_mode_shows_only_even_cells_doubled() {
        let mut v = Video::new(VideoConfig::default(), false);
        v.write(0, 0xBF, 0); // solid block in cell 0
        v.write(1, 0x80, 0); // blank block in cell 1
        v.wide = true;
        let bmp = v.render(&gen(), CellRect::new(0, 0, 2, 1).unwrap());
        // Cell 0 is stretched across both cells' worth of dots; cell 1 is not shown.
        assert!(
            (0..CELL_W * 2).all(|x| bmp.get(x, 0)),
            "{}",
            bmp.to_ascii('#', '.')
        );
    }

    #[test]
    fn the_second_generator_supplies_the_glyphs_when_it_is_selected() {
        // Generator B is a stand-in font whose every glyph is a solid 5 x 8 block, so
        // "which ROM was read" is visible in the bitmap rather than inferred.
        let solid = CharRom::new(&[0xFF; 1024]).unwrap();
        let two = CharGen {
            a: rom(),
            b: Some(solid),
        };
        assert!(two.has_alt());

        let mut v = Video::new(VideoConfig::default(), false);
        v.write(0, 0x41, 0); // 'A'
        let rect = CellRect::new(0, 0, 1, 1).unwrap();

        let a = v.render(&two, rect);
        assert_eq!(a.to_ascii('#', '.').lines().next().unwrap(), "..#...");

        v.alt_charset = true;
        let b = v.render(&two, rect);
        for y in 0..GLYPH_H {
            for x in 0..GLYPH_W {
                assert!(b.get(x, y), "dot {x},{y} should come from generator B");
            }
        }
        // The sixth column and the four lines below the glyph are still cell gap.
        assert!(!b.get(GLYPH_W, 0));
        assert!(!b.get(0, GLYPH_H));

        // Block graphics bypass the generator entirely, so they are identical either
        // way — the video board synthesises them from the stored bits.
        v.write(0, 0xBF, 0);
        v.alt_charset = false;
        let blocks_a = v.render(&two, rect);
        v.alt_charset = true;
        assert_eq!(
            blocks_a.to_ascii('#', '.'),
            v.render(&two, rect).to_ascii('#', '.')
        );
    }

    #[test]
    fn a_missing_second_generator_falls_back_to_the_first() {
        // An empty socket: nothing drives the dot output, and the board shows A.
        let one = gen();
        assert!(!one.has_alt());
        assert_eq!(one.select(true), one.select(false));
    }

    #[test]
    fn sextants_match_the_trs80_bit_layout() {
        assert_eq!(block_char(0, TextEncoding::Unicode), ' ');
        assert_eq!(block_char(63, TextEncoding::Unicode), '█');
        assert_eq!(block_char(21, TextEncoding::Unicode), '▌'); // both left cells
        assert_eq!(block_char(42, TextEncoding::Unicode), '▐'); // both right cells
        assert_eq!(block_char(1, TextEncoding::Unicode), '\u{1FB00}');
        assert_eq!(block_char(62, TextEncoding::Unicode), '\u{1FB3B}');
        // Every pattern maps to a distinct character.
        let mut seen = alloc::collections::BTreeSet::new();
        for m in 0..64u8 {
            assert!(seen.insert(block_char(m, TextEncoding::Unicode)), "dup {m}");
        }
    }

    /// The video board decodes D7 to select graphics and ignores D6 entirely, which is
    /// why `cell_pixel`, `render_blocks` and `point` all test `code & 0x80` alone. The
    /// text view used to stop at `BF` and return a blank for the rest, so on a machine
    /// with the lowercase mod — where `store_mask` no longer clears D6 — half the
    /// graphics were drawn as pixels but read back as spaces.
    #[test]
    fn d6_is_not_decoded_so_c0_ff_are_the_same_blocks_as_80_bf() {
        for code in 0xC0..=0xFFu8 {
            assert_eq!(
                code_to_char(code, TextEncoding::Unicode),
                code_to_char(code & 0xBF, TextEncoding::Unicode),
                "{code:02X} should draw as {:02X}",
                code & 0xBF
            );
            // C0 itself is all six cells off, which really is a space.
            if code & 0x3F != 0 {
                assert_ne!(code_to_char(code, TextEncoding::Unicode), ' ', "{code:02X}");
            }
        }

        // End to end on a lowercase-modded machine: what is stored is what is read.
        let mut v = Video::new(VideoConfig::default(), true);
        for (i, code) in [0x81u8, 0xC1, 0xBF, 0xFF].iter().enumerate() {
            v.write(i, *code, 0);
        }
        assert_eq!(v.display_code(1, 0), 0xC1, "D6 must survive the store");
        let row: alloc::string::String = (0..4)
            .map(|c| code_to_char(v.display_code(c, 0), TextEncoding::Unicode))
            .collect();
        assert!(!row.contains(' '), "text view lost a glyph: {row:?}");
    }

    #[test]
    fn arrows_are_arrows_not_brackets() {
        assert_eq!(code_to_char(0x5B, TextEncoding::Unicode), '↑');
        assert_eq!(code_to_char(0x5F, TextEncoding::Unicode), '_');
        assert_eq!(code_to_char(0x41, TextEncoding::Unicode), 'A');
        assert_eq!(code_to_char(0x01, TextEncoding::Unicode), 'A');
    }

    #[test]
    fn rects_clamp_and_centre() {
        assert_eq!(
            CellRect::new(-5, -5, 10, 10).unwrap(),
            CellRect {
                col: 0,
                row: 0,
                w: 5,
                h: 5
            }
        );
        assert!(CellRect::new(70, 0, 4, 4).is_none());
        // A box near the edge slides inward rather than shrinking.
        assert_eq!(
            CellRect::around(1, 1, 20, 5),
            CellRect {
                col: 0,
                row: 0,
                w: 20,
                h: 5
            }
        );
        assert_eq!(
            CellRect::around(63, 15, 20, 5),
            CellRect {
                col: 44,
                row: 11,
                w: 20,
                h: 5
            }
        );
        assert_eq!(
            CellRect::from_pixels(7, 13, 1, 1).unwrap(),
            CellRect {
                col: 1,
                row: 1,
                w: 1,
                h: 1
            }
        );
    }

    #[test]
    fn version_and_row_hashes_only_move_on_real_changes() {
        let mut v = Video::new(VideoConfig::default(), false);
        let before = v.version();
        let hashes = *v.row_hashes();
        v.write(0, 0x00, 100);
        assert_eq!(v.version(), before, "writing the same byte is not a change");
        assert_eq!(v.last_write_cycle, 100, "but it is still a write");
        v.write(COLS * 3, 0x41, 200);
        assert!(v.version() > before);
        assert_eq!(v.changed_rows(&hashes), 1 << 3);
    }
}

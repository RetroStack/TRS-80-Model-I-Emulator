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
    CharRom::new(include_bytes!("../../../../roms/char/character_set_16.bin")).unwrap()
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

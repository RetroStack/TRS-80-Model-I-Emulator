# trs80-icon

The application's icon: a TRS-80 Model I as it sat on a desk, drawn once and painted at any
size.

The monitor shows the Level II prompt, `READY` with `>` and the cursor on the line under it,
in the machine's own glyphs. They are read through `trs80_core::video::cell_pixel`, the
function the emulated screen is drawn with. The cursor is `_`, because that is what the ROM
writes (`LD (HL),5FH` at `048D`). In front of the monitor is the keyboard unit: a silver-grey
plate on a charcoal base, carrying the machine's 53 keys in its five rows.

The drawing is data rather than pixels: rounded rectangles on a square 1024 units a side,
gathered into layers of one colour each. `Image` paints it into pixels at any size. Anything
that wants vector paths writes them from the same list, so a pixel icon and a vector one
cannot drift apart.

## Using it

```rust
use trs80_icon::{picture, Image, TILE};

let mut image = Image::new(256);
image.fill(TILE);
image.paint(&picture(), 0.0, 0.0, 256.0);
let rgb = image.rgb().expect("the tile covers every pixel");
assert_eq!(rgb.len(), 256 * 256 * 3);
```

## What is in it

| | |
|---|---|
| `picture` | the icon in colour, bottom layer first |
| `silhouette` | the icon in one colour, for anything that tints a shape of its own: the monitor with its screen cut out, the text, and the keyboard with its keys cut out |
| `Layer` / `Outline` / `Fill` | one colour's worth of rounded rectangles, and whether they combine as a union or cut holes in each other |
| `GRID` | the side of the square the drawing is laid out on, in units |
| `TILE`, `CASE`, `KEY`, `TUBE`, `PHOSPHOR`, `INK` | the colours |
| `Image` | the rasteriser: `new`, `fill`, `paint` at any position and size, and the result as straight `rgba`, or as `rgb` once every pixel is covered |

The square is the whole visible tile. The machine stays inside a circle 66/72 of its side
across, which is what the most cautious icon mask leaves standing, so it can sit on a rounded
square, a squircle or a disc and lose nothing.

`Image` samples each pixel sixteen times, a layer at a time, so two outlines of one layer that
meet inside a pixel leave no seam. A pixel nothing covered comes back as four zero bytes,
colour included, because some readers take the bytes as premultiplied. The arithmetic is `+`,
`-`, `*`, `/` and rounding, with no square roots or trigonometry, so a drawing paints to the
same bytes on every machine and its output can be compared exactly.

## How it is checked

```sh
cargo test -p trs80-icon --release
```

Against the machine, not against a picture of it. One test boots a 16K machine with the
embedded ROMs, answers MEM SIZE and waits for READY. It then checks that video RAM holds the
codes the icon draws, and that every dot the screen lights for them is a dot in the icon, and
no other. The rest pin the layout: the machine stays inside the mask's circle, the screen sits
in the monitor with the text clear of its corners, the 53 keys lie on the plate without
touching, no corner is rounder than its rectangle allows, and the silhouette is open at the
screen, the keys and the gap above the keyboard. The rasteriser's own tests cover hard edges on
whole pixels, joins inside a pixel, even-odd holes, partial coverage in the layer's own colour,
and `rgb` refusing an image with anything left uncovered.

## Where it sits

Depends on `trs80-core` alone, for the character generator and the cell renderer. It links
nothing, so it builds anywhere the emulator does. Used by `trs80-gui`, which paints it for the
window's icon, and by both phone bridges' tests, which write the app icons from it.

Part of [TRS-80 Model I](../../README.md).

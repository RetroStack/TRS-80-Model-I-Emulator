//! The app icon is the drawing every platform's icon is painted from, at the size the App
//! Store asks for.
//!
//! `crates/trs80-icon` holds the drawing: a Model I on a desk, at the READY prompt. The one
//! image in `AppIcon.appiconset` is that drawing on its tile, 1024 pixels square, and this test
//! fails when the file holds anything else. To change the icon, change the drawing and rewrite
//! it:
//!
//! ```sh
//! TRS80_WRITE_ICONS=1 cargo test --test app_icon
//! ```
//!
//! The image is the whole tile, opaque, with no alpha channel: the App Store refuses an icon
//! that has one, and iOS rounds the corners itself. The machine keeps to a circle well inside
//! the square, so whatever iOS cuts away is tile.

use std::fs;
use std::path::PathBuf;

use trs80_icon::{picture, Image, Rgb, CASE, KEY, TILE};
use trs80_ios::keys::PALETTE;

const SIDE: u32 = 1024;

fn icon_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../TRS80/Assets.xcassets/AppIcon.appiconset/icon-1024.png")
}

/// The drawing on its tile, as RGB.
fn drawn() -> Vec<u8> {
    let mut image = Image::new(SIDE);
    image.fill(TILE);
    image.paint(&picture(), 0.0, 0.0, SIDE as f32);
    image.rgb().expect("the tile covers every pixel")
}

#[test]
fn the_app_icon_is_the_drawing() {
    let want = drawn();
    if std::env::var_os("TRS80_WRITE_ICONS").is_some() {
        let png = trs80_agent::encode::png_rgb(SIDE, SIDE, &want).unwrap();
        fs::write(icon_path(), png).unwrap();
        return;
    }

    let mut decoder = png::Decoder::new(std::io::BufReader::new(
        fs::File::open(icon_path()).unwrap(),
    ));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().unwrap();
    let info = reader.info();
    assert_eq!((info.width, info.height), (SIDE, SIDE));
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight),
        "the App Store refuses an icon with an alpha channel"
    );
    let mut got = vec![
        0;
        reader
            .output_buffer_size()
            .expect("an icon that fits in memory")
    ];
    reader.next_frame(&mut got).unwrap();
    let differ = got
        .chunks(3)
        .zip(want.chunks(3))
        .filter(|(g, w)| g != w)
        .count();
    assert!(
        differ == 0,
        "{differ} pixels of icon-1024.png are not the drawing. \
         TRS80_WRITE_ICONS=1 cargo test --test app_icon rewrites it."
    );
}

/// The icon's machine is the drawn keyboard's: the same case and the same keys.
#[test]
fn the_icon_is_coloured_as_the_keyboard() {
    let argb = |c: Rgb| 0xFF00_0000 | u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2);
    assert_eq!(argb(CASE), PALETTE.case);
    assert_eq!(argb(KEY), PALETTE.cap);
}

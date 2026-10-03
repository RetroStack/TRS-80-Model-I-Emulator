//! The launcher icon is the drawing every platform's icon is painted from, written out as
//! vector drawables.
//!
//! `crates/trs80-icon` holds the drawing: a Model I on a desk, at the READY prompt. The two
//! drawables under `app/src/main/res/drawable` are that drawing in Android's vector format,
//! and this test fails when either is anything else. To change the icon, change the drawing
//! and rewrite them:
//!
//! ```sh
//! TRS80_WRITE_ICONS=1 cargo test --test launcher_icon
//! ```
//!
//! An adaptive icon's layers are 108 dp square, and a launcher shows the middle 72 dp through
//! its mask. The drawing's square is the visible tile, so it is laid on those 72 dp: the
//! viewport is half as big again as the drawing's grid, with the drawing a quarter of the grid
//! in from each edge.

use std::fs;
use std::path::{Path, PathBuf};

use trs80_android::keys::PALETTE;
use trs80_icon::{picture, silhouette, Fill, Layer, Outline, Rgb, CASE, GRID, KEY, TILE};

/// The layer's side in viewport units: 108 dp, where the drawing's grid is the 72 dp that show.
const VIEWPORT: i32 = GRID * 108 / 72;
/// How far in the drawing starts, on both axes.
const INSET: i32 = (VIEWPORT - GRID) / 2;
/// Path data this long draws lint's warning that it is slow to draw, which for an icon, drawn
/// once into a cache, does not matter.
const LONG_PATH: usize = 800;

/// What each file says about itself, a line at a time.
const FOREGROUND: &[&str] = &[
    "The launcher icon: a TRS-80 Model I on a desk, at the READY prompt.",
    "",
    "Written by rust/tests/launcher_icon.rs from the drawing in crates/trs80-icon, which every",
    "platform's icon is painted from. Do not edit it by hand: change the drawing, then run",
    "TRS80_WRITE_ICONS=1 cargo test in android/rust.",
];
const MONOCHROME: &[&str] = &[
    "The launcher icon in one colour, for a launcher that tints icons to its theme: the",
    "monitor with its screen cut out, the text, and the keyboard with its keys cut out.",
    "",
    "Written by rust/tests/launcher_icon.rs from the drawing in crates/trs80-icon. Do not edit",
    "it by hand: change the drawing, then run TRS80_WRITE_ICONS=1 cargo test in android/rust.",
];

fn res(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../app/src/main/res")
        .join(name)
}

#[test]
fn the_launcher_icon_is_the_drawing() {
    for (name, layers, about) in [
        ("drawable/ic_launcher_foreground.xml", picture(), FOREGROUND),
        (
            "drawable/ic_launcher_monochrome.xml",
            silhouette(),
            MONOCHROME,
        ),
    ] {
        let want = vector(&layers, about);
        let path = res(name);
        if std::env::var_os("TRS80_WRITE_ICONS").is_some() {
            fs::write(&path, &want).unwrap();
            continue;
        }
        let got = fs::read_to_string(&path).unwrap_or_default();
        let first_difference = got
            .lines()
            .zip(want.lines())
            .position(|(g, w)| g != w)
            .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
        assert!(
            got == want,
            "{name} is not the drawing, from line {}. \
             TRS80_WRITE_ICONS=1 cargo test --test launcher_icon rewrites it.",
            first_difference + 1
        );
    }
}

/// Both launcher icons are built from the two drawables and the tile's colour.
#[test]
fn both_launcher_icons_are_built_from_the_drawing() {
    for name in ["ic_launcher.xml", "ic_launcher_round.xml"] {
        let xml = fs::read_to_string(res(&format!("mipmap-anydpi-v26/{name}"))).unwrap();
        for layer in [
            r#"<background android:drawable="@color/ic_launcher_background" />"#,
            r#"<foreground android:drawable="@drawable/ic_launcher_foreground" />"#,
            r#"<monochrome android:drawable="@drawable/ic_launcher_monochrome" />"#,
        ] {
            assert!(xml.contains(layer), "{name} has no {layer}");
        }
    }
}

/// The icon's machine is the drawn keyboard's, case and keys, on the tile the launcher fills
/// the layer behind it with.
#[test]
fn the_icon_is_coloured_as_the_keyboard_and_the_tile() {
    let argb = |c: Rgb| 0xFF00_0000 | u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2);
    assert_eq!(argb(CASE), PALETTE.case);
    assert_eq!(argb(KEY), PALETTE.cap);

    let colors = fs::read_to_string(res("values/colors.xml")).unwrap();
    let tile = format!(
        r#"<color name="ic_launcher_background">{}</color>"#,
        hex(TILE)
    );
    assert!(
        colors.contains(&tile),
        "the background is not {}",
        hex(TILE)
    );
}

/// The layers as a vector drawable, a path a layer, under a comment saying what it is.
fn vector(layers: &[Layer], about: &[&str]) -> String {
    let paths: Vec<(String, &Layer)> = layers.iter().map(|l| (path_data(&l.outlines), l)).collect();
    let long = paths.iter().any(|(data, _)| data.len() >= LONG_PATH);

    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!--\n");
    for line in about {
        // A double hyphen inside a comment is not XML, and the file would not build.
        assert!(!line.contains("--"), "{line}");
        xml += &if line.is_empty() {
            "\n".into()
        } else {
            format!("    {line}\n")
        };
    }
    xml += "-->\n";
    xml += "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n";
    if long {
        xml += "    xmlns:tools=\"http://schemas.android.com/tools\"\n";
    }
    xml += &format!(
        "    android:width=\"108dp\"\n    android:height=\"108dp\"\n    \
         android:viewportWidth=\"{VIEWPORT}\"\n    android:viewportHeight=\"{VIEWPORT}\">\n"
    );
    xml += &format!(
        "    <group\n        android:translateX=\"{INSET}\"\n        android:translateY=\"{INSET}\">\n"
    );
    for (data, layer) in &paths {
        xml += "        <path\n";
        if data.len() >= LONG_PATH {
            xml += "            tools:ignore=\"VectorPath\"\n";
        }
        xml += &format!("            android:fillColor=\"{}\"\n", hex(layer.colour));
        if layer.fill == Fill::EvenOdd {
            xml += "            android:fillType=\"evenOdd\"\n";
        }
        xml += &format!("            android:pathData=\"{data}\" />\n");
    }
    xml + "    </group>\n</vector>\n"
}

fn path_data(outlines: &[Outline]) -> String {
    outlines.iter().map(outline).collect::<Vec<_>>().join(" ")
}

/// One outline as a closed subpath, clockwise, with an arc for each rounded corner.
fn outline(o: &Outline) -> String {
    let (x, y, w, h) = (o.x, o.y, o.w, o.h);
    if o.radii == [0; 4] {
        return format!("M{x},{y}h{w}v{h}h-{w}z");
    }
    let [tl, tr, br, bl] = o.radii;
    let (right, bottom) = (x + w, y + h);
    let arc = |r: i32, to_x: i32, to_y: i32| {
        if r == 0 {
            String::new()
        } else {
            format!("A{r},{r} 0 0 1 {to_x},{to_y}")
        }
    };
    format!(
        "M{},{y}H{}{}V{}{}H{}{}V{}{}z",
        x + tl,
        right - tr,
        arc(tr, right, y + tr),
        bottom - br,
        arc(br, right - br, bottom),
        x + bl,
        arc(bl, x, bottom - bl),
        y + tl,
        arc(tl, x + tl, y),
    )
}

fn hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

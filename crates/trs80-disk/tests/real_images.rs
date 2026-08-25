//! Read real disk images, if any are to hand.
//!
//! TRSDOS, NEWDOS and LDOS images are not redistributable, so they cannot live in the
//! repository. Point `TRS80_TEST_DISKS` at a directory of them and this runs; leave it
//! unset and it skips, which is what CI does.
//!
//! ```sh
//! TRS80_TEST_DISKS=~/disks cargo test -p trs80-disk --test real_images -- --nocapture
//! ```
//!
//! The point is not that a particular disk works. It is that images written by other
//! people's tools, years ago, parse into tracks whose CRCs check out — which no amount
//! of round-tripping this crate's own output can establish.

use trs80_disk::{dmk, jv1, jv3, Density, DiskImage, ImageError};

fn parse_any(bytes: &[u8]) -> Result<(&'static str, DiskImage), ImageError> {
    if dmk::plausible(bytes) {
        return dmk::parse(bytes).map(|i| ("dmk", i));
    }
    if jv3::plausible(bytes) {
        return jv3::parse(bytes).map(|i| ("jv3", i));
    }
    if jv1::plausible(bytes) {
        return jv1::parse(bytes).map(|i| ("jv1", i));
    }
    Err(ImageError::BadHeader)
}

#[test]
fn real_images_parse_and_their_crcs_check_out() {
    let Ok(dir) = std::env::var("TRS80_TEST_DISKS") else {
        eprintln!("TRS80_TEST_DISKS not set; skipping");
        return;
    };
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("readable directory") {
        let path = entry.expect("entry").path();
        if !path.is_file() {
            continue;
        }
        let bytes = std::fs::read(&path).expect("readable file");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (format, image) = match parse_any(&bytes) {
            Ok(v) => v,
            Err(e) => panic!("{name}: {e}"),
        };
        seen += 1;

        let mut sectors = 0;
        let mut bad_id = 0;
        let mut bad_data = 0;
        let mut densities = (0, 0);
        for t in 0..image.tracks() {
            for s in 0..image.sides() {
                let Some(track) = image.track(t, s) else {
                    continue;
                };
                for i in 0..track.idams.len() {
                    let Some(f) = track.sector_at(i) else {
                        continue;
                    };
                    sectors += 1;
                    match f.density {
                        Density::Single => densities.0 += 1,
                        Density::Double => densities.1 += 1,
                    }
                    if f.id_crc_error {
                        bad_id += 1;
                    } else if track.data_crc_error(&f) {
                        bad_data += 1;
                    }
                    // Every sector the ID field describes must actually be there.
                    if !f.id_crc_error {
                        assert!(
                            track.read_sector_data(&f).is_some(),
                            "{name}: track {t} side {s} sector {} has no data field",
                            f.id.sector
                        );
                    }
                }
            }
        }

        eprintln!(
            "{name}: {format}, {} tracks, {} sides, {sectors} sectors \
             ({} FM, {} MFM), {bad_id} bad ID CRCs, {bad_data} bad data CRCs",
            image.tracks(),
            image.sides(),
            densities.0,
            densities.1
        );

        assert!(sectors > 0, "{name}: no sectors found");
        // A working system disk should be clean. A deliberately protected one need not
        // be, so this is a ceiling rather than a demand for zero.
        assert!(
            bad_id * 20 < sectors,
            "{name}: {bad_id} of {sectors} ID fields failed their CRC — that is a \
             decoder fault, not a disk with a few bad sectors"
        );

        // And whatever came in must survive a round trip through its own container.
        let again = match format {
            "dmk" => dmk::parse(&dmk::write(&image).expect("re-write")),
            "jv3" => jv3::parse(&jv3::write(&image).expect("re-write")),
            _ => jv1::parse(&jv1::write(&image).expect("re-write")),
        }
        .expect("re-parse");
        assert_eq!(again.tracks(), image.tracks(), "{name}: track count changed");
        assert_eq!(again.sides(), image.sides(), "{name}: side count changed");
    }
    assert!(seen > 0, "no images found in {dir}");
}

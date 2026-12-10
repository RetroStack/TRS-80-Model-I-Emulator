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

use trs80_disk::detect;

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
        let (format, image) = match detect::parse(&bytes) {
            Ok(v) => v,
            Err(e) => panic!("{name}: {e}"),
        };
        seen += 1;

        let c = image.counts();
        let (sectors, bad_id, bad_data) = (c.sectors, c.bad_id, c.bad_data);
        let densities = (c.fm, c.mfm);
        for (t, s, track, f) in image.sectors() {
            // Every sector the ID field describes must actually be there.
            if !f.id_crc_error {
                assert!(
                    track.read_sector_data(&f).is_some(),
                    "{name}: track {t} side {s} sector {} has no data field",
                    f.id.sector
                );
            }
        }

        eprintln!(
            "{name}: {}, {} tracks, {} sides, {sectors} sectors \
             ({} FM, {} MFM), {bad_id} bad ID CRCs, {bad_data} bad data CRCs",
            format.name(),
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
        let again = format
            .parse(&format.write(&image).expect("re-write"))
            .expect("re-parse");
        assert_eq!(
            again.tracks(),
            image.tracks(),
            "{name}: track count changed"
        );
        assert_eq!(again.sides(), image.sides(), "{name}: side count changed");
    }
    assert!(seen > 0, "no images found in {dir}");
}

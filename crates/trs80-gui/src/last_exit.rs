//! What went wrong when the window last closed, said when it next opens.
//!
//! The way out is where disks are written back, settings saved and a recording found still
//! armed, and every failure there went to stderr, which a window launched from an icon has
//! nowhere to show. Lost disk writes left no trace. So the lines are also kept in the user's
//! own folder, and the next start says them once.

use crate::App;

/// The file the way out writes, in [`trs80_host::files::user_dir`].
pub(crate) const LAST_EXIT: &str = "last-exit.txt";

/// What a record becomes once it has been said, so it is said once and can still be read.
const SEEN: &str = "last-exit-seen.txt";

/// `secs` since 1970 as a UTC date and time, to the minute. Howard Hinnant's civil-from-days,
/// since nothing else here needs a calendar.
fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let (hour, minute) = ((secs % 86_400) / 3_600, (secs % 3_600) / 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

impl App {
    /// Keep what went wrong on the way out for the next start. Best effort: failing to keep
    /// it is said on stderr and is never a reason not to close.
    pub(crate) fn keep_last_exit(&self, wrong: &[String]) {
        let Some(path) = &self.last_exit else {
            return;
        };
        if wrong.is_empty() {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut text = format!(
            "trs80 {} closed at {} with:\n",
            env!("CARGO_PKG_VERSION"),
            utc(secs)
        );
        for line in wrong {
            text.push_str("- ");
            text.push_str(line);
            text.push('\n');
        }
        let kept = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| trs80_host::files::replace(path, text.as_bytes()));
        if let Err(e) = kept {
            trs80_host::diag::warn(format!(
                "could not keep that for the next start in {}: {e}",
                path.display()
            ));
        }
    }

    /// Say once what went wrong when the window last closed. The record is then set aside as
    /// `last-exit-seen.txt`, so it is said once and stays readable.
    pub(crate) fn recall_last_exit(&mut self) {
        let Some(path) = self.last_exit.clone() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let seen = path.with_file_name(SEEN);
        let set_aside = std::fs::rename(&path, &seen).is_ok();
        if !set_aside {
            // Gone, rather than said at every start.
            let _ = std::fs::remove_file(&path);
        }
        let lines: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("- ")).collect();
        let Some(first) = lines.first() else {
            return;
        };
        let more = match lines.len() {
            1 => String::new(),
            n => format!(", and {} more", n - 1),
        };
        let whole = if set_aside {
            format!(" (all of it in {})", seen.display())
        } else {
            String::new()
        };
        self.fail(format!("when the window last closed: {first}{more}{whole}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;
    use trs80_host::Speed;

    /// The calendar is right at the edges that catch a civil-from-days slip: the epoch, a
    /// leap day, and the turn of a century that is not a leap year.
    #[test]
    fn the_time_is_written_as_a_date() {
        assert_eq!(utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(utc(4_107_542_400 + 3_660), "2100-03-01 01:01 UTC");
    }

    /// A disk left written to and unsaved is kept on the way out and said once at the next
    /// start. It went to stderr only, which a window opened from an icon never shows.
    #[test]
    fn what_went_wrong_on_the_way_out_is_said_at_the_next_start() {
        let dir = testkit::Scratch::new("last-exit");
        let disk = dir.disk("game.dsk");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.last_exit = Some(dir.0.join(LAST_EXIT));
        app.write_back_on_exit = false;
        app.session.with(move |ctx| {
            ctx.disk.insert(&mut ctx.machine, 0, &disk).unwrap();
            let fdc = ctx.machine.hw.fdc.as_mut().unwrap();
            fdc.drives[0].track_mut(0).unwrap().bytes[100] ^= 0xFF;
        });
        for _ in 0..200 {
            let dirty = app.session.view().disk.drives[0]
                .as_ref()
                .is_some_and(|d| d.dirty);
            if dirty {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        eframe::App::on_exit(&mut app, None);
        let kept = std::fs::read_to_string(dir.0.join(LAST_EXIT)).unwrap();
        assert!(kept.contains("drive 0 has unsaved changes"), "{kept}");
        app.session.shutdown();

        let mut next = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        next.last_exit = Some(dir.0.join(LAST_EXIT));
        next.recall_last_exit();
        let said = testkit::said(&next);
        assert!(said.contains("drive 0 has unsaved changes"), "{said}");
        assert!(said.contains(SEEN), "{said}");
        assert!(!dir.0.join(LAST_EXIT).exists(), "said once");
        next.status = None;
        next.recall_last_exit();
        assert!(testkit::said(&next).is_empty(), "and not again");
        next.session.shutdown();
    }
}

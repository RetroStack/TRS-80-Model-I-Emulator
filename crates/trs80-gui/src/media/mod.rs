//! Where a file goes: dropped, opened, picked from the library or the store, into a drive, a deck or
//! memory, and which drive or deck is free for it.

use super::*;

/// Where Open… sends a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Opens {
    /// An assembly source, to edit.
    Assembler,
    /// Everything else: a disk, a tape or a program, or a file the machine names a reason to
    /// refuse.
    Machine,
}

/// Where Open… sends `path`. A source goes to the assembler rather than straight into memory,
/// as Open… in a program with an editor does; the media library's Load still loads one.
pub(crate) fn opens_in(path: &std::path::Path) -> Opens {
    match Media::of_path(path) {
        Media::Program("asm") => Opens::Assembler,
        _ => Opens::Machine,
    }
}

/// The first drive that is both fitted and empty.
///
/// Separate from the machine so the rule itself is testable: `disk_view` reports `None`
/// for a drive that is absent as well as one that is empty, and taking the first `None`
/// therefore put disks in drives that were not on the cable. They appeared to mount, and
/// a later restart reported them as drives that had been removed.
pub(crate) fn first_free_drive(present: &[bool], empty: &[bool]) -> Option<usize> {
    (0..empty.len()).find(|&n| present.get(n).copied().unwrap_or(false) && empty[n])
}

pub(crate) fn first_free_deck(empty: &[bool], has_ei: bool) -> Option<usize> {
    let reachable = if has_ei { 2 } else { 1 };
    (0..reachable.min(empty.len())).find(|&n| empty[n])
}

/// Where the next tape goes. There is always an answer: a full deck is swapped.
///
/// Nothing below this window has ever wanted an eject — `TapeHost::insert` overwrites and
/// `Cassette::insert` rewinds, and the agent's own tape tool has always loaded over a
/// loaded deck. The eject-first rule was an accident of routing through "find an *empty*
/// slot", and it cost a trip to the Storage tab, now the Storage pane, to change a tape.
///
/// Deck 0 when every reachable deck is full, rather than whichever one `37E4` selects: the
/// button's caption has to name the deck the click will use, and a caption that moved with
/// the latch would be read long before it was true.
pub(crate) fn deck_for_tape(empty: &[bool], has_ei: bool) -> usize {
    first_free_deck(empty, has_ei).unwrap_or(0)
}

/// Where the next disk goes: a fitted drive, empty for preference, else the lowest fitted.
///
/// `None` only when nothing is on the cable, which is the one case the window still has to
/// refuse — a disk in a drive that is not there appears to mount and is reported as removed
/// at the next restart.
pub(crate) fn drive_for_disk(present: &[bool], empty: &[bool]) -> Option<usize> {
    first_free_drive(present, empty).or_else(|| (0..present.len()).find(|&n| present[n]))
}

impl App {
    /// Open… : any file the machine reads, chosen in one dialog and sent where it belongs.
    /// There was no Open at all: Browse… in the media window picks a folder, and dropping a
    /// file on the window was mentioned only while one was being dragged over it.
    pub(crate) fn open_any(&mut self) {
        self.open_any_in(None);
    }

    /// Open…, starting in `dir`.
    pub(crate) fn open_any_in(&mut self, dir: Option<&std::path::Path>) {
        let kinds = "disks, tapes, programs and sources";
        if let Some(path) =
            crate::widgets::open_file("Open", kinds, trs80_host::media::EXTENSIONS, dir)
        {
            self.open_path(path);
        }
    }

    /// Send a file where it belongs: a source to the assembler, anything else to the machine,
    /// which says why when it cannot take it.
    pub(crate) fn open_path(&mut self, path: PathBuf) {
        match opens_in(&path) {
            Opens::Assembler => {
                self.show_editor = true;
                self.editor_open_path(path);
            }
            Opens::Machine => self.accept_file(path, false),
        }
    }

    /// Take whatever was dropped on the window.
    ///
    /// Routing is deliberately dull: a disk goes to the first drive that can take it, a
    /// tape to the first empty deck. Anything else is named rather than guessed at —
    /// dropping a `.bas` into a drive would produce a disk that is not a disk, and
    /// finding that out at a blank screen is worse than being told now.
    pub(crate) fn take_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        match dropped.len() {
            0 => {}
            1 => dropped.into_iter().for_each(|p| self.accept_file(p, false)),
            _ => self.take_several(dropped),
        }
    }

    /// Several files dropped at once, summed up in one message that names each of them. Each
    /// file's own message replaced the one before, so only the last result was ever seen, and a
    /// refusal for the first was gone. Each is still in the recent messages.
    pub(crate) fn take_several(&mut self, paths: Vec<std::path::PathBuf>) {
        let mut loaded = Vec::new();
        let mut refused = Vec::new();
        let mut warned = false;
        for path in paths {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.status = None;
            self.accept_file(path, false);
            match self.status.take() {
                Some(s) if s.failed() => refused.push(format!("{name}: {}", s.text)),
                Some(s) => {
                    warned |= s.level == Severity::Warn;
                    loaded.push(name);
                }
                None => loaded.push(name),
            }
        }
        let total = loaded.len() + refused.len();
        if refused.is_empty() {
            let text = format!("{total} files loaded: {}", loaded.join(", "));
            if warned {
                self.warn(format!("{text} (see recent messages)"));
            } else {
                self.say(text);
            }
        } else {
            let mut text = format!(
                "{} of {total} files refused, {}",
                refused.len(),
                refused.join("; ")
            );
            if !loaded.is_empty() {
                text.push_str(&format!("; loaded {}", loaded.join(", ")));
            }
            self.fail(text);
        }
    }

    /// The first drive that is on the cable and empty.
    ///
    /// Not "the first `None` in `disk_view`": that reports `None` for a drive that is
    /// absent as well as one that is empty, so a disk could be put in a drive that is
    /// not fitted — it would appear to mount, and the restart plan would then report it
    /// as a drive that had been removed. The configuration is the only source that can
    /// tell the two apart, and it is the one the disk panel already reads.
    pub(crate) fn free_drive(&self) -> Option<usize> {
        let (present, empty) = self.drive_occupancy();
        first_free_drive(&present, &empty)
    }

    /// Which drives are on the cable, from the configuration, and which are empty, through the
    /// mailbox: the four helpers that choose a drive or a deck each read them their own way.
    pub(crate) fn drive_occupancy(&self) -> (Vec<bool>, Vec<bool>) {
        let present = self
            .session
            .view()
            .config
            .disk()
            .drives
            .map(|d| d.present)
            .to_vec();
        let disk = self.session.with(|c| trs80_host::disk_view(c));
        (present, disk.drives.iter().map(|d| d.is_none()).collect())
    }

    /// Which decks are empty, through the mailbox, and whether there is an Expansion Interface
    /// for the second.
    pub(crate) fn deck_occupancy(&self) -> (Vec<bool>, bool) {
        let has_ei = self.session.view().config.has_ei();
        let cas = self.session.with(|c| trs80_host::cassette_view(c));
        (cas.decks.iter().map(|d| d.is_none()).collect(), has_ei)
    }

    /// The first deck that is empty *and* reachable.
    ///
    /// Deck 1 is selected by bit 0 of the Expansion Interface's latch at `37E4`, so a
    /// machine without one has exactly one deck and a tape in the second is a tape the
    /// machine cannot read. Offering it looked like it worked and did nothing.
    pub(crate) fn free_deck(&self) -> Option<usize> {
        // Through the mailbox, like `free_drive`: the published view is a slice behind by
        // construction, and this now decides insert against swap rather than which of two
        // empty decks to fill. Two clicks a frame apart could otherwise both read "empty".
        let (empty, has_ei) = self.deck_occupancy();
        first_free_deck(&empty, has_ei)
    }

    /// The deck the next tape will go in, free or not.
    pub(crate) fn tape_deck(&self) -> usize {
        let (empty, has_ei) = self.deck_occupancy();
        deck_for_tape(&empty, has_ei)
    }

    /// The drive the next disk will go in, free or not. `None` when none is fitted.
    pub(crate) fn disk_drive(&self) -> Option<usize> {
        let (present, empty) = self.drive_occupancy();
        drive_for_disk(&present, &empty)
    }

    /// Put a file where it belongs, saying why when it cannot go there.
    ///
    /// One router for the three doors that need it — a file dropped on the window, one
    /// picked from the media library, and the library's own status-bar button. `start`
    /// asks for the program to be run once it is in, which only a file that carries an
    /// entry point can honour.
    pub(crate) fn accept_file(&mut self, path: std::path::PathBuf, start: bool) {
        // One guard, here. `load_program` used to be the only path that checked, so an
        // inserted disk would report "press F5 to boot it" on a machine that was not
        // going to run at all.
        // A paused machine can still be given a disk, a tape or a program that is written
        // straight into memory; `load_program` makes the one distinction that matters, for
        // `.bas`. This guard used to refuse everything, which after a breakpoint stop would
        // have made the whole library unusable.
        if start && self.session.view().paused {
            return self.fail("the machine is paused, so it cannot be started — resume it first");
        }
        // A label from the media library rather than a path: resolve it there. The
        // library is the only thing that turns one into a path, and it checks the answer
        // is inside the folder it was told about.
        let path = match self.media_path(&path) {
            Some(p) => p,
            None => path,
        };
        match Media::of_path(&path) {
            Media::Disk => {
                let disk = self.session.with(|c| trs80_host::disk_view(c));
                if !disk.fitted {
                    return self.fail("no floppy controller fitted — see the Machine tab");
                }
                match self.disk_drive() {
                    Some(drive) => {
                        self.insert_disk(drive, path);
                    }
                    // The only case left: nothing on the cable. A full drive is swapped.
                    None => self.fail("no drive is fitted — fit one on the Machine tab"),
                }
            }
            Media::Tape => {
                let has_ei = self.session.view().config.ei.is_some();
                let p = path.clone();
                // One mailbox turn for the whole thing: which deck, what was in it, and
                // whether the motor is running all have to be read at the instant the
                // insert happens, or the message describes a machine that has moved on.
                let outcome = self.session.with(move |c| {
                    let cas = trs80_host::cassette_view(c);
                    let empty: Vec<bool> = cas.decks.iter().map(|d| d.is_none()).collect();
                    let deck = deck_for_tape(&empty, has_ei);
                    let out = cas.decks[deck].as_ref().map(|(name, _)| name.clone());
                    // A tape pulled out from under the ROM's read loop is not a swap the
                    // machine survives: `Cassette::insert` rewinds, and the loader at
                    // `0241` spins on the cassette port with no BREAK check and no
                    // timeout, so it would sit on the new tape's lead-in for good.
                    if cas.motor && out.is_some() && cas.unit as usize == deck {
                        return (deck, out, true, Ok(()));
                    }
                    let r = c.tape.insert(&mut c.machine, deck, &p);
                    (deck, out, false, r)
                });
                match outcome {
                    (deck, _, true, _) => self.fail(format!(
                        "the machine is reading deck {deck} — let it finish, or press F5, \
                         before changing the tape"
                    )),
                    (deck, out, false, Ok(())) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("tape")
                            .to_string();
                        let what = match out {
                            // What came out is the one fact the user cannot recover by
                            // looking at the window afterwards.
                            Some(old) => format!("deck {deck}: {name} replaced {old}"),
                            None => format!("tape in deck {deck}"),
                        };
                        let hint = trs80_host::media::tape_hint(&path);
                        self.say(format!("{what} — {hint}"))
                    }
                    (_, _, false, Err(e)) => self.fail(e.to_string()),
                }
            }
            Media::Program(kind) => {
                let entry = self.load_program(&path);
                // `load_program` fills in the entry point and stops. From a library
                // button there is no Program pane in view to notice that it did, so the
                // one thing anyone wants next has to happen here: from this program's own
                // entry, never one left over from the program before it.
                if start && !self.status.as_ref().is_some_and(|s| s.failed()) {
                    // Added to what the load said, warnings included, never in place of it.
                    let loaded = self
                        .status
                        .as_ref()
                        .map_or(String::new(), |s| s.text.clone());
                    match entry {
                        Some(entry) => {
                            let addr = format!("0x{entry:04X}");
                            match self.start_at(&addr) {
                                Ok(()) => self.say(added(&loaded, &format!("started at {addr}"))),
                                Err(why) => self.fail(why),
                            }
                        }
                        None => {
                            let next = if kind == "bas" {
                                "type RUN to start it"
                            } else {
                                "not started: it names no entry point"
                            };
                            self.say(added(&loaded, next));
                        }
                    }
                }
            }
            // Why, as the library says it, rather than only what it is: a .bin dropped here
            // was "a raw image" with nothing about what to use instead.
            other => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("that file");
                self.fail(match other.why_not() {
                    Some(why) => format!("{name}: {why}"),
                    None => format!("{name} is {}", other.describe()),
                })
            }
        }
    }

    /// A media-library label turned back into a path, if that is what this is. Looked for in
    /// the library first: a file of the same name where the window started won, so a library
    /// row could load a different disk.
    pub(crate) fn media_path(&self, path: &std::path::Path) -> Option<std::path::PathBuf> {
        if path.is_absolute() {
            return None;
        }
        self.library().resolve(&path.to_string_lossy())
    }

    /// Put a disk in a drive and say so, taking out whatever was there first.
    ///
    /// A disk inserted into a running machine is not booted by it: the ROM reads track 0
    /// sector 0 once, about 151,000 T-states into power-on, and never looks again. So the
    /// message for drive 0 names the RESET button, F5, which boots it.
    ///
    /// Through `eject` — flush then discard — never a bare `insert`: `DiskHost::insert`
    /// overwrites the drive's path and format without writing anything back, so swapping
    /// straight over a disk would drop every sector the machine had written to it. Ejecting
    /// first is the same thing the Storage pane's Eject button does, and it reports whether
    /// it wrote so the message can say so. Returns whether the disk went in.
    pub(crate) fn insert_disk(&mut self, drive: usize, path: std::path::PathBuf) -> bool {
        // F5 only for drive 0, the one the ROM boots from: on any other drive it would reboot
        // from drive 0 and end the session the disk was put in for.
        let boot = if drive == 0 {
            " — press F5 to boot it"
        } else {
            ""
        };
        match self.put_disk(drive, path) {
            Ok(said) => {
                self.say(format!("{said}{boot}"));
                true
            }
            Err(why) => {
                self.fail(why);
                false
            }
        }
    }

    /// Put a disk in, as [`Self::insert_disk`] does, and give back the sentence that says so,
    /// or why it did not go in. A boot adds to the sentence rather than replacing it, so what
    /// came out and whether it was written back are still said.
    pub(crate) fn put_disk(
        &mut self,
        drive: usize,
        path: std::path::PathBuf,
    ) -> Result<String, String> {
        // Named by its file, in and out: an empty drive's message named the whole path.
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("disk")
            .to_string();
        let outcome = self.session.with(move |ctx| {
            let out = trs80_host::disk_view(ctx).drives[drive]
                .as_ref()
                .map(|d| d.label.clone());
            let m = &mut ctx.machine;
            let wrote = match out.is_some() {
                true => ctx.disk.eject(m, drive)?,
                false => false,
            };
            // The old disk is out by now, so a new one that will not go in is said with it.
            let put = ctx
                .disk
                .insert(m, drive, &path)
                .map(|()| ctx.disk.holder(&path, drive));
            Ok::<_, trs80_host::DiskError>((out, wrote, put))
        });
        // A file already in another drive goes in write-protected, which is worth saying.
        let held = |holder: Option<usize>| match holder {
            Some(n) => format!(", write-protected because drive {n} holds the same file"),
            None => String::new(),
        };
        match outcome {
            Ok((None, _, Ok(holder))) => Ok(format!("drive {drive}: {name}{}", held(holder))),
            Ok((None, _, Err(e))) => Err(format!("drive {drive}: {e}")),
            // Only the failure was said, so the drive was empty with nothing to say why.
            Ok((Some(old), wrote, Err(e))) => {
                let kept = if wrote {
                    ", its changes written back,"
                } else {
                    ""
                };
                Err(format!(
                    "drive {drive}: {old} was taken out{kept} and {name} did not go in: {e}"
                ))
            }
            Ok((Some(old), wrote, Ok(holder))) => {
                let kept = if wrote { ", changes written back" } else { "" };
                Ok(format!(
                    "drive {drive}: {name} replaced {old}{kept}{}",
                    held(holder)
                ))
            }
            Err(e) => Err(format!("drive {drive}: {e}")),
        }
    }
}

#[cfg(test)]
mod tests;

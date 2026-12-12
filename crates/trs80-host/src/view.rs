//! What a front end reads of the machine: the view the runner publishes after every slice,
//! and how it is built.

use super::*;

/// A cheap, lock-free snapshot of what the machine looks like right now.
///
/// Republished once per slice. Front-ends read this to draw; they do not need to
/// interrupt the machine thread to do it.
#[derive(Clone, Debug)]
pub struct MachineView {
    pub cycles: u64,
    pub millis: f64,
    pub vram: [u8; VRAM_LEN],
    pub vram_version: u64,
    pub cursor: (u8, u8),
    /// Whether the video driver's `CURSOR` pointer at `4020` points into video RAM, so that
    /// [`cursor`](Self::cursor) means something. `Machine::cursor` folds any pointer into range,
    /// which is right for the agent's `cur=` but would have the phones lift a row the ROM never
    /// pointed at: before the ROM has set it, or under a program that uses those two bytes for
    /// something else.
    pub cursor_live: bool,
    pub wide: bool,
    /// Port `FF` bit 7: the second character generator is selected. Always false on a
    /// machine with only one fitted.
    pub alt_charset: bool,
    pub pc: u16,
    pub sp: u16,
    pub halted: bool,
    pub speed: Speed,
    pub paused: bool,
    /// Emulated megahertz actually achieved, for a status readout.
    pub measured_mhz: f64,
    pub config: MachineConfig,
    /// Every register, the flags decoded, the shadow set and the top of the stack.
    ///
    /// In the view rather than fetched on demand, which is the opposite of what it looks like it
    /// should be. It is about 48 bytes against the kilobyte of video RAM this view already copies
    /// on every publish — and putting it here removes three blocking mailbox round trips *per
    /// frame* from the desktop debugger window, and a freshly built agent plus a round trip per
    /// frame from both phones. A paused machine publishes its view before it blocks waiting for
    /// work, so a stopped machine's registers here are exact, which is the only case where
    /// exactness matters.
    pub regs: trs80_core::Registers,
    /// Every armed breakpoint, ascending.
    ///
    /// An `Arc` rather than a `Vec` because every reader clones this view every frame. Rebuilt on
    /// each publish, which is 1,024 word tests and one small allocation — cheap enough not to
    /// warrant a generation counter, and it is what lets an editor draw a gutter full of
    /// breakpoint marks without asking the machine thread anything.
    pub breaks: std::sync::Arc<[u16]>,
    /// Every watched range: `(low, high, watches_writes)`, reads first.
    pub watches: std::sync::Arc<[(u16, u16, bool)]>,
    /// Why the machine is stopped, when it decided that for itself rather than being asked.
    ///
    /// `None` covers both "running" and "paused because somebody pressed Pause": this is the
    /// record of a *breakpoint or watchpoint*, and it is what lets a front end tell the two
    /// apart without interrupting the machine thread to ask. It is withdrawn once the program
    /// counter moves away from where the machine stopped, so it never describes a stop the
    /// machine has since been taken away from.
    pub stopped: Option<trs80_core::debug::Stopped>,
    /// Set while a long agent-driven run is in flight.
    pub running_job: bool,
    pub cassette: CassetteView,
    pub disk: DiskView,
    /// How much printout the host is holding. The bytes themselves are read through the
    /// mailbox, from [`Ctx::printer`]: a megabyte is too much to copy into every view.
    pub printer: PrinterView,
    /// What the RS-232 card is plugged into, and how much has gone each way.
    pub serial: SerialView,
    /// When the CPU last touched each device, for an activity lamp.
    ///
    /// Stamps rather than flags, and that is the reason they can travel through this view
    /// at all. A view is published once per slice — 8 ms of wall clock — while a window
    /// repaints every 16, so a front-end reading booleans would miss every other edge with
    /// no way to notice. A cycle count is still true whenever it is read; the reader
    /// compares it against [`cycles`](Self::cycles) to decide how long a lamp stays lit.
    pub activity: Activity,
}

/// The printout the host is holding, counted.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrinterView {
    /// Bytes held.
    pub held: usize,
    /// Bytes that fell off the front of what is held.
    pub dropped: u64,
}

/// What the RS-232 card is plugged into, counted. The bytes themselves are read through the
/// mailbox, from [`Ctx::serial`], as the printout is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SerialView {
    pub endpoint: serial::EndpointKind,
    /// Every byte the machine has sent, including those that rolled off the transcript.
    pub sent: u64,
    /// Every byte that came back from a socket, likewise.
    pub received: u64,
}

/// What is in each drive, for a front-end that wants to show a head position.
#[derive(Clone, Debug, Default)]
pub struct DiskView {
    /// Whether a controller card is fitted at all.
    pub fitted: bool,
    pub drives: [Option<DiskSlot>; 4],
    /// `Z47`'s outputs — which drives are selected right now, and so whether the motor
    /// is turning. Both go away together when the one-shot expires.
    pub select: u8,
    pub motor: bool,
    /// Which chip a doubler has switched in, and which side it has selected.
    pub double_density: bool,
    pub side: u8,
}

/// One drive's contents.
#[derive(Clone, Debug)]
pub struct DiskSlot {
    pub label: String,
    /// Where the head is, which is a drive's most useful single number.
    pub track: u8,
    pub write_protect: bool,
    /// Written to since the disk went in, and so not yet on disk.
    pub dirty: bool,
}

/// Deck status, for a front-end that wants to show a tape counter.
#[derive(Clone, Debug, Default)]
pub struct CassetteView {
    /// Per deck: the loaded tape's name, and its position in seconds.
    pub decks: [Option<(String, f64)>; 2],
    pub motor: bool,
    /// Which deck `37E4` currently selects.
    pub unit: u8,
    pub recording: Option<usize>,
    /// Transitions lost from an armed recording. Non-zero means the tape would be
    /// silently short, so committing it is refused.
    pub dropped: u64,
    /// A device is installed and unmuted.
    pub audio_on: bool,
    /// A recording running, or a stopped take not yet written to a file: arming the recorder
    /// again would throw it away.
    pub unsaved: bool,
}

/// What is in the decks right now.
///
/// Public for the same reason [`disk_view`] is, and it is worth stating twice: a
/// caller that has just changed something cannot use the published view to see it.
/// The publish happens at the end of a slice, and a `with` job runs at the start of
/// one — so a load followed by a read of `Session::view` sees the state from *before*
/// the load, every time, unless something else happens to run a slice in between.
pub fn cassette_view(ctx: &Ctx) -> CassetteView {
    let cas = ctx.machine.cassette();
    let now = ctx.machine.cycles();
    let deck = |i: usize| {
        cas.tape(i).map(|_| {
            (
                ctx.tape.decks[i].label.clone(),
                cas.decks[i].position(now) as f64 / trs80_core::CPU_HZ as f64,
            )
        })
    };
    CassetteView {
        decks: [deck(0), deck(1)],
        motor: cas.motor_on(),
        unit: cas.unit(),
        recording: ctx.tape.recording,
        dropped: ctx.tape.dropped(),
        audio_on: ctx.audio.as_ref().is_some_and(|a| !a.muted),
        unsaved: ctx.tape.unsaved(),
    }
}

/// What is in the drives right now.
///
/// Public because a caller that has just changed something cannot use the published
/// view to see it: that is republished once a slice, and a machine sitting idle at a
/// prompt may not run one for milliseconds. Asking through the mailbox is exact.
pub fn disk_view(ctx: &Ctx) -> DiskView {
    let m = &ctx.machine;
    let Some(fdc) = m.fdc() else {
        return DiskView::default();
    };
    let now = m.cycles();
    let select = m.hw.ei.as_ref().map_or(0, |ei| ei.drive_select(now));
    let slot = |i: usize| {
        fdc.drives[i].loaded().then(|| DiskSlot {
            label: ctx.disk.drives[i].label.clone(),
            track: fdc.drives[i].head(),
            write_protect: fdc.drives[i].write_protected(),
            dirty: fdc.drives[i].dirty(),
        })
    };
    DiskView {
        fitted: true,
        drives: [slot(0), slot(1), slot(2), slot(3)],
        select,
        motor: m.hw.ei.as_ref().is_some_and(|ei| ei.motor_on(now)),
        double_density: fdc.density() == trs80_core::Density::Double,
        side: fdc.side(),
    }
}

/// Whether `4020` points into video RAM. See [`MachineView::cursor_live`].
fn cursor_live(m: &Machine) -> bool {
    let at = m.read_u16(0x4020);
    (trs80_core::VRAM_BASE..trs80_core::VRAM_BASE + VRAM_LEN as u16).contains(&at)
}

pub(crate) fn build_view(
    m: &Machine,
    pacer: &Pacer,
    running_job: bool,
    stopped: Option<trs80_core::debug::Stopped>,
) -> MachineView {
    MachineView {
        cycles: m.cycles(),
        millis: m.millis(),
        vram: *m.video().ram(),
        vram_version: m.video().version(),
        cursor: m.cursor(),
        cursor_live: cursor_live(m),
        wide: m.video().wide,
        alt_charset: m.video().alt_charset,
        pc: m.cpu.pc,
        sp: m.cpu.sp,
        halted: m.cpu.halted,
        speed: pacer.speed(),
        paused: pacer.is_paused(),
        measured_mhz: pacer.measured_mhz(),
        config: m.config().clone(),
        regs: trs80_core::Registers::of(m),
        breaks: m.breakpoints.iter().collect(),
        watches: m.watchpoints().list().into(),
        // Only while the machine is still where it stopped. Pausing does not clear the record —
        // it cannot, since a breakpoint stop *is* a pause — so a Load, a reset or a restored state
        // that moves the program counter of a paused machine would otherwise go on publishing
        // "stopped at breakpoint 7D03" over a machine sitting somewhere else entirely.
        stopped: stopped.filter(|stop| stop.at == m.cpu.pc),
        running_job,
        cassette: CassetteView::default(),
        disk: DiskView::default(),
        printer: crate::PrinterView::default(),
        serial: crate::SerialView::default(),
        // Copied wholesale rather than reduced to booleans here. Deciding *how long* a
        // lamp stays lit is the front-end's business — it knows its own repaint rate —
        // and `cycles` above is the other half of every one of these comparisons.
        activity: m.hw.activity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cursor counts only while `4020` points into video RAM: any other value still folds
    /// into a position, and a phone would lift a row nothing is being typed on.
    #[test]
    fn the_cursor_is_live_only_while_it_points_into_video_ram() {
        let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
        m.reset();
        let pacer = Pacer::new(Speed::Unthrottled, 0);
        let at = |m: &mut Machine, ptr: u16| {
            m.poke(0x4020, ptr as u8);
            m.poke(0x4021, (ptr >> 8) as u8);
            let v = build_view(m, &pacer, false, None);
            (v.cursor_live, v.cursor)
        };
        assert_eq!(at(&mut m, 0x3C00 + 64 * 15 + 3), (true, (3, 15)));
        assert_eq!(at(&mut m, 0x3C00), (true, (0, 0)));
        assert_eq!(at(&mut m, 0x3FFF), (true, (63, 15)));
        assert!(!at(&mut m, 0x4000).0, "one past video RAM is not a cursor");
        assert!(!at(&mut m, 0x3BFF).0, "one before it is not either");
        assert!(!at(&mut m, 0x0000).0);
    }

    /// The activity stamps survive the trip from the CPU into the published view.
    ///
    /// The seam, not the field: `build_view` is the only constructor of a `MachineView`,
    /// and a stamp that the core records but nobody copies is a lamp that never lights.
    /// So this executes a real `OUT (FF),A` rather than assigning `hw.activity` — the path
    /// under test is CPU → `Hardware::activity` → view, and the middle of it is what the
    /// core's own tests pin.
    #[test]
    fn the_view_carries_what_the_cpu_last_touched() {
        let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
        m.reset();
        let pacer = Pacer::new(Speed::Unthrottled, 0);
        assert_eq!(
            build_view(&m, &pacer, false, None).activity.cassette,
            None,
            "a machine that has run nothing reported traffic"
        );

        // `LD A,MOTOR / OUT (FF),A` — the relay closed, which is a tape moving.
        for (i, byte) in [0x3E, 0x04, 0xD3, 0xFF].into_iter().enumerate() {
            m.poke(0x4000 + i as u16, byte);
        }
        m.cpu.pc = 0x4000;
        m.step(); // LD A,MOTOR
                  // `Machine::step` mirrors the clock into `Hardware` before running the
                  // instruction, so a stamp names the moment its `OUT` began rather than the moment
                  // it finished. Read it here rather than write the number down: 7 T-states for an
                  // `LD A,n` is true but has nothing to do with what this test is about.
        let at_out = m.cycles();
        m.step(); // OUT (FF),A

        let v = build_view(&m, &pacer, false, None);
        assert_eq!(
            v.activity.cassette,
            Some(at_out),
            "the view did not carry the stamp the OUT left behind"
        );
        assert!(v.cycles > at_out, "the OUT should have advanced the clock");
        // And nothing else was claimed. A view that lit every lamp on any access would
        // pass the assertion above and be useless.
        assert_eq!(
            (v.activity.sound, v.activity.floppy, v.activity.printer),
            (None, None, None)
        );
    }
}

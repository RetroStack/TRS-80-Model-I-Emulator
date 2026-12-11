use super::*;
use trs80_core::RamSize;
use trs80_core::{MachineConfig, Roms};
use trs80_host::Speed;

pub(crate) const K16: u16 = 0x7FFF;
const K4: u16 = 0x4FFF;

pub(crate) fn built(src: &str, origin: u16, ram_top: u16) -> Built {
    build(src, origin, ram_top, None)
}

/// `Start::AtEntry` writes the bytes, points the processor at the entry, and holds it.
///
/// The third answer a `bool` could not give. Both halves matter: the program counter has to
/// move, or a continue would run from wherever the machine happened to be, and the machine has
/// to stay stopped, or the program would be past the first breakpoint before one could be set.
#[test]
fn loading_at_the_entry_does_not_execute_it() {
    let s = session(RamSize::K16);
    let b = built("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n", 0x7D00, K16);
    s.with(|c| c.machine.cpu.a = 0xAA);

    let loaded = load(&s, &b, Start::AtEntry);

    assert_eq!(loaded.started, Some(0x7D00), "it reports where it stopped");
    assert_eq!(s.with(|c| c.machine.cpu.pc), 0x7D00, "at the front door");
    assert_eq!(
        s.with(|c| c.machine.cpu.a),
        0xAA,
        "and did not go through it"
    );
    assert!(
        s.with(|c| c.pacer.is_paused()),
        "held, so a breakpoint can be set first"
    );
}

/// A paused machine. `Speed::Unthrottled` means the CPU is executing as fast as the host
/// can manage, so a test that reads `cpu.pc` on a running machine reads a different number
/// every time — the first version of these tests failed with `left: 1007, right: 32000`
/// for exactly that reason.
pub(crate) fn session(ram: RamSize) -> Session {
    let mut cfg = if ram.needs_ei() {
        MachineConfig::ei_48k()
    } else {
        MachineConfig::base_16k()
    };
    cfg.ram = ram;
    let s = Session::spawn(cfg, Roms::embedded(), Speed::Unthrottled).expect("a machine");
    s.pause();
    s
}

/// **Why the placement analysis exists at all.** The assembler's own default origin is
/// fine on the machine most people run and off the end of the smallest one, and until
/// now nothing said so.
#[test]
fn the_default_origin_fits_a_16k_machine_and_not_a_4k_one() {
    let src = "\tDEFB\t1,2,3,4\n";
    let origin = trs80_asm::Options::default().origin;

    let on_16k = built(src, origin, K16);
    assert!(on_16k.report.ok);
    assert!(on_16k.report.all_lands(), "{:?}", on_16k.report.segments);
    assert_eq!(on_16k.report.segments[0].regions, vec![Region::Ram]);

    let on_4k = built(src, origin, K4);
    // It assembles either way — the bytes are perfectly good bytes.
    assert!(on_4k.report.ok);
    // They just have nowhere to go.
    assert!(!on_4k.report.all_lands());
    assert_eq!(on_4k.report.segments[0].regions, vec![Region::AboveRam]);
    assert!(
        on_4k.report.segments[0].note.contains("past the top"),
        "{}",
        on_4k.report.segments[0].note
    );
}

/// A segment is checked byte by byte, because one can start in a region it must not be in
/// and finish somewhere perfectly good.
#[test]
fn a_segment_that_straddles_a_boundary_half_lands() {
    // 3FF0 is the last sixteen bytes of video RAM; 4000 is where memory starts.
    let p = placement(0x3FF0, 32, K16);
    assert_eq!(p.regions, vec![Region::Video, Region::Ram]);
    assert_eq!(p.end, 0x400F);
    assert!(!p.lands, "half of this lands in video RAM: {}", p.note);
    assert!(p.note.contains("3FF0 is video RAM"), "{}", p.note);

    // Entirely inside video RAM is the case somebody hits by typing 3C00 by mistake.
    let all_video = placement(0x3C00, 128, K16);
    assert_eq!(all_video.regions, vec![Region::Video]);
    assert!(!all_video.lands);

    // And the EI latches, where writing does something rather than storing something.
    let latches = placement(0x37E0, 4, K16);
    assert_eq!(latches.regions, vec![Region::EiLatch]);
    assert!(!latches.lands);
    assert!(
        latches.note.contains("hang the machine"),
        "the latches deserve a stronger warning than 'not stored': {}",
        latches.note
    );
}

/// Running off the top of the address space does not fault — it silently begins again at
/// zero — so it gets a flag of its own.
#[test]
fn a_segment_that_wraps_past_ffff_is_reported() {
    let p = placement(0xFFF0, 32, 0xFFFF);
    assert!(p.wraps);
    assert!(!p.lands);
    assert!(p.note.contains("begins again at 0000"), "{}", p.note);

    // Exactly filling the top of memory is not wrapping.
    let exact = placement(0xFFF0, 16, 0xFFFF);
    assert!(!exact.wraps, "{}", exact.note);
    assert!(exact.lands, "{}", exact.note);
    assert_eq!(exact.end, 0xFFFF);
}

/// **The defect this module was written to fix.** The tool arm takes eight diagnostics and
/// joins them into one string; a list you click through needs all of them, separately,
/// in the order they appear in the file.
#[test]
fn errors_do_not_become_one_string() {
    // All three from the same pass. A source with an unknown mnemonic *and* an
    // undefined symbol reports only the first, because pass 1 failing means pass 2 never
    // runs — which is the assembler's business, not this module's.
    let src = "\tLD\tA,MISSA\n\tLD\tB,MISSB\n\tLD\tC,MISSC\n";
    let b = built(src, 0x7D00, K16);
    assert!(!b.report.ok);
    assert_eq!(b.report.problems.len(), 3, "{:?}", b.report.problems);
    assert_eq!(
        b.report.problems.iter().map(|p| p.line).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "and sorted by position, so clicking through walks down the file"
    );
    // Each one keeps its own column, which is the whole point of carrying them apart.
    assert!(b.report.problems[0].col.is_some());
    assert_eq!(b.report.truncated, 0);
    assert!(b.image.is_none(), "a failed build has no bytes to load");
}

/// A cascade is capped, and says how much it cut.
#[test]
fn a_cascade_of_problems_is_capped_and_says_so() {
    let mut src = String::new();
    for i in 0..MAX_PROBLEMS + 40 {
        src.push_str(&format!("\tLD\tA,MISSING{i}\n"));
    }
    let b = built(&src, 0x7D00, K16);
    assert_eq!(b.report.problems.len(), MAX_PROBLEMS);
    assert_eq!(b.report.truncated, 40, "the count has to stay honest");
}

/// An `INCLUDE` is refused rather than resolved, and says why.
///
/// Not a limitation for its own sake: `flatten` numbers a parent's lines `i + 1` while the
/// lines it pushes are numbered `out.len() + 1`, so with an include a diagnostic's line is
/// an offset into a different stream from the one on screen. Clicking a problem would
/// scroll somewhere wrong, confidently.
#[test]
fn the_editor_cannot_resolve_an_include() {
    let b = built("\tINCLUDE\t\"other.asm\"\n\tRET\n", 0x7D00, K16);
    assert!(!b.report.ok);
    assert!(
        b.report.problems[0]
            .message
            .contains("cannot resolve INCLUDE"),
        "{:?}",
        b.report.problems
    );
}

/// **The silent failure this fixes.** Assembling above the installed RAM used to report
/// success and load nothing.
#[test]
fn injecting_above_the_top_of_ram_is_reported_not_swallowed() {
    let s = session(RamSize::K16);
    let b = built("\tORG\t9000h\n\tDEFB\t1,2,3\n", 0x7D00, K16);
    assert!(b.report.ok, "{:?}", b.report.problems);
    assert!(!b.report.all_lands(), "the report should already know");

    let loaded = load(&s, &b, Start::Leave);
    assert_eq!(loaded.wrote, 3, "it tried to write three bytes");
    assert_eq!(
        loaded.lost,
        vec!["9000-9002".to_string()],
        "and it has to say that none of them stayed"
    );
}

/// A build that does land, lands — and `run` sends the machine to its entry point and lets it
/// go, even from a machine that was stopped.
#[test]
fn a_program_that_fits_is_written_and_started() {
    let s = session(RamSize::K16);
    assert!(
        s.with(|c| c.pacer.is_paused()),
        "the fixture starts stopped"
    );
    // Interrupts off, then a loop on the spot: once it is running, the program counter can
    // only be at the loop.
    let b = built(
        "\tORG\t7D00h\nGO:\tDI\nHERE:\tJR\tHERE\n\tEND\tGO\n",
        0x7D00,
        K16,
    );
    assert!(b.loadable(), "{:?}", b.report.segments);

    let loaded = load(&s, &b, Start::Run);
    assert!(loaded.lost.is_empty(), "{:?}", loaded.lost);
    assert_eq!(loaded.entry, Some(0x7D00));
    assert_eq!(loaded.started, Some(0x7D00));
    assert_eq!(s.with(|c| c.machine.peek(0x7D00)), 0xF3);
    assert!(!s.with(|c| c.pacer.is_paused()), "run means running");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while s.with(|c| c.machine.cpu.pc) != 0x7D01 {
        assert!(
            std::time::Instant::now() < deadline,
            "it never reached the loop, so it did not run from the entry"
        );
        std::thread::yield_now();
    }

    // The labels came out too, so a disassembly around it reads properly.
    assert!(labels(&b).contains(&(0x7D00u16, "GO".to_string())));
}

/// Run and Run-to-entry wake a halted processor.
///
/// A halted Z80 fetches nothing, and both only moved the program counter: after a program
/// ended in HALT, Compile and Run said "running at 7D00" over a machine executing
/// nothing, and a step from the entry went nowhere. `trs80_run`'s `start` already wakes it.
#[test]
fn running_from_the_entry_wakes_a_halted_cpu() {
    let s = session(RamSize::K16);
    let halt = |s: &Session| {
        s.with(|c| {
            c.machine.cpu.halted = true;
            c.pause();
        })
    };
    let b = built(
        "\tORG\t7D00h\nGO:\tDI\nHERE:\tJR\tHERE\n\tEND\tGO\n",
        0x7D00,
        K16,
    );

    halt(&s);
    load(&s, &b, Start::Run);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while s.with(|c| c.machine.cpu.pc) != 0x7D01 {
        assert!(
            std::time::Instant::now() < deadline,
            "it never reached the loop: the processor stayed halted"
        );
        std::thread::yield_now();
    }

    halt(&s);
    load(&s, &b, Start::AtEntry);
    assert!(
        !s.with(|c| c.machine.cpu.halted),
        "held at the entry, but still halted, so a step goes nowhere"
    );
}

/// An incomplete load is not started. Turning a clear error into a hung machine is not an
/// improvement.
#[test]
fn a_program_that_did_not_all_arrive_is_not_started() {
    let s = session(RamSize::K16);
    let before = s.with(|c| c.machine.cpu.pc);
    let b = built("\tORG\t9000h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n", 0x7D00, K16);
    let loaded = load(&s, &b, Start::Run);
    assert!(!loaded.lost.is_empty());
    assert_eq!(loaded.started, None);
    assert_eq!(s.with(|c| c.machine.cpu.pc), before);
}

/// **Loading is not the machine using its hardware.** The activity lamps must not flash
/// for it, which is what writing through `poke` rather than the CPU's path buys.
///
/// The segment here lands on the Expansion Interface latches, which is the one place a
/// write does something rather than storing something — so if any path were going to
/// stamp, it would be this one.
#[test]
fn injecting_does_not_light_a_lamp() {
    let s = session(RamSize::K16);
    let b = built("\tORG\t37E0h\n\tDEFB\t1,2,3,4\n", 0x7D00, K16);
    assert!(!b.report.all_lands(), "the latches never store");

    load(&s, &b, Start::Leave);
    let a = s.with(|c| c.machine.hw.activity);
    assert_eq!(a.floppy, None, "{a:?}");
    assert_eq!(a.cassette, None, "{a:?}");
    assert_eq!(a.printer, None, "{a:?}");
    assert_eq!(a.sound, None, "{a:?}");
    assert_eq!(a.rs232, None, "{a:?}");
}

/// Segments are written and read back by one function, which `load` and the file tool's
/// `load cmd` both call: each had the loop, and once only one of them read back. A segment
/// above the installed RAM is named; one below it is not.
#[test]
fn segments_are_written_and_what_did_not_store_is_named() {
    let s = session(RamSize::K16);
    let segments = [
        trs80_asm::Segment {
            org: 0x7D00,
            bytes: vec![1, 2, 3],
        },
        trs80_asm::Segment {
            org: 0x9000,
            bytes: vec![4, 5],
        },
    ];
    let (wrote, lost) = write_segments(&s, &segments);
    assert_eq!(wrote, 5);
    assert_eq!(lost, vec!["9000-9001".to_string()]);
    assert_eq!(s.with(|c| c.machine.peek(0x7D02)), 3);
}

/// The gutter's data survives the trip, and the report is JSON a phone can read.
#[test]
fn the_report_carries_the_gutter_and_round_trips_as_json() {
    let b = built(
        "\tORG\t7D00h\nGO:\tLD\tA,5\n\tRET\n\tEND\tGO\n",
        0x7D00,
        K16,
    );
    assert_eq!(
        b.report.line_addr.iter().map(|l| l.pc).collect::<Vec<_>>(),
        vec![0x7D00, 0x7D02],
        "{:?}",
        b.report.line_addr
    );

    let json = serde_json::to_string(&b.report).expect("serialises");
    let back: Report = serde_json::from_str(&json).expect("and comes back");
    assert_eq!(back, b.report);
}

/// 1 ORG, 2 comment, 3 `LD` at 7D00, 4 `INC` at 7D02, 5 `JR` at 7D03, 6 END.
pub(crate) const LOOP: &str =
    "\tORG\t7D00h\n; a comment\nSTART:\tLD\tA,1\n\tINC\tA\n\tJR\tSTART\n\tEND\tSTART\n";

/// Every outcome of a build is said in words, and whether it went wrong is carried beside them.
///
/// Pinned by the facts a reader acts on — how many errors, where it stopped or runs, why it was
/// refused — rather than by whole sentences, so the phrasing can improve without the test in
/// the way.
#[test]
fn what_a_build_did_is_said_in_words() {
    let s = session(RamSize::K16);

    let broken = built("\tLD\tA,MISSA\n\tLD\tB,MISSB\n", 0x7D00, K16);
    let said_it = said(&broken.report, Went::Compiled);
    assert!(said_it.failed && said_it.text == "2 errors", "{said_it:?}");

    let fine = built(LOOP, 0x7D00, K16);
    let said_it = said(&fine.report, Went::Compiled);
    assert!(!said_it.failed, "{said_it:?}");
    assert!(
        said_it.text.starts_with("assembled 5 bytes — "),
        "{said_it:?}"
    );

    let far = built("\tORG\t9000h\nGO:\tDEFB\t1,2,3\n\tEND\tGO\n", 0x7D00, K16);
    assert!(!far.loadable());
    let said_it = said(&far.report, Went::Refused);
    assert!(said_it.failed, "{said_it:?}");
    assert!(said_it.text.starts_with("not loaded: "), "{said_it:?}");
    assert!(said_it.text.contains("past the top"), "{said_it:?}");

    let held = load(&s, &fine, Start::AtEntry);
    let said_it = said(&fine.report, Went::Loaded(&held, Start::AtEntry));
    assert_eq!(
        said_it.text,
        "loaded 5 bytes, stopped at 7D00 — Step or Resume"
    );
    let running = Loaded {
        started: Some(0x7D00),
        ..held.clone()
    };
    let said_it = said(&fine.report, Went::Loaded(&running, Start::Run));
    assert_eq!(said_it.text, "loaded 5 bytes, running at 7D00");

    let nowhere = Loaded {
        started: None,
        ..held.clone()
    };
    let said_it = said(&fine.report, Went::Loaded(&nowhere, Start::Run));
    assert!(
        said_it.text.contains(trs80_asm::NO_ENTRY_HINT),
        "{said_it:?}"
    );
    let said_it = said(&fine.report, Went::Loaded(&nowhere, Start::Leave));
    assert_eq!(
        said_it.text, "loaded 5 bytes",
        "nothing was asked, so nothing is missing"
    );

    let lost = Loaded {
        lost: vec!["3C00-3C02".to_owned()],
        ..held
    };
    let said_it = said(&fine.report, Went::Loaded(&lost, Start::AtEntry));
    assert!(
        said_it.failed && said_it.text == "3C00-3C02 did not store",
        "{said_it:?}"
    );

    // A build with a warning says how many, after the rest.
    let warned = built(
        "\tORG\t7D00h\n\tDEFB\t1,2,3,4\n\tORG\t7D02h\n\tDEFB\t9\n",
        0x7D00,
        K16,
    );
    let said_it = said(&warned.report, Went::Compiled);
    assert!(!said_it.failed, "{said_it:?}");
    assert!(said_it.text.ends_with(", 1 warning"), "{said_it:?}");

    // The words this adds are ASCII but for the house dash, which the window's font has. A
    // refusal quotes the segment's own note, which is the
    // region's description and may carry a dash the font has; that is the note's business.
    for text in [
        said(&broken.report, Went::Compiled).text,
        said(&fine.report, Went::Compiled).text,
        said(&fine.report, Went::Loaded(&running, Start::Run)).text,
        said(&fine.report, Went::Loaded(&nowhere, Start::Run)).text,
    ] {
        assert!(text.chars().all(|c| c.is_ascii() || c == '—'), "{text:?}");
    }
}

/// The report's one line names the machine the way a person would, and what the build came to.
#[test]
fn a_report_sums_itself_up_in_one_line() {
    let b = built(LOOP, 0x7D00, K16);
    assert_eq!(
        b.report.summary(),
        "16K machine, RAM to 7FFF, origin 7D00, entry 7D00, 5 bytes"
    );
    let small = built("\tRET\n", 0x4200, K4);
    assert_eq!(
        small.report.summary(),
        "4K machine, RAM to 4FFF, origin 4200, 1 byte",
        "no END, so no entry to name"
    );
}

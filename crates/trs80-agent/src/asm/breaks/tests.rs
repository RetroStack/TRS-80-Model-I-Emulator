use super::*;
use crate::asm::tests::{built, session, K16, LOOP};
use trs80_core::RamSize;

fn map_of(src: &str) -> LineMap {
    let b = built(src, 0x7D00, K16);
    assert!(
        b.report.ok,
        "the fixture must assemble: {:?}",
        b.report.problems
    );
    LineMap::of(&b.report)
}

/// A breakpoint asked for on a line that emits nothing slides to the next line that does.
///
/// The rule the whole type exists for. Half the lines in a real source — comments, bare
/// labels, `ORG`, `EQU`, `END` — have no address at all, and a click on one has to land
/// somewhere better than nowhere.
#[test]
fn a_line_that_emits_nothing_lands_on_the_next_one_that_does() {
    // 1 ORG, 2 comment, 3 EQU, 4 label alone, 5 LD, 6 blank, 7 INC, 8 END
    let map = map_of(
        "\tORG\t7D00h\n\
         ; nothing here\n\
         FIVE\tEQU\t5\n\
         START:\n\
         \tLD\tA,FIVE\n\
         \n\
         \tINC\tA\n\
         \tEND\n",
    );

    // The two lines that emit are 5 and 7.
    assert_eq!(map.addr_of_line(5), Some((5, 0x7D00)), "the LD itself");
    assert_eq!(map.addr_of_line(7), Some((7, 0x7D02)), "the INC itself");

    // Everything above the LD slides down to it, and says so by naming line 5.
    for line in 1..=4 {
        assert_eq!(
            map.addr_of_line(line),
            Some((5, 0x7D00)),
            "line {line} should slide to the first line that emits"
        );
    }
    // And line 6, the blank, slides to the INC.
    assert_eq!(map.addr_of_line(6), Some((7, 0x7D02)));
    // Past the last emitting line there is nowhere to go, and it says so rather than
    // guessing at the end of the program.
    assert_eq!(
        map.addr_of_line(8),
        None,
        "END emits nothing and has nothing after it"
    );
    assert_eq!(map.addr_of_line(99), None);
}

/// An address inside a multi-byte line belongs to that line.
#[test]
fn an_address_inside_an_instruction_belongs_to_its_line() {
    // `LD HL,nn` is three bytes, so 7D01 and 7D02 are both inside line 2.
    let map = map_of("\tORG\t7D00h\n\tLD\tHL,1234h\n\tINC\tA\n");
    assert_eq!(map.line_at(0x7D00), Some(2));
    assert_eq!(
        map.line_at(0x7D01),
        Some(2),
        "the middle of the instruction"
    );
    assert_eq!(map.line_at(0x7D02), Some(2), "and its last byte");
    assert_eq!(map.line_at(0x7D03), Some(3), "the next line starts here");
    assert_eq!(map.line_at(0x4000), None, "nothing was assembled there");
}

/// A `DS` block owns every address it reserves, not just its first.
///
/// Which is why the address lookup is by range: one line can own thousands of bytes, and
/// stopping anywhere inside them is stopping on that line.
#[test]
fn a_reserved_block_owns_every_address_in_it() {
    let map = map_of("\tORG\t7D00h\n\tDEFS\t100h\n\tINC\tA\n");
    assert_eq!(map.line_at(0x7D00), Some(2));
    assert_eq!(map.line_at(0x7DFF), Some(2), "the last byte of the block");
    assert_eq!(map.line_at(0x7E00), Some(3), "and the line after it");
}

/// Two `ORG`s map both ways, and an overlap prefers the line whose bytes are in memory.
///
/// The assembler only *warns* about a source that writes over itself, so this is a case a
/// map has to have an answer for rather than one it can refuse.
#[test]
fn two_origins_map_both_ways_and_the_later_line_wins_an_overlap() {
    let map = map_of("\tORG\t7D00h\n\tINC\tA\n\tORG\t8000h\n\tINC\tB\n");
    assert_eq!(map.addr_of_line(2), Some((2, 0x7D00)));
    assert_eq!(map.addr_of_line(4), Some((4, 0x8000)));
    assert_eq!(map.line_at(0x7D00), Some(2));
    assert_eq!(
        map.line_at(0x8000),
        Some(4),
        "an address is not searched by line order"
    );

    // Backwards over itself: line 4 writes where line 2 did, and memory holds line 4's byte.
    let over = map_of("\tORG\t7D00h\n\tINC\tA\n\tORG\t7D00h\n\tINC\tB\n");
    assert_eq!(
        over.line_at(0x7D00),
        Some(4),
        "the later line is the one actually in memory"
    );
}

/// The last address there is belongs to the line that wrote it. A line's range ended a byte
/// past it, which at FFFF saturated to FFFF itself, so that byte belonged to no line.
#[test]
fn a_line_ending_at_ffff_owns_ffff() {
    let b = built("\tORG\t0FFFEh\n\tNOP\n\tNOP\n", 0x7D00, K16);
    let map = LineMap::of(&b.report);
    assert_eq!(map.line_at(0xFFFE), Some(2));
    assert_eq!(map.line_at(0xFFFF), Some(3));
}

/// A build that failed has no map, and the verdict says so rather than pointing anywhere.
#[test]
fn a_failed_build_has_no_map_at_all() {
    let b = built("\tORG\t7D00h\n\tLD\tA,(NOWHERE)\n", 0x7D00, K16);
    assert!(!b.report.ok, "this fixture must fail");
    let map = LineMap::of(&b.report);
    assert!(map.is_empty(), "a failed build emits no addresses");
    assert_eq!(map.addr_of_line(2), None);
    assert_eq!(map_state(&map, false, false), MapState::None);
    assert!(map_note(MapState::None).contains("compile it first"));
}

/// The verdict covers the three states a live map can be in, in the order that matters.
#[test]
fn the_verdict_says_which_of_the_three_problems_it_is() {
    let map = map_of("\tORG\t7D00h\n\tINC\tA\n");
    assert_eq!(map_state(&map, false, true), MapState::Live);
    assert_eq!(map_state(&map, false, false), MapState::NotLoaded);
    assert_eq!(map_state(&map, true, true), MapState::SourceChanged);
    // Edited *and* never loaded: the edit is the more useful thing to say, because it is
    // the one that makes the line numbers wrong rather than merely the addresses stale.
    assert_eq!(map_state(&map, true, false), MapState::SourceChanged);
    assert_eq!(
        map_note(MapState::Live),
        "",
        "nothing to say when it is right"
    );
}

fn armed(s: &Session, at: u16) -> bool {
    s.with(move |c| c.machine.breakpoints.contains(at))
}

/// Build and load `src`, and tell the marks so, the way an editor's Load button does.
fn build_and_load(s: &Session, marks: &mut SourceBreaks, src: &str) {
    let b = built(src, 0x7D00, K16);
    marks.built(&b.report);
    let loaded = load(s, &b, Start::Leave);
    assert!(loaded.lost.is_empty(), "the fixture must load: {loaded:?}");
    marks.loaded(s);
}

/// A mark is a line until a build is in the machine, and a breakpoint after.
///
/// Compile alone writes nothing, so arming against its addresses would stop in whatever was
/// already there — which is why a mark waits for the load.
#[test]
fn a_mark_becomes_a_breakpoint_only_when_its_build_is_loaded() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();

    marks.toggle(4, &s);
    assert!(marks.contains(4), "kept with no build at all");
    assert_eq!(marks.state(), MapState::None);
    assert!(!armed(&s, 0x7D02));

    let b = built(LOOP, 0x7D00, K16);
    marks.built(&b.report);
    assert_eq!(marks.state(), MapState::NotLoaded);
    assert!(!armed(&s, 0x7D02), "compiled is not loaded");

    load(&s, &b, Start::Leave);
    marks.loaded(&s);
    assert_eq!(marks.state(), MapState::Live);
    assert!(
        armed(&s, 0x7D02),
        "armed at the INC once it is really there"
    );
}

/// A click on a line that emits nothing marks the line that does, and says which.
#[test]
fn a_click_on_a_comment_marks_the_instruction_below_it() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);

    assert_eq!(marks.toggle(2, &s), 3, "the comment lands on the LD");
    assert!(marks.contains(3) && !marks.contains(2));
    assert!(armed(&s, 0x7D00), "armed at once, because the map is live");

    // The same blank click again undoes it, rather than doing nothing.
    assert_eq!(marks.toggle(2, &s), 3);
    assert!(marks.is_empty());
    assert!(!armed(&s, 0x7D00), "and the machine lets go of it");
}

/// A mark set before there was a map moves to where it will stop, once there is one.
///
/// Left beside the comment it was clicked on, the dot would say one line while the machine
/// stopped on another.
#[test]
fn a_build_moves_a_mark_onto_the_line_it_will_stop_on() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    marks.toggle(2, &s);
    assert!(
        marks.contains(2),
        "no map yet, so it stays where it was clicked"
    );

    build_and_load(&s, &mut marks, LOOP);
    assert_eq!(marks.lines().collect::<Vec<_>>(), vec![3]);
    assert!(armed(&s, 0x7D00));

    // And a click on the dot where it is now drawn takes it away.
    marks.toggle(3, &s);
    assert!(marks.is_empty());
    assert!(!armed(&s, 0x7D00));
}

/// Taking a mark away while the map is stale still disarms it.
///
/// The address it was armed at is remembered, so there is nothing to guess. Before, a mark
/// removed after an edit left the machine stopping on a line with no dot beside it.
#[test]
fn a_mark_taken_away_after_an_edit_stops_nothing() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);
    marks.toggle(5, &s);
    assert!(armed(&s, 0x7D03));

    marks.edited();
    assert_eq!(marks.state(), MapState::SourceChanged);
    marks.toggle(5, &s);
    assert!(
        !armed(&s, 0x7D03),
        "removed while stale, and disarmed all the same"
    );

    // Rebuilt but not loaded is stale in the other direction: the old program is what runs.
    marks.toggle(5, &s);
    let b = built(&format!("; one more line\n{LOOP}"), 0x7D00, K16);
    marks.built(&b.report);
    assert!(!armed(&s, 0x7D03), "set while stale is not armed");
}

/// A mark that a rebuild moves takes its breakpoint with it.
///
/// Rebuilt and not yet loaded, the old program is still what runs, so the old address is still
/// right — and taking the mark away from the line it moved to must still find it.
#[test]
fn a_moved_mark_still_owns_its_breakpoint() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);
    marks.toggle(3, &s);
    assert!(armed(&s, 0x7D00));

    // Line 3 is now the comment, so the mark lands on the LD at line 4.
    let edited = "\tORG\t7D00h\n; a comment\n; and another\nSTART:\tLD\tA,1\n\tEND\tSTART\n";
    marks.built(&built(edited, 0x7D00, K16).report);
    assert_eq!(marks.lines().collect::<Vec<_>>(), vec![4]);

    marks.toggle(4, &s);
    assert!(
        !armed(&s, 0x7D00),
        "the old program's breakpoint went with the mark"
    );
}

/// Re-assembling at another origin moves the breakpoint with the code.
#[test]
fn a_load_at_a_new_origin_moves_every_breakpoint_with_the_code() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);
    marks.toggle(4, &s);
    assert!(armed(&s, 0x7D02));

    build_and_load(&s, &mut marks, &LOOP.replace("7D00h", "7E00h"));
    assert!(armed(&s, 0x7E02), "armed where the INC is now");
    assert!(!armed(&s, 0x7D02), "and gone from where it was");
}

/// The editor takes back its own breakpoints and nobody else's.
///
/// `Breakpoints::clear` would take an agent's too, and a debugger that quietly disarms
/// somebody else's work is worse than one that leaves a mark behind.
#[test]
fn a_rebuild_leaves_other_breakpoints_alone() {
    let s = session(RamSize::K16);
    s.with(|c| c.machine.breakpoints.add(0x0049));
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);
    marks.toggle(4, &s);
    marks.toggle(4, &s);
    build_and_load(&s, &mut marks, LOOP);

    assert!(
        armed(&s, 0x0049),
        "an agent's breakpoint survived the editor"
    );
    assert!(!armed(&s, 0x7D02));
}

/// Another document forgets the marks, and the next load takes back what they armed.
///
/// Not at once: opening a file changes nothing in the machine, and the old program's
/// breakpoints are still real breakpoints in it.
#[test]
fn opening_another_document_forgets_its_marks_but_not_the_machine() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    build_and_load(&s, &mut marks, LOOP);
    marks.toggle(4, &s);

    marks.forget();
    assert!(marks.is_empty());
    assert_eq!(marks.state(), MapState::None);
    assert!(armed(&s, 0x7D02), "the machine still holds it");

    build_and_load(&s, &mut marks, "\tORG\t7E00h\n\tRET\n\tEND\n");
    assert!(!armed(&s, 0x7D02), "the next load takes it back");
}

/// A stop is a new one when the machine has run since, or a build has been loaded since — even
/// at the same address — and the same one for as long as nothing has happened.
#[test]
fn a_stop_is_told_apart_by_its_cycle_and_by_a_load() {
    let s = session(RamSize::K16);
    let mut marks = SourceBreaks::default();
    assert_eq!(
        marks.rest(false, 0x7D00, 100),
        None,
        "running is not a stop"
    );

    let first = marks.rest(true, 0x7D00, 100);
    assert!(first.is_some());
    assert_eq!(
        marks.rest(true, 0x7D00, 100),
        first,
        "nothing has happened, so it is the same stop"
    );
    assert_ne!(
        marks.rest(true, 0x7D00, 250),
        first,
        "the same breakpoint, hit again"
    );

    build_and_load(&s, &mut marks, LOOP);
    let loaded = marks.rest(true, 0x7D00, 100);
    assert_ne!(loaded, first, "a Load onto the address it was already at");
    assert_ne!(
        loaded.map(|r| r.to_string()),
        marks.rest(true, 0x7D00, 250).map(|r| r.to_string()),
        "and the string form tells stops apart as well"
    );
}

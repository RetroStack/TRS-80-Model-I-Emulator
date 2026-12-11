//! The dispatcher, driven the way a caller drives it: one request in, one reply out.
//!
//! These lived in the crate root until they outgrew it. They are here because this is the
//! code they test, and `use crate::*` because a caller sees the crate, not this module.

use crate::*;
use trs80_core::{MachineConfig, Roms};
use trs80_host::{Session, Speed};

fn agent() -> Agent {
    let session = Session::spawn(
        MachineConfig::base_16k(),
        Roms::embedded(),
        Speed::Unthrottled,
    )
    .unwrap();
    Agent::new(session, &Roms::embedded()).unwrap()
}

/// Every refusal of an unknown word lists the words it takes, the same way. The screen's left
/// out `raw`, which it accepts and the guide and the schema both teach; each list was typed
/// out at its refusal, with its own quoting.
#[test]
fn an_unknown_word_is_refused_with_every_word_taken() {
    use crate::tools::{DEBUG_OPS, ECHO, MEM_FORMATS, SETTLE, UNTIL};
    let mut a = agent();
    let said = |a: &mut Agent, req: &str| a.dispatch_json(req).unwrap_err().to_string();
    let mode = said(&mut a, r#"{"tool":"trs80_screen","mode":"bogus"}"#);
    assert!(
        mode.contains("unknown mode \"bogus\"; use one of"),
        "{mode}"
    );
    assert!(mode.contains("raw"), "{mode}");
    for (req, list) in [
        (r#"{"tool":"trs80_run","until":"bogus"}"#, &UNTIL[..]),
        (
            r#"{"tool":"trs80_key","text":"A","settle":"bogus"}"#,
            &SETTLE[..],
        ),
        (
            r#"{"tool":"trs80_key","text":"A","echo":"bogus"}"#,
            &ECHO[..],
        ),
        (
            r#"{"tool":"trs80_mem","addr":"0x4000","as":"bogus"}"#,
            &MEM_FORMATS[..],
        ),
        (r#"{"tool":"trs80_debug","op":"bogus"}"#, &DEBUG_OPS[..]),
    ] {
        let refused = said(&mut a, req);
        assert!(
            refused.contains(&format!("use one of {}", list.join(", "))),
            "{refused}"
        );
    }
    a.session.shutdown();
}

/// A refusal written for a model offers what a model can do (`type:true`, a checkpoint); the
/// window and the phones show it to a person, who can do neither, so it is worded again for
/// them. The model's words stay as they were.
#[test]
fn a_refusal_for_a_model_is_worded_again_for_a_person() {
    assert!(ToolError::NotAtPrompt.to_string().contains("type:true"));
    let person = ToolError::NotAtPrompt.for_people();
    assert!(
        !person.contains("type:true") && person.contains("stop the program"),
        "{person}"
    );

    let mut a = agent();
    let e = a
        .dispatch_json(r#"{"tool":"trs80_file","op":"load","kind":"checkpoint","name":"nope"}"#)
        .unwrap_err();
    assert!(e.to_string().contains("no checkpoint"), "{e}");
    let person = e.for_people();
    assert!(
        person.contains("nope") && !person.contains("checkpoint"),
        "{person}"
    );
    a.session.shutdown();
}

/// An unrecognised reset used to mean "power cycle", because `hard` was defined as
/// the negation of the soft set. So `{"reset":"sof"}` wiped the program the caller
/// was working on, with nothing in the response saying anything had happened — the
/// worst way to guess at a token nobody recognises.
#[test]
fn an_unknown_reset_is_refused_rather_than_treated_as_a_power_cycle() {
    let mut a = agent();
    for bad in ["sof", "warm", "", "HARD "] {
        let req = format!(r#"{{"tool":"trs80_run","reset":"{bad}"}}"#);
        let e = a.dispatch_json(&req).unwrap_err();
        assert!(format!("{e}").contains("unknown reset"), "{bad:?} -> {e}");
    }
    // Both meanings, and every spelling of each, still work.
    for good in ["hard", "power", "cold", "soft", "button", "nmi"] {
        let req = format!(r#"{{"tool":"trs80_run","reset":"{good}","ms":1}}"#);
        assert!(a.dispatch_json(&req).is_ok(), "{good}");
    }
    a.session.shutdown();
}

/// Without `deny_unknown_fields` a misspelled field was simply dropped, so
/// `{"resett":"soft"}` did nothing at all and reported success.
#[test]
fn a_misspelled_field_is_refused() {
    let mut a = agent();
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","resett":"soft"}"#)
        .unwrap_err();
    assert!(format!("{e}").contains("resett"), "{e}");
    // The tool tag itself is not an unknown field — serde consumes it for the
    // enum before the variant sees the rest, which is what the MCP path relies on.
    assert!(a.dispatch_json(r#"{"tool":"trs80_run","ms":1}"#).is_ok());
    a.session.shutdown();
}

/// Four fields fell through to a default instead of reporting an unknown value.
/// None of them destroyed anything, which is why they outlived `reset` — but each
/// answered a question the caller had not asked, and said it had succeeded:
/// `region` returned the whole screen, `what` returned an empty body, `echo`
/// returned the tail, `settle` waited for idle.
#[test]
fn a_value_nobody_recognises_is_named_rather_than_defaulted() {
    let mut a = agent();
    for (req, want) in [
        (
            r#"{"tool":"trs80_screen","region":"middle"}"#,
            "unknown region",
        ),
        (
            r#"{"tool":"trs80_state","what":["registers"]}"#,
            "unknown state",
        ),
        (
            r#"{"tool":"trs80_run","ms":1,"echo":"everything"}"#,
            "unknown echo",
        ),
        (
            r#"{"tool":"trs80_key","text":"A","settle":"maybe"}"#,
            "unknown settle",
        ),
    ] {
        let e = a.dispatch_json(req).unwrap_err();
        assert!(format!("{e}").contains(want), "{req} -> {e}");
    }

    // The legal values keep working, including the shapes that are not names.
    for req in [
        r#"{"tool":"trs80_screen","region":"cursor"}"#,
        r#"{"tool":"trs80_screen","region":[0,0,8,2]}"#,
        r#"{"tool":"trs80_screen","region":{"px":[0,0,16,16]}}"#,
        r#"{"tool":"trs80_state","what":["cpu","config"]}"#,
        r#"{"tool":"trs80_run","ms":1,"echo":"none"}"#,
    ] {
        assert!(a.dispatch_json(req).is_ok(), "{req}");
    }
    a.session.shutdown();
}

/// A reply read by a person carries its body without the header line meant for a model.
#[test]
fn a_reply_for_a_person_leaves_the_header_out() {
    let mut a = agent();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["cpu"]}"#)
        .unwrap();
    assert!(r.to_text().starts_with("ok t="), "{}", r.to_text());
    let body = r.body_text();
    assert!(!body.contains("ok t="), "{body}");
    assert!(body.contains("PC="), "{body}");
    a.session.shutdown();
}

/// An address above FFFF is refused wherever one is taken, not cut down to sixteen bits.
///
/// The parser returns 32 bits and every caller cast the answer to 16, so `break 0x17D00`
/// armed 7D00 and `addr 0x13C00` read 3C00, both reported as success.
#[test]
fn an_address_above_ffff_is_refused_everywhere() {
    let mut a = agent();
    for call in [
        r#"{"tool":"trs80_debug","op":"break","addr":"0x17D00"}"#,
        r#"{"tool":"trs80_mem","addr":"0x13C00"}"#,
        r#"{"tool":"trs80_run","call":"70000"}"#,
        r#"{"tool":"trs80_run","start":"0x12000"}"#,
        r#"{"tool":"trs80_run","until":"pc","pc":"0x17D00"}"#,
        r#"{"tool":"trs80_file","op":"load","kind":"asm","name":"0x17D00","source":" NOP"}"#,
    ] {
        let e = a.dispatch_json(call).unwrap_err().to_string();
        assert!(e.contains("FFFF"), "{call}: {e}");
    }
    // The 8-bit register is held to eight bits.
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","call":"0x7D00","a":"0x1FF"}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"0x1FF\""), "{e}");
    a.session.shutdown();
}

/// An address that was given but cannot be read is quoted, as it was written.
///
/// `until:"pc"` said it "needs a pc address" when one was given, and the call/start hint
/// spliced the input into its examples, offering `0x0xZZ`.
#[test]
fn an_unreadable_address_is_quoted_not_spliced() {
    let mut a = agent();
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","until":"pc","pc":"7D00"}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"7D00\""), "{e}");
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","call":"0xZZ"}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"0xZZ\"") && !e.contains("0x0x"), "{e}");
    a.session.shutdown();
}

/// `start` takes the same address forms as `call`, and refuses to share a request
/// with it: they are two different answers to where the program counter goes.
#[test]
fn start_is_parsed_like_call_and_cannot_share_a_request_with_it() {
    let mut a = agent();
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","start":"7D00"}"#)
        .unwrap_err();
    assert!(format!("{e}").contains("hex needs a marker"), "{e}");
    let e = a
        .dispatch_json(r#"{"tool":"trs80_run","start":"0x7D00","call":"0x7D00"}"#)
        .unwrap_err();
    assert!(format!("{e}").contains("start"), "{e}");
    a.session.shutdown();
}

/// The assembler knows the entry point as a typed `Option<u16>`, but the only way
/// out of the dispatcher was English, so the CLI recovered it by splitting the
/// sentence on `"entry="` — in two places, with two parsers that disagreed about
/// what a missing value looked like.
#[test]
fn an_assembled_entry_point_comes_back_as_a_number() {
    let mut a = agent();
    let src = r#"{"tool":"trs80_file","op":"load","kind":"asm","source":" ORG 7D00h\nGO: RET\n END GO\n"}"#;
    let r = a.dispatch_json(src).unwrap();

    assert_eq!(r.entry(), Some(0x7D00));
    assert_eq!(r.data.as_ref().unwrap()["bytes"], 1);
    assert_eq!(r.data.as_ref().unwrap()["segments"], 1);
    // The prose is unchanged: a person reads the CLI output, and tooling.rs
    // asserts on this exact spelling.
    assert!(r.to_text().contains("entry=7D00"), "{}", r.to_text());

    // Source with no END has no entry, and that is a value rather than a parse
    // failure — which is precisely where the two old scrapers disagreed.
    let none = a
        .dispatch_json(
            r#"{"tool":"trs80_file","op":"load","kind":"asm","source":" ORG 7D00h\n RET\n"}"#,
        )
        .unwrap();
    assert_eq!(none.entry(), None);
    a.session.shutdown();
}

/// `MachineEvent` was a write-only channel: the core pushed printer bytes, drive
/// selects and width changes into a bounded queue that `Session::take_events`
/// could drain, and nothing in the workspace ever called it. Everything the core
/// carefully reported about itself was produced, bounded, and discarded.
#[test]
fn the_machine_can_report_what_it_did_besides_drawing() {
    let mut a = agent();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["events"]}"#)
        .unwrap();
    // The channel is readable; on a machine that has done nothing, it is empty.
    assert!(r.to_text().contains("events none"), "{}", r.to_text());
    a.session.shutdown();
}

/// Events lost before anything read them are said to be lost. The queue dropped its oldest
/// without a word, so a reply listing the last few thousand writes read as the whole story.
#[test]
fn events_lost_before_they_were_read_are_counted() {
    let mut a = agent();
    // 7D00  LD BC,10000 / OUT (0),A / DEC BC / LD A,B / OR C / JR NZ / RET
    a.session.with(|c| {
        c.machine.write_bytes(
            0x7D00,
            &[
                0x01, 0x10, 0x27, 0xD3, 0x00, 0x0B, 0x78, 0xB1, 0x20, 0xF9, 0xC9,
            ],
        )
    });
    a.dispatch_json(r#"{"tool":"trs80_run","call":"0x7D00"}"#)
        .unwrap();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["events"]}"#)
        .unwrap();
    assert!(r.to_text().contains("events dropped "), "{}", r.to_text());
    // Reading them takes the count with them, as it takes the events.
    let again = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["events"]}"#)
        .unwrap();
    assert!(
        again.to_text().contains("events none"),
        "{}",
        again.to_text()
    );
    a.session.shutdown();
}

/// The guide names every word the header can carry. It called the header "usually all the
/// state you need" and listed none of them, and it still described `idle` as it was before the
/// header began reporting the machine rather than the run.
#[test]
fn the_guide_names_every_word_the_header_can_carry() {
    for word in [
        "breakpoint",
        "watch",
        "halted",
        "paused",
        "idle",
        "running",
        super::request::TIMEOUT_NOTE,
        "matched",
        "started=",
        "breakpoint=",
        "watch=",
        "returned",
        "no-return",
        "wrote=",
        "region=",
    ] {
        assert!(
            crate::GUIDE.contains(&format!("`{word}")),
            "the guide does not name `{word}`"
        );
    }
    assert!(
        !crate::GUIDE.contains("means no run is in flight"),
        "the guide still describes idle as it was"
    );
}

/// The guide names every debug op, every `until` and every `echo`, so a model that reads it
/// knows all it can ask for. It named six of the nine debug ops, and neither of the other lists.
#[test]
fn the_guide_names_every_debug_op_until_and_echo() {
    use crate::tools::{DEBUG_OPS, ECHO, UNTIL};
    for word in DEBUG_OPS.iter().chain(&UNTIL).chain(&ECHO) {
        assert!(
            crate::GUIDE.contains(&format!("`{word}`"))
                || crate::GUIDE.contains(&format!("\"{word}\"")),
            "the guide never names {word:?}"
        );
    }
}

/// Boot to the BASIC prompt the way an agent would: two calls.
fn booted() -> Agent {
    let mut a = agent();
    a.dispatch_json(r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#)
        .unwrap();
    a.dispatch_json(r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#)
        .unwrap();
    a
}

/// `what:["basic"]`'s `CURLIN` is the line being run, which Level II keeps at 40A2 and sets to
/// FFFF at the prompt. It was read from 40A7, the input buffer's address, so it said 41E8.
#[test]
fn the_basic_readout_says_which_line_is_running() {
    let mut a = booted();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["basic"]}"#)
        .unwrap();
    assert!(r.to_text().contains("CURLIN=FFFF"), "{}", r.to_text());
    a.session.shutdown();
}

#[test]
fn an_agent_boots_the_machine_in_two_calls() {
    let mut a = agent();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#)
        .unwrap();
    assert!(r.header.starts_with("ok t="), "{}", r.header);
    assert!(r.header.contains("matched"), "{}", r.header);
    assert!(r.to_text().contains("MEM SIZE"), "{}", r.to_text());

    let r = a
        .dispatch_json(r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#)
        .unwrap();
    assert!(r.to_text().contains("READY"), "{}", r.to_text());
    a.session.shutdown();
}

#[test]
fn typing_a_program_and_running_it_takes_two_calls() {
    let mut a = booted();
    a.dispatch_json(
        r#"{"tool":"trs80_key","text":"10 FOR I=1 TO 3:PRINT I*I;:NEXT\n","echo":"none"}"#,
    )
    .unwrap();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_key","text":"RUN\n","until_text":"READY"}"#)
        .unwrap();
    let text = r.to_text();
    assert!(text.contains(" 1  4  9"), "{text}");
    a.session.shutdown();
}

#[test]
fn a_region_read_costs_a_fraction_of_the_whole_screen() {
    let mut a = booted();
    // Fill the screen so there is something to save on.
    a.dispatch_json(
        r#"{"tool":"trs80_key","text":"FOR I=1 TO 40:PRINT \"LINE\";I:NEXT\n","echo":"none"}"#,
    )
    .unwrap();
    let body = |r: Response| match r.body {
        Body::Text(t) => t,
        _ => panic!("expected text"),
    };
    let full = body(a.dispatch_json(r#"{"tool":"trs80_screen"}"#).unwrap());
    let region = body(
        a.dispatch_json(r#"{"tool":"trs80_screen","region":[0,2,16,2]}"#)
            .unwrap(),
    );
    assert!(
        region.len() * 4 < full.len(),
        "full {} chars vs region {} chars",
        full.len(),
        region.len()
    );
    a.session.shutdown();
}

#[test]
fn an_unchanged_delta_read_is_a_single_character() {
    let mut a = booted();
    let first = a.dispatch_json(r#"{"tool":"trs80_screen"}"#).unwrap();
    let version: u64 = first
        .header
        .split_whitespace()
        .find_map(|w| w.strip_prefix("v="))
        .unwrap()
        .parse()
        .unwrap();

    let same = a
        .dispatch_json(&format!(r#"{{"tool":"trs80_screen","since":{version}}}"#))
        .unwrap();
    assert_eq!(
        same.to_text().lines().nth(1),
        Some("="),
        "an unchanged screen should be one character: {:?}",
        same.to_text()
    );
    a.session.shutdown();
}

#[test]
fn a_cursor_region_needs_no_coordinates() {
    let mut a = booted();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_screen","region":"cursor"}"#)
        .unwrap();
    // A 20x5 box, slid to stay on screen.
    assert!(r.header.contains("region="), "{}", r.header);
    let dims: Vec<&str> = r
        .header
        .split_whitespace()
        .find_map(|w| w.strip_prefix("region="))
        .unwrap()
        .split(',')
        .collect();
    assert_eq!((dims[2], dims[3]), ("20", "5"));
    a.session.shutdown();
}

#[test]
fn pixels_come_back_as_an_image_by_default() {
    let mut a = booted();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_screen","mode":"pixels"}"#)
        .unwrap();
    match &r.body {
        Body::Image { mime, base64 } => {
            assert_eq!(*mime, "image/png");
            // The whole screen at 2x, and still a small payload.
            assert!(base64.len() < 12_000, "{} base64 chars", base64.len());
        }
        other => panic!("expected an image, got {other:?}"),
    }

    // A small square region is far smaller again.
    let small = a
        .dispatch_json(r#"{"tool":"trs80_screen","mode":"pixels","region":[0,0,8,2]}"#)
        .unwrap();
    let (Body::Image { base64: big, .. }, Body::Image { base64: little, .. }) =
        (&r.body, &small.body)
    else {
        panic!("both should be images")
    };
    assert!(little.len() * 4 < big.len());
    a.session.shutdown();
}

#[test]
fn memory_reads_and_writes_round_trip() {
    let mut a = booted();
    a.dispatch_json(r#"{"tool":"trs80_mem","addr":"0x4300","data":"41 42 43"}"#)
        .unwrap();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"0x4300","len":3,"as":"text"}"#)
        .unwrap();
    assert!(r.to_text().contains("ABC"), "{}", r.to_text());

    // And the video RAM path shows the regenerated bit.
    a.dispatch_json(r#"{"tool":"trs80_mem","addr":"15360","data":"41"}"#)
        .unwrap();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"15360","len":1}"#)
        .unwrap();
    assert!(r.to_text().contains("41"), "{}", r.to_text());
    assert!(r.header.contains("video RAM"), "{}", r.header);
    a.session.shutdown();
}

#[test]
fn empty_ram_collapses_under_run_length_encoding() {
    let mut a = booted();
    // Well above BASIC's program area and below its string space: untouched RAM.
    let hex = a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"0x5000","len":4096}"#)
        .unwrap()
        .to_text();
    let rle = a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"0x5000","len":4096,"as":"rle"}"#)
        .unwrap()
        .to_text();
    assert!(
        rle.len() * 20 < hex.len(),
        "hex {} vs rle {}",
        hex.len(),
        rle.len()
    );
    a.session.shutdown();
}

#[test]
fn disassembly_of_the_reset_vector_reads_correctly() {
    let mut a = booted();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"0","len":5,"as":"disasm"}"#)
        .unwrap();
    let t = r.to_text();
    assert!(t.contains("DI"), "{t}");
    assert!(t.contains("XOR  A"), "{t}");
    assert!(t.contains("JP   0674h"), "{t}");
    assert!(t.contains("INIT"), "should annotate the entry point: {t}");
    a.session.shutdown();
}

#[test]
fn checkpoints_let_an_agent_try_something_and_back_out() {
    let mut a = booted();
    a.dispatch_json(r#"{"tool":"trs80_file","op":"save","name":"clean"}"#)
        .unwrap();
    a.dispatch_json(r#"{"tool":"trs80_key","text":"10 PRINT \"OOPS\"\n","echo":"none"}"#)
        .unwrap();
    let listed = a
        .dispatch_json(r#"{"tool":"trs80_key","text":"CLS:LIST\n","echo":"full"}"#)
        .unwrap()
        .to_text();
    assert!(listed.contains("OOPS"));

    a.dispatch_json(r#"{"tool":"trs80_file","op":"load","name":"clean"}"#)
        .unwrap();
    let after = a
        .dispatch_json(r#"{"tool":"trs80_key","text":"CLS:LIST\n","echo":"full"}"#)
        .unwrap()
        .to_text();
    assert!(
        !after.contains("OOPS"),
        "restore should have undone it:\n{after}"
    );
    a.session.shutdown();
}

#[test]
fn breakpoints_stop_the_machine_where_asked() {
    let mut a = booted();
    // The keyboard driver, which BASIC calls constantly while it waits.
    a.dispatch_json(r#"{"tool":"trs80_debug","op":"break","addr":"0x03E3"}"#)
        .unwrap();
    let r = a.dispatch_json(r#"{"tool":"trs80_run","ms":100}"#).unwrap();
    assert!(r.header.contains("breakpoint=03E3"), "{}", r.header);

    let state = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["cpu"]}"#)
        .unwrap()
        .to_text();
    assert!(state.contains("PC=03E3"), "{state}");
    assert!(state.contains("KBDRV"), "should name the routine: {state}");
    a.session.shutdown();
}

#[test]
fn stepping_disassembles_as_it_goes() {
    let mut a = booted();
    a.dispatch_json(r#"{"tool":"trs80_debug","op":"break","addr":"0x03E3"}"#)
        .unwrap();
    a.dispatch_json(r#"{"tool":"trs80_run","ms":100}"#).unwrap();
    let r = a
        .dispatch_json(r#"{"tool":"trs80_debug","op":"step","count":3}"#)
        .unwrap();
    let t = r.to_text();
    // 03E3: LD HL,4036h / LD BC,3801h / LD D,00h — the driver's setup.
    assert!(t.contains("03E3  LD   HL,4036h"), "{t}");
    assert!(t.contains("LD   BC,3801h"), "{t}");
    a.session.shutdown();
}

/// Typing must survive the machine racing ahead between calls.
///
/// An unthrottled session keeps running between tool calls, so anything that
/// schedules input at an absolute cycle and *then* asks for a run can find the
/// machine has already gone past the whole window — at which point every key-down
/// and key-up lands in one instant and the ROM's debounce sees nothing. Under a
/// loaded machine this showed up as roughly one lost line in a hundred.
#[test]
fn typing_survives_the_machine_running_between_calls() {
    let mut a = booted();
    for i in 10..22 {
        a.dispatch_json(&format!(
            r#"{{"tool":"trs80_key","text":"{i} PRINT {i}\n","echo":"none"}}"#
        ))
        .unwrap();
        // Let the machine free-run, as it does between real tool calls.
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    let listing = a
        .dispatch_json(r#"{"tool":"trs80_key","text":"CLS:LIST\n","echo":"full"}"#)
        .unwrap()
        .to_text();
    for i in 10..22 {
        assert!(
            listing.contains(&format!("{i} PRINT {i}")),
            "line {i} was dropped:\n{listing}"
        );
    }
    a.session.shutdown();
}

#[test]
fn a_bad_request_is_an_error_not_a_panic() {
    let mut a = agent();
    assert!(a.dispatch_json(r#"{"tool":"nope"}"#).is_err());
    assert!(a
        .dispatch_json(r#"{"tool":"trs80_mem","addr":"zzz"}"#)
        .is_err());
    assert!(a
        .dispatch_json(r#"{"tool":"trs80_screen","mode":"holograph"}"#)
        .is_err());
    assert!(a.dispatch_json(r#"{"tool":"trs80_key"}"#).is_err());
    a.session.shutdown();
}

/// A saved listing labels a branch target with its symbol only when the assembler can read
/// that symbol back as a name.
///
/// `SET/RESET/POINT` (0150h) has no space in it, so it passed the old filter and would
/// have been written out as a label that does not assemble.
#[test]
fn a_saved_label_is_a_name_the_assembler_reads() {
    use super::file::label_for;
    assert_eq!(label_for(Some("SET/RESET/POINT"), 0x0150), "L0150");
    assert_eq!(label_for(Some("RST08 → RAM relay 4000h"), 0x0008), "L0008");
    assert_eq!(label_for(Some("KBSCAN"), 0x002B), "KBSCAN");
    assert_eq!(label_for(None, 0xC005), "LC005");
}

/// Each event reads as words, with ports and values in hex as every other readout has them: it
/// was the Debug form, `UnknownPortWrite { port: 255, value: 0 }`, in decimal.
#[test]
fn events_read_as_words_in_hex() {
    use trs80_core::MachineEvent as E;
    assert_eq!(
        super::event_said(&E::UnknownPortWrite {
            port: 0xFF,
            value: 0
        }),
        "out FF=00, no device answers"
    );
    assert_eq!(
        super::event_said(&E::DiskSelect(0b0011)),
        "drives 0 and 1 selected"
    );
    assert_eq!(
        super::event_said(&E::DiskSelect(0b0100)),
        "drive 2 selected"
    );
    assert_eq!(super::event_said(&E::DiskSelect(0)), "no drive selected");
    assert_eq!(
        super::event_said(&E::CassetteUnit(1)),
        "cassette deck 1 selected"
    );
    assert_eq!(
        super::event_said(&E::CassetteMotor { cycle: 5, on: true }),
        "cassette motor on at cycle 5"
    );
    assert_eq!(
        super::event_said(&E::WidthChanged { wide: true }),
        "screen 32 columns"
    );
    assert_eq!(
        super::event_said(&E::CharGenChanged { alt: true }),
        "second character generator"
    );
}

/// The audio state says how many frames the device could not take, and what went wrong with
/// it. The bridge counted the dropped frames and nothing read them, and a stream error was only
/// ever printed.
#[test]
fn the_audio_state_says_what_the_device_dropped() {
    struct Full;
    impl trs80_host::AudioSink for Full {
        fn sample_rate(&self) -> u32 {
            44_100
        }
        fn queued(&self) -> usize {
            0
        }
        fn free(&self) -> usize {
            0
        }
        fn push(&mut self, _: &[f32]) {}
        fn trouble(&self) -> Option<String> {
            Some("the device went away".into())
        }
    }
    let mut a = agent();
    a.session.with(|ctx| ctx.set_audio(Some(Box::new(Full))));
    a.dispatch_json(r#"{"tool":"trs80_run","ms":100}"#).unwrap();
    let said = a
        .dispatch_json(r#"{"tool":"trs80_state","what":["audio"]}"#)
        .unwrap()
        .to_text();
    assert!(
        said.contains("frames the sound device could not take"),
        "{said}"
    );
    assert!(
        said.contains("sound device: the device went away"),
        "{said}"
    );
    a.session.shutdown();
}

/// Each cut list says how many it left out. The warnings after a load stopped at eight and
/// BASIC's errors at four, joined with semicolons, and neither said there were more.
#[test]
fn a_cut_list_says_how_many_it_left_out() {
    let mut a = agent();
    let mut src = String::from("\tORG\t7000H\n\tDB\t1\n");
    for _ in 0..12 {
        src.push_str("\tORG\t7000H\n\tDB\t2\n");
    }
    let req = serde_json::json!({"tool": "trs80_file", "op": "load", "kind": "asm", "source": src});
    let said = a.dispatch_json(&req.to_string()).unwrap().to_text();
    assert!(said.contains("... and 4 more"), "{said}");
    let req = serde_json::json!({
        "tool": "trs80_file", "op": "load", "kind": "bas", "source": "PRINT\n".repeat(30)
    });
    let refused = a.dispatch_json(&req.to_string()).unwrap_err().to_string();
    assert!(refused.contains("... and 10 more"), "{refused}");
    assert!(!refused.contains("; "), "{refused}");
    a.session.shutdown();
}

/// Break and unbreak say what happened, and the config line spells yes and no one way: unbreak
/// said "removed" with nothing there, and `ei=yes` sat beside `lowercase=false`.
#[test]
fn breakpoints_and_the_config_say_what_is_so() {
    let mut a = agent();
    let say = |a: &mut Agent, json: &str| a.dispatch_json(json).unwrap().to_text();
    let said = say(
        &mut a,
        r#"{"tool":"trs80_debug","op":"unbreak","addr":"0x7D00"}"#,
    );
    assert!(said.contains("no breakpoint at 7D00"), "{said}");
    say(
        &mut a,
        r#"{"tool":"trs80_debug","op":"break","addr":"0x7D00"}"#,
    );
    let said = say(
        &mut a,
        r#"{"tool":"trs80_debug","op":"break","addr":"0x7D00"}"#,
    );
    assert!(
        said.contains("breakpoint at 7D00 was already set"),
        "{said}"
    );
    let said = say(&mut a, r#"{"tool":"trs80_state","what":["config"]}"#);
    assert!(
        said.contains("ei=false") && said.contains("lowercase=false"),
        "{said}"
    );
    let said = say(&mut a, r#"{"tool":"trs80_state","what":["tape"]}"#);
    assert!(said.contains("unit=deck0"), "{said}");
    a.session.shutdown();
}

/// With no media library the refusal suits any caller. The window's chat cannot restart
/// anything, and was told to start the emulator with a flag.
#[test]
fn no_media_library_is_said_for_any_caller() {
    let mut a = agent();
    let refused = a
        .dispatch_json(r#"{"tool":"trs80_file","op":"list","kind":"media"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("whoever starts the emulator") && refused.contains("--media-dir"),
        "{refused}"
    );
    a.session.shutdown();
}

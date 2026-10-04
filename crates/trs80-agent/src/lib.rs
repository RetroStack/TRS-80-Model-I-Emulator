//! A control surface over a TRS-80 Model I designed for an LLM to drive, where the
//! scarce resource is tokens rather than cycles.
//!
//! Three decisions do nearly all of the work, in descending order of impact:
//!
//! 1. **Run until something happens, rather than polling.** Watching a program with
//!    fifty full-screen reads costs thousands of tokens; one `trs80_run` with
//!    `until_text` costs about thirty-five.
//! 2. **Read a region, and read only what changed.** A whole trimmed screen is about
//!    seventy-five tokens, a three-row delta twenty-three, and an unchanged screen
//!    exactly one.
//! 3. **Send a PNG when real pixels are wanted.** An image is priced by its
//!    dimensions, so the entire 384x192 screen costs less than two text reads —
//!    against roughly three thousand tokens for ASCII art and twenty-seven thousand
//!    for full-resolution braille.
//!
//! See [`encode`] for the measurements these rest on, including the two candidate
//! optimisations that turned out to cost *more* than they saved.

pub mod asm;
pub mod browse;
pub mod encode;
pub mod inspect;
pub mod root;
pub mod symbols;
pub mod tools;

pub use encode::PixelStyle;
pub use root::{Root, RootError};
pub use tools::{
    maximal_requests, Agent, Body, DebugReq, FileReq, KeyReq, MemReq, RegionSpec, Request,
    Response, RunReq, ScreenReq, StateReq, ToolError,
};

/// The reference material an agent needs once, offered as a resource rather than
/// repeated in every tool description.
///
/// Tool descriptions are re-sent on every request; a resource is fetched when it is
/// wanted. Putting this text in the descriptions instead would cost more over a long
/// session than every screen read in it.
pub const GUIDE: &str = include_str!("guide.md");

/// What an MCP client shows the model at the start of every session: the rules of
/// engagement, the boot recipe and the two injection calls, in a couple of dozen
/// lines.
///
/// The detail stays in [`GUIDE`], but a resource is only read when a client asks for
/// it, and by default none does. This is the part that has to arrive unasked, so it
/// points at the guide for everything it leaves out.
pub const INSTRUCTIONS: &str = include_str!("instructions.md");

#[cfg(test)]
mod tests {
    use super::*;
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

    /// Boot to the BASIC prompt the way an agent would: two calls.
    fn booted() -> Agent {
        let mut a = agent();
        a.dispatch_json(r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#)
            .unwrap();
        a.dispatch_json(r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#)
            .unwrap();
        a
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
}

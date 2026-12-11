//! The tape, assembler, BASIC and audio surfaces, end to end through the dispatcher.

use trs80_agent::root::Root;
use trs80_agent::{Agent, DebugReq, FileReq, KeyReq, MemReq, Request, RunReq, StateReq};
use trs80_core::{MachineConfig, Roms};
use trs80_host::{Session, Speed};

fn agent() -> Agent {
    let s = Session::spawn(
        MachineConfig::base_16k(),
        Roms::embedded(),
        Speed::Unthrottled,
    )
    .unwrap();
    rooted(s)
}

/// An agent whose file tool reaches the scratch directory and nothing else.
///
/// The tool refuses absolute paths, so a test that wants to write a file moves the root
/// rather than naming one — which is also the shape a real caller uses.
fn rooted(s: Session) -> Agent {
    Agent::with_root(s, &Roms::embedded(), Root::new(scratch()).unwrap()).unwrap()
}

fn call(a: &mut Agent, r: Request) -> String {
    let resp = a.dispatch(r).unwrap_or_else(|e| panic!("{e}"));
    resp.to_text()
}

/// Boot to the BASIC prompt.
fn booted() -> Agent {
    let mut a = agent();
    call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            reset: Some("hard".into()),
            until_text: Some("MEM SIZE".into()),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("\n".into()),
            until_text: Some("READY".into()),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );
    a
}

/// The directory a test writes into, and its file tool's root: one per test, removed when the
/// test's thread ends, which every test has to itself. One shared by the whole run was never
/// removed.
///
/// Distinguished by pid, or two concurrent runs collide — a CI matrix testing the
/// default and headless configurations in one container is enough to do it, and the
/// failure would look like a decoder bug rather than a test-harness one.
fn scratch() -> std::path::PathBuf {
    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    thread_local! {
        static FOLDER: Folder = {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("trs80-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).expect("scratch directory");
            Folder(p)
        };
    }
    FOLDER.with(|f| f.0.clone())
}

/// The absolute path of a scratch file, for a test's own filesystem assertions. What
/// goes *into* a request is the bare name, since the root is already the directory.
fn tmp(name: &str) -> std::path::PathBuf {
    scratch().join(name)
}

/// Injecting over a running program is refused instead of corrupting it.
///
/// `inject_basic` types `NEW\n` with `settle:"idle"`, and `settle_idle` returns `Ok`
/// when its budget runs out just as readily as when the machine goes quiet. So on a
/// machine that is running, the keystrokes go nowhere, the settle times out silently,
/// and everything downstream used to carry on — writing the new program over the
/// running one's text area and moving VARTAB, ARYTAB and STREND underneath the
/// interpreter. `Injection::prepare` only checks that it fits under MEMSIZ, so nothing
/// could tell. The result was a crash or garbage with no error anywhere.
#[test]
fn injecting_over_a_running_program_is_refused() {
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 GOTO 10\n".into()),
            ..Default::default()
        }),
    );
    // Start it and leave it running.
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("RUN\n".into()),
            settle: Some("none".into()),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );

    let err = a
        .dispatch(Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 PRINT 1\n".into()),
            ..Default::default()
        }))
        .expect_err("injecting into a running machine should be refused");
    let msg = format!("{err}");
    assert!(msg.contains("BASIC prompt"), "{msg}");
    assert!(msg.contains("type:true"), "{msg}");

    a.session.shutdown();
}

/// A BASIC program written straight into memory rather than typed. The whole point
/// is that it costs no emulated time per character.
#[test]
fn a_basic_program_is_injected_and_runs() {
    let mut a = booted();
    let out = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 FOR I=1 TO 3\n20 PRINT I*I;\n30 NEXT I\n".into()),
            ..Default::default()
        }),
    );
    assert!(out.contains("injected 3 line(s)"), "{out}");

    let run = call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("RUN\n".into()),
            until_text: Some("READY".into()),
            ..Default::default()
        }),
    );
    assert!(
        run.contains('1') && run.contains('4') && run.contains('9'),
        "{run}"
    );

    // And reading it back gives the source again.
    let listed = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("bas".into()),
            ..Default::default()
        }),
    );
    assert!(listed.contains("10 FOR I=1 TO 3"), "{listed}");
    assert!(listed.contains("20 PRINT I*I;"), "{listed}");
    a.session.shutdown();
}

fn load_asm(a: &mut Agent, src: &str) -> String {
    call(
        a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some(src.into()),
            ..Default::default()
        }),
    )
}

fn call_at(a: &mut Agent, r: RunReq) -> String {
    call(a, Request::Trs80Run(Box::new(r)))
}

/// Prove the machine is still usable: BASIC answers, which it only can if every
/// register and the program counter went back where they were.
fn basic_still_works(a: &mut Agent) {
    call(
        a,
        Request::Trs80Key(KeyReq {
            text: Some("PRINT 6*7\n".into()),
            ..Default::default()
        }),
    );
    let screen = call(a, Request::Trs80Screen(Default::default()));
    assert!(screen.contains("42"), "BASIC should still work: {screen}");
}

/// The loop this whole surface exists for: assemble a routine, call it, read the
/// registers. No BASIC underneath, nothing typed.
#[test]
fn a_routine_is_called_directly_and_reports_its_registers() {
    let mut a = booted();
    load_asm(
        &mut a,
        " ORG 7D00h\nGO: LD HL,1234h\n LD B,7\n RET\n END GO\n",
    );
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("returned after"), "{out}");
    assert!(out.contains("HL=1234"), "{out}");
    assert!(out.contains("BC=07"), "{out}");
    assert!(!out.contains("unbalanced"), "{out}");

    // The call is only useful if it can be made twice, which means the machine has
    // to come back exactly as it was.
    basic_still_works(&mut a);
    a.session.shutdown();
}

/// Arguments in registers, so a routine can be exercised over a range of inputs
/// without reassembling it.
#[test]
fn a_call_passes_registers_in() {
    let mut a = booted();
    load_asm(&mut a, " ORG 7D00h\nGO: ADD HL,BC\n RET\n END GO\n");
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            hl: Some("0x1000".into()),
            bc: Some("0x0234".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("HL=1234"), "{out}");
    a.session.shutdown();
}

/// The commonest bug in hand-written Z80: it returns, to the wrong place. Left
/// undetected the symptom surfaces somewhere else entirely.
#[test]
fn an_unbalanced_stack_is_reported() {
    let mut a = booted();
    load_asm(
        &mut a,
        " ORG 7D00h\nGO: POP DE\n LD HL,0\n PUSH HL\n PUSH HL\n PUSH DE\n RET\n END GO\n",
    );
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("returned after"), "{out}");
    assert!(out.contains("unbalanced stack"), "{out}");
    a.session.shutdown();
}

/// A routine that never returns has to read differently from one that returned the
/// wrong answer, and must not take the machine down with it.
#[test]
fn a_routine_that_never_returns_is_reported_and_the_machine_survives() {
    let mut a = booted();
    load_asm(&mut a, " ORG 7D00h\nGO: JR GO\n END GO\n");
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            timeout_ms: Some(50.0),
            ..Default::default()
        },
    );
    assert!(out.contains("did NOT return"), "{out}");
    assert!(out.contains("PC=7D00"), "{out}");

    basic_still_works(&mut a);
    a.session.shutdown();
}

/// Labels from the last assembly show up in a disassembly of the same code, and what
/// comes back out assembles to the bytes that went in.
///
/// Without the labels the one region you have names for is the only region that shows
/// bare addresses; without the `ORG` and the branch labels the text disassembles
/// perfectly and assembles to something else, since every relative jump would be read
/// as an absolute address.
#[test]
fn assembled_labels_annotate_the_disassembly_and_survive_a_round_trip() {
    let mut a = booted();
    let src = " ORG 7D00h\nFILL: LD HL,3C00h\n LD B,64\nNEXT: LD (HL),A\n INC HL\n \
               DJNZ NEXT\n RET\n END FILL\n";
    let out = load_asm(&mut a, src);
    assert!(out.contains("FILL=7D00"), "names, not just a count: {out}");
    assert!(out.contains("NEXT=7D05"), "{out}");

    let dis = call(
        &mut a,
        Request::Trs80Mem(trs80_agent::MemReq {
            addr: "0x7D00".into(),
            len: Some(10),
            format: Some("disasm".into()),
            ..Default::default()
        }),
    );
    assert!(
        dis.contains("; NEXT"),
        "the branch should name the label: {dis}"
    );
    assert!(dis.contains("(FILL)"), "and the header the entry: {dis}");

    let text = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("asm".into()),
            name: Some("0x7D00".into()),
            len: Some(10),
            ..Default::default()
        }),
    );
    assert!(text.contains("ORG 7D00h"), "{text}");
    assert!(text.contains("NEXT:"), "{text}");
    assert!(text.contains("DJNZ NEXT"), "{text}");

    // The assertion that matters: it goes back in and produces the same bytes.
    let want = trs80_asm::assemble(src, trs80_asm::Options::default())
        .unwrap()
        .image
        .segments[0]
        .bytes
        .clone();
    let body = text.split_once('\n').map(|(_, b)| b).unwrap_or(&text);
    let again = trs80_asm::assemble(body, trs80_asm::Options::default())
        .unwrap_or_else(|e| panic!("the saved source did not assemble: {e:?}\n{body}"));
    assert_eq!(
        again.image.segments[0].bytes, want,
        "round trip changed the bytes:\n{body}"
    );
    a.session.shutdown();
}

/// A breakpoint inside a called routine is a deliberate stop, not a failure.
///
/// Reporting it as "did not return within 10000ms" would send the reader hunting a
/// hang in something that stopped after seven cycles.
#[test]
fn a_breakpoint_inside_a_call_reports_as_a_breakpoint() {
    let mut a = booted();
    // 7D00 LD B,5 / 7D02 ADD A,B / 7D03 DJNZ 7D02 / 7D05 RET  — sums 1..5 into A.
    load_asm(
        &mut a,
        " ORG 7D00h\nGO: LD B,5\nSUM: ADD A,B\n DJNZ SUM\n RET\n END GO\n",
    );
    call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "break".into(),
            addr: Some("0x7D02".into()),
            ..Default::default()
        }),
    );
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            a: Some("0".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("stopped at breakpoint 7D02"), "{out}");
    assert!(!out.contains("did NOT return"), "{out}");
    assert!(out.contains("BC=05"), "B should hold the loop count: {out}");

    // Clear it and the same call runs to completion: 1+2+3+4+5 = 0Fh.
    call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "unbreak".into(),
            addr: Some("0x7D02".into()),
            ..Default::default()
        }),
    );
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            a: Some("0".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("returned after"), "{out}");
    assert!(out.contains("AF=0F"), "A should be 15: {out}");
    a.session.shutdown();
}

/// Assembler out to a tape, and the ROM's own SYSTEM loader back in.
///
/// This closes the last loop in the chain: the tape framing in `trs80-tape` had only
/// ever been checked against itself and against captured `CSAVE` output, never against
/// `02CEh` reading a tape this project *wrote*. A wrong record length, a wrong checksum
/// seed or a missing leader would all pass the codec's own round-trip and fail here.
#[test]
fn a_system_tape_this_project_wrote_loads_through_the_rom() {
    let src = " ORG 7D00h\nGO: LD HL,3C00h\n LD B,64\nFILL: LD (HL),A\n INC HL\n \
               DJNZ FILL\n RET\n END GO\n";
    let asm = trs80_asm::assemble(src, trs80_asm::Options::default()).unwrap();
    let segs: Vec<(u16, Vec<u8>)> = asm
        .image
        .segments
        .iter()
        .map(|s| (s.org, s.bytes.clone()))
        .collect();
    let want = segs[0].1.clone();
    let tape = trs80_tape::file::system_tape(b"DEMO", &segs, asm.image.entry.unwrap());

    let name = "system.cas";
    std::fs::write(tmp(name), &tape).unwrap();

    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("cas".into()),
            path: Some(name.into()),
            ..Default::default()
        }),
    );
    // SYSTEM, then the six-character name; the second `*?` means it loaded, and a bad
    // checksum would have printed `C` on the way.
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("SYSTEM\n".into()),
            until_text: Some("*?".into()),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("DEMO\n".into()),
            until_text: Some("*?".into()),
            timeout_ms: Some(30_000.0),
            ..Default::default()
        }),
    );

    let mem = call(
        &mut a,
        Request::Trs80Mem(trs80_agent::MemReq {
            addr: "0x7D00".into(),
            len: Some(want.len() as u16),
            ..Default::default()
        }),
    );
    let hex: String = want.iter().map(|b| format!("{b:02X} ")).collect();
    assert!(
        mem.contains(hex.trim()),
        "the ROM should have loaded exactly what the assembler produced.\nwant {}\ngot {mem}",
        hex.trim()
    );

    // And it runs.
    let out = call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            a: Some("0x2A".into()),
            ..Default::default()
        },
    );
    assert!(out.contains("returned after"), "{out}");
    assert!(
        out.contains("HL=3C40"),
        "it should have filled one row: {out}"
    );

    let _ = std::fs::remove_file(tmp(name));
    a.session.shutdown();
}

/// Assembly source in, machine code in memory, and BASIC calls it.
#[test]
fn assembly_source_is_assembled_into_memory_and_executes() {
    let mut a = booted();
    let out = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some(
                "        ORG 7D00h\n\
                 START:  LD HL,3E00h\n\
                         LD (HL),'A'\n\
                         RET\n\
                         END START\n"
                    .into(),
            ),
            ..Default::default()
        }),
    );
    assert!(out.contains("assembled 6 bytes"), "{out}");
    assert!(out.contains("entry=7D00"), "{out}");

    // Call it the way a Level II machine does: POKE the USR vector, not DEFUSR,
    // which is Disk BASIC only.
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("POKE 16526,0:POKE 16527,125:X=USR(0)\n".into()),
            ..Default::default()
        }),
    );
    let screen = call(
        &mut a,
        Request::Trs80Screen(trs80_agent::ScreenReq {
            region: Some(trs80_agent::RegionSpec::Cells([0, 8, 4, 1])),
            ..Default::default()
        }),
    );
    assert!(
        screen.contains('A'),
        "the routine should have run: {screen}"
    );

    // And the inverse: disassemble it back out.
    let src = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("asm".into()),
            name: Some("0x7D00".into()),
            len: Some(6),
            ..Default::default()
        }),
    );
    assert!(src.contains("LD   HL,3E00h"), "{src}");
    a.session.shutdown();
}

/// A tape written by the machine, read back by the machine.
#[test]
fn a_program_round_trips_through_a_cassette_file() {
    let name = "roundtrip.cas";
    let path = tmp(name);
    let _ = std::fs::remove_file(&path);
    let mut a = booted();

    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 PRINT\"TAPE\"\n".into()),
            ..Default::default()
        }),
    );

    // Arm the recorder, then let the ROM write the tape.
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "record".into(),
            deck: Some(0),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("CSAVE\"T\"\n".into()),
            timeout_ms: Some(60_000.0),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );
    let saved = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("cas".into()),
            path: Some(name.into()),
            ..Default::default()
        }),
    );
    assert!(saved.contains("wrote"), "{saved}");
    assert!(
        std::fs::metadata(&path).unwrap().len() > 200,
        "tape too short"
    );

    // Wipe the program, put the tape back in, and load it.
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("NEW\n".into()),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("cas".into()),
            path: Some(name.into()),
            deck: Some(0),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("CLOAD\"T\"\n".into()),
            timeout_ms: Some(60_000.0),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );

    let listed = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("bas".into()),
            ..Default::default()
        }),
    );
    assert!(listed.contains("10 PRINT\"TAPE\""), "loaded back: {listed}");

    let status = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["tape".into()]),
            ms: None,
        }),
    );
    // The deck reports the file name it was given, whatever `tmp` made it — and it is
    // deck *0*, the number the request used. A reply that renumbered it could not be
    // fed back in.
    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(status.contains(&format!("deck0 {name}")), "{status}");
    let _ = std::fs::remove_file(&path);
    a.session.shutdown();
}

/// The Model I has no sound chip; games toggle the cassette DAC. An agent has to be
/// able to ask what that sounded like without being handed a waveform.
#[test]
fn an_agent_can_ask_what_the_machine_sounded_like() {
    let mut a = booted();

    // A tone loop, exactly as a period game would write it.
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some(
                "        ORG 7D00h\n\
                 TONE:   LD B,80h\n\
                 CYCLE:  LD A,2\n\
                         OUT (0FFh),A\n\
                         LD C,50h\n\
                 .W1:    DEC C\n\
                         JR NZ,.W1\n\
                         XOR A\n\
                         OUT (0FFh),A\n\
                         LD C,50h\n\
                 .W2:    DEC C\n\
                         JR NZ,.W2\n\
                         DJNZ CYCLE\n\
                         RET\n\
                         END TONE\n"
                    .into(),
            ),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("POKE 16526,0:POKE 16527,125:X=USR(0)\n".into()),
            echo: Some("none".into()),
            ..Default::default()
        }),
    );

    let heard = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["audio".into()]),
            ms: Some(60_000.0),
        }),
    );
    assert!(heard.contains("segment"), "expected a tone, got: {heard}");
    assert!(heard.contains("tone"), "{heard}");
    // The loop is roughly 1.2 kHz; assert it reported something in the audible
    // range rather than a specific figure, which the delay constants pin loosely.
    let hz: u32 = heard
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_suffix("Hz")?
                .rsplit(' ')
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("no frequency in:\n{heard}"));
    assert!(
        (200..8000).contains(&hz),
        "{hz} Hz is not a plausible tone:\n{heard}"
    );
    a.session.shutdown();
}

/// Silence describes itself, and cheaply.
#[test]
fn a_quiet_machine_reports_silence() {
    let mut a = booted();
    let heard = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["audio".into()]),
            ms: Some(1_000.0),
        }),
    );
    assert!(heard.contains("silent"), "{heard}");
    assert!(
        heard.len() < 100,
        "a silence report should be tiny: {heard}"
    );
    a.session.shutdown();
}

/// The `PC=XXXX` in a `cpu` state line.
fn pc_of(cpu: &str) -> u16 {
    let hex = cpu
        .split("PC=")
        .nth(1)
        .and_then(|s| s.get(..4))
        .unwrap_or_else(|| panic!("no PC in {cpu}"));
    u16::from_str_radix(hex, 16).unwrap()
}

fn cpu_state(a: &mut Agent) -> String {
    call(
        a,
        Request::Trs80State(StateReq {
            what: Some(vec!["cpu".into()]),
            ms: None,
        }),
    )
}

fn peek(a: &mut Agent, addr: &str, len: u16, format: &str) -> String {
    call(
        a,
        Request::Trs80Mem(MemReq {
            addr: addr.into(),
            len: Some(len),
            format: Some(format.into()),
            ..Default::default()
        }),
    )
}

/// `call` restores every register, so a program that never returns is stopped dead
/// by the very mechanism that makes `call` safe. `start` is the other half: set the
/// program counter and leave it there.
#[test]
fn a_program_is_started_and_left_running() {
    let mut a = booted();
    load_asm(
        &mut a,
        " ORG 7D00h\nGO: LD HL,3C00h\n LD A,41h\nLOOP: LD (HL),A\n INC A\n JR LOOP\n END GO\n",
    );
    let out = call_at(
        &mut a,
        RunReq {
            start: Some("0x7D00".into()),
            ms: Some(20.0),
            ..Default::default()
        },
    );
    assert!(out.contains("started=7D00"), "{out}");
    assert!(
        !out.contains("timeout"),
        "a program still running is not a timeout: {out}"
    );

    // The program counter is inside the program, and the label overlay names it.
    let cpu = cpu_state(&mut a);
    assert!((0x7D00..=0x7D0F).contains(&pc_of(&cpu)), "{cpu}");
    assert!(cpu.contains("LOOP"), "{cpu}");

    // And it is still running between calls: the byte it hammers keeps changing.
    let before = peek(&mut a, "0x3C00", 1, "hex");
    call_at(
        &mut a,
        RunReq {
            ms: Some(5.0),
            echo: Some("none".into()),
            ..Default::default()
        },
    );
    let after = peek(&mut a, "0x3C00", 1, "hex");
    assert_ne!(before, after, "the started program should still be running");

    // The RESET button gets BASIC back, with the program in memory untouched.
    call_at(
        &mut a,
        RunReq {
            reset: Some("soft".into()),
            until: Some("idle".into()),
            echo: Some("none".into()),
            ..Default::default()
        },
    );
    basic_still_works(&mut a);
    a.session.shutdown();
}

/// A started program gets the stack it was given, which matters the moment it pushes.
#[test]
fn start_honours_sp() {
    let mut a = booted();
    load_asm(
        &mut a,
        " ORG 7D00h\nGO: LD (7E00h),SP\nHERE: JR HERE\n END GO\n",
    );
    let out = call_at(
        &mut a,
        RunReq {
            start: Some("0x7D00".into()),
            sp: Some("0x7F00".into()),
            ms: Some(1.0),
            ..Default::default()
        },
    );
    assert!(out.contains("started=7D00"), "{out}");
    let mem = peek(&mut a, "0x7E00", 2, "u16");
    assert!(mem.contains("7F00"), "{mem}");
    a.session.shutdown();
}

/// `start` owns the program counter, so it cannot share a request with the other
/// things that do — and it refuses rather than guessing which one wins.
#[test]
fn start_is_refused_alongside_call_reset_pause_or_registers() {
    let mut a = booted();
    let start = || Some(String::from("0x7D00"));
    for (req, why) in [
        (
            RunReq {
                start: start(),
                call: start(),
                ..Default::default()
            },
            "call",
        ),
        (
            RunReq {
                start: start(),
                reset: Some("hard".into()),
                ..Default::default()
            },
            "reset",
        ),
        (
            RunReq {
                start: start(),
                pause: Some(true),
                ..Default::default()
            },
            "pause",
        ),
        (
            RunReq {
                start: start(),
                hl: Some("0x1234".into()),
                ..Default::default()
            },
            "registers",
        ),
    ] {
        let e = a.dispatch(Request::Trs80Run(Box::new(req))).unwrap_err();
        assert!(format!("{e}").contains("start"), "{why}: {e}");
    }
    // None of them touched the machine.
    basic_still_works(&mut a);
    a.session.shutdown();
}

/// A halted CPU never fetches, so a bare change of program counter would leave it
/// halted for good. `start` wakes it.
#[test]
fn start_wakes_a_halted_cpu() {
    let mut a = booted();
    load_asm(&mut a, " ORG 7D00h\nGO: HALT\n END GO\n");
    let out = call_at(
        &mut a,
        RunReq {
            start: Some("0x7D00".into()),
            until: Some("halt".into()),
            ..Default::default()
        },
    );
    assert!(
        out.contains("started=7D00") && out.contains("halted"),
        "{out}"
    );

    load_asm(
        &mut a,
        " ORG 7D10h\nGO: LD HL,3C00h\nLOOP: LD (HL),41h\n JR LOOP\n END GO\n",
    );
    let out = call_at(
        &mut a,
        RunReq {
            start: Some("0x7D10".into()),
            ms: Some(5.0),
            ..Default::default()
        },
    );
    assert!(
        out.contains("started=7D10") && !out.contains("halted"),
        "{out}"
    );
    let cpu = cpu_state(&mut a);
    assert!((0x7D10..=0x7D1F).contains(&pc_of(&cpu)), "{cpu}");
    a.session.shutdown();
}

// ---------------------------------------------------------------------------
// Floppy disks
// ---------------------------------------------------------------------------

/// The serial reply carries what was sent, not just how much. The guide called it the only
/// way to see what went over a socket, and it gave only byte counts.
#[test]
fn the_serial_reply_shows_what_was_sent() {
    use trs80_core::serial::{format, status};
    let cfg = MachineConfig {
        ei: Some(trs80_core::EiConfig {
            rs232: true,
            ..trs80_core::EiConfig::default()
        }),
        ..MachineConfig::ei_48k()
    };
    let s = Session::spawn(cfg, Roms::embedded(), Speed::Unthrottled).unwrap();
    s.with(|ctx| ctx.serial.connect("loopback")).unwrap();
    let mut a = rooted(s);
    let source = format!(
        " ORG 7D00H\n\
         LD A,0EEH\n OUT (0E9H),A\n\
         LD A,0{:02X}H\n OUT (0EAH),A\n\
         LD HL,MSG\n\
         NEXT LD A,(HL)\n OR A\n RET Z\n LD B,A\n\
         WAIT IN A,(0EAH)\n AND 0{:02X}H\n JR Z,WAIT\n\
         LD A,B\n OUT (0EBH),A\n INC HL\n JR NEXT\n\
         MSG DB 'HELLO',0\n END 7D00H\n",
        format::WORD_LEN | format::PARITY_INHIBIT,
        status::TX_BUFFER_EMPTY
    );
    load_asm(&mut a, &source);
    call_at(
        &mut a,
        RunReq {
            call: Some("0x7D00".into()),
            ..Default::default()
        },
    );
    let out = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["serial".into()]),
            ..Default::default()
        }),
    );
    assert!(out.contains("sent 5 byte(s)"), "{out}");
    assert!(out.contains("sent \"HELLO\""), "{out}");
}

fn disk_agent() -> Agent {
    let cfg = MachineConfig::preset("ei-48k-disk").unwrap();
    let s = Session::spawn(cfg, Roms::embedded(), Speed::Unthrottled).unwrap();
    rooted(s)
}

fn file(op: &str, kind: &str, drive: usize, path: Option<std::path::PathBuf>) -> Request {
    Request::Trs80File(FileReq {
        op: op.into(),
        kind: Some(kind.into()),
        path,
        drive: Some(drive),
        ..Default::default()
    })
}

/// A blank image in the scratch directory. Returns the bare name, which is what a
/// request carries; `tmp` gives the absolute path for the test's own assertions.
fn blank_disk(name: &str) -> String {
    let image = trs80_disk::jv1::blank(35);
    std::fs::write(tmp(name), trs80_disk::Format::Dmk.write(&image).unwrap()).unwrap();
    name.to_string()
}

#[test]
fn a_disk_can_be_put_in_a_drive_and_taken_out_again() {
    let path = blank_disk("mount.dmk");
    let mut a = disk_agent();

    let loaded = call(&mut a, file("load", "disk", 1, Some(path.clone().into())));
    assert!(loaded.contains("drive1"), "{loaded}");
    assert!(loaded.contains("mount.dmk"), "{loaded}");

    let state = call(
        &mut a,
        Request::Trs80State(StateReq {
            ms: None,
            what: Some(vec!["disk".into()]),
        }),
    );
    assert!(state.contains("drive1"), "{state}");
    assert!(state.contains("track 0"), "{state}");
    assert!(state.contains("drive0 empty"), "{state}");
    assert!(state.contains("density=single"), "{state}");

    let ejected = call(&mut a, file("eject", "disk", 1, None));
    assert!(ejected.contains("drive1 ejected"), "{ejected}");
    let _ = std::fs::remove_file(tmp(&path));
}

/// The state lists the drives and decks the machine has, and only those, as empty. A bare
/// 16K machine was told it had an empty deck 1, which it cannot select.
#[test]
fn the_state_lists_only_the_drives_and_decks_there_are() {
    let mut a = agent();
    let bare = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["tape".into()]),
            ms: None,
        }),
    );
    assert!(
        bare.contains("deck0 empty") && !bare.contains("deck1"),
        "{bare}"
    );
    let mut d = disk_agent();
    let fitted = call(
        &mut d,
        Request::Trs80State(StateReq {
            what: Some(vec!["disk".into()]),
            ms: None,
        }),
    );
    assert!(
        fitted.contains("drive1 empty") && !fitted.contains("drive2"),
        "{fitted}"
    );
}

/// A deck number in a reply is the number a request would use.
///
/// Input was 0-based and every reply was 1-based, so a model that read `deck2` from a
/// reply and passed it back was told "deck 2 does not exist; there are two, 0 and 1".
/// The floppy drives were 0-based on both sides all along; tape was the lone exception.
#[test]
fn cassette_decks_are_numbered_the_same_way_coming_back() {
    // Deck 1 is the Expansion Interface's, so the machine has one.
    let mut a = disk_agent();
    let name = "numbering.cas";
    // Any CAS-shaped bytes will do; nothing here reads the tape back.
    std::fs::write(tmp(name), [0u8; 64]).unwrap();

    let loaded = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("cas".into()),
            path: Some(name.into()),
            deck: Some(1),
            ..Default::default()
        }),
    );
    assert!(loaded.contains("deck1"), "{loaded}");

    let state = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["tape".into()]),
            ms: None,
        }),
    );
    assert!(state.contains("deck0 empty"), "{state}");
    assert!(state.contains(&format!("deck1 {name}")), "{state}");

    let ejected = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "eject".into(),
            kind: Some("cas".into()),
            deck: Some(1),
            ..Default::default()
        }),
    );
    assert!(ejected.contains("deck1 ejected"), "{ejected}");
    let _ = std::fs::remove_file(tmp(name));
}

/// An armed watchpoint stops the run.
///
/// `trs80_debug op:"watch"` armed the ranges and the README advertised the feature, but
/// nothing in the workspace ever put `Stop::Watchpoint` into a `StopSet` — so the machine
/// ran past every watched access and the run ended on its deadline instead.
#[test]
fn an_armed_watchpoint_stops_the_run() {
    let mut a = booted();
    // The keyboard matrix, which the ROM polls continuously at the READY prompt, so a
    // plain run reaches it without anything having to be typed.
    let armed = call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "watch".into(),
            addr: Some("0x3800".into()),
            end: Some("0x38FF".into()),
            write: Some(false),
            ..Default::default()
        }),
    );
    assert!(armed.contains("3800"), "{armed}");

    let out = call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            ms: Some(2000.0),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    assert!(
        out.contains("watch="),
        "the run did not stop on the watchpoint: {out}"
    );

    // And with none armed, a run is not cut short by a stop nobody asked for.
    call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "unwatch".into(),
            ..Default::default()
        }),
    );
    let out = call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            ms: Some(50.0),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    assert!(!out.contains("watch="), "{out}");
}

/// The file tool reaches its root and nothing else.
///
/// Paths in a request are chosen by a language model, and a model's input is not
/// trustworthy — a fetched page or text an untrusted disk image printed to the screen can
/// carry an instruction. Unconfined, `load bas` reads any file into RAM where `trs80_mem`
/// reads it straight back out, and `save` writes model-chosen bytes anywhere.
#[test]
fn the_file_tool_refuses_paths_outside_its_root() {
    let mut a = disk_agent();
    for (path, want) in [
        ("/etc/passwd", "absolute"),
        ("../../../etc/passwd", "leaves the file root"),
        ("sub/../../escape.dmk", "leaves the file root"),
    ] {
        let err = a
            .dispatch(file("load", "disk", 0, Some(path.into())))
            .expect_err("must be refused")
            .to_string();
        assert!(err.contains(want), "{path} gave {err:?}");
        // And the message says where the caller may write instead.
        assert!(err.contains("name a path inside"), "{path} gave {err:?}");
    }

    // A save is refused before it writes anything, not after.
    let escape = std::env::temp_dir().join("trs80-escape-proof.jv1");
    let _ = std::fs::remove_file(&escape);
    assert!(a
        .dispatch(file("save", "disk", 0, Some(escape.clone())))
        .is_err());
    assert!(!escape.exists(), "a refused save still wrote the file");
}

/// A drive is not a deck, and asking for one that is not on the cable says so.
#[test]
fn a_drive_that_does_not_exist_is_refused() {
    let mut a = disk_agent();
    let err = a
        .dispatch(Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("disk".into()),
            path: Some("nowhere.dmk".into()),
            drive: Some(9),
            ..Default::default()
        }))
        .unwrap_err()
        .to_string();
    assert!(err.contains("drive 9"), "{err}");
}

/// Writing goes by the extension, because there the name is the instruction.
#[test]
fn saving_a_disk_needs_a_container_in_the_name() {
    let path = blank_disk("save.dmk");
    let mut a = disk_agent();
    call(&mut a, file("load", "disk", 0, Some(path.clone().into())));

    let err = a
        .dispatch(file("save", "disk", 0, Some("copy.dsk".into())))
        .unwrap_err()
        .to_string();
    assert!(err.contains(".jv1"), "{err}");

    let ok = call(&mut a, file("save", "disk", 0, Some("copy.jv1".into())));
    assert!(ok.contains("JV1"), "{ok}");
    assert_eq!(
        trs80_disk::detect::sniff(&std::fs::read(tmp("copy.jv1")).unwrap()),
        Some(trs80_disk::Format::Jv1)
    );
    let _ = std::fs::remove_file(tmp(&path));
    let _ = std::fs::remove_file(tmp("copy.jv1"));
}

/// A machine with no controller says so rather than reporting four empty drives.
#[test]
fn a_machine_with_no_controller_says_so() {
    let mut a = agent();
    let state = call(
        &mut a,
        Request::Trs80State(StateReq {
            ms: None,
            what: Some(vec!["disk".into()]),
        }),
    );
    assert!(state.contains("no floppy controller"), "{state}");
}

/// The reply header is built from the machine, not from the published view.
///
/// The view is republished at the end of a slice and a mailbox job runs at the start of
/// one, so a header taken from it describes the machine as it was *before* whatever the
/// reply is about. A checkpoint restore makes that visible in one step: it rewinds the
/// clock, so a stale header quotes the abandoned timeline instead of the restored one.
///
/// `v=` is the field that makes this more than cosmetic — a caller passes it straight
/// back as `since:`, so a wrong version silently corrupts the next delta read.
#[test]
fn the_header_describes_the_machine_after_the_call_not_before() {
    let mut a = booted();
    let millis = |h: &str| -> f64 {
        h.split_once("t=")
            .and_then(|(_, r)| r.split_once("ms"))
            .and_then(|(n, _)| n.parse().ok())
            .unwrap_or_else(|| panic!("no t= in {h:?}"))
    };

    let at_save = millis(&call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            name: Some("mark".into()),
            ..Default::default()
        }),
    ));

    // Somewhere well past the checkpoint.
    let after_run = millis(&call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            ms: Some(3000.0),
            echo: Some("none".into()),
            ..Default::default()
        })),
    ));
    assert!(after_run > at_save + 2000.0, "the run did not advance");

    // Restoring rewinds the clock. The header must report where the machine now is.
    let restored = millis(&call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            name: Some("mark".into()),
            ..Default::default()
        }),
    ));
    // Against the abandoned timeline rather than against `at_save`, because these
    // sessions run `Speed::Unthrottled` and the machine keeps going between mailbox
    // turns: the snapshot is taken in one turn and the header read in the next, so
    // `at_save` is always somewhat *later* than the moment the checkpoint holds, by a
    // margin that grows with how loaded the machine is. Requiring the two to match
    // within 100 ms passed on an idle box and failed 17 runs in 20 under a full
    // `cargo test --workspace`, which is a property of the clock and not of the bug.
    //
    // The bug is unambiguous either way: a header taken from the published view quotes
    // the timeline that was just thrown away, so `restored` would come back at roughly
    // `after_run` instead of undoing the 3000 ms run.
    assert!(
        after_run - restored > 2000.0,
        "the header still quotes the abandoned timeline: restored to {restored}ms, \
         with the run at {after_run}ms and the checkpoint taken around {at_save}ms"
    );
}

/// The header's state word describes the machine, not the caller.
///
/// It used to be derived from `running_job` — whether an agent run was in flight — so a
/// BASIC program executing flat out between two tool calls was reported as `idle`. A
/// caller deciding whether to wait was told the opposite of the truth.
#[test]
fn a_running_program_is_not_reported_as_idle() {
    let mut a = booted();
    // The header is the first line; the body below it can end in anything.
    let state = |h: &str| {
        h.lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_string()
    };

    // At the prompt, the ROM sits in its keyboard-wait loop.
    let at_prompt = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["cpu".into()]),
            ..Default::default()
        }),
    );
    assert_eq!(state(&at_prompt), "idle", "{at_prompt}");

    // A program that never returns to the prompt.
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("10 GOTO 10\n".into()),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("RUN\n".into()),
            timeout_ms: Some(600.0),
            ..Default::default()
        }),
    );
    let running = call(
        &mut a,
        Request::Trs80State(StateReq {
            what: Some(vec!["cpu".into()]),
            ..Default::default()
        }),
    );
    assert_eq!(
        state(&running),
        "running",
        "a machine executing 10 GOTO 10 is not idle: {running}"
    );
}

/// `call` with an explicit `sp` must not invent an unbalanced stack.
///
/// The entry CPU was saved before the `sp` override was applied, so the teardown
/// compared the SP the routine came back with against the machine's *old* one. A bare
/// `RET` — the most balanced routine there is — was reported as off by whatever the
/// caller had moved SP by. The warning is advertised in the guide as the tool's headline
/// check, so a false one sends the reader hunting a bug that is not there.
#[test]
fn a_balanced_call_with_a_supplied_sp_reports_no_warning() {
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80Mem(MemReq {
            addr: "0x7D00".into(),
            data: Some("C9".into()), // RET
            ..Default::default()
        }),
    );
    let out = call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            call: Some("0x7D00".into()),
            sp: Some("0x7F00".into()),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    assert!(out.contains("SP=7F00"), "the override did not take: {out}");
    assert!(
        !out.contains("unbalanced"),
        "a bare RET is balanced, whatever SP it ran on: {out}"
    );
}

/// `call` with an explicit `sp` puts the machine's own SP back afterwards.
///
/// The CPU saved for the restore was the one with the override already applied, so after
/// the call the machine sat on the caller's stack: at `READY`, a call with `sp:0x7F00`
/// left BASIC running on a stack it never set up, against the tool's promise that the
/// machine is put back exactly as it was.
#[test]
fn a_call_with_a_supplied_sp_puts_the_machines_sp_back() {
    let mut a = booted();
    let sp = |a: &mut Agent| -> String {
        let cpu = call(
            a,
            Request::Trs80State(StateReq {
                what: Some(vec!["cpu".into()]),
                ms: None,
            }),
        );
        let at = cpu.find("SP=").expect("the readout names SP");
        cpu[at..at + 7].to_string()
    };
    // Parked on `JR $`, which touches no stack, so SP holds still between the two reads.
    // At READY the keyboard loop is in and out of subroutines and SP moves on its own.
    call(
        &mut a,
        Request::Trs80Mem(MemReq {
            addr: "0x7D00".into(),
            data: Some("C9 18 FE".into()), // RET, then JR $ at 7D01
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            start: Some("0x7D01".into()),
            ms: Some(1.0),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    let before = sp(&mut a);
    call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            call: Some("0x7D00".into()),
            sp: Some("0x7F00".into()),
            echo: Some("none".into()),
            ..Default::default()
        })),
    );
    assert_eq!(sp(&mut a), before, "the call left SP at the override");
}

/// A wait that expires says so, and one that is satisfied does not.
///
/// `settle_idle` returns `Ok(())` on an exhausted budget and `Agent::run` reports a
/// deadline only in the header, so a caller that cannot read this back has no way to
/// tell a finished load from one it gave up on. The CLI fails a command on it.
#[test]
fn a_run_that_hits_its_ceiling_reports_it() {
    let mut a = booted();

    let expired = a
        .dispatch(Request::Trs80Run(Box::new(RunReq {
            until_text: Some("NEVER ON THIS SCREEN".into()),
            timeout_ms: Some(50.0),
            echo: Some("none".into()),
            ..Default::default()
        })))
        .unwrap();
    assert!(
        expired.timed_out(),
        "a needle that never appears should time out: {}",
        expired.header
    );

    // READY is already on screen at the prompt, so this matches on the first check.
    let matched = a
        .dispatch(Request::Trs80Run(Box::new(RunReq {
            until_text: Some("READY".into()),
            timeout_ms: Some(5_000.0),
            echo: Some("none".into()),
            ..Default::default()
        })))
        .unwrap();
    assert!(
        !matched.timed_out(),
        "a satisfied wait is not a timeout: {}",
        matched.header
    );

    a.session.shutdown();
}

/// **A silent failure, now audible.** Assembling above the installed RAM used to report
/// success and load nothing at all.
///
/// The `("load", "cmd")` arm has read its writes back since it was written, with a comment
/// explaining that `poke` drops a write to RAM that is not fitted and says nothing. The
/// `asm` arm never did.
#[test]
fn assembling_above_the_installed_ram_says_so() {
    let mut a = booted();
    // The default machine here is 16K, so RAM ends at 7FFF.
    let out = load_asm(&mut a, " ORG 9000h\nGO: DEFB 1,2,3\n END GO\n");
    assert!(
        out.contains("9000-9002 did not store"),
        "it has to name the range that vanished: {out}"
    );
    assert!(
        out.contains("past the top"),
        "and say why, in terms of this machine: {out}"
    );
    // The bytes really are not there.
    let mem = call(
        &mut a,
        Request::Trs80Mem(MemReq {
            addr: "0x9000".into(),
            len: Some(3),
            ..Default::default()
        }),
    );
    assert!(!mem.contains("01 02 03"), "{mem}");
    a.session.shutdown();
}

/// Video RAM assembles perfectly and is still the wrong place, so the reply says which —
/// and then the readback catches something I had not expected it to.
///
/// I wrote this test expecting "draw on the screen" and *no* lost range, on the grounds that
/// video RAM is memory and stores what you put in it. It does not. Without the lowercase
/// modification video RAM is **seven bits wide**: `Video::write` drops `D6` and
/// `Video::read` regenerates it, so `DEFB 1,2,3` reads back as 65, 66, 67. Machine code is
/// full of bytes with bit 6 clear, so a program assembled into video RAM is not merely in
/// the wrong place — it is corrupted on the way in, and the readback is what notices.
#[test]
fn assembling_into_video_ram_is_called_out() {
    let mut a = booted();
    let out = load_asm(&mut a, " ORG 3C00h\nGO: DEFB 1,2,3\n END GO\n");
    assert!(
        out.contains("draw on the screen"),
        "this is not where a program goes: {out}"
    );
    assert!(
        out.contains("3C00-3C02 did not store"),
        "and seven-bit video RAM cannot even hold these bytes: {out}"
    );
    a.session.shutdown();
}

/// Every error, not the first eight joined into one sentence.
///
/// This is the specific defect that made the old path unusable for an editor: a list you
/// click through needs each problem separately, with its own line.
#[test]
fn every_assembly_error_is_reported_not_just_the_first_eight() {
    let mut a = booted();
    let mut src = String::from(" ORG 7D00h\n");
    for i in 0..12 {
        src.push_str(&format!(" LD A,MISSING{i}\n"));
    }
    let e = a
        .dispatch(Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some(src),
            ..Default::default()
        }))
        .expect_err("twelve undefined symbols is a failure");
    let text = e.to_string();
    for i in 0..12 {
        assert!(
            text.contains(&format!("MISSING{i}")),
            "MISSING{i} is missing from the report: {text}"
        );
    }
    // And each one carries a column, so a caller can point at the token.
    assert!(text.contains("column "), "{text}");
    a.session.shutdown();
}

/// A save over a file that is there replaces it whole, through a new file, and says so.
///
/// Overwriting is the documented contract, and the chat and the RetroStack skills rely on it,
/// so it stays (decision 3 of the sweep at bc72d53). What changes is how and what is said: the
/// write went through `fs::write`, which truncated in place and wrote through a hard link to
/// whatever file outside the root shared the inode, and the reply read the same whether a file
/// had been made or one had been replaced.
#[test]
fn a_save_over_a_file_replaces_it_whole_and_says_so() {
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 PRINT \"NEW\"\n".into()),
            ..Default::default()
        }),
    );
    let target = tmp("replaced.bas");
    std::fs::write(&target, b"10 PRINT \"OLD\"\n").unwrap();
    // A second name for the same file, as a hard link outside the root would be.
    let twin = tmp("replaced-twin.bas");
    let _ = std::fs::remove_file(&twin);
    std::fs::hard_link(&target, &twin).unwrap();

    let said = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("bas".into()),
            path: Some("replaced.bas".into()),
            ..Default::default()
        }),
    );
    assert!(
        said.contains("replaced"),
        "the reply says a file was replaced: {said}"
    );
    let now = std::fs::read_to_string(&target).unwrap();
    assert!(now.contains("NEW"), "the new program is in the file: {now}");
    assert_eq!(
        std::fs::read_to_string(&twin).unwrap(),
        "10 PRINT \"OLD\"\n",
        "and a hard link to the old file is left as it was"
    );

    // A save to a name that is free says it wrote one.
    let _ = std::fs::remove_file(tmp("fresh.bas"));
    let said = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("bas".into()),
            path: Some("./fresh.bas".into()),
            ..Default::default()
        }),
    );
    assert!(
        said.contains("wrote") && !said.contains("replaced"),
        "{said}"
    );
    for p in [target, twin, tmp("fresh.bas")] {
        let _ = std::fs::remove_file(p);
    }
}

/// A save never names a hidden file. `.git/config`, `.env` and `.ssh` are the files a
/// prompt-injected model would aim at, and nothing the tool is for needs a name with a dot
/// in front. `./x` is not one of them: that dot is the folder itself.
#[test]
fn a_save_to_a_hidden_name_is_refused() {
    let mut a = booted();
    for path in [".git/config", ".env", "sub/.hidden.bas"] {
        let err = a
            .dispatch(Request::Trs80File(FileReq {
                op: "save".into(),
                kind: Some("bas".into()),
                path: Some(path.into()),
                ..Default::default()
            }))
            .expect_err("a hidden name is refused")
            .to_string();
        assert!(err.contains(path) && err.contains("dot"), "{path}: {err}");
    }
    assert!(!tmp(".env").exists(), "and nothing was written");
}

/// A source file far larger than any program is refused from its size, before any of it is
/// read: the file tool read whole files with no limit.
#[test]
fn a_source_file_too_large_to_be_one_is_refused_unread() {
    let mut a = booted();
    let p = tmp("huge.bas");
    std::fs::File::create(&p)
        .unwrap()
        .set_len(64 << 20)
        .unwrap();
    let e = a
        .dispatch(Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            path: Some("huge.bas".into()),
            ..Default::default()
        }))
        .unwrap_err()
        .to_string();
    let _ = std::fs::remove_file(&p);
    assert!(e.contains("huge.bas") && e.contains("more than"), "{e}");
}

/// An armed watchpoint stops whatever run reaches it, a call included, and says so.
///
/// Only `trs80_run`'s plain runs added the watchpoint to their stops, so a call (and typing,
/// a settle or a step over) ran straight past the watched write, and the hit it left behind
/// stopped some later run at an address with nothing to do with it.
#[test]
fn a_watchpoint_stops_a_call_that_reaches_it() {
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some("\tORG\t7D00h\n\tLD\tA,1\n\tLD\t(7E00h),A\n\tRET\n".into()),
            ..Default::default()
        }),
    );
    call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "watch".into(),
            addr: Some("0x7E00".into()),
            write: Some(true),
            ..Default::default()
        }),
    );
    let out = call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            call: Some("0x7D00".into()),
            ..Default::default()
        })),
    );
    assert!(out.contains("stopped on the watchpoint at 7E00"), "{out}");
}

/// An INCLUDE resolves through the file root, so a link inside it cannot lead out.
///
/// `load asm` with a path read each INCLUDE as `parent.join(name)` straight off the disk.
/// The assembler refuses an absolute name or one with `..`, but a link inside the root
/// pointing out of it passed both checks, and up to twenty error lines then echoed what
/// it led to: a way to read files the root exists to keep out of reach.
#[cfg(unix)]
#[test]
fn an_include_cannot_follow_a_link_out_of_the_root() {
    let base = std::env::temp_dir().join(format!("trs80-include-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(base.join("secret.txt"), "TOPSECRET LINE\n").unwrap();
    std::os::unix::fs::symlink("..", root.join("up")).unwrap();
    std::fs::write(root.join("x.asm"), "        INCLUDE \"up/secret.txt\"\n").unwrap();

    let s = Session::spawn(
        MachineConfig::base_16k(),
        Roms::embedded(),
        Speed::Unthrottled,
    )
    .unwrap();
    let mut a = Agent::with_root(s, &Roms::embedded(), Root::new(&root).unwrap()).unwrap();
    let said = match a.dispatch(Request::Trs80File(FileReq {
        op: "load".into(),
        kind: Some("asm".into()),
        path: Some("x.asm".into()),
        ..Default::default()
    })) {
        Ok(r) => r.to_text(),
        Err(e) => e.to_string(),
    };
    let _ = std::fs::remove_dir_all(&base);
    assert!(said.contains("cannot resolve INCLUDE"), "{said}");
    assert!(!said.contains("TOPSECRET"), "{said}");
}

/// `trs80_key` says when what it was told to wait for never came.
///
/// The guide's main recipe is `RUN` with `until_text "READY"`. The idle settle returned
/// the same way whether the text arrived or its budget ran out, and the text settle's
/// outcome was thrown away, so a program that never finished looked exactly like one that
/// did. The header now carries the same `timeout` note `trs80_run` gives.
#[test]
fn a_key_wait_that_never_matches_says_timeout() {
    let mut a = booted();
    let wait = |a: &mut Agent, settle: &str, needle: &str| {
        a.dispatch(Request::Trs80Key(KeyReq {
            text: Some("\n".into()),
            settle: Some(settle.into()),
            until_text: Some(needle.into()),
            timeout_ms: Some(50.0),
            echo: Some("none".into()),
            ..Default::default()
        }))
        .unwrap_or_else(|e| panic!("{e}"))
    };
    for settle in ["idle", "text"] {
        let never = wait(&mut a, settle, "NEVER");
        assert!(never.timed_out(), "{settle}: {}", never.to_text());
        let ready = wait(&mut a, settle, "READY");
        assert!(!ready.timed_out(), "{settle}: {}", ready.to_text());
    }
}

/// A disassembly decodes its last instruction from the bytes really there.
///
/// `trs80_mem` read exactly `len` bytes and fed zeros past them, so an instruction that
/// started inside the range and ended after it was decoded with made-up operands:
/// `addr 0 len 4` showed `JP 0074h` where the ROM holds `JP 0674h`. Plausible, and wrong.
#[test]
fn a_disassembly_reads_its_last_instruction_whole() {
    let mut a = booted();
    let dis = call(
        &mut a,
        Request::Trs80Mem(trs80_agent::MemReq {
            addr: "0".into(),
            len: Some(4),
            format: Some("disasm".into()),
            ..Default::default()
        }),
    );
    // The header names the routine and its jump, so look at the instruction's own line.
    let jump = dis
        .lines()
        .find(|l| l.starts_with("0002"))
        .unwrap_or_else(|| panic!("no line at 0002: {dis}"));
    assert!(jump.contains("JP") && jump.contains("0674h"), "{dis}");
    a.session.shutdown();
}

/// `save asm` writes source that assembles back to the same bytes, wherever it came from.
///
/// It wrote `ORG C000h`, which the assembler reads as a name, not a number, and used ROM
/// symbol names such as `SET/RESET/POINT` as labels, which are not names at all.
#[test]
fn saved_assembly_reassembles_above_9fff_and_across_rom_symbols() {
    let s = Session::spawn(
        MachineConfig::preset("ei-48k").unwrap(),
        Roms::embedded(),
        Speed::Unthrottled,
    )
    .unwrap();
    let mut a = rooted(s);
    let save = |a: &mut Agent, at: &str, len: u16| -> String {
        let text = call(
            a,
            Request::Trs80File(FileReq {
                op: "save".into(),
                kind: Some("asm".into()),
                name: Some(at.into()),
                len: Some(len),
                ..Default::default()
            }),
        );
        text.split_once('\n')
            .map(|(_, b)| b.to_string())
            .unwrap_or(text)
    };
    let bytes_at = |a: &mut Agent, at: u16, n: usize| -> Vec<u8> {
        a.session.with(move |ctx| ctx.machine.read_bytes(at, n))
    };
    let reassembled = |body: &str| -> Vec<u8> {
        trs80_asm::assemble(body, trs80_asm::Options::default())
            .unwrap_or_else(|e| panic!("the saved source did not assemble: {e:?}\n{body}"))
            .image
            .segments
            .iter()
            .flat_map(|s| s.bytes.clone())
            .collect()
    };

    // LD HL,3C00h / LD B,40h / here: LD (HL),A / INC HL / DJNZ here / RET, at C000h.
    let code = [0x21, 0x00, 0x3C, 0x06, 0x40, 0x77, 0x23, 0x10, 0xFC, 0xC9];
    a.session
        .with(move |ctx| ctx.machine.write_bytes(0xC000, &code));
    let body = save(&mut a, "0xC000", code.len() as u16);
    assert!(body.contains("ORG 0C000h"), "{body}");
    assert_eq!(reassembled(&body), code, "{body}");

    // The ROM around SET/RESET/POINT, which branches into it.
    let body = save(&mut a, "0x0100", 0x80);
    let rom = bytes_at(&mut a, 0x0100, reassembled(&body).len());
    assert_eq!(reassembled(&body), rom, "{body}");
    a.session.shutdown();
}

/// A disk put in a machine with no floppy controller is refused, not reported as loaded.
///
/// `DiskHost::insert` kept the image, but with no controller it reached no drive, and the
/// reply fell back to a bare "loaded". On `base-16k`, the default for `serve` and `mcp`, a
/// disk "loaded" and nothing could ever read it.
#[test]
fn a_disk_is_refused_by_a_machine_with_no_controller() {
    let path = blank_disk("nocontroller.dmk");
    let mut a = agent();
    let refused = a
        .dispatch(file("load", "disk", 0, Some(path.clone().into())))
        .map(|r| r.to_text())
        .unwrap_err()
        .to_string();
    assert!(refused.contains("floppy controller"), "{refused}");

    let mut fitted = disk_agent();
    let loaded = call(
        &mut fitted,
        file("load", "disk", 0, Some(path.clone().into())),
    );
    assert!(loaded.contains("drive0 loaded"), "{loaded}");
    let _ = std::fs::remove_file(tmp(&path));
}

/// One disk image in two drives: the second copy comes up write-protected, and the reply says
/// which drive holds the file. Both could write it, and each wrote its whole image back over
/// the other's.
#[test]
fn a_disk_already_in_a_drive_goes_into_another_write_protected() {
    let path = blank_disk("twodrives.dmk");
    let mut a = disk_agent();
    let first = call(&mut a, file("load", "disk", 0, Some(path.clone().into())));
    assert!(!first.contains("write protected"), "{first}");
    let second = call(&mut a, file("load", "disk", 1, Some(path.clone().into())));
    assert!(
        second.contains("drive1 loaded") && second.contains("drive0 holds the same file"),
        "{second}"
    );
    let _ = std::fs::remove_file(tmp(&path));
}

/// A call that another caller's run cuts short says so, not that it never returned.
///
/// With the chat, an agent and the browser sharing one machine, a second run cancels the
/// first. The call was told it ran out of time and reported "did NOT return within" the ten
/// minutes it had been given, after a fraction of a second.
#[test]
fn a_call_another_caller_cuts_short_says_so() {
    let mut a = booted();
    // JR $ — a routine that never returns.
    a.session
        .with(|ctx| ctx.machine.write_bytes(0x7D00, &[0x18, 0xFE]));
    let other = a.session.clone();
    let calling = std::thread::spawn(move || {
        call(
            &mut a,
            Request::Trs80Run(Box::new(RunReq {
                call: Some("0x7D00".into()),
                ms: Some(600_000.0),
                ..Default::default()
            })),
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    other
        .run(trs80_host::RunRequest::for_cycles(1_000))
        .unwrap();
    let said = calling.join().unwrap();
    assert!(said.contains("another caller started a run"), "{said}");
    assert!(said.contains(" cancelled"), "the header says so: {said}");
    other.shutdown();
}

/// `drop` and `list` are for checkpoints, and `eject` and `record` for tapes: an op given a
/// kind it does nothing to is refused. `drop` with `kind:"disk"` deleted the checkpoint
/// called `default` and said `dropped "default"`; and dropping a checkpoint that was never
/// there said the same.
#[test]
fn an_op_is_refused_for_a_kind_it_does_nothing_to() {
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            ..Default::default()
        }),
    );
    let refused = a.dispatch(Request::Trs80File(FileReq {
        op: "drop".into(),
        kind: Some("disk".into()),
        ..Default::default()
    }));
    assert!(refused.is_err(), "drop of a disk was accepted");
    let kept = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "list".into(),
            ..Default::default()
        }),
    );
    assert!(kept.contains("default"), "the checkpoint went: {kept}");
    let gone = a.dispatch(Request::Trs80File(FileReq {
        op: "drop".into(),
        name: Some("never-saved".into()),
        ..Default::default()
    }));
    assert!(gone.is_err(), "a checkpoint that was not there was dropped");
    for op in ["eject", "record"] {
        let refused = a.dispatch(Request::Trs80File(FileReq {
            op: op.into(),
            kind: Some("snapshot".into()),
            ..Default::default()
        }));
        assert!(refused.is_err(), "{op} of a snapshot was accepted");
    }
}

/// `call` runs until the routine returns, so it is refused alongside what it would ignore.
/// With `pause:true` it paused the machine and answered `ok` without calling anything.
#[test]
fn call_is_refused_alongside_what_it_would_ignore() {
    let mut a = booted();
    for extra in [
        RunReq {
            pause: Some(true),
            ..Default::default()
        },
        RunReq {
            until_text: Some("READY".into()),
            ..Default::default()
        },
        RunReq {
            until: Some("idle".into()),
            ..Default::default()
        },
        RunReq {
            since: Some(1),
            ..Default::default()
        },
    ] {
        let req = RunReq {
            call: Some("0x7D00".into()),
            ..extra
        };
        let said = a.dispatch(Request::Trs80Run(Box::new(req.clone())));
        assert!(said.is_err(), "{req:?} was accepted");
    }
}

/// A write that memory does not keep is reported. `wrote=N` came back for bytes written to ROM
/// or to RAM the machine does not have, where nothing was stored.
#[test]
fn a_write_memory_does_not_keep_is_reported() {
    let mut a = booted();
    let said = call(
        &mut a,
        Request::Trs80Mem(MemReq {
            addr: "0x9000".into(),
            data: Some("AABB".into()),
            ..Default::default()
        }),
    );
    assert!(said.contains("not_stored=9000-9001"), "{said}");
    let kept = call(
        &mut a,
        Request::Trs80Mem(MemReq {
            addr: "0x7D00".into(),
            data: Some("AABB".into()),
            ..Default::default()
        }),
    );
    assert!(
        kept.contains("wrote=2") && !kept.contains("not_stored"),
        "{kept}"
    );
}

/// A watch whose end comes before its start is refused: it armed a range that could never
/// fire and answered "watching 7D10-7D00".
#[test]
fn a_reversed_watch_is_refused() {
    let mut a = booted();
    let said = a.dispatch(Request::Trs80Debug(DebugReq {
        op: "watch".into(),
        addr: Some("0x7D10".into()),
        end: Some("0x7D00".into()),
        ..Default::default()
    }));
    assert!(said.is_err(), "a reversed range was armed");
}

/// The `delta` echo trims its rows, as a screen read does: it kept every row's trailing
/// blanks, sixty-four characters a row whatever was on it.
#[test]
fn the_delta_echo_is_trimmed() {
    let mut a = booted();
    let said = call(
        &mut a,
        Request::Trs80Key(KeyReq {
            text: Some("PRINT 1\n".into()),
            echo: Some("delta".into()),
            ..Default::default()
        }),
    );
    assert!(said.lines().all(|l| !l.ends_with(' ')), "{said:?}");
}

/// `call` takes the tighter of `ms` and `timeout_ms`, as `run` does.
///
/// `run` was changed to use both; `call` still used `timeout_ms.or(ms)`, so
/// `{call, ms:1, timeout_ms:10000}` ran a looping routine for ten seconds of emulated time
/// where the same pair on `run` stopped after one millisecond.
#[test]
fn a_call_takes_the_tighter_of_ms_and_timeout_ms() {
    let mut a = booted();
    // JR $ — a routine that never returns.
    a.session
        .with(|ctx| ctx.machine.write_bytes(0x7D00, &[0x18, 0xFE]));
    let said = call(
        &mut a,
        Request::Trs80Run(Box::new(RunReq {
            call: Some("0x7D00".into()),
            ms: Some(1.0),
            timeout_ms: Some(10_000.0),
            ..Default::default()
        })),
    );
    assert!(said.contains("within 1ms"), "{said}");
    a.session.shutdown();
}

/// Step over runs a repeating block instruction to its end, as the window's does.
///
/// The agent's `over` only ran to a return address for text starting `CALL` or `RST`, so
/// `LDIR` was stepped one byte at a time while the desktop debugger, which reads the opcode,
/// completed it.
#[test]
fn step_over_completes_a_block_copy() {
    let mut a = booted();
    // Held still: an unthrottled session runs on between calls.
    a.session.pause();
    a.session.with(|ctx| {
        ctx.machine.write_bytes(0x7D00, &[0xED, 0xB0, 0x00]); // LDIR; NOP
        ctx.machine.cpu.pc = 0x7D00;
        ctx.machine.cpu.set_hl(0x7E00);
        ctx.machine.cpu.set_de(0x7F00);
        ctx.machine.cpu.set_bc(5);
    });
    let said = call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "over".into(),
            ..Default::default()
        }),
    );
    assert!(said.contains("stepped over to 7D02"), "{said}");
    assert_eq!(a.session.with(|ctx| ctx.machine.cpu.bc()), 0);
    a.session.shutdown();
}

/// Step over `RST 08h` comes back after the byte Level II puts behind it.
///
/// SYNCHR returns past its inline byte; the stop was set one byte on, which nothing returns
/// to, and the step "ran out of time".
#[test]
fn step_over_rst_08_returns_after_the_inline_byte() {
    let mut a = booted();
    // Held still: an unthrottled session runs on between calls.
    a.session.pause();
    a.session.with(|ctx| {
        // The relay SYNCHR goes through, replaced by one that only skips the byte.
        ctx.machine.write_bytes(0x4000, &[0xE3, 0x23, 0xE3, 0xC9]);
        ctx.machine.write_bytes(0x7D00, &[0xCF, 0x41, 0x00]); // RST 08h; DEFB 'A'; NOP
        ctx.machine.cpu.pc = 0x7D00;
    });
    let said = call(
        &mut a,
        Request::Trs80Debug(trs80_agent::DebugReq {
            op: "over".into(),
            ..Default::default()
        }),
    );
    assert!(said.contains("stepped over to 7D02"), "{said}");
    a.session.shutdown();
}

/// A file a person named is opened with the root moved to its folder, and the root comes back
/// afterwards, on a failure as well as a success: a model's reach must not be left wherever
/// the last dialog pointed.
#[test]
fn a_file_opened_where_it_is_leaves_the_root_where_it_was() {
    let mut a = agent();
    let home = a.root().path().to_path_buf();
    let away = std::env::temp_dir().join(format!("trs80-file-at-{}", std::process::id()));
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("ok.asm"), " ORG 7D00H\nGO RET\n END GO\n").unwrap();

    let load = |kind: &str| FileReq {
        op: "load".into(),
        kind: Some(kind.into()),
        ..Default::default()
    };
    let r = a.file_at(&away.join("ok.asm"), load("asm")).expect("loads");
    assert_eq!(r.entry(), Some(0x7D00));
    assert_eq!(a.root().path(), home, "put back after a success");

    let e = a
        .file_at(&away.join("missing.asm"), load("asm"))
        .expect_err("there is no such file");
    assert!(e.to_string().contains("missing.asm"), "{e}");
    assert_eq!(a.root().path(), home, "put back after a failure");

    let e = a
        .file_at(&away.join("gone").join("x.asm"), load("asm"))
        .expect_err("there is no such folder");
    assert!(e.to_string().contains("gone"), "{e}");
    assert_eq!(
        a.root().path(),
        home,
        "and when the folder cannot be opened"
    );
    let _ = std::fs::remove_dir_all(&away);
}

/// A bare file name is in the folder the process was started in: its parent is "", which
/// cannot be opened as a folder, so a Load, Save or Load file of one failed in the window.
#[test]
fn a_bare_file_name_is_in_the_working_folder() {
    use std::path::Path;
    let parts = |p: &str| {
        trs80_agent::folder_and_name(Path::new(p)).map(|(d, f)| (d.to_path_buf(), f.to_owned()))
    };
    assert_eq!(parts("game.bas"), Some((".".into(), "game.bas".into())));
    assert_eq!(parts("a/b.state"), Some(("a".into(), "b.state".into())));
    assert_eq!(parts("/x/y"), Some(("/x".into(), "y".into())));
    assert_eq!(parts("/"), None);
    assert_eq!(parts(""), None);
}

fn debug(a: &mut Agent, op: &str, addr: Option<&str>, end: Option<&str>) -> String {
    call(
        a,
        Request::Trs80Debug(DebugReq {
            op: op.into(),
            addr: addr.map(Into::into),
            end: end.map(Into::into),
            ..Default::default()
        }),
    )
}

/// A watch is listed by `breaks` and taken back by its address, one range at a time; a bare
/// `unwatch` still clears them all. `unwatch` cleared every range whatever it was given, and
/// nothing listed them, so a watch armed and forgotten stopped runs with no way to see why.
#[test]
fn a_watch_is_listed_and_removed_on_its_own() {
    let mut a = agent();
    debug(&mut a, "watch", Some("0x3C00"), Some("0x3FFF"));
    debug(&mut a, "watch", Some("0x7D00"), None);
    let listed = debug(&mut a, "breaks", None, None);
    assert!(listed.contains("watch 3C00-3FFF w"), "{listed}");
    assert!(listed.contains("watch 7D00-7D00 w"), "{listed}");

    let removed = debug(&mut a, "unwatch", Some("0x7D00"), None);
    assert!(removed.contains("7D00"), "{removed}");
    let listed = debug(&mut a, "breaks", None, None);
    assert!(listed.contains("watch 3C00-3FFF w"), "{listed}");
    assert!(!listed.contains("7D00"), "{listed}");

    debug(&mut a, "unwatch", None, None);
    let listed = debug(&mut a, "breaks", None, None);
    assert!(!listed.contains("watch"), "{listed}");
}

/// `stop` ends a recording, as the window's Stop does: the deck no longer shows REC, and a
/// save writes the take recorded before it, not what the machine wrote afterwards. Nothing
/// could stop one: the deck stayed armed, and a save wrote everything since arming.
#[test]
fn a_recording_is_stopped_and_the_save_keeps_only_its_take() {
    let name = "stopped.cas";
    let path = tmp(name);
    let _ = std::fs::remove_file(&path);
    let mut a = booted();
    call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("bas".into()),
            source: Some("10 PRINT\"TAPE\"\n".into()),
            ..Default::default()
        }),
    );
    let csave = |a: &mut Agent| {
        call(
            a,
            Request::Trs80Key(KeyReq {
                text: Some("CSAVE\"T\"\n".into()),
                timeout_ms: Some(60_000.0),
                echo: Some("none".into()),
                ..Default::default()
            }),
        )
    };
    let tape = |a: &mut Agent| {
        call(
            a,
            Request::Trs80State(StateReq {
                what: Some(vec!["tape".into()]),
                ms: None,
            }),
        )
    };
    let file = |a: &mut Agent, op: &str| {
        call(
            a,
            Request::Trs80File(FileReq {
                op: op.into(),
                deck: Some(0),
                ..Default::default()
            }),
        )
    };

    file(&mut a, "record");
    assert!(tape(&mut a).contains("REC"), "{}", tape(&mut a));
    csave(&mut a);
    let stopped = file(&mut a, "stop");
    assert!(stopped.contains("stopped"), "{stopped}");
    assert!(!tape(&mut a).contains("REC"), "{}", tape(&mut a));
    csave(&mut a);
    let saved = call(
        &mut a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("cas".into()),
            path: Some(name.into()),
            ..Default::default()
        }),
    );
    assert!(saved.contains("wrote"), "{saved}");

    // A BASIC file opens with the sync byte and three D3s: one program, not two.
    let bytes = std::fs::read(&path).unwrap();
    let starts = bytes
        .windows(4)
        .filter(|w| *w == [0xA5, 0xD3, 0xD3, 0xD3])
        .count();
    assert_eq!(starts, 1, "the take holds {starts} programs");
    let _ = std::fs::remove_file(&path);
}

fn save_cmd(a: &mut Agent, path: &str, start: Option<&str>, len: Option<u16>) -> String {
    call(
        a,
        Request::Trs80File(FileReq {
            op: "save".into(),
            kind: Some("cmd".into()),
            path: Some(path.into()),
            name: start.map(Into::into),
            len,
            ..Default::default()
        }),
    )
}

/// The last program put in memory is written as a /CMD, which reads back with the same bytes
/// and entry point, and loads in another machine; given a start and a length, that much memory
/// as it is now. `save cmd` was refused as "not something that can be done to a cmd".
#[test]
fn a_program_is_saved_as_a_cmd_and_loads_back_the_same() {
    let mut a = booted();
    load_asm(
        &mut a,
        "        ORG 7D00H\nDATA:   DB 1,2,3\nSTART:  LD A,42\n        RET\n        END START\n",
    );
    let saved = save_cmd(&mut a, "saved.cmd", None, None);
    assert!(saved.contains("wrote"), "{saved}");
    let image = trs80_asm::out::read_cmd(&std::fs::read(tmp("saved.cmd")).unwrap()).unwrap();
    assert_eq!(image.entry, Some(0x7D03));
    assert_eq!(image.segments[0].org, 0x7D00);
    let bytes: Vec<u8> = image
        .segments
        .iter()
        .flat_map(|s| s.bytes.clone())
        .collect();
    assert_eq!(bytes, [1, 2, 3, 0x3E, 42, 0xC9]);

    let mut b = booted();
    let loaded = call(
        &mut b,
        Request::Trs80File(FileReq {
            op: "load".into(),
            kind: Some("cmd".into()),
            path: Some("saved.cmd".into()),
            ..Default::default()
        }),
    );
    assert!(loaded.contains("entry=7D03"), "{loaded}");

    let ranged = save_cmd(&mut a, "range.cmd", Some("0x7D03"), Some(3));
    assert!(ranged.contains("wrote"), "{ranged}");
    let image = trs80_asm::out::read_cmd(&std::fs::read(tmp("range.cmd")).unwrap()).unwrap();
    assert_eq!(image.entry, Some(0x7D03));
    assert_eq!(image.segments[0].bytes, [0x3E, 42, 0xC9]);
    let _ = std::fs::remove_file(tmp("saved.cmd"));
    let _ = std::fs::remove_file(tmp("range.cmd"));
}

/// A folder in the media library that could not be read is named in the reply and in its
/// data, as `trs80 media list` names it. It was left out, so a permissions problem read as
/// a short list.
#[cfg(unix)]
#[test]
fn a_media_folder_that_cannot_be_read_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch().join("media-unreadable");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("locked")).unwrap();
    std::fs::write(dir.join("game.cas"), [0u8; 64]).unwrap();
    let locked = dir.join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Someone who reads everything regardless, root in a container, cannot see the case.
    if std::fs::read_dir(&locked).is_ok() {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let mut a = agent().with_media(trs80_host::MediaLibrary::from_dirs(vec![dir.clone()]));
    let out = a.dispatch(Request::Trs80File(FileReq {
        op: "list".into(),
        kind: Some("media".into()),
        ..Default::default()
    }));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let out = out.unwrap();
    let text = out.to_text();
    assert!(
        text.contains("could not read") && text.contains("locked"),
        "{text}"
    );
    assert!(text.contains("game.cas"), "{text}");
    let data = out.data.expect("data");
    let named = data["unreadable"].as_array().expect("an unreadable list");
    assert!(
        named
            .iter()
            .any(|d| d.as_str().unwrap_or("").contains("locked")),
        "{data}"
    );
}

/// A blank disk is made and put in a drive, as this machine formats one: JV1 for a `.dsk` on
/// a machine without a doubler. An existing file is kept unless forced. The window and
/// `trs80 disk new` could make one; the agent could not.
#[test]
fn a_blank_disk_is_made_and_put_in_a_drive() {
    let s = Session::spawn(
        MachineConfig::preset("ei-48k-disk").unwrap(),
        Roms::embedded(),
        Speed::Unthrottled,
    )
    .unwrap();
    let mut a = rooted(s);
    let _ = std::fs::remove_file(tmp("blank-new.dsk"));
    let new = || {
        Request::Trs80File(FileReq {
            op: "new".into(),
            kind: Some("disk".into()),
            path: Some("blank-new.dsk".into()),
            drive: Some(0),
            ..Default::default()
        })
    };
    let made = call(&mut a, new());
    assert!(made.contains("blank") && made.contains("JV1"), "{made}");
    let len = std::fs::metadata(tmp("blank-new.dsk")).unwrap().len();
    // Ten 256-byte sectors on each of the drive's own tracks, 40 on this preset.
    let tracks = MachineConfig::preset("ei-48k-disk")
        .unwrap()
        .ei
        .unwrap()
        .disk
        .drives[0]
        .tracks;
    assert_eq!(len, u64::from(tracks) * 10 * 256);
    assert!(
        a.dispatch(new()).is_err(),
        "a disk that is there was formatted over"
    );
    let _ = std::fs::remove_file(tmp("blank-new.dsk"));
}

/// Memory is searched as the window's Find box searches it: text in the machine's display
/// codes, a 16-bit word or bytes, from an address through a length. Nothing could search.
#[test]
fn memory_is_searched_from_an_address() {
    let mut a = booted();
    load_asm(
        &mut a,
        "        ORG 7D00H\nSTART:  LD HL,7D00H\n        RET\nMSG:    DB 'SCORE'\n        END START\n",
    );
    let mut find = |what: &str| {
        call(
            &mut a,
            Request::Trs80Mem(MemReq {
                addr: "0x7D00".into(),
                len: Some(16),
                find: Some(what.into()),
                ..Default::default()
            }),
        )
    };
    assert!(find("\"SCORE\"").contains("7D04"), "text");
    assert!(find("=7D00").contains("7D01"), "word");
    assert!(find("21 00 7D").contains("7D00"), "bytes");
    assert!(find("\"NOWHERE\"").contains("not found"), "missing");
}

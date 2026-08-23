//! A whole MCP session, many times over, with the machine threads oversubscribed.
//!
//! This exists because a single observed failure of the stdio-session test could not
//! be reproduced by repeating it — the interesting condition is not repetition but
//! *contention*, many emulator threads competing while each one free-runs unthrottled
//! between tool calls. Running the scenario inside one process across more workers
//! than the machine has cores is far more sensitive than running the test binary
//! again, and it is where a scheduling-dependent bug would show.
//!
//! Set `WORKERS` and `ROUNDS` in the environment to turn it up when hunting something.

use trs80_core::{MachineConfig, Roms};
use trs80_host::{Session, Speed};
use trs80_mcp::serve;

const INPUT: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"trs80_run","arguments":{"reset":"hard","until_text":"MEM SIZE"}}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"trs80_key","arguments":{"text":"\n","until_text":"READY"}}}"#,
    "\n",
);

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn many_sessions_survive_contention() {
    let workers = env("WORKERS", 12);
    let rounds = env("ROUNDS", 8);

    let handles: Vec<_> = (0..workers)
        .map(|w| std::thread::spawn(move || one_worker(w, rounds)))
        .collect();
    let failures: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(
        failures,
        0,
        "{failures} of {} sessions did not reach the BASIC prompt",
        workers * rounds
    );
}

fn one_worker(worker: usize, rounds: usize) -> usize {
    let mut failures = 0usize;
    for i in 0..rounds {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let mut agent = trs80_agent::Agent::new(session, &Roms::embedded()).unwrap();
        let mut out = Vec::new();
        serve(&mut agent, std::io::Cursor::new(INPUT), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let replies: Vec<&str> = text.lines().collect();

        // The keystroke answering MEMORY SIZE has to have registered, which means the
        // sign-on banner is on screen by the time the reply comes back.
        if replies.len() != 3 || !replies[2].contains("R/S L2 BASIC") {
            failures += 1;
            eprintln!("worker {worker} round {i}: {} replies", replies.len());
            if let Some(r) = replies.get(2) {
                eprintln!("{}", &r[..r.len().min(1600)]);
            }
        }
        agent.session.shutdown();
    }
    failures
}

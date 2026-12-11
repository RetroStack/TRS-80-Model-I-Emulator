//! `trs80 tool`: one agent call per argument, each reply printed as a model reads it.

use super::*;

#[derive(Args)]
pub(crate) struct ToolArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
    /// Skip the MEM SIZE prompt; leave the machine at cold start. Use this when
    /// the calls answer the prompt themselves, e.g. to reserve memory.
    #[arg(long)]
    pub(crate) no_boot: bool,
    /// One or more tool calls as JSON, e.g. '{"tool":"trs80_screen"}'.
    pub(crate) calls: Vec<String>,
}

pub(crate) fn tool(args: ToolArgs) -> Result<()> {
    if args.calls.is_empty() {
        eprintln!(
            "trs80: no calls were given, so nothing was done; pass each as JSON, as in \
             trs80 tool '{{\"tool\":\"trs80_screen\"}}'"
        );
    }
    let (session, mut agent) = booted_agent(&args.machine, !args.no_boot)?;

    let mut failed = false;
    for call in &args.calls {
        match agent.dispatch_json(call) {
            Ok(r) => {
                println!("{}", r.header);
                // A body ends the line it is on, so consecutive replies do not run
                // together — `START=7D00` and the next `ok t=…` were one line before.
                if let Some(text) = r.text_body() {
                    println!("{text}");
                } else if let Body::Image { mime, base64 } = &r.body {
                    println!("[{mime}, {} base64 chars]", base64.len())
                }
                // The typed values behind the prose. Only the HTTP front end ever saw
                // these, so a script driving `trs80 tool` had to recover an entry
                // point by splitting English that the assembler had handed over as a
                // number a few frames earlier. After the body, because the prose is
                // what a person is reading and this is for whatever comes next.
                if let Some(data) = &r.data {
                    println!("data {data}");
                }
            }
            // To stderr, and remembered: a script that runs `trs80 tool … && …` must see
            // a failed call as a failed command, not a success with an error printed to
            // stdout.
            Err(e) => {
                eprintln!("error: {e}");
                failed = true;
            }
        }
    }
    end_session(&args.machine, &session);
    if failed {
        bail!("one or more tool calls failed");
    }
    Ok(())
}

/// Turn the escapes a shell user would write into the control characters the
/// keyboard mapper expects.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('b') => out.push('\u{8}'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

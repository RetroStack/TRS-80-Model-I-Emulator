//! What the command line says to a person: replies without their header, warnings on stderr, and
//! diagnostic lists.

/// A reply, for a person: its body, and how a run ended in words when it did not simply
/// finish. The header (`ok t=… v=… cur=… idle`) is written for a model; only `tool` prints it.
pub(crate) fn for_people(out: &trs80_agent::Response) -> String {
    let body = out.body_text();
    let ended = out.header.split_whitespace().skip(1).find_map(|t| match t {
        "no-return" | "timeout" => Some("it had not finished when the time ran out"),
        "breakpoint" => Some("it stopped at a breakpoint"),
        "watch" => Some("a watchpoint stopped it"),
        "halted" => Some("the CPU halted"),
        "cancelled" => Some("another run cancelled it"),
        _ => None,
    });
    match ended {
        Some(e) if body.is_empty() => e.to_string(),
        Some(e) => format!("{body}\n({e})"),
        None => body,
    }
}

/// Say something about the run on stderr, every line starting `trs80: ` as the warnings do.
/// stdout is the screen, or the protocol, and nothing else.
pub(crate) fn say(text: &str) {
    for line in text.lines() {
        eprintln!("trs80: {line}");
    }
}

/// Say, once a run, that a folder named with `--media-dir` is not there. The library leaves a
/// missing folder out without a word, so a mistyped path gave an empty list. The environment's
/// folder and `./media` stay quiet: nobody typed them.
pub(crate) fn warn_missing_media_dir(dir: &std::path::Path) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !dir.is_dir() {
        SAID.call_once(|| {
            eprintln!(
                "trs80: --media-dir {} is not a folder, so the media library leaves it out",
                dir.display()
            )
        });
    }
}

/// A source's diagnostics on stderr, twenty at most and then how many more, and an error naming
/// the file and the count. `asm` and `basic tokenize` share it: `basic` joined twenty into one
/// error, with no count and no file. Printed rather than returned, so anyhow does not put its
/// `Error:` before each line that already says `error:`.
pub(crate) fn diagnostics<D: std::fmt::Display>(
    errs: &[D],
    path: &std::path::Path,
    verb: &str,
) -> anyhow::Error {
    const SHOWN: usize = 20;
    for d in errs.iter().take(SHOWN) {
        eprintln!("{d}");
    }
    let more = errs.len().saturating_sub(SHOWN);
    if more > 0 {
        eprintln!("... and {more} more");
    }
    anyhow::anyhow!(
        "{} did not {verb} ({} error{})",
        path.display(),
        errs.len(),
        if errs.len() == 1 { "" } else { "s" }
    )
}

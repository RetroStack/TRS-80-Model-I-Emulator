//! `trs80_file`: everything that crosses between the machine and a file.
//!
//! Unrelated container families in one `match (op, kind)` — checkpoints and snapshots of
//! machine state, BASIC and assembler source, `/CMD` programs, cassettes, floppy images and
//! the media library. It is the largest single unit in the crate and shares nothing with the other
//! six handlers except the `Agent` it hangs off, which is why it is its own file.
//!
//! Everything here reads `r.path`, and every one of those paths was chosen by a
//! language model. They are resolved against [`crate::root`] once, at the top, rather
//! than at each of the eleven sinks below — see the note there.

use super::*;

impl Agent {
    pub(super) fn file(&mut self, mut r: FileReq) -> Result<Response, ToolError> {
        // A save never names a hidden file. `.git/config`, `.env` and `~/.ssh` are where a
        // prompt-injected model would aim, and nothing this tool is for needs a name with a
        // dot in front. Only a name: `./x.bas` starts with the folder itself, which is a
        // `CurDir`, not a `Normal` component, and stays valid.
        if r.op == "save" {
            if let Some(p) = &r.path {
                let hidden = p.components().any(|c| {
                    matches!(c, std::path::Component::Normal(name)
                        if name.to_string_lossy().starts_with('.'))
                });
                if hidden {
                    return Err(bad(format!(
                        "{}: a save never names a hidden file, one starting with a dot",
                        p.display()
                    )));
                }
            }
        }
        // Every filesystem sink below reads `r.path`, and the request came from a model.
        // Resolving here rather than at each sink is deliberate: there are eleven of
        // them, and a new one added later is confined without anyone remembering to.
        if let Some(p) = r.path.take() {
            let resolved = self.root.resolve(&p).map_err(|e| {
                bad(format!(
                    "{}: {e} — name a path inside {}",
                    p.display(),
                    self.root.path().display()
                ))
            })?;
            r.path = Some(resolved);
        }
        let kind = r.kind.as_deref().unwrap_or("checkpoint");
        let name = r.name.clone().unwrap_or_else(|| "default".into());
        // Values an in-process caller wants, filled in by the arms that have any.
        let mut data: Option<serde_json::Value> = None;

        let text = match (r.op.as_str(), kind) {
            // ---- the media library -------------------------------------------------
            //
            // A folder someone pointed the emulator at, listed and loaded *by label*.
            // The labels come from the library's own scan and `MediaLibrary::resolve`
            // is the only thing that turns one back into a path — so nothing here can
            // name a file, and `--file-root` keeps its exact meaning for every other
            // kind. With no library configured both arms refuse and say how to get one.
            ("list", "media") => {
                let library = self.need_media()?;
                let scan = library.scan();
                let rows: Vec<serde_json::Value> = scan
                    .items
                    .iter()
                    .map(|i| {
                        serde_json::json!({
                            "name": i.label,
                            "kind": i.media.tag(),
                            "loadable": i.media.loadable(),
                            // Why a row cannot be loaded, in the library's words, for a
                            // front end to show rather than guess; null when it can be.
                            "why": i.media.why_not(),
                            "bytes": i.bytes,
                        })
                    })
                    .collect();
                // Folders the crawl could not open, said rather than left out: a permissions
                // problem otherwise reads as a short list, or as nothing found.
                let unreadable: Vec<String> = scan
                    .unreadable
                    .iter()
                    .map(|d| d.display().to_string())
                    .collect();
                data = Some(serde_json::json!({
                    "items": rows,
                    "total": scan.total,
                    "dirs": library
                        .dirs()
                        .iter()
                        .map(|d| d.display().to_string())
                        .collect::<Vec<_>>(),
                    "unreadable": unreadable,
                }));
                let could_not = if unreadable.is_empty() {
                    String::new()
                } else {
                    format!("\ncould not read: {}", unreadable.join(", "))
                };
                if scan.items.is_empty() {
                    format!("no media found. Searched {}{could_not}", show_dirs(library))
                } else {
                    let mut lines: Vec<String> = scan
                        .items
                        .iter()
                        .map(|i| {
                            format!(
                                "{:<8} {:>8}  {}{}",
                                i.media.tag(),
                                i.bytes,
                                i.label,
                                i.media
                                    .why_not()
                                    .map(|_| "  (cannot be loaded)")
                                    .unwrap_or("")
                            )
                        })
                        .collect();
                    if scan.truncated() {
                        lines.push(format!("showing {} of {}", scan.items.len(), scan.total));
                    }
                    lines.join("\n") + &could_not
                }
            }
            ("load", "media") => {
                let Some(label) = r.name.clone() else {
                    return Err(bad(
                        "load media needs a name — one of the names `op:\"list\" \
                         kind:\"media\"` reports",
                    ));
                };
                let library = self.need_media()?.clone();
                let Some(path) = library.resolve(&label) else {
                    return Err(bad(format!(
                        "{label:?} is not in the library. `op:\"list\" kind:\"media\"` \
                         says what is; searched {}",
                        show_dirs(&library)
                    )));
                };
                let media = trs80_host::Media::of_path(&path);
                if let Some(why) = media.why_not() {
                    return Err(bad(format!("{label}: {why}")));
                }
                // Re-enter with the concrete kind, rooted at the file's own directory —
                // the same move `--load` makes for an absolute path, and for the same
                // reason: `Root` refuses one, so the root goes to the file rather than
                // the file coming to the root.
                let inner = FileReq {
                    op: "load".into(),
                    // A file with no loader was refused above.
                    kind: Some(media.load_kind(&path).unwrap_or("cas").into()),
                    deck: r.deck,
                    drive: r.drive,
                    r#type: r.r#type,
                    force: r.force,
                    ..Default::default()
                };
                let out = self.file_at(&path, inner)?;
                data = out.data.clone();
                // The body alone: `to_text` prepends the header, and this reply gets one
                // of its own on the way out, so using it would nest two.
                let inner = match &out.body {
                    Body::Text(t) => t.trim().to_string(),
                    _ => String::new(),
                };
                format!("{label}: {inner}")
            }
            ("save", "checkpoint") => {
                let n = name.clone();
                self.session.with(move |ctx| {
                    let snap = ctx.machine.snapshot();
                    ctx.checkpoints.insert(n, snap);
                });
                format!("checkpoint {name:?} saved")
            }
            ("load", "checkpoint") => {
                let n = name.clone();
                // Two different failures, and they used to collapse into one `bool` and
                // come back as `no checkpoint "x"`. A `ConfigMismatch` means the
                // checkpoint is right there and the *machine* has changed underneath it
                // — telling someone their checkpoint does not exist sends them looking
                // for the wrong thing entirely. `SnapshotError` already words both
                // cases, so this returns what it says.
                let outcome =
                    self.session
                        .with(move |ctx| match ctx.checkpoints.get(&n).cloned() {
                            Some(s) => Some(ctx.machine.restore(&s)),
                            None => None,
                        });
                match outcome {
                    None => return Err(ToolError::NoCheckpoint(name)),
                    Some(Err(e)) => {
                        return Err(ToolError::CheckpointRefused {
                            name,
                            why: e.to_string(),
                        })
                    }
                    Some(Ok(())) => {}
                }
                self.seen = None; // its screen version no longer matches ours
                format!("restored {name:?}")
            }
            ("list", "checkpoint") => self.session.with(|ctx| {
                if ctx.checkpoints.is_empty() {
                    "no checkpoints".into()
                } else {
                    ctx.checkpoints
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                }
            }),
            ("drop", "checkpoint") => {
                let n = name.clone();
                // Said when there was nothing to drop: "dropped" for a name never saved reads
                // as success to a caller that misspelled it.
                if self
                    .session
                    .with(move |ctx| ctx.checkpoints.remove(&n))
                    .is_none()
                {
                    return Err(ToolError::NoCheckpoint(name));
                }
                format!("dropped {name:?}")
            }
            ("save", "snapshot") => {
                let path = super::check::need_path(&r, "save snapshot")?;
                let bytes = self.session.with(|ctx| {
                    postcard::to_allocvec(&ctx.machine.snapshot()).map_err(|e| e.to_string())
                });
                let replaced = super::check::write_file(&path, &bytes.map_err(bad)?)?;
                format!("{} {}", super::check::wrote(replaced), path.display())
            }
            ("load", "snapshot") => {
                let path = super::check::need_path(&r, "load snapshot")?;
                let bytes = super::check::read_file(&path)?;
                let shown = path.display().to_string();
                let snap = snapshot_from(&bytes).map_err(|e| bad(format!("{shown}: {e}")))?;
                self.session
                    .with(move |ctx| ctx.machine.restore(&snap))
                    .map_err(|e| bad(format!("{shown}: {e}")))?;
                self.seen = None;
                format!("restored {}", path.display())
            }
            ("load", "bas") => {
                let src = super::check::source_or_path(&r, "load bas")?;
                if r.r#type {
                    // The old path, kept for a machine that is not at READY: type the
                    // program in through the keyboard. Correct, but it costs about
                    // 65 ms of emulated debounce per character.
                    let lines = src.lines().count();
                    for line in src.lines() {
                        self.key(KeyReq::typing(format!("{line}\n")))?;
                    }
                    format!("{lines} line(s) typed")
                } else {
                    self.inject_basic(&src)?
                }
            }
            ("save", "bas") => {
                let (tokens, image) = self.session.with(|ctx| {
                    let m = &ctx.machine;
                    let (start, end) = (
                        m.read_u16(trs80_basic::TXTTAB),
                        m.read_u16(trs80_basic::VARTAB),
                    );
                    let image: Vec<u8> = (start..end).map(|a| m.peek(a)).collect();
                    (
                        trs80_basic::Tokens::from_rom_or_level2(&m.roms().system),
                        image,
                    )
                });
                let program = trs80_basic::Program::from_image(&image)
                    .map_err(|e| bad(format!("no BASIC program in memory: {e}")))?;
                let text = trs80_basic::detokenize(&program, &tokens);
                match &r.path {
                    Some(p) => {
                        let lines = program.lines.len();
                        if super::check::write_file(p, text.as_bytes())? {
                            format!("replaced {} with {lines} line(s)", p.display())
                        } else {
                            format!("wrote {lines} line(s) to {}", p.display())
                        }
                    }
                    None => text,
                }
            }
            // The container the assembler writes, read back. A `/CMD` is binary, so
            // unlike `bas` and `asm` it can only arrive as a path — `source` is a
            // `String`.
            ("load", "cmd") => {
                let path = &super::check::need_path(&r, "load cmd")?;
                let bytes = super::check::read_file(path)?;
                let image = trs80_asm::out::read_cmd(&bytes)
                    .map_err(|e| bad(format!("{}: {e}", path.display())))?;
                self.program = Some(image.clone());
                // Where the bytes did not stick: a `/CMD` with a segment above 7FFF on a
                // 16K machine would otherwise report "loaded N bytes" half missing.
                let (wrote, lost) = crate::asm::write_segments(&self.session, &image.segments);
                self.seen = None;
                data = Some(serde_json::json!({
                    "entry": image.entry,
                    "bytes": wrote,
                    "segments": image.segments.len(),
                    "not_stored": lost,
                }));
                let entry = super::check::entry_note(image.entry);
                let missing = if lost.is_empty() {
                    String::new()
                } else {
                    format!(
                        " — but {} did not store: no RAM fitted there, so the program \
                         is incomplete",
                        lost.join(", ")
                    )
                };
                format!(
                    "loaded {wrote} bytes in {} segment(s){entry}{missing}",
                    image.segments.len()
                )
            }
            // The container `load cmd` reads, written: the last program `load asm` or `load
            // cmd` put in memory, as it was loaded; or, given `name` (a start address) and
            // `len`, that much memory as it is now, entered at its start.
            ("save", "cmd") => {
                let Some(path) = &r.path else {
                    return Err(bad("save cmd needs a path"));
                };
                let image = match &r.name {
                    Some(s) => {
                        let start = crate::encode::addr("start address (name)", s)?;
                        let len = r.len.filter(|&n| n > 0).ok_or_else(|| {
                            bad("save cmd from a start address (name) needs len, the bytes to write")
                        })?;
                        if usize::from(start) + usize::from(len) > 0x10000 {
                            return Err(bad(format!(
                                "{start:04X} plus {len} bytes runs past FFFF"
                            )));
                        }
                        let bytes = self.session.with(move |ctx| {
                            (0..len)
                                .map(|i| ctx.machine.peek(start.wrapping_add(i)))
                                .collect::<Vec<u8>>()
                        });
                        trs80_asm::Image {
                            segments: vec![trs80_asm::Segment { org: start, bytes }],
                            entry: Some(start),
                        }
                    }
                    None => self.program.clone().ok_or_else(|| {
                        bad(
                            "nothing to save: load asm or load cmd first, or give name (a start \
                             address) and len",
                        )
                    })?,
                };
                // The name a /CMD carries, from the file's own: six characters, as the format
                // keeps them.
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_ascii_uppercase())
                    .unwrap_or_default();
                let bytes = trs80_asm::out::cmd(&image, &stem).map_err(|e| bad(e.to_string()))?;
                let n: usize = image.segments.iter().map(|s| s.bytes.len()).sum();
                data = Some(serde_json::json!({
                    "entry": image.entry,
                    "bytes": n,
                    "segments": image.segments.len(),
                }));
                let entry = super::check::entry_note(image.entry);
                if super::check::write_file(path, &bytes)? {
                    format!("replaced {} with {n} bytes{entry}", path.display())
                } else {
                    format!("wrote {n} bytes{entry} to {}", path.display())
                }
            }
            ("load", "asm") => {
                let src = super::check::source_or_path(&r, "load asm")?;
                // A source file may INCLUDE its neighbours; a `source` string has no
                // directory to resolve against, so INCLUDE is only available when a
                // path was given. The crate never names a filesystem itself.
                //
                // Each name goes through the root, as the source's own path did. The
                // assembler refuses an absolute name or one with `..`, but a link inside
                // the root pointing out of it passed both, and the error lines then
                // echoed what it led to. Refused here, the reply says it cannot resolve
                // the INCLUDE.
                let dir = r
                    .path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .and_then(|p| p.strip_prefix(self.root.path()).ok())
                    .map(|p| p.to_path_buf());
                let root = self.root.clone();
                let origin = match &r.name {
                    Some(s) => encode::addr("origin", s)?,
                    None => trs80_asm::Options::default().origin,
                };
                let ram_top = self.session.with(|ctx| ctx.machine.config().ram.top());
                let built = crate::asm::build(
                    &src,
                    origin,
                    ram_top,
                    dir.map(|d| -> trs80_asm::IncludeResolver {
                        Box::new(move |name: &str| {
                            let path = root.resolve(&d.join(name)).map_err(|e| e.to_string())?;
                            super::check::read_text(&path).map_err(|e| e.to_string())
                        })
                    }),
                );

                // Every error, not the first eight joined into a sentence. A caller that
                // cannot glance at the source is the one that most needs all of them, and
                // this arm used to hand back `.take(8).join("\n")`.
                if !built.report.ok {
                    let lines = built.report.problems.iter().map(problem_line).collect();
                    let text = super::cut_list(lines, 20, built.report.truncated);
                    return Err(bad(text.trim_end().to_string()));
                }

                let loaded = crate::asm::load(&self.session, &built, crate::asm::Start::Leave);
                // Labels for the code just written, so `trs80_mem as:"disasm"` reads
                // the way the ROM around it already does. Replaces the previous set:
                // assembling again means the old code is gone.
                self.symbols.set(crate::asm::labels(&built).iter().cloned());
                self.program = built.image().cloned();
                self.seen = None;

                let report = &built.report;
                let entry = super::check::entry_note(report.entry);
                // The same facts, typed — now including where each segment went, which
                // this arm used to discard, and what did not stay written.
                data = Some(serde_json::json!({
                    "entry": report.entry,
                    "bytes": loaded.wrote,
                    "segments": report.segments.len(),
                    "placements": report.segments,
                    "not_stored": loaded.lost,
                    "origin": report.origin,
                    "ram_top": report.ram_top,
                }));
                // The names, not just how many. A caller that has just assembled
                // something needs the addresses to call and to read.
                let mut names: Vec<&crate::asm::SymRow> =
                    report.symbols.iter().filter(|s| s.is_address).collect();
                names.sort_by_key(|s| s.value);
                let listed: Vec<String> = names
                    .iter()
                    .take(24)
                    .map(|s| format!("{}={:04X}", s.name, s.value))
                    .collect();
                let more = names.len().saturating_sub(listed.len());
                // Warnings first, because they change what the rest of the reply means:
                // the byte count below is still right, but some of those bytes covered
                // others. A model is the one caller that cannot glance at the source to
                // notice, so dropping these — as this arm did — left it with no signal
                // at all. Bounded like the error path above it, and like it says how many
                // more there were: a model told of eight could not know of thirty.
                let warned = super::cut_list(
                    report.problems.iter().map(problem_line).collect(),
                    8,
                    report.truncated,
                );
                // Where the bytes would not run, and where they did not stay. The `cmd`
                // arm has read its writes back since it was written; this one never did,
                // so assembling above the installed RAM reported success and loaded
                // nothing at all.
                let placed: String = report
                    .segments
                    .iter()
                    .filter(|s| !s.lands)
                    .map(|s| format!("\n{}", s.note))
                    .collect();
                let missing = if loaded.lost.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n{} did not store, so the program is incomplete",
                        loaded.lost.join(", ")
                    )
                };
                format!(
                    "{warned}assembled {} bytes into {} segment(s){entry}{placed}{missing}\n{}{}",
                    loaded.wrote,
                    report.segments.len(),
                    listed.join(" "),
                    if more > 0 {
                        format!(" ... and {more} more")
                    } else {
                        String::new()
                    }
                )
            }
            ("save", "asm") => {
                let addr = crate::encode::addr(
                    "start address (name)",
                    r.name.as_deref().unwrap_or("0x4000"),
                )?;
                // Capped so one call cannot disassemble the whole address space into a
                // Vec of formatted strings while holding the machine lock.
                let len = r.len.unwrap_or(64).min(8192);
                // Collect the instruction boundaries first, so labels can be placed on
                // the lines that are actually branch targets.
                let insns = self.session.with(move |ctx| {
                    crate::encode::walk(addr, len, |a| ctx.machine.peek(a))
                        .into_iter()
                        .map(|(pc, insn)| (pc, insn.text, insn.target))
                        .collect::<Vec<_>>()
                });

                // Re-assemblable output: an ORG so it lands where it came from, and a
                // label on every branch target inside the range, with the branches
                // rewritten to name it. Without these the text disassembles fine and
                // assembles to something else entirely, since every relative jump
                // would be read as an absolute address.
                let starts: std::collections::BTreeSet<u16> =
                    insns.iter().map(|(a, _, _)| *a).collect();
                let labels: std::collections::BTreeMap<u16, String> = insns
                    .iter()
                    .filter_map(|(_, _, t)| *t)
                    .filter(|t| starts.contains(t))
                    .map(|t| (t, label_for(self.symbols.lookup(t), t)))
                    .collect();

                // With the leading zero an assembler needs when the first digit is a
                // letter: `ORG C000h` reads as a name.
                let mut text = if addr >= 0xA000 {
                    format!("        ORG 0{addr:04X}h\n")
                } else {
                    format!("        ORG {addr:04X}h\n")
                };
                for (pc, insn, target) in &insns {
                    if let Some(name) = labels.get(pc) {
                        text.push_str(&format!("{name}:\n"));
                    }
                    let line = match target.and_then(|t| labels.get(&t)) {
                        // The operand is the last thing on the line in every branch
                        // form the disassembler emits, so replacing the trailing
                        // address is unambiguous.
                        Some(name) => match insn.rfind([' ', ',']) {
                            Some(i) => format!("{}{name}", &insn[..=i]),
                            None => insn.clone(),
                        },
                        None => insn.clone(),
                    };
                    text.push_str(&format!("        {line}\n"));
                }
                match &r.path {
                    Some(p) => {
                        let replaced = super::check::write_file(p, text.as_bytes())?;
                        format!("{} {}", super::check::wrote(replaced), p.display())
                    }
                    None => text,
                }
            }
            ("load", "disk") => {
                let path = super::check::need_path(&r, "load disk")?;
                let drive = check_drive(r.drive)?;
                // With no controller the image is kept and reaches no drive, and the reply
                // used to say "loaded" all the same.
                let fitted = self
                    .session
                    .view()
                    .config
                    .ei
                    .as_ref()
                    .is_some_and(|ei| ei.disk.fitted);
                if !fitted {
                    return Err(bad(
                        "this machine has no floppy controller, so no drive could read the \
                         disk; start one that has, such as preset ei-48k-disk or --disk0, or \
                         fit a controller on the window's Machine tab",
                    ));
                }
                let holder = self
                    .session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk.insert(m, drive, &path)?;
                        Ok::<_, trs80_host::DiskError>(ctx.disk.holder(&path, drive))
                    })
                    .map_err(|e| bad(e.to_string()))?;
                let view = self.session.with(|ctx| trs80_host::disk_view(ctx));
                match &view.drives[drive] {
                    Some(d) => format!(
                        "drive{drive} loaded {}{}",
                        d.label,
                        match (holder, d.write_protect) {
                            (Some(n), _) => format!(
                                " (write protected: drive{n} holds the same file, and only one \
                                 drive may write to it)"
                            ),
                            (None, true) => String::from(" (write protected)"),
                            (None, false) => String::new(),
                        }
                    ),
                    // Not reached: the host refuses a drive that is not on the cable, with
                    // "there is no drive N on this machine", before anything goes in.
                    None => format!("drive{drive} loaded"),
                }
            }
            ("save", "disk") => {
                let path = super::check::need_path(&r, "save disk")?;
                let drive = check_drive(r.drive)?;
                // Unlike reading, where the container is always sniffed, writing goes by
                // the extension — here the name is the instruction.
                let format = disk_format_of(&path)?;
                let shown = path.display().to_string();
                let force = r.force;
                let replaced = path.exists();
                self.session
                    .with(move |ctx| ctx.disk.save_as(&ctx.machine, drive, &path, format, force))
                    .map_err(|e| bad(e.to_string()))?;
                let wrote = super::check::wrote(replaced);
                format!("{wrote} {shown} as {}", format.name())
            }
            // A freshly formatted disk, written to `path` and put in the drive, as this machine
            // formats one (`trs80_host::disk::blank_for`). The window and the CLI could make one
            // and the agent could not. An existing file is kept unless `force`.
            ("new", "disk") => {
                let path = super::check::need_path(&r, "new disk")?;
                let drive = check_drive(r.drive)?;
                let shown = path.display().to_string();
                let force = r.force;
                let cfg = self.session.with(|ctx| ctx.machine.config().clone());
                let (layout, format) = trs80_host::disk::blank_for(&cfg, drive, &path);
                self.session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk
                            .insert_blank(m, drive, &path, &layout, format, force)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                let made = trs80_host::disk::blank_words(&layout, format);
                format!("drive{drive}: blank {made} disk at {shown}")
            }
            ("eject", "disk") => {
                let drive = check_drive(r.drive)?;
                let wrote = self
                    .session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk.eject(m, drive)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                if wrote {
                    format!("drive{drive} ejected, changes written back")
                } else {
                    format!("drive{drive} ejected")
                }
            }
            ("load", "cas" | "wav" | "cpt" | "tape") => {
                let path = super::check::need_path(&r, "load tape")?;
                let deck = check_deck(r.deck)?;
                check_container(kind, &path)?;
                // How the machine loads it, from the tape: the browser view shows this reply.
                let how = trs80_host::media::tape_hint(&path);
                self.session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.tape.insert(m, deck, &path)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                // Through the mailbox, not `Session::view`: the published view is
                // written at the end of a slice and this job ran at the start of one,
                // so reading it here reports the deck as it was *before* the load.
                // The drive arm above has always done it this way.
                let v = self.session.with(|ctx| trs80_host::cassette_view(ctx));
                match &v.decks[deck] {
                    Some((name, _)) => format!("deck{deck} loaded {name}; {how}"),
                    None => format!("loaded; {how}"),
                }
            }
            ("save", "cas" | "wav" | "cpt" | "tape") => {
                let path = super::check::need_path(&r, "save tape")?;
                check_container(kind, &path)?;
                let (shown, replaced) = (path.display().to_string(), path.exists());
                let n = self
                    .session
                    .with(move |ctx| ctx.tape.save(&path))
                    .map_err(|e| bad(e.to_string()))?;
                if replaced {
                    format!("replaced {shown} with {n} bytes")
                } else {
                    format!("wrote {n} bytes to {shown}")
                }
            }
            // Not "drop": that already means deleting a checkpoint. A tape's kinds, or none.
            ("eject", k) if tape_kind(k) || r.kind.is_none() => {
                let deck = check_deck(r.deck)?;
                self.session.with(move |ctx| {
                    let m = &mut ctx.machine;
                    ctx.tape.eject(m, deck);
                });
                format!("deck{deck} ejected")
            }
            ("record", k) if tape_kind(k) || r.kind.is_none() => {
                let deck = check_deck(r.deck)?;
                self.session.with(move |ctx| {
                    let now = ctx.machine.cycles();
                    ctx.tape.arm(deck, now);
                });
                format!("deck{deck} armed for recording")
            }
            // The take ends here, as the window's Stop ends it: a save afterwards writes what
            // was recorded between arming and now. Nothing could stop one, so a save wrote
            // everything since arming. A tape's kinds, or none.
            ("stop", k) if tape_kind(k) || r.kind.is_none() => {
                let was = self.session.with(|ctx| {
                    let was = ctx.tape.recording;
                    ctx.tape.disarm();
                    was
                });
                match was {
                    Some(deck) => {
                        format!("deck{deck} stopped recording; save a tape kind to keep the take")
                    }
                    None => return Err(bad("nothing is recording; op \"record\" arms a deck")),
                }
            }
            // Which half is wrong decides the message. `cannot nope a checkpoint` pasted
            // an unknown *op* into a verb slot and named no ops at all, and `cannot save
            // a bogus` blamed the operation when it was the kind that was not recognised.
            (op, k) => {
                const OPS: [&str; 8] = [
                    "save", "load", "list", "drop", "eject", "record", "stop", "new",
                ];
                const KINDS: [&str; 11] = [
                    "checkpoint",
                    "snapshot",
                    "bas",
                    "asm",
                    "cmd",
                    "cas",
                    "wav",
                    "cpt",
                    "tape",
                    "disk",
                    "media",
                ];
                return Err(bad(if !OPS.contains(&op) {
                    format!("unknown op {op:?}; use one of {}", OPS.join(", "))
                } else if !KINDS.contains(&k) {
                    format!("unknown kind {k:?}; use one of {}", KINDS.join(", "))
                } else {
                    format!("{op} is not something that can be done to a {k}")
                }));
            }
        };

        Ok(Response {
            data,
            header: self.header(""),
            body: Body::Text(text),
        })
    }

    /// The media library, or an error saying how to get one.
    ///
    /// The refusal names the flag rather than saying "not configured", because with no
    /// library there is nothing a caller can inspect to work out what went wrong.
    fn need_media(&self) -> Result<&trs80_host::MediaLibrary, ToolError> {
        self.media
            .as_ref()
            .filter(|l| !l.is_empty())
            .ok_or_else(|| {
                // For any caller: the window's chat cannot restart anything, and was told to
                // start the emulator with a flag.
                bad(
                    "no media library is open to this session; whoever starts the emulator can \
                     name a folder of tapes, disks and programs with --media-dir or \
                     $TRS80_MEDIA_DIR",
                )
            })
    }

    /// Tokenise a BASIC program and write it straight into memory.
    ///
    /// `NEW` is typed first rather than replicating what it does. BASIC's own edit
    /// path runs `CLEAR` at `1B5Dh`, which touches ten locations including the `DATA`
    /// pointer, the 26 default variable types, `FRETOP` and the stack pointer; two of
    /// those are easy to get subtly wrong in ways that surface hours later as a
    /// corrupted string heap. Four keystrokes is a small price against 65 ms of
    /// emulated debounce for every character of the program.
    pub(super) fn inject_basic(&mut self, src: &str) -> Result<String, ToolError> {
        let tokens = self
            .session
            .with(|ctx| trs80_basic::Tokens::from_rom_or_level2(&ctx.machine.roms().system));
        let program = trs80_basic::tokenize(src, &tokens).map_err(|e| {
            let lines = e.iter().map(|d| d.to_string()).collect();
            bad(cut_list(lines, 20, 0).trim_end().to_string())
        })?;

        self.key(KeyReq::typing("NEW\n".into()))?;

        let (txttab, memsiz, first) = self.session.with(|ctx| {
            let txttab = ctx.machine.read_u16(trs80_basic::TXTTAB);
            (
                txttab,
                ctx.machine.read_u16(trs80_basic::MEMSIZ),
                ctx.machine.read_u16(txttab),
            )
        });
        // Did `NEW` actually run? It is typed above with `settle:"idle"`, and
        // `settle_idle` returned when its budget ran out as readily as when the
        // machine went quiet — so on a machine that is *running* a program the
        // keystrokes are swallowed, the settle times out, and everything below used to
        // carry on: writing a tokenised program over the running one's text area and
        // moving VARTAB, ARYTAB and STREND underneath the interpreter. `prepare` only
        // checks that it fits under MEMSIZ, so nothing downstream could tell either.
        // The result was a crash or garbage with no error anywhere.
        //
        // An empty program is two zero bytes at TXTTAB — the end-of-program marker —
        // so this asks the machine whether `NEW` took, rather than trusting that it
        // was delivered.
        if first != 0 {
            return Err(ToolError::NotAtPrompt);
        }
        let inj = trs80_basic::Injection::prepare(&program, txttab, memsiz, 512)
            .map_err(|e| bad(e.to_string()))?;
        let vartab = inj.vartab();
        let size = inj.image.len();
        let image = inj.image;
        let lines = program.lines.len();

        self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            m.write_bytes(txttab, &image);
            // VARTAB, ARYTAB and STREND are the only pointers that move with the size
            // of the program; CLEAR derives the latter two from the first (1B83).
            for addr in [
                trs80_basic::VARTAB,
                trs80_basic::ARYTAB,
                trs80_basic::STREND,
            ] {
                m.write_bytes(addr, &vartab.to_le_bytes());
            }
        });
        self.seen = None;
        Ok(format!(
            "injected {lines} line(s), {size} bytes at {txttab:04X}"
        ))
    }
}

/// Which `kind` string actually loads this file.
///
/// `Media` says what a file *is*; the file tool is keyed on the container name for
/// tapes, so a `.wav` is `"wav"` and not `"tape"`.
/// One problem on one line, the way `trs80_asm::Diagnostic` prints itself.
///
/// The type crossing this arm is now `asm::Problem`, which has no `Display` of its own
/// because it also has to serialise as JSON for a front end to render. The source echo stays
/// bounded for the reason the assembler bounds it: assembling a file that is not assembly
/// would otherwise quote its contents back, which turns this tool into a way of reading a
/// file it was never asked to read.
/// The label a saved listing puts on a branch target: its symbol when the assembler reads
/// that as a name, or `L` and the address. A ROM symbol is often a description
/// (`RST08 → RAM relay 4000h`) or not a name at all (`SET/RESET/POINT`), and either written
/// out as a label makes the listing fail to assemble.
pub(super) fn label_for(symbol: Option<&str>, at: u16) -> String {
    symbol
        .filter(|n| trs80_asm::lex::is_identifier(n))
        .map(|n| n.to_string())
        .unwrap_or_else(|| format!("L{at:04X}"))
}

fn problem_line(p: &crate::asm::Problem) -> String {
    let what = match p.severity {
        crate::asm::Severity::Error => "error",
        crate::asm::Severity::Warning => "warning",
    };
    let mut out = match p.col {
        Some(col) => format!("line {}, column {}: {what}: {}", p.line, col + 1, p.message),
        None => format!("line {}: {what}: {}", p.line, p.message),
    };
    const ECHO: usize = 60;
    let src = p.source.trim_end();
    if !src.trim().is_empty() {
        match src.char_indices().nth(ECHO) {
            Some((cut, _)) => out.push_str(&format!("\n  {}…", &src[..cut])),
            None => out.push_str(&format!("\n  {src}")),
        }
    }
    out
}

/// The search path, for an error that has to be actionable.
fn show_dirs(library: &trs80_host::MediaLibrary) -> String {
    library
        .dirs()
        .iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Read a saved state, its version first, for the agent, the window and both phones.
///
/// The version is the first field, so postcard hands it over without decoding the rest; a
/// file from another build will not decode, so checking it afterwards (as `restore` does)
/// showed the codec's own text instead of the sentence written for this. Version 0 is no
/// build's: it is what a tape's leader, or a file of zeros, reads as. Anything that then does
/// not decode is "not a saved state this build can read", never "Hit the end of buffer".
pub fn snapshot_from(bytes: &[u8]) -> Result<trs80_core::Snapshot, String> {
    const NOT_A_STATE: &str = "not a saved state this build can read";
    match postcard::take_from_bytes::<u16>(bytes) {
        Ok((0, _)) | Err(_) => return Err(format!("{NOT_A_STATE} (it may be a tape or a disk)")),
        Ok((v, _)) if v != trs80_core::machine::SNAPSHOT_VERSION => {
            return Err(trs80_core::SnapshotError::Version(v).to_string());
        }
        Ok(_) => {}
    }
    postcard::from_bytes(bytes).map_err(|_| NOT_A_STATE.to_string())
}

/// Whether `kind` names a tape, which is what `eject` and `record` act on.
fn tape_kind(kind: &str) -> bool {
    matches!(kind, "cas" | "wav" | "cpt" | "tape")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reading of a state file for the agent, the window and both phones: its version
    /// first, then the rest. A file from another build names its version and which way it
    /// differs; a tape, or anything else that is not a saved state, says so rather than
    /// "format v0" or the codec's "Hit the end of buffer".
    #[test]
    fn a_state_file_is_read_by_its_version_first() {
        let v = trs80_core::machine::SNAPSHOT_VERSION;
        let mut older = postcard::to_allocvec(&(v - 1)).unwrap();
        older.extend([0u8; 32]);
        let said = snapshot_from(&older).unwrap_err();
        assert!(said.contains("older"), "{said}");
        let said = snapshot_from(&[0u8; 300]).unwrap_err();
        assert!(said.contains("not a saved state"), "{said}");
        let mut cut = postcard::to_allocvec(&v).unwrap();
        cut.extend([1u8; 4]);
        let said = snapshot_from(&cut).unwrap_err();
        assert!(
            said.contains("not a saved state this build can read"),
            "{said}"
        );
        assert!(!said.contains("buffer"), "{said}");
    }
}

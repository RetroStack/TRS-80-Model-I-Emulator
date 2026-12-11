//! Writing assembly: compiling, injecting and starting a program, and the line map an editor reads.

use super::*;

impl Emu {
    /// Assemble a buffer, say where it would land, and optionally put it in the machine.
    ///
    /// One call rather than three, because *which button was pressed* is a decision and it
    /// belongs on this side: Compile alone must change nothing, Compile & run must refuse to
    /// load a program that would not all arrive, and neither of those is something an app
    /// should be re-deciding in two languages.
    ///
    /// The three buttons are the three combinations that mean something. `inject` false is
    /// Compile, which writes nothing. `inject` and `run` is Compile & run. `inject` alone is
    /// Load: the bytes go in, the processor is pointed at the entry, and the machine stays
    /// stopped there — which is where a debugger starts, because Compile writes nothing and so a
    /// breakpoint set after it would point at whatever was already in memory.
    ///
    /// Every build also becomes the editor's map from lines to addresses, and a build that
    /// reaches the machine arms the editor's breakpoints against it.
    ///
    /// Never fails. A failed assembly is not an error condition in an editor, it is the
    /// normal state of a file somebody is halfway through typing — so the problems come back
    /// as data, each with its own line and column, rather than as one flattened sentence.
    pub fn assemble(&mut self, src: &str, origin: u16, inject: bool, run: bool) -> String {
        let ram_top = self.session.with(|c| c.machine.config().ram.top());
        // No INCLUDE resolver, deliberately. With an include, a diagnostic's line is an
        // offset into the flattened stream rather than into the file on screen, so tapping a
        // problem would scroll somewhere wrong. It fails honestly instead.
        let built = trs80_agent::asm::build(src, origin, ram_top, None);
        self.breaks.built(&built.report);
        self.names = Names::of(&built);

        // The report's one-line summary and the sentence about what happened travel with it, in the
        // words every front end uses, so the status bar and the report read the same everywhere.
        let mut out = serde_json::json!({
            "report": built.report,
            "summary": built.report.summary(),
        });
        let said = if inject {
            if built.loadable() {
                let start = if run { Start::Run } else { Start::AtEntry };
                let loaded = trs80_agent::asm::load(&self.session, &built, start);
                if loaded.lost.is_empty() {
                    self.breaks.loaded(&self.session);
                }
                if start == Start::AtEntry && loaded.started.is_some() {
                    // Stopped by the load itself, inside the machine thread — so this is what
                    // the app asked for as far as the status row is concerned.
                    self.asked(true);
                }
                let said = trs80_agent::asm::said(&built.report, Went::Loaded(&loaded, start));
                out["loaded"] = serde_json::json!(loaded);
                said
            } else {
                // Nothing is written unless all of it would stay written. Half-loading a
                // program turns a readable message into a hung machine.
                out["refused"] = serde_json::json!(built
                    .report
                    .segments
                    .iter()
                    .find(|s| !s.lands)
                    .map(|s| s.note.clone())
                    .unwrap_or_else(|| "there is nothing to load".to_string()));
                trs80_agent::asm::said(&built.report, Went::Refused)
            }
        } else {
            trs80_agent::asm::said(&built.report, Went::Compiled)
        };
        out["said"] = serde_json::json!(said.text);
        out["failed"] = serde_json::json!(said.failed);
        out.to_string()
    }

    /// Read a source file out of the app's storage.
    pub fn read_source(&self, name: &str) -> Result<String, String> {
        let path = self.resolve(name)?;
        Self::is_source(&path)?;
        std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))
    }

    /// Write one back.
    pub fn write_source(&self, name: &str, text: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        Self::is_source(&path)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{name}: {e}"))?;
        }
        trs80_host::files::replace(&path, text.as_bytes()).map_err(|e| format!("{name}: {e}"))
    }

    /// Only assembly, and only inside the sandbox `resolve` already enforces.
    ///
    /// The extension check is here rather than in the bridge for the reason the sandbox rule
    /// is: a boundary is the wrong place to keep a rule, because the next entry point added
    /// will not have it.
    fn is_source(path: &std::path::Path) -> Result<(), String> {
        if trs80_host::media::is_source(path) {
            Ok(())
        } else {
            Err(format!(
                "{}: the editor only opens assembly — {}",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
                trs80_host::media::SOURCE_EXTENSIONS.join(", ")
            ))
        }
    }
}

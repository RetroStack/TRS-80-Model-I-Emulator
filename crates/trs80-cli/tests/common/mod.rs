//! What every CLI integration test needs: the binary, the flag that keeps a developer's own
//! settings out of a run, and a folder of the test's own.
//!
//! Each test file used to carry its own copy, and the copies had drifted: only one `Scratch`
//! had the counter its comment called necessary, and one helper made a file with nothing to
//! clean it up. Not every file uses every item, hence the `allow`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The `trs80` binary this test run built, by the path Cargo gives an integration test.
///
/// Not worked out from where the test binary itself sits, as it once was: newer Cargo places a
/// test binary under `target/<profile>/build/…/out/`, not in `deps/`, and the walk from there
/// found nothing. CI's headless job, which runs the newest stable toolchain, failed every test
/// in this folder on it.
pub fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_trs80"))
}

/// `args` with `--no-config` added where the subcommand takes it.
///
/// A `trs80.toml` in the developer's working directory, or one a test leaves behind, must not
/// decide the answer, the same reason the media tests clear `TRS80_MEDIA_DIR` rather than merely
/// leaving it unset. The five machine-bearing subcommands take the flag, and `dos` and
/// `media`, which read the saved folders; a test that names `--config` gets that file instead.
pub fn hermetic(args: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    if matches!(
        args.first().copied(),
        Some("run" | "gui" | "mcp" | "serve" | "tool" | "dos" | "media")
    ) && !args.contains(&"--config")
    {
        out.push("--no-config".into());
    }
    out
}

/// A directory of the test's own, removed when it goes out of scope.
pub struct Scratch(PathBuf);

impl Scratch {
    /// A fresh, empty folder named after the test file (`prefix`) and the test (`name`).
    ///
    /// The counter is not decoration: Rust's test binaries are threaded, several tests want the
    /// same *shape* of folder, and a name derived from the process id alone had them share one
    /// directory, so the first to finish deleted it out from under the rest.
    pub fn new(prefix: &str, name: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("trs80-{prefix}-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("scratch directory");
        Scratch(p)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A path inside the folder.
    pub fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    /// Write `bytes` at `rel`, making the folders on the way.
    pub fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `/CMD` file holding `payload` at `load_at`, starting at `entry`: a load record, then the
/// transfer record.
pub fn cmd_file(load_at: u16, payload: &[u8], entry: u16) -> Vec<u8> {
    let mut out = vec![0x01, (payload.len() as u8).wrapping_add(2)];
    out.extend_from_slice(&load_at.to_le_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&[0x02, 0x02]);
    out.extend_from_slice(&entry.to_le_bytes());
    out
}

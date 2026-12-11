//! What this crate's unit tests share.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fresh, empty folder for one test, named after the module (`prefix`) and the test (`name`),
/// and removed when the test's thread ends.
///
/// Every test runs on a thread of its own, so a folder the thread keeps outlives everything the
/// test made in it, a machine that writes back as it is dropped included, and is gone after. A
/// guard the test had to hold would be one more thing to get wrong, and a test that fails part
/// way would leave its folder behind; these left ninety a run. The counter keeps two tests that
/// ask for the same name apart.
pub(crate) fn scratch(prefix: &str, name: &str) -> PathBuf {
    struct Made(RefCell<Vec<PathBuf>>);
    impl Drop for Made {
        fn drop(&mut self) {
            for p in self.0.borrow().iter() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }
    thread_local! {
        static MADE: Made = const { Made(RefCell::new(Vec::new())) };
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("trs80-{prefix}-{}-{n}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("scratch directory");
    MADE.with(|m| m.0.borrow_mut().push(p.clone()));
    p
}

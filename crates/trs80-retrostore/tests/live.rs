//! The store itself, asked through `curl`.
//!
//! Ignored, because the test suite never reaches the network. Run by hand to check that the
//! schema this crate was written against is still the one the store speaks:
//!
//! ```sh
//! cargo test -p trs80-retrostore -- --ignored
//! ```

use std::io::Write;
use std::process::{Command, Stdio};
use trs80_retrostore::{catalogue, files, refs, Request};

fn ask(request: &Request) -> Vec<u8> {
    let mut curl = Command::new("curl")
        .args(["-fsS", "--max-time", "30", "--data-binary", "@-", "--url"])
        .arg(&request.url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("curl is on the PATH");
    let body = request.body.clone().unwrap_or_default();
    curl.stdin.take().unwrap().write_all(&body).unwrap();
    let out = curl.wait_with_output().unwrap();
    assert!(out.status.success(), "{} failed", request.url);
    out.stdout
}

/// Every Model I title in the store has a name, at least one file, and a thumbnail that can be
/// fetched; and every file it lists comes back with the size it was listed with.
#[test]
#[ignore = "reaches the network"]
fn the_store_answers_as_the_schema_says() {
    let titles = catalogue(&ask(&Request::catalogue())).unwrap();
    assert!(!titles.is_empty(), "no Model I titles at all");
    for title in &titles {
        assert!(!title.name.is_empty());
        assert!(
            title.thumbnail().is_some(),
            "{} has no usable screenshot",
            title.name
        );
        let listed = refs(&ask(&Request::refs(&title.id))).unwrap();
        assert!(!listed.is_empty(), "{} comes as nothing", title.name);
        for r in &listed {
            let got = files(&ask(&Request::files(&title.id, r.kind))).unwrap();
            let file = got
                .iter()
                .find(|f| f.name == r.name)
                .unwrap_or_else(|| panic!("{}: {} did not come back", title.name, r.name));
            assert_eq!(
                file.data.len(),
                r.size as usize,
                "{}: {}",
                title.name,
                r.name
            );
        }
        println!("{}: {} file(s)", title.name, listed.len());
    }
}

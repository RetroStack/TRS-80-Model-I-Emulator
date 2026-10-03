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
use trs80_core::MachineConfig;
use trs80_retrostore::{
    catalogue, choose, files, judge, needs, refs, Loading, Request, Status, Store, Verdict,
};

fn ask(request: &Request) -> Vec<u8> {
    fetch(&request.url, request.body.as_deref()).unwrap()
}

/// A POST when there is a body, a GET when there is not.
fn fetch(url: &str, body: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut curl = Command::new("curl");
    curl.args(["-fsS", "--max-time", "30"]);
    if body.is_some() {
        curl.args(["--data-binary", "@-"]);
    }
    let mut curl = curl
        .arg("--url")
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("curl is on the PATH");
    curl.stdin
        .take()
        .unwrap()
        .write_all(body.unwrap_or_default())
        .unwrap();
    let out = curl.wait_with_output().unwrap();
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("{url} failed"))
    }
}

/// Every Model I title in the store has a name, at least one file, and a thumbnail that can be
/// fetched; every file it lists comes back with the size it was listed with; and the one chosen
/// to load it can be loaded on some Model I.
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
        // The file chosen for it can be loaded on some Model I, and this is what the default
        // machine makes of it.
        let chosen = choose(&listed).unwrap();
        let got = files(&ask(&Request::files(&title.id, chosen.kind))).unwrap();
        let file = got.iter().find(|f| f.name == chosen.name).unwrap();
        let verdict = judge(&MachineConfig::base_16k(), &needs(file));
        assert!(
            !matches!(verdict, Verdict::Never(_)),
            "{}: {verdict:?}",
            title.name
        );
        println!("{}: {} file(s); {verdict:?}", title.name, listed.len());
    }
}

/// The store, driven the way a front end drives it, ends with every title judged and pictured.
#[test]
#[ignore = "reaches the network"]
fn the_store_fills_in_from_the_real_one() {
    let mut store = Store::new();
    store.open();
    while let Some(request) = store.next_request() {
        let answer = fetch(&request.url, request.body.as_deref());
        store.done(request.ticket, answer);
    }
    assert_eq!(store.status(), Status::Ready);
    assert!(!store.failed());
    let cfg = MachineConfig::base_16k();
    for title in store.titles() {
        let png = store.picture(&title.id).expect("a picture");
        assert_eq!(&png[..4], b"\x89PNG", "{}", title.name);
        let loading = store.loading(&title.id, &cfg);
        assert!(
            matches!(loading, Loading::Judged(_)),
            "{}: {loading:?}",
            title.name
        );
        println!("{}: {} byte picture; {loading:?}", title.name, png.len());
    }
}

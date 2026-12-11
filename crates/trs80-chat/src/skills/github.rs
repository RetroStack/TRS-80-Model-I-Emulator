//! What the skills ask GitHub for, and how its answers are read: the latest commit, the tree of
//! files at it, and each file by its path at that commit.

use super::*;

/// The request for the latest commit's id.
pub(super) fn head() -> Request {
    let mut r = Request::get(
        format!("https://api.github.com/repos/{REPOSITORY}/commits/main"),
        crate::providers::CHECK_SECONDS,
    );
    // Just the commit's id: without this, the answer carries the whole diff.
    r.headers
        .push(("accept".into(), "application/vnd.github.sha".into()));
    r.follow = true;
    r.max_bytes = crate::wire::LIST_MOST;
    r
}

/// The request for `commit`'s list of files.
pub(super) fn tree_request(commit: &str) -> Request {
    let mut r = Request::get(
        format!("https://api.github.com/repos/{REPOSITORY}/git/trees/{commit}?recursive=1"),
        crate::providers::CHECK_SECONDS,
    );
    r.headers
        .push(("accept".into(), "application/vnd.github+json".into()));
    r.follow = true;
    r.max_bytes = crate::wire::LIST_MOST;
    r
}

/// The request for a file of `commit`.
pub(super) fn raw(commit: &str, path: &str) -> Request {
    let mut r = Request::get(
        format!(
            "https://raw.githubusercontent.com/{REPOSITORY}/{commit}/{}",
            encoded(path)
        ),
        crate::providers::CHECK_SECONDS,
    );
    r.follow = true;
    // One file, which is refused past LARGEST anyway.
    r.max_bytes = LARGEST;
    r
}

/// The first seven characters of a commit id, as GitHub shows it.
pub(super) fn short(commit: &str) -> &str {
    &commit[..7.min(commit.len())]
}

/// Whether `path` is one a copy may hold: Markdown under the skills, not the setup skill's, and
/// not going anywhere by `..`.
pub(super) fn allowed(path: &str) -> bool {
    path.starts_with(ROOT)
        && path.ends_with(".md")
        && !path.starts_with(&format!("{ROOT}{SETUP}/"))
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Each Markdown file a tree lists, by path: its size, and the name git gives its contents.
pub(super) type Listed = BTreeMap<String, (u64, String)>;

/// A tree: every Markdown file under the skills, the setup skill's aside, with its size and the
/// name git gives its contents; and whether GitHub cut it short.
pub(super) fn read_tree(body: &[u8]) -> Result<(Listed, bool), String> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|_| "the plugin's file list was not JSON".to_string())?;
    let entries = v["tree"]
        .as_array()
        .ok_or_else(|| "the plugin's file list was empty".to_string())?;
    let tree = entries
        .iter()
        .filter(|e| e["type"] == "blob")
        .filter_map(|e| {
            let listed = (e["size"].as_u64()?, e["sha"].as_str()?.to_string());
            Some((e["path"].as_str()?.to_string(), listed))
        })
        .filter(|(path, _)| allowed(path))
        .collect();
    Ok((tree, v["truncated"].as_bool().unwrap_or(false)))
}

/// The name git gives a file's contents, which a tree lists beside its path: the SHA-1 of
/// `blob`, its length, a zero byte, and the bytes.
pub(super) fn blob_name(bytes: &[u8]) -> String {
    let mut blob = format!("blob {}\0", bytes.len()).into_bytes();
    blob.extend_from_slice(bytes);
    trs80_core::sha1::hex(&blob)
}

/// A commit id, from an answer that should be nothing else.
pub(super) fn commit(body: &[u8]) -> Result<String, String> {
    let text = String::from_utf8_lossy(body).trim().to_string();
    if text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(text)
    } else {
        Err("GitHub's answer was not a commit".to_string())
    }
}

/// A path with each part percent-encoded, for a URL.
pub(super) fn encoded(path: &str) -> String {
    path.split('/')
        .map(|part| {
            part.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

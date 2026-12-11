use super::github::encoded;
use super::pack::indexed;
use super::pack::plain;
use super::pack::DESCRIPTION_MOST;
use super::pack::NAME_MOST;
use super::tool::listing;
use super::tool::resolve;
use super::tool::INDEX_MOST;
use super::*;

/// A skill's name and description are kept to a line or two, without control characters,
/// before they go into the system prompt: a file of up to 64 KB, for each of up to three
/// hundred skills, went in whole.
#[test]
fn a_skill_is_indexed_by_a_short_plain_line() {
    let long = "x".repeat(10_000);
    let name = format!("n\u{1b}[2J{}", "y".repeat(200));
    let (name, description) = indexed(&name, &format!("does\u{7} {long}"));
    assert!(name.chars().count() <= NAME_MOST + 1, "{}", name.len());
    assert!(description.chars().count() <= DESCRIPTION_MOST + 1);
    assert!(!name.contains('\u{1b}') && !description.contains('\u{7}'));
    assert!(description.ends_with('…'));
    assert_eq!(indexed("short", "fine").1, "fine");
}

/// The list of skills has a ceiling of its own: three hundred at their longest would have
/// put a third of a megabyte into every request.
#[test]
fn the_list_of_skills_stops_at_its_ceiling() {
    let many: Vec<Skill> = (0..300)
        .map(|n| Skill {
            name: format!("skill-{n}"),
            folder: format!("skill-{n}"),
            description: "d".repeat(DESCRIPTION_MOST),
        })
        .collect();
    let listed = listing(&many);
    assert!(listed.len() <= INDEX_MOST + 64, "{}", listed.len());
    assert!(
        listed.ends_with("more, not listed here"),
        "{}",
        &listed[listed.len() - 60..]
    );
    assert_eq!(listing(&many[..2]).matches("\n- ").count(), 2);
}

const COMMIT: &str = "31886c3aace22793e8ec11d880f015fb171f5172";
const NEWER: &str = "9f2e4c1b0a8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f";

const DEVELOP: &str = "---\nname: trs80-develop\ndescription: This skill should be used when \
    the user asks \"does this actually work\". Requires the TRS-80 emulator on the PATH; to \
    install it use trs80-setup. For driving the machine directly use trs80-emulator.\n---\n\n\
    # Writing Code for the Machine\n\nRead references/recipes.md.\n";
const ROM: &str = "---\nname: rom-subroutines\ndescription: >\n  Calling ROM routines\n  \
    from your own code.\n---\n# ROM\nSee ../shared/references/trs80-memory-map.md\n";

/// The files of the canned tree, with their sizes: the large one is listed, not fetched.
const FILES: [(&str, u64); 7] = [
    ("plugin/skills/trs80-develop/SKILL.md", 8183),
    ("plugin/skills/trs80-develop/references/recipes.md", 7024),
    ("plugin/skills/rom-subroutines/SKILL.md", 2039),
    ("plugin/skills/rom-subroutines/references/huge.md", 70_000),
    ("plugin/skills/rom-subroutines/references/data.bin", 10),
    ("plugin/skills/shared/references/trs80-memory-map.md", 5985),
    ("plugin/skills/trs80-setup/SKILL.md", 4322),
];

/// A tree listing `files`, each at the size and git name of what [`text_of`] serves for it,
/// except one listed larger than [`LARGEST`], which is never fetched.
fn tree_of(files: &[(&str, u64)], truncated: bool) -> Vec<u8> {
    let served: Vec<(&str, u64)> = files
        .iter()
        .map(|&(path, size)| match size {
            size if size > LARGEST => (path, size),
            _ => (path, text_of(path).len() as u64),
        })
        .collect();
    listed_as(&served, truncated)
}

/// A tree listing `files` at the sizes given, each named as git names what [`text_of`]
/// serves for it.
fn listed_as(files: &[(&str, u64)], truncated: bool) -> Vec<u8> {
    let mut tree = vec![
        json!({"path": "plugin/skills", "type": "tree"}),
        json!({"path": "README.md", "type": "blob", "size": 100, "sha": "0".repeat(40)}),
    ];
    for (path, size) in files {
        let text = text_of(path).as_bytes();
        let mut blob = format!("blob {}\0", text.len()).into_bytes();
        blob.extend_from_slice(text);
        let sha = trs80_core::sha1::hex(&blob);
        tree.push(json!({"path": path, "type": "blob", "size": size, "sha": sha}));
    }
    json!({"tree": tree, "truncated": truncated})
        .to_string()
        .into_bytes()
}

fn text_of(path: &str) -> &'static str {
    if path.ends_with("trs80-develop/SKILL.md") {
        DEVELOP
    } else if path.ends_with("rom-subroutines/SKILL.md") {
        ROM
    } else if path.ends_with("recipes.md") {
        "# Recipes\n"
    } else {
        "# Memory map\n"
    }
}

fn head_answer(commit: &str) -> Result<(u16, Vec<u8>), String> {
    Ok((200, format!("{commit}\n").into_bytes()))
}

/// Answer every file request until there are none, checking no more than [`AT_ONCE`] are
/// ever out; the paths asked for come back.
fn serve_files(s: &mut Skills, mut out: Vec<(SkillFetch, Request)>, commit: &str) -> Vec<String> {
    let mut asked = Vec::new();
    while let Some((fetch, request)) = out.pop() {
        let SkillFetch::File { path, .. } = &fetch else {
            panic!("{fetch:?}")
        };
        assert!(request.url.starts_with(&format!(
            "https://raw.githubusercontent.com/{REPOSITORY}/{commit}/"
        )));
        assert!(request.auth.is_none());
        asked.push(path.clone());
        let next = s.done(fetch.clone(), Ok((200, text_of(path).as_bytes().to_vec())));
        out.extend(next);
        assert!(out.len() <= AT_ONCE, "{} out at once", out.len());
    }
    asked.sort();
    asked
}

/// A download from nothing, through the latest commit, of the canned tree.
fn downloaded() -> Skills {
    let mut s = Skills::new();
    let first = s.download();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, SkillFetch::Head);
    assert!(first[0]
        .1
        .headers
        .contains(&("accept".into(), "application/vnd.github.sha".into())));
    let tree = s.done(SkillFetch::Head, head_answer(COMMIT));
    assert_eq!(tree[0].0, SkillFetch::Tree);
    assert!(tree[0]
        .1
        .url
        .contains(&format!("/git/trees/{COMMIT}?recursive=1")));
    let files = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
    let asked = serve_files(&mut s, files, COMMIT);
    assert_eq!(
        asked,
        [
            "plugin/skills/rom-subroutines/SKILL.md",
            "plugin/skills/shared/references/trs80-memory-map.md",
            "plugin/skills/trs80-develop/SKILL.md",
            "plugin/skills/trs80-develop/references/recipes.md",
        ],
        "every Markdown file but the setup skill's and the one too large"
    );
    assert!(!s.busy());
    s
}

fn reading(name: &str, file: Option<&str>) -> Call {
    let mut input = json!({"name": name});
    if let Some(file) = file {
        input["file"] = json!(file);
    }
    Call {
        id: "s1".into(),
        name: TOOL.into(),
        input,
    }
}

#[test]
fn nothing_is_fetched_until_asked_and_the_chat_goes_without() {
    let s = Skills::new();
    assert_eq!(s.index(), None);
    assert!(s.pending.is_empty());
    assert_eq!(
        s.status(),
        Status {
            note: "The RetroStack skills are not downloaded. The chat works without them.".into(),
            can_check: true,
            download: Some("Download".into()),
        }
    );
    let o = s.read(&reading("trs80-develop", None));
    assert!(
        o.error && o.text.contains("none have been downloaded"),
        "{}",
        o.text
    );
}

#[test]
fn the_index_names_each_skill_without_the_terminal_sentence() {
    let s = downloaded();
    let index = s.index().unwrap();
    assert!(index.contains("plugin commit 31886c3"));
    assert!(index.contains("- trs80-develop: This skill should be used when the user asks \"does this actually work\". For driving the machine directly use trs80-emulator."), "{index}");
    assert!(
        index.contains("- rom-subroutines: Calling ROM routines from your own code."),
        "{index}"
    );
    assert!(!index.contains("Requires the TRS-80 emulator"));
    assert!(!index.contains("- trs80-setup"));
    assert!(!index.contains("- shared"));
    assert_eq!(
        s.status(),
        Status {
            note: "The RetroStack skills: 2 from plugin commit 31886c3. This is the latest.".into(),
            can_check: true,
            download: None,
        }
    );
}

#[test]
fn a_skill_and_the_files_it_names_are_read_from_the_copy() {
    let s = downloaded();
    let body = s.read(&reading("trs80-develop", None));
    assert!(body.text.starts_with("# Writing Code"), "{}", body.text);
    let recipes = s.read(&reading("trs80-develop", Some("references/recipes.md")));
    assert_eq!(recipes.text, "# Recipes\n");
    // The shared references are reached the way the skills name them.
    let shared = s.read(&reading(
        "rom-subroutines",
        Some("../shared/references/trs80-memory-map.md"),
    ));
    assert_eq!(shared.text, "# Memory map\n");
    assert!(s.pending.is_empty(), "nothing is fetched to read");
}

#[test]
fn nothing_outside_the_skills_and_nothing_large_or_not_markdown_is_read() {
    let s = downloaded();
    for bad in [
        "../../../README.md",
        "/etc/passwd",
        "..\\..\\x.md",
        "https://evil.example/x.md",
        "../..",
    ] {
        let read = s.read(&reading("rom-subroutines", Some(bad)));
        assert!(read.error, "{bad}: {read:?}");
    }
    let large = s.read(&reading("rom-subroutines", Some("references/huge.md")));
    assert!(large.error && large.text.contains("too large"), "{large:?}");
    let binary = s.read(&reading("rom-subroutines", Some("references/data.bin")));
    assert!(binary.error, "not in the tree of Markdown files");
    let unknown = s.read(&reading("no-such-skill", None));
    assert!(unknown.text.contains("there are"), "{unknown:?}");
}

#[test]
fn the_setup_skill_is_not_needed_here() {
    let s = downloaded();
    for (name, file) in [
        ("trs80-setup", None),
        ("trs80-develop", Some("../trs80-setup/SKILL.md")),
    ] {
        let o = s.read(&reading(name, file));
        assert!(!o.error);
        assert!(o.text.starts_with("not needed"), "{}", o.text);
    }
}

#[test]
fn check_says_whether_the_kept_copy_is_the_latest() {
    // Nothing kept: what is on GitHub is offered.
    let mut s = Skills::new();
    let out = s.check();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, SkillFetch::Head);
    assert!(!s.status().can_check && s.status().download.is_none());
    assert!(s.status().note.ends_with("Checking GitHub…"));
    assert!(s.done(SkillFetch::Head, head_answer(COMMIT)).is_empty());
    let status = s.status();
    assert!(
        status.note.ends_with("Version 31886c3 is on GitHub."),
        "{}",
        status.note
    );
    assert_eq!(status.download.as_deref(), Some("Download 31886c3"));
    assert_eq!(s.index(), None, "a check downloads nothing");

    // The same commit kept: the latest, and nothing offered.
    let mut s = downloaded();
    s.check();
    s.done(SkillFetch::Head, head_answer(COMMIT));
    assert!(s.status().note.ends_with("This is the latest."));
    assert_eq!(s.status().download, None);
    assert!(
        s.download().is_empty(),
        "the kept commit is not downloaded again"
    );

    // Another commit: offered, and the kept one still used.
    s.check();
    s.done(SkillFetch::Head, head_answer(NEWER));
    let status = s.status();
    assert!(
        status.note.ends_with("Version 9f2e4c1 is available."),
        "{}",
        status.note
    );
    assert_eq!(status.download.as_deref(), Some("Download 9f2e4c1"));
    assert!(s.index().unwrap().contains("31886c3"));
}

#[test]
fn a_download_after_a_check_takes_exactly_the_commit_offered() {
    let mut s = downloaded();
    assert!(s.take_unsaved().is_some());
    s.check();
    s.done(SkillFetch::Head, head_answer(NEWER));
    let out = s.download();
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].0,
        SkillFetch::Tree,
        "no second ask for the latest commit"
    );
    assert!(out[0].1.url.contains(&format!("/git/trees/{NEWER}?")));
    let files = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
    assert!(
        s.status()
            .note
            .contains("Downloading 9f2e4c1: 0 of 4 files…"),
        "{}",
        s.status().note
    );
    // The old copy is used until the new one is whole.
    assert!(s.index().unwrap().contains("31886c3"));
    serve_files(&mut s, files, NEWER);
    assert!(s.index().unwrap().contains("9f2e4c1"));
    assert!(s.take_unsaved().unwrap().contains(NEWER));
}

#[test]
fn at_most_a_few_files_are_out_at_once() {
    let many: Vec<(String, u64)> = (0..20)
        .map(|i| {
            (
                format!("plugin/skills/trs80-develop/references/r{i}.md"),
                10,
            )
        })
        .chain([("plugin/skills/trs80-develop/SKILL.md".to_string(), 8183)])
        .collect();
    let listed: Vec<(&str, u64)> = many.iter().map(|(p, n)| (p.as_str(), *n)).collect();
    let mut s = Skills::new();
    s.download();
    s.done(SkillFetch::Head, head_answer(COMMIT));
    let first = s.done(SkillFetch::Tree, Ok((200, tree_of(&listed, false))));
    assert_eq!(first.len(), AT_ONCE);
    assert_eq!(serve_files(&mut s, first, COMMIT).len(), 21);
    assert!(s.index().is_some());
}

/// A file that is not what the plugin's list of files says is refused, by its length or by
/// its contents, and the copy kept stays. Only a file past [`LARGEST`] was refused, so a file
/// cut short or changed on its way was kept as though it were the one listed.
#[test]
fn a_file_unlike_its_listing_is_refused() {
    for (served, why) in [
        ("# Recipes\n\n", "it is 11 bytes where its listing says 10"),
        (
            "# Recipez\n",
            "its contents are not the ones its listing names",
        ),
    ] {
        let mut s = downloaded();
        s.take_unsaved();
        s.check();
        s.done(SkillFetch::Head, head_answer(NEWER));
        s.download();
        let mut out = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
        while let Some((fetch, _)) = out.pop() {
            let SkillFetch::File { path, .. } = &fetch else {
                panic!("{fetch:?}")
            };
            let body = if path.ends_with("recipes.md") {
                served
            } else {
                text_of(path)
            };
            out.extend(s.done(fetch.clone(), Ok((200, body.as_bytes().to_vec()))));
        }
        let note = s.status().note;
        assert!(
            note.contains("plugin/skills/trs80-develop/references/recipes.md"),
            "{note}"
        );
        assert!(note.contains(why), "{note}");
        assert!(s.index().unwrap().contains("31886c3"), "the old copy stays");
        assert_eq!(s.take_unsaved(), None);
    }
}

/// A file still on its way when its download failed is not taken into the next download.
/// Matched by its path alone, it was stored into a download of a newer commit, which does
/// not list it.
#[test]
fn a_late_file_from_a_failed_download_is_not_taken_into_the_next() {
    let mut s = Skills::new();
    s.download();
    s.done(SkillFetch::Head, head_answer(COMMIT));
    let first = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
    let (failed, _) = first[0].clone();
    s.done(failed, Err("timed out".into()));
    s.check();
    s.done(SkillFetch::Head, head_answer(NEWER));
    s.download();
    let second = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
    for (late, _) in first.into_iter().skip(1) {
        assert!(s.done(late, Ok((200, b"# stale\n".to_vec()))).is_empty());
    }
    serve_files(&mut s, second, NEWER);
    assert!(
        s.index().is_some_and(|i| i.contains("9f2e4c1")),
        "{}",
        s.status().note
    );
    let recipes = s.read(&reading("trs80-develop", Some("references/recipes.md")));
    assert_eq!(recipes.text, "# Recipes\n");
}

#[test]
fn a_failed_file_keeps_the_copy_and_the_offer() {
    let mut s = downloaded();
    s.take_unsaved();
    s.check();
    s.done(SkillFetch::Head, head_answer(NEWER));
    s.download();
    let files = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))));
    let (fetch, _) = files[0].clone();
    assert!(s.done(fetch, Err("timed out".into())).is_empty());
    // The others, answered late, are ignored.
    for (fetch, _) in files.into_iter().skip(1) {
        assert!(s.done(fetch, Ok((200, b"# x\n".to_vec()))).is_empty());
    }
    let status = s.status();
    assert!(
        status.note.contains("Could not download: plugin/skills/"),
        "{}",
        status.note
    );
    assert!(status.note.contains("timed out"));
    assert_eq!(
        status.download.as_deref(),
        Some("Download 9f2e4c1"),
        "still offered"
    );
    assert!(s.index().unwrap().contains("31886c3"), "the old copy stays");
    assert_eq!(s.take_unsaved(), None);
}

#[test]
fn a_plugin_too_large_fails_before_any_file_is_fetched() {
    let many: Vec<(String, u64)> = (0..=MOST_FILES)
        .map(|i| (format!("plugin/skills/trs80-develop/r{i}.md"), 10))
        .chain([("plugin/skills/trs80-develop/SKILL.md".to_string(), 10)])
        .collect();
    let listed: Vec<(&str, u64)> = many.iter().map(|(p, n)| (p.as_str(), *n)).collect();
    let heavy: Vec<(String, u64)> = (0..70)
        .map(|i| (format!("plugin/skills/trs80-develop/r{i}.md"), LARGEST))
        .chain([("plugin/skills/trs80-develop/SKILL.md".to_string(), 10)])
        .collect();
    let weighed: Vec<(&str, u64)> = heavy.iter().map(|(p, n)| (p.as_str(), *n)).collect();
    for tree in [listed_as(&listed, false), listed_as(&weighed, false)] {
        let mut s = Skills::new();
        s.download();
        s.done(SkillFetch::Head, head_answer(COMMIT));
        assert!(s.done(SkillFetch::Tree, Ok((200, tree))).is_empty());
        assert!(
            s.status().note.contains("larger than this app takes"),
            "{}",
            s.status().note
        );
        assert!(s.pending.is_empty());
    }
}

#[test]
fn nothing_starts_while_a_check_or_a_download_is_under_way() {
    let mut s = Skills::new();
    s.check();
    assert!(s.check().is_empty() && s.download().is_empty());
    s.done(SkillFetch::Head, head_answer(COMMIT));
    s.download();
    assert!(s.check().is_empty() && s.download().is_empty());
    let status = s.status();
    assert!(!status.can_check && status.download.is_none());
}

#[test]
fn the_kept_copy_loads_back_whole() {
    let mut s = downloaded();
    let kept = s.take_unsaved().expect("a download is kept");
    assert_eq!(s.take_unsaved(), None, "given once");
    let mut again = Skills::new();
    again.load(&kept).unwrap();
    assert_eq!(again.index(), s.index());
    for (name, file) in [
        ("trs80-develop", None),
        ("trs80-develop", Some("references/recipes.md")),
        ("rom-subroutines", Some("references/huge.md")),
    ] {
        assert_eq!(
            again.read(&reading(name, file)),
            s.read(&reading(name, file))
        );
    }
    assert!(again.pending.is_empty());
    assert_eq!(again.take_unsaved(), None, "a loaded copy is kept already");
}

#[test]
fn a_kept_copy_that_is_not_whole_or_not_the_skills_is_not_used() {
    let mut s = downloaded();
    let kept: Value = serde_json::from_str(&s.take_unsaved().unwrap()).unwrap();
    let develop = "plugin/skills/trs80-develop/SKILL.md";
    let changed = |f: &dyn Fn(&mut Value)| {
        let mut v = kept.clone();
        f(&mut v);
        v.to_string()
    };
    for (text, why) in [
        ("not json".to_string(), "not JSON"),
        (changed(&|v| v["format"] = json!(2)), "format"),
        (changed(&|v| v["commit"] = json!("main")), "no commit"),
        (
            changed(&|v| {
                v["tree"]["plugin/skills/../../etc/x.md"] = json!(1);
            }),
            "not one of the skills' files",
        ),
        (
            changed(&|v| {
                v["tree"]["plugin/skills/trs80-develop/run.sh"] = json!(1);
            }),
            "not one of the skills' files",
        ),
        (
            changed(&|v| {
                v["files"]["plugin/skills/elsewhere.md"] = json!("x");
            }),
            "not in its list",
        ),
        (
            changed(&|v| {
                v["files"][develop] = json!("x".repeat(LARGEST as usize + 1));
            }),
            "too large",
        ),
        (
            changed(&|v| {
                v["files"].as_object_mut().unwrap().remove(develop);
            }),
            "missing",
        ),
    ] {
        let mut t = Skills::new();
        let err = t.load(&text).unwrap_err();
        assert!(err.contains(why), "{why}: {err}");
        assert_eq!(t.index(), None);
        let status = t.status();
        assert!(
            status
                .note
                .starts_with("The saved skills could not be read"),
            "{}",
            status.note
        );
        assert_eq!(status.download.as_deref(), Some("Download"));
    }
}

#[test]
fn where_the_copy_is_kept_is_said() {
    let mut s = downloaded();
    s.keep_at(Some("/home/me/trs80-skills.json".into()));
    assert!(
        s.status()
            .note
            .contains("Kept in /home/me/trs80-skills.json."),
        "{}",
        s.status().note
    );
    s.not_kept("the disk is full".into());
    assert!(s
        .status()
        .note
        .contains("They could not be kept: the disk is full."));
    let mut s = downloaded();
    s.keep_at(None);
    assert!(
        s.status().note.contains("They last this session"),
        "{}",
        s.status().note
    );
    // The copy lives in the user's folder, not beside a settings file.
    assert!(!s.status().note.contains("beside"), "{}", s.status().note);
}

/// Only a 403 that says it is the rate limit is called that: a blocked repository or a
/// proxy was told to wait. And a copy in another format names both formats.
#[test]
fn a_403_is_the_limit_only_when_it_says_so() {
    let mut s = Skills::new();
    s.check();
    s.done(
        SkillFetch::Head,
        Ok((403, br#"{"message":"Repository access blocked"}"#.to_vec())),
    );
    assert!(
        s.status().note.contains("Repository access blocked"),
        "{}",
        s.status().note
    );
    assert!(!s.status().note.contains("limit"), "{}", s.status().note);
    let mut s = Skills::new();
    let refused = s.load(r#"{"format":2}"#).unwrap_err();
    assert!(
        refused.contains("format 2") && refused.contains("format 1"),
        "{refused}"
    );
}

#[test]
fn githubs_limits_and_silence_are_noted() {
    for (answer, said) in [
        (
            Ok((403, br#"{"message":"API rate limit exceeded"}"#.to_vec())),
            "limit",
        ),
        (Ok((429, Vec::new())), "limit"),
        (
            Err("timed out".to_string()),
            "could not be reached: timed out",
        ),
        (Ok((200, b"<html>".to_vec())), "not a commit"),
    ] {
        let mut s = Skills::new();
        s.check();
        s.done(SkillFetch::Head, answer.clone());
        assert!(
            s.status().note.contains("Could not check: "),
            "{}",
            s.status().note
        );
        assert!(s.status().note.contains(said), "{}", s.status().note);
        assert!(s.status().can_check, "it can be tried again");
        let mut s = Skills::new();
        s.download();
        s.done(SkillFetch::Head, answer);
        assert!(
            s.status().note.contains("Could not download: "),
            "{}",
            s.status().note
        );
        assert!(s.status().note.contains(said), "{}", s.status().note);
        assert_eq!(s.index(), None);
    }
    // An answer nobody is waiting for is ignored.
    let mut s = downloaded();
    assert!(s
        .done(SkillFetch::Tree, Ok((200, tree_of(&FILES, false))))
        .is_empty());
}

#[test]
fn a_tree_github_cut_short_is_said() {
    let mut s = Skills::new();
    s.download();
    s.done(SkillFetch::Head, head_answer(COMMIT));
    let files = s.done(SkillFetch::Tree, Ok((200, tree_of(&FILES, true))));
    serve_files(&mut s, files, COMMIT);
    assert!(
        s.status().note.contains("cut the list of its files short"),
        "{}",
        s.status().note
    );
}

#[test]
fn paths_are_resolved_and_encoded() {
    assert_eq!(
        resolve("a", "references/x.md").as_deref(),
        Some("plugin/skills/a/references/x.md")
    );
    assert_eq!(
        resolve("a", "./../b/./y.md").as_deref(),
        Some("plugin/skills/b/y.md")
    );
    assert_eq!(resolve("a", "../../x.md"), None);
    assert_eq!(resolve("a", "../.."), None);
    assert_eq!(resolve("a", ".."), None);
    assert_eq!(
        encoded("plugin/skills/a b/ü#.md"),
        "plugin/skills/a%20b/%C3%BC%23.md"
    );
    assert_eq!(plain("No sentence here."), "No sentence here.");
    assert_eq!(
        plain("Before. Requires the TRS-80 emulator on the PATH; install it."),
        "Before."
    );
}

/// The real repository, keyless: a check, then a download. Ignored by default: it needs the
/// network and GitHub's patience.
#[test]
#[ignore]
fn the_real_skills_come_from_github() {
    use trs80_host::fetch::{downloader, Http};
    let curl = downloader().expect("curl");
    let mut s = Skills::new();
    let run = |s: &mut Skills, mut queue: Vec<(SkillFetch, Request)>| {
        while let Some((fetch, r)) = queue.pop() {
            let http = Http::from(&r);
            let answer = curl
                .exchange(&http, &[])
                .map(|reply| (reply.status, reply.body))
                .map_err(|e| e.to_string());
            queue.extend(s.done(fetch, answer));
        }
    };
    let check = s.check();
    run(&mut s, check);
    assert!(s.status().download.is_some(), "{}", s.status().note);
    let download = s.download();
    run(&mut s, download);
    let index = s.index().unwrap_or_else(|| panic!("{}", s.status().note));
    for skill in ["trs80-develop", "trs80-emulator", "z80-assembly"] {
        assert!(index.contains(&format!("- {skill}: ")), "{index}");
    }
    assert!(!index.contains("- trs80-setup:"));
    assert!(!index.contains(REQUIRES), "{index}");
    let mut again = Skills::new();
    again.load(&s.take_unsaved().unwrap()).unwrap();
    assert_eq!(again.index(), s.index());
}

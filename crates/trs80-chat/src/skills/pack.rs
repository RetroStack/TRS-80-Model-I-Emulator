//! The copy of the skills that is kept: its format, how it is checked when it is read back, and the
//! index built from each skill's front matter.

use super::*;

impl Skills {
    /// The copy a download has just put in place, as the text to keep, once. `None` when there
    /// is nothing new to keep.
    pub fn take_unsaved(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.unsaved) {
            return None;
        }
        let pack = self.kept.as_ref()?;
        Some(
            json!({
                "format": FORMAT,
                "commit": pack.commit,
                "truncated": pack.truncated,
                "tree": pack.tree,
                "files": pack.files,
            })
            .to_string(),
        )
    }

    /// Use the copy kept from an earlier run, as [`Skills::take_unsaved`] gave it. A copy that is
    /// not whole, or holds anything but the skills' Markdown files, is not used at all.
    pub fn load(&mut self, text: &str) -> Result<(), String> {
        match unpack(text) {
            Ok(pack) => {
                self.kept = Some(pack);
                self.unreadable = None;
                Ok(())
            }
            Err(why) => {
                self.unreadable = Some(why.clone());
                Err(why)
            }
        }
    }

    /// The kept copy could not be read, for a reason that is not its absence: a permission,
    /// or bytes that are not text. It was taken for no copy at all.
    pub fn unreadable(&mut self, why: String) {
        self.unreadable = Some(why);
    }

    /// Say where the copy is kept: a path, or `None` for nowhere, so it lasts the session.
    pub fn keep_at(&mut self, place: Option<String>) {
        self.place = match place {
            Some(path) => Place::At(path),
            None => Place::Nowhere,
        };
    }

    /// The copy could not be kept, and why. It is still used for the session.
    pub fn not_kept(&mut self, why: String) {
        self.not_kept = Some(why);
    }
}

/// The skills in a tree: each folder under the skills with a `SKILL.md`, the shared references
/// aside.
pub(super) fn skill_names(tree: &BTreeMap<String, u64>) -> Vec<String> {
    tree.keys()
        .filter_map(|path| path.strip_prefix(ROOT)?.strip_suffix("/SKILL.md"))
        .filter(|name| !name.contains('/') && *name != SHARED && *name != SETUP)
        .map(String::from)
        .collect()
}

/// The longest a skill's name is kept in the index, in characters.
pub(super) const NAME_MOST: usize = 64;

/// The longest a skill's description is kept in the index, in characters: a few lines. Every
/// one goes into the system prompt, and a `SKILL.md` can be 64 KB.
pub(super) const DESCRIPTION_MOST: usize = 1024;

/// A skill's name and description as the index keeps them: without control characters, and cut
/// to [`NAME_MOST`] and [`DESCRIPTION_MOST`] with an ellipsis.
pub(super) fn indexed(name: &str, description: &str) -> (String, String) {
    let clean = |text: &str, most: usize| {
        let plain: String = text.chars().filter(|c| !c.is_control()).collect();
        match plain.char_indices().nth(most) {
            Some((cut, _)) => format!("{}…", &plain[..cut]),
            None => plain,
        }
    };
    (clean(name, NAME_MOST), clean(description, DESCRIPTION_MOST))
}

/// Each skill's name and description, from its `SKILL.md`. One without a description is left
/// out.
pub(super) fn build_index(
    tree: &BTreeMap<String, u64>,
    files: &HashMap<String, String>,
) -> Vec<Skill> {
    skill_names(tree)
        .into_iter()
        .filter_map(|name| {
            let text = files.get(&format!("{ROOT}{name}/SKILL.md"))?;
            let (fields, _) = front_matter(text);
            let description = fields.get("description").map(|d| plain(d))?;
            let shown = fields.get("name").cloned().unwrap_or_else(|| name.clone());
            let (shown, description) = indexed(&shown, &description);
            Some(Skill {
                name: shown,
                folder: name,
                description,
            })
        })
        .collect()
}

/// A kept copy, checked as closely as a download is.
pub(super) fn unpack(text: &str) -> Result<Pack, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "it is not JSON".to_string())?;
    // Both formats named: "a format this app does not read" said neither.
    match v["format"].as_u64() {
        Some(FORMAT) => {}
        Some(n) => {
            return Err(format!(
                "it is in format {n}, and this app reads format {FORMAT}"
            ))
        }
        None => {
            return Err(format!(
                "it names no format, and this app reads format {FORMAT}"
            ))
        }
    }
    let commit = commit(v["commit"].as_str().unwrap_or("").as_bytes())
        .map_err(|_| "it names no commit".to_string())?;
    let tree: BTreeMap<String, u64> = v["tree"]
        .as_object()
        .ok_or_else(|| "it lists no files".to_string())?
        .iter()
        .map(|(path, size)| Some((path.clone(), size.as_u64()?)))
        .collect::<Option<_>>()
        .ok_or_else(|| "a file's size is not a number".to_string())?;
    if let Some(path) = tree.keys().find(|p| !allowed(p)) {
        return Err(format!("{path} is not one of the skills' files"));
    }
    let files: HashMap<String, String> = v["files"]
        .as_object()
        .ok_or_else(|| "it holds no files".to_string())?
        .iter()
        .map(|(path, text)| Some((path.clone(), text.as_str()?.to_string())))
        .collect::<Option<_>>()
        .ok_or_else(|| "a file is not text".to_string())?;
    let small: Vec<&String> = tree
        .iter()
        .filter(|(_, &size)| size <= LARGEST)
        .map(|(path, _)| path)
        .collect();
    if small.len() > MOST_FILES {
        return Err("it holds more files than this app takes".to_string());
    }
    let mut bytes = 0u64;
    for (path, text) in &files {
        if !tree.contains_key(path) {
            return Err(format!("{path} is not in its list of files"));
        }
        if text.len() as u64 > LARGEST {
            return Err(format!("{path} is too large"));
        }
        bytes += text.len() as u64;
    }
    if bytes > MOST_BYTES {
        return Err("it is larger than this app takes".to_string());
    }
    if let Some(path) = small.iter().find(|p| !files.contains_key(**p)) {
        return Err(format!("{path} is missing"));
    }
    let index = build_index(&tree, &files);
    if index.is_empty() {
        return Err("it holds no skill".to_string());
    }
    Ok(Pack {
        commit,
        truncated: v["truncated"].as_bool().unwrap_or(false),
        tree,
        files,
        index,
    })
}

/// A file's front matter, as fields, and the rest of it.
///
/// Only the plain `key: value` lines skills use, with a value quoted or folded onto the lines
/// under it.
pub(super) fn front_matter(text: &str) -> (HashMap<String, String>, &str) {
    let mut fields = HashMap::new();
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (fields, text);
    };
    let Some(end) = rest.find("\n---") else {
        return (fields, text);
    };
    let head = &rest[..end];
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
    let mut last: Option<String> = None;
    for line in head.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some(key) = &last {
                let value = fields.entry(key.clone()).or_insert_with(String::new);
                if !value.is_empty() {
                    value.push(' ');
                }
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let value = value.trim();
            let value = match value {
                ">" | ">-" | "|" | "|-" => "",
                v => v
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                    .unwrap_or(v),
            };
            fields.insert(key.trim().to_string(), value.to_string());
            last = Some(key.trim().to_string());
        }
    }
    (fields, body)
}

/// A description without the sentence about the emulator's being needed on the PATH, which is
/// for a terminal session and wrong inside the emulator.
pub(super) fn plain(description: &str) -> String {
    let Some(at) = description.find(REQUIRES) else {
        return description.trim().to_string();
    };
    let after = &description[at..];
    let end = after.find(". ").map(|e| e + 2).unwrap_or(after.len());
    format!("{}{}", &description[..at], &after[end..])
        .trim()
        .to_string()
}

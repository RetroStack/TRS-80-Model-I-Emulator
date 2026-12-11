//! The RetroStack plugin's skills, downloaded when the person says so, for any model.
//!
//! The skills live in their own repository and change there; nothing of them is kept in this
//! one. Nothing is fetched by itself. **Check** asks GitHub for the latest commit on `main`, and
//! says whether it is the one kept. **Download** reads that commit's tree and fetches every
//! Markdown file under the skills from it, so all of them come from one commit, each checked
//! against the size and the git name the tree lists for it, and keeps them as one copy: the front end writes it out ([`Skills::take_unsaved`]) and hands it back at the next
//! start ([`Skills::load`]). The model is given each kept skill's name and description; a skill's
//! body, and the files it refers to, it reads from the copy when it wants them, as Claude Code
//! reads them from the plugin.
//!
//! Everything is fetched without an account.
//!
//! The front end's half is the same shape as the RetroStore's (`trs80_retrostore`): this hands
//! out requests with something to answer them by, the front end carries them over whatever HTTP
//! its platform has, and hands back what came. Here a request goes out as a [`SkillFetch`] and a
//! [`Request`], and its answer comes back through [`Skills::done`] with the same `SkillFetch`.

use crate::history::{Call, Outcome, Tool};
use crate::tools::{page, PAGE_CHARS};
use crate::wire::{failure, Request};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
mod github;
use github::{allowed, blob_name, commit, head, raw, read_tree, short, tree_request};
mod pack;
use pack::{build_index, front_matter, skill_names};
mod tool;

/// The repository the skills come from.
pub const REPOSITORY: &str = "RetroStack/TRS-80-Model-I-Claude";
/// The tool that reads a skill.
pub const TOOL: &str = "trs80_skill";
/// The largest file ever fetched, in bytes. A larger one is left out of a download.
pub const LARGEST: u64 = 64 * 1024;
/// The most files a download takes.
pub const MOST_FILES: usize = 300;
/// The most bytes a download takes, all its files together.
pub const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// How many files are fetched at a time.
pub const AT_ONCE: usize = 6;
/// The kept copy's format.
const FORMAT: u64 = 1;

/// What GitHub's limit on requests without an account is called.
const RATE_LIMIT: &str =
    "GitHub's limit on requests without an account has been reached; try again later";

/// Where the skills are in the repository.
const ROOT: &str = "plugin/skills/";
/// Shared reference files, which are not a skill of their own.
const SHARED: &str = "shared";
/// The skill that installs the emulator, which is pointless inside it.
const SETUP: &str = "trs80-setup";
/// What is said about the setup skill, and about any file of it.
const NOT_NEEDED: &str = "not needed: you are inside the emulator, and your trs80_* tools are \
                          already connected";
/// The sentence the descriptions carry for a terminal session, which is wrong here.
const REQUIRES: &str = "Requires the TRS-80 emulator on the PATH";

/// What a request of the skills' is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SkillFetch {
    /// The latest commit on `main`.
    Head,
    /// The commit being downloaded's list of files.
    Tree,
    /// One file of a commit, by its path in the repository. The commit tells an answer for a
    /// download that has failed from one for the next: matched by its path alone, a file of an
    /// older commit was taken into a newer one.
    File { commit: String, path: String },
}

/// One skill in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Skill {
    name: String,
    /// Its folder, which its files are named from.
    folder: String,
    description: String,
}

/// One commit's skills, whole: what the model reads, and what is kept.
#[derive(Clone, Debug)]
struct Pack {
    commit: String,
    /// Whether GitHub cut the commit's list of files short.
    truncated: bool,
    /// Every Markdown file under the skills, with its size, the large ones included.
    tree: BTreeMap<String, u64>,
    /// Every one of them that is not too large.
    files: HashMap<String, String>,
    index: Vec<Skill>,
}

/// What is known of the latest commit on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Remote {
    Unknown,
    Checking,
    Known(String),
    Failed(String),
}

/// A download under way.
#[derive(Debug)]
struct Run {
    /// `None` until the latest commit has been asked for.
    commit: Option<String>,
    truncated: bool,
    tree: BTreeMap<String, u64>,
    /// The name git gives each listed file's contents, which what is fetched must match.
    names: HashMap<String, String>,
    files: HashMap<String, String>,
    /// Files not yet asked for.
    queue: VecDeque<String>,
    total: usize,
}

#[derive(Debug)]
enum Download {
    Idle,
    Running(Run),
    Failed(String),
}

/// Where the front end keeps the copy, for the settings to say.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// Not said: the front end keeps it somewhere of its own.
    Unsaid,
    At(String),
    /// Nowhere: it lasts the session.
    Nowhere,
}

/// What the settings show of the skills: a line, and which of the two buttons there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub note: String,
    /// Whether Check can be pressed.
    pub can_check: bool,
    /// What the Download button says, when there is one to press.
    pub download: Option<String>,
}

/// The skills: the copy kept, and the checking and downloading of another.
#[derive(Debug)]
pub struct Skills {
    kept: Option<Pack>,
    /// Why the copy handed back at the start could not be used.
    unreadable: Option<String>,
    remote: Remote,
    download: Download,
    pending: HashSet<SkillFetch>,
    /// Whether a download has come in that the front end has not taken to keep.
    unsaved: bool,
    place: Place,
    /// Why the last copy could not be kept.
    not_kept: Option<String>,
}

impl Default for Skills {
    fn default() -> Self {
        Skills::new()
    }
}

impl Skills {
    /// No skills, and nothing fetched.
    pub fn new() -> Skills {
        Skills {
            kept: None,
            unreadable: None,
            remote: Remote::Unknown,
            download: Download::Idle,
            pending: HashSet::new(),
            unsaved: false,
            place: Place::Unsaid,
            not_kept: None,
        }
    }

    /// Whether a check or a download is under way. Neither starts while one is.
    pub fn busy(&self) -> bool {
        self.remote == Remote::Checking || matches!(self.download, Download::Running(_))
    }

    /// Ask GitHub for the latest commit, to see whether it is the one kept.
    pub fn check(&mut self) -> Vec<(SkillFetch, Request)> {
        if self.busy() {
            return Vec::new();
        }
        self.remote = Remote::Checking;
        if matches!(self.download, Download::Failed(_)) {
            self.download = Download::Idle;
        }
        self.ask(vec![(SkillFetch::Head, head())])
    }

    /// Download the commit Check found, or with none found, the latest. Nothing happens while a
    /// check or a download is under way, or when that commit is the one kept.
    pub fn download(&mut self) -> Vec<(SkillFetch, Request)> {
        if self.busy() {
            return Vec::new();
        }
        let known = match &self.remote {
            Remote::Known(sha) => Some(sha.clone()),
            _ => None,
        };
        if known.is_some() && known.as_deref() == self.kept_commit() {
            return Vec::new();
        }
        if matches!(self.remote, Remote::Failed(_)) {
            self.remote = Remote::Unknown;
        }
        self.download = Download::Running(Run {
            commit: known.clone(),
            truncated: false,
            tree: BTreeMap::new(),
            names: HashMap::new(),
            files: HashMap::new(),
            queue: VecDeque::new(),
            total: 0,
        });
        match known {
            Some(commit) => self.ask(vec![(SkillFetch::Tree, tree_request(&commit))]),
            None => self.ask(vec![(SkillFetch::Head, head())]),
        }
    }

    fn ask(&mut self, wanted: Vec<(SkillFetch, Request)>) -> Vec<(SkillFetch, Request)> {
        for (fetch, _) in &wanted {
            self.pending.insert(fetch.clone());
        }
        wanted
    }

    fn kept_commit(&self) -> Option<&str> {
        self.kept.as_ref().map(|p| p.commit.as_str())
    }

    /// A request has been answered: `Ok` with the status and the body, or `Err` with why it
    /// never was. What has to be fetched next comes back.
    pub fn done(
        &mut self,
        fetch: SkillFetch,
        answer: Result<(u16, Vec<u8>), String>,
    ) -> Vec<(SkillFetch, Request)> {
        if !self.pending.remove(&fetch) {
            return Vec::new();
        }
        let body = match answer {
            Ok((200, body)) => Ok(body),
            // The limit only when GitHub says it is: a 403 is also a blocked repository, an
            // organisation's policy or a proxy, which were all told to wait.
            Ok((429, _)) => Err(RATE_LIMIT.to_string()),
            Ok((403, body))
                if String::from_utf8_lossy(&body)
                    .to_ascii_lowercase()
                    .contains("rate limit") =>
            {
                Err(RATE_LIMIT.to_string())
            }
            Ok((status, body)) => Err(failure(status, &body, false).to_string()),
            Err(why) => Err(format!("GitHub could not be reached: {why}")),
        };
        match fetch {
            SkillFetch::Head => self.head_came(body.and_then(|b| commit(&b))),
            SkillFetch::Tree => self.tree_came(body),
            SkillFetch::File { path, .. } => self.file_came(path, body),
        }
    }

    fn head_came(&mut self, latest: Result<String, String>) -> Vec<(SkillFetch, Request)> {
        if self.remote == Remote::Checking {
            self.remote = match latest {
                Ok(sha) => Remote::Known(sha),
                Err(why) => Remote::Failed(why),
            };
            return Vec::new();
        }
        if !matches!(self.download, Download::Running(_)) {
            return Vec::new();
        }
        let sha = match latest {
            Ok(sha) => sha,
            Err(why) => return self.fail(why),
        };
        self.remote = Remote::Known(sha.clone());
        if self.kept_commit() == Some(sha.as_str()) {
            // What is kept is the latest: there is nothing to download.
            self.download = Download::Idle;
            return Vec::new();
        }
        if let Download::Running(run) = &mut self.download {
            run.commit = Some(sha.clone());
        }
        self.ask(vec![(SkillFetch::Tree, tree_request(&sha))])
    }

    fn tree_came(&mut self, body: Result<Vec<u8>, String>) -> Vec<(SkillFetch, Request)> {
        let Download::Running(run) = &mut self.download else {
            return Vec::new();
        };
        let (listed, truncated) = match body.and_then(|b| read_tree(&b)) {
            Ok(read) => read,
            Err(why) => return self.fail(why),
        };
        let tree: BTreeMap<String, u64> = listed
            .iter()
            .map(|(path, (size, _))| (path.clone(), *size))
            .collect();
        if skill_names(&tree).is_empty() {
            return self.fail("the plugin holds no skills".to_string());
        }
        let wanted: Vec<String> = tree
            .iter()
            .filter(|(_, &size)| size <= LARGEST)
            .map(|(path, _)| path.clone())
            .collect();
        let bytes: u64 = tree.values().filter(|&&size| size <= LARGEST).sum();
        if wanted.len() > MOST_FILES || bytes > MOST_BYTES {
            return self.fail(format!(
                "the plugin is larger than this app takes ({} files, {} KB)",
                wanted.len(),
                bytes / 1024
            ));
        }
        run.total = wanted.len();
        run.queue = wanted.into();
        run.tree = tree;
        run.names = listed
            .into_iter()
            .map(|(path, (_, name))| (path, name))
            .collect();
        run.truncated = truncated;
        self.more()
    }

    fn file_came(
        &mut self,
        path: String,
        body: Result<Vec<u8>, String>,
    ) -> Vec<(SkillFetch, Request)> {
        let Download::Running(run) = &mut self.download else {
            return Vec::new();
        };
        let listed = run.tree.get(&path).copied().zip(run.names.get(&path));
        let text = body.and_then(|b| {
            // Held to the list of files, which names each by its contents: only a file past
            // LARGEST was refused, so one cut short or changed on its way was kept as listed.
            let Some((size, name)) = listed else {
                return Err("it is not in its listing".to_string());
            };
            if b.len() as u64 != size {
                return Err(format!(
                    "it is {} bytes where its listing says {size}",
                    b.len()
                ));
            }
            if blob_name(&b) != *name {
                return Err("its contents are not the ones its listing names".to_string());
            }
            String::from_utf8(b).map_err(|_| "it is not text".to_string())
        });
        match text {
            Ok(text) => {
                run.files.insert(path, text);
            }
            Err(why) => return self.fail(format!("{path}: {why}")),
        }
        self.more()
    }

    /// The next files to fetch, as many as may be out at once; or, with all of them in, the copy
    /// put in place of the one kept.
    fn more(&mut self) -> Vec<(SkillFetch, Request)> {
        let out = self
            .pending
            .iter()
            .filter(|f| matches!(f, SkillFetch::File { .. }))
            .count();
        let Download::Running(run) = &mut self.download else {
            return Vec::new();
        };
        let Some(commit) = run.commit.clone() else {
            return Vec::new();
        };
        let mut wanted = Vec::new();
        while out + wanted.len() < AT_ONCE {
            let Some(path) = run.queue.pop_front() else {
                break;
            };
            let fetch = SkillFetch::File {
                commit: commit.clone(),
                path: path.clone(),
            };
            wanted.push((fetch, raw(&commit, &path)));
        }
        if wanted.is_empty() && out == 0 {
            let run = std::mem::replace(&mut self.download, Download::Idle);
            let Download::Running(run) = run else {
                unreachable!()
            };
            let pack = Pack {
                commit,
                truncated: run.truncated,
                index: build_index(&run.tree, &run.files),
                tree: run.tree,
                files: run.files,
            };
            if pack.index.is_empty() {
                return self.fail("no skill in it could be read".to_string());
            }
            self.kept = Some(pack);
            self.unreadable = None;
            self.not_kept = None;
            self.unsaved = true;
            return Vec::new();
        }
        self.ask(wanted)
    }

    /// The download comes to nothing: what is kept stays, and so does what Check found.
    fn fail(&mut self, why: String) -> Vec<(SkillFetch, Request)> {
        self.download = Download::Failed(why);
        // A check never runs beside a download, so everything still out was the download's.
        self.pending.clear();
        Vec::new()
    }

    /// What the settings show.
    pub fn status(&self) -> Status {
        let mut note = match (&self.kept, &self.unreadable) {
            (Some(pack), _) => {
                let cut = if pack.truncated {
                    "; GitHub cut the list of its files short, so some may be missing"
                } else {
                    ""
                };
                let mut note = format!(
                    "The RetroStack skills: {} from plugin commit {}{cut}.",
                    pack.index.len(),
                    short(&pack.commit)
                );
                match (&self.not_kept, &self.place) {
                    (Some(why), _) => note.push_str(&format!(" They could not be kept: {why}.")),
                    (None, Place::At(path)) => note.push_str(&format!(" Kept in {path}.")),
                    (None, Place::Nowhere) => {
                        note.push_str(" They last this session: this run has nowhere to keep them.")
                    }
                    (None, Place::Unsaid) => {}
                }
                note
            }
            (None, Some(why)) => {
                format!("The saved skills could not be read ({why}); download them again.")
            }
            (None, None) => {
                "The RetroStack skills are not downloaded. The chat works without them.".to_string()
            }
        };
        let activity = match (&self.download, &self.remote) {
            (Download::Running(run), _) => match (&run.commit, run.total) {
                (None, _) => "Checking GitHub…".to_string(),
                (Some(sha), 0) => format!("Downloading {}…", short(sha)),
                (Some(sha), total) => format!(
                    "Downloading {}: {} of {total} files…",
                    short(sha),
                    run.files.len()
                ),
            },
            (_, Remote::Checking) => "Checking GitHub…".to_string(),
            (Download::Failed(why), _) => format!("Could not download: {why}."),
            (_, Remote::Failed(why)) => format!("Could not check: {why}."),
            (_, Remote::Known(sha)) if Some(sha.as_str()) == self.kept_commit() => {
                "This is the latest.".to_string()
            }
            (_, Remote::Known(sha)) if self.kept.is_some() => {
                format!("Version {} is available.", short(sha))
            }
            (_, Remote::Known(sha)) => format!("Version {} is on GitHub.", short(sha)),
            (_, Remote::Unknown) => String::new(),
        };
        if !activity.is_empty() {
            note.push(' ');
            note.push_str(&activity);
        }
        let download = match &self.remote {
            _ if self.busy() => None,
            Remote::Known(sha) if Some(sha.as_str()) == self.kept_commit() => None,
            Remote::Known(sha) => Some(format!("Download {}", short(sha))),
            _ if self.kept.is_none() => Some("Download".to_string()),
            _ => None,
        };
        Status {
            note,
            can_check: !self.busy(),
            download,
        }
    }
}

#[cfg(test)]
mod tests;

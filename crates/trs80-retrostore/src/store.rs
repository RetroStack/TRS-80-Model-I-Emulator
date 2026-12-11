//! The store as a front end sees it: what to fetch next, and what is known so far.
//!
//! A front end owns one [`Store`]. When its tab is shown it calls [`Store::open`], then keeps
//! asking [`Store::next_request`] for a request to make, makes it however it can, and hands the
//! answer to [`Store::done`] with the request's ticket. What it draws comes from the readers:
//! [`Store::titles`], [`Store::picture`] and [`Store::loading`]. So every front end fetches the
//! same things in the same order and knows the same things at the same point, and none of them
//! keeps a second copy of the rules.

use crate::api::{self, File, FileRef, Request, Title};
use crate::load::{self, Verdict};
use std::collections::HashMap;
use trs80_core::MachineConfig;

/// How many requests may be out at once. The store is one small server, and four keeps a list
/// of a handful of titles filling in without queueing it behind itself.
const AT_ONCE: usize = 4;

/// How long a request may take, in seconds: the thirty a background transfer is given.
pub const TIMEOUT: u32 = 30;

/// A request for a front end to make, and the ticket to hand its answer back with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoreRequest {
    pub ticket: u64,
    pub url: String,
    /// What to POST, or `None` for a GET.
    pub body: Option<Vec<u8>>,
    /// Seconds the whole exchange may take, as a chat request carries its own.
    pub timeout: u32,
}

/// How far the catalogue has got.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    /// Nothing has been asked for yet.
    Closed,
    Fetching,
    /// It could not be fetched. [`Store::retry`] asks again.
    Failed(String),
    Ready,
}

/// What is known about loading a title.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Loading {
    /// Still being fetched.
    Waiting,
    /// Fetching it failed. [`Store::retry`] asks again.
    Failed(String),
    /// Fetched, and judged against the machine.
    Judged(Verdict),
}

#[derive(Clone, Debug, Default)]
enum Phase<T> {
    #[default]
    Todo,
    Out,
    Got(T),
    Failed(String),
}

impl<T> Phase<T> {
    fn got(&self) -> Option<&T> {
        match self {
            Phase::Got(t) => Some(t),
            _ => None,
        }
    }

    /// Back to be asked for again, if asking failed.
    fn retry(&mut self) {
        if matches!(self, Phase::Failed(_)) {
            *self = Phase::Todo;
        }
    }
}

/// What a title's own requests have brought back.
struct Entry {
    title: Title,
    /// Which file loads it, or why none does.
    choice: Phase<Result<FileRef, String>>,
    file: Phase<File>,
    /// Its thumbnail, or `None` when it has none worth fetching.
    picture: Option<Phase<Vec<u8>>>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Job {
    Catalogue,
    Choice(String),
    File(String),
    Picture(String),
}

/// The store, as one front end has fetched it so far.
#[derive(Default)]
pub struct Store {
    open: bool,
    catalogue: Phase<()>,
    titles: Vec<Entry>,
    out: HashMap<u64, Job>,
    tickets: u64,
}

impl Store {
    pub fn new() -> Store {
        Store::default()
    }

    /// Start fetching. Nothing is fetched before this, so a front end calls it when its tab is
    /// first shown rather than at start-up; calling it again changes nothing.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Ask again for everything that failed, and nothing that worked.
    pub fn retry(&mut self) {
        self.catalogue.retry();
        for entry in &mut self.titles {
            entry.choice.retry();
            entry.file.retry();
            if let Some(p) = &mut entry.picture {
                p.retry();
            }
        }
    }

    /// The next request to make, if one is due.
    ///
    /// The catalogue comes first, and nothing else until it has answered. Then each title's
    /// list of files, then the file chosen to load it (the verdict needs its bytes), and the
    /// thumbnails last, since a row is useful without its picture. At most a few are out at
    /// once; the rest wait for an answer to make room.
    pub fn next_request(&mut self) -> Option<StoreRequest> {
        if !self.open || self.out.len() >= AT_ONCE {
            return None;
        }
        let (job, request) = self.due()?;
        self.mark_out(&job);
        self.tickets += 1;
        self.out.insert(self.tickets, job);
        Some(StoreRequest {
            ticket: self.tickets,
            url: request.url,
            body: request.body,
            timeout: TIMEOUT,
        })
    }

    /// The answer to a request: its bytes, or why there are none.
    ///
    /// A ticket this store did not hand out, or already has an answer for, is ignored.
    pub fn done(&mut self, ticket: u64, answer: Result<Vec<u8>, String>) {
        let Some(job) = self.out.remove(&ticket) else {
            return;
        };
        // Neutral, so the carrier's own words say what happened: "could not be reached" was
        // put before every failure, a server's 500 included.
        let answer = answer.map_err(|why| format!("RetroStore: {why}"));
        match job {
            Job::Catalogue => {
                match answer.and_then(|b| api::catalogue(&b).map_err(|e| e.to_string())) {
                    Ok(titles) => {
                        self.catalogue = Phase::Got(());
                        // One entry for each id, the first. Every job is keyed by id, so a
                        // second copy was never answered: the lookup found the first, the queue
                        // kept picking the second, and it was asked for again for ever.
                        let mut seen = std::collections::HashSet::new();
                        self.titles = titles
                            .into_iter()
                            .filter(|t| seen.insert(t.id.clone()))
                            .map(Entry::new)
                            .collect();
                    }
                    Err(why) => self.catalogue = Phase::Failed(why),
                }
            }
            Job::Choice(id) => {
                let refs = answer.and_then(|b| api::refs(&b).map_err(|e| e.to_string()));
                let phase = match refs {
                    Ok(refs) => Phase::Got(load::choose(&refs).cloned()),
                    Err(why) => Phase::Failed(why),
                };
                if let Some(entry) = self.entry(&id) {
                    entry.choice = phase;
                }
            }
            Job::File(id) => {
                let Some(entry) = self.entry(&id) else {
                    return;
                };
                let Some(Ok(want)) = entry.choice.got().cloned() else {
                    return;
                };
                let files = answer.and_then(|b| api::files(&b).map_err(|e| e.to_string()));
                entry.file = match files {
                    Ok(files) => match files.into_iter().find(|f| f.name == want.name) {
                        Some(file) => Phase::Got(file),
                        None => Phase::Failed(format!("the store did not send {}", want.name)),
                    },
                    Err(why) => Phase::Failed(why),
                };
            }
            Job::Picture(id) => {
                if let Some(entry) = self.entry(&id) {
                    entry.picture = Some(match answer {
                        Ok(png) => Phase::Got(png),
                        Err(why) => Phase::Failed(why),
                    });
                }
            }
        }
    }

    pub fn status(&self) -> Status {
        match (&self.catalogue, self.open) {
            (_, false) => Status::Closed,
            (Phase::Todo | Phase::Out, true) => Status::Fetching,
            (Phase::Failed(why), true) => Status::Failed(why.clone()),
            (Phase::Got(()), true) => Status::Ready,
        }
    }

    /// Whether anything failed, so that offering to try again would do something.
    pub fn failed(&self) -> bool {
        matches!(self.catalogue, Phase::Failed(_))
            || self.titles.iter().any(|e| {
                matches!(e.choice, Phase::Failed(_))
                    || matches!(e.file, Phase::Failed(_))
                    || matches!(e.picture, Some(Phase::Failed(_)))
            })
    }

    /// The Model I titles, in the store's order, once the catalogue is in.
    pub fn titles(&self) -> impl Iterator<Item = &Title> {
        self.titles.iter().map(|e| &e.title)
    }

    /// A title's thumbnail, as the PNG the store sent, once it has come.
    pub fn picture(&self, id: &str) -> Option<&[u8]> {
        self.find(id)?.picture.as_ref()?.got().map(Vec::as_slice)
    }

    /// How big the file a title would load from is, once the store has said.
    pub fn size(&self, id: &str) -> Option<u32> {
        self.find(id)?.choice.got()?.as_ref().ok().map(|r| r.size)
    }

    /// Whether a title could be loaded on `cfg`, as far as is known yet.
    pub fn loading(&self, id: &str, cfg: &MachineConfig) -> Loading {
        let Some(entry) = self.find(id) else {
            return Loading::Waiting;
        };
        match &entry.choice {
            Phase::Todo | Phase::Out => return Loading::Waiting,
            Phase::Failed(why) => return Loading::Failed(why.clone()),
            Phase::Got(Err(why)) => return Loading::Judged(Verdict::Never(why.clone())),
            Phase::Got(Ok(_)) => {}
        }
        match &entry.file {
            Phase::Todo | Phase::Out => Loading::Waiting,
            Phase::Failed(why) => Loading::Failed(why.clone()),
            Phase::Got(file) => Loading::Judged(load::judge(cfg, &load::needs(file))),
        }
    }

    /// The file that loads a title, once fetched: what to call it in the library, and its
    /// bytes.
    pub fn file(&self, id: &str) -> Option<(String, &[u8])> {
        let entry = self.find(id)?;
        let file = entry.file.got()?;
        Some((
            load::file_name(&entry.title.name, file.kind, &file.name),
            &file.data,
        ))
    }

    /// The first request due, and the job it does.
    fn due(&self) -> Option<(Job, Request)> {
        match self.catalogue {
            Phase::Todo => return Some((Job::Catalogue, Request::catalogue())),
            Phase::Got(()) => {}
            Phase::Out | Phase::Failed(_) => return None,
        }
        let titles = || self.titles.iter();
        if let Some(e) = titles().find(|e| matches!(e.choice, Phase::Todo)) {
            return Some((Job::Choice(e.title.id.clone()), Request::refs(&e.title.id)));
        }
        let chosen = |e: &Entry| e.choice.got().and_then(|c| c.as_ref().ok()).map(|r| r.kind);
        if let Some((e, kind)) = titles()
            .filter(|e| matches!(e.file, Phase::Todo))
            .find_map(|e| chosen(e).map(|k| (e, k)))
        {
            return Some((
                Job::File(e.title.id.clone()),
                Request::files(&e.title.id, kind),
            ));
        }
        let e = titles().find(|e| matches!(e.picture, Some(Phase::Todo)))?;
        let url = e.title.thumbnail()?;
        Some((
            Job::Picture(e.title.id.clone()),
            Request { url, body: None },
        ))
    }

    /// Note that the phase a job fills in has been asked for.
    fn mark_out(&mut self, job: &Job) {
        match job {
            Job::Catalogue => self.catalogue = Phase::Out,
            Job::Choice(id) => {
                if let Some(e) = self.entry(id) {
                    e.choice = Phase::Out;
                }
            }
            Job::File(id) => {
                if let Some(e) = self.entry(id) {
                    e.file = Phase::Out;
                }
            }
            Job::Picture(id) => {
                if let Some(e) = self.entry(id) {
                    e.picture = Some(Phase::Out);
                }
            }
        }
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        self.titles.iter().find(|e| e.title.id == id)
    }

    fn entry(&mut self, id: &str) -> Option<&mut Entry> {
        self.titles.iter_mut().find(|e| e.title.id == id)
    }
}

impl Entry {
    fn new(title: Title) -> Entry {
        let picture = title.thumbnail().map(|_| Phase::Todo);
        Entry {
            title,
            choice: Phase::Todo,
            file: Phase::Todo,
            picture,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::Action;
    use crate::wire::Writer;

    const PICTURE: &str = "https://lh3.googleusercontent.com/pic";

    fn worked(items: &[Vec<u8>]) -> Vec<u8> {
        let mut reply = Writer::default().varint(1, 1);
        for item in items {
            reply = reply.bytes(3, item);
        }
        reply.finish()
    }

    /// A Model I `App`, with a screenshot or without.
    fn app(id: &str, picture: bool) -> Vec<u8> {
        let mut app = Writer::default()
            .bytes(1, id.as_bytes())
            .bytes(2, format!("Game {id}").as_bytes());
        if picture {
            app = app.bytes(6, format!("{PICTURE}{id}=s800").as_bytes());
        }
        app.bytes(8, &Writer::default().varint(1, 1).finish())
            .finish()
    }

    fn catalogue(ids: &[&str]) -> Vec<u8> {
        worked(&ids.iter().map(|id| app(id, true)).collect::<Vec<_>>())
    }

    /// A title that comes as a disk and a program.
    fn refs() -> Vec<u8> {
        let disk = Writer::default()
            .varint(1, 1)
            .bytes(2, b"disk_0.dsk")
            .varint(6, 89_600)
            .finish();
        let program = Writer::default()
            .varint(1, 3)
            .bytes(2, b"command.CMD")
            .varint(6, 9)
            .finish();
        worked(&[disk, program])
    }

    /// The program: four bytes at 5200, starting there.
    fn program() -> Vec<u8> {
        let cmd = [
            0x01, 0x06, 0x00, 0x52, 0xC9, 0xC9, 0xC9, 0xC9, 0x02, 0x02, 0x00, 0x52,
        ];
        worked(&[Writer::default()
            .varint(1, 3)
            .bytes(2, b"command.CMD")
            .bytes(3, &cmd)
            .finish()])
    }

    /// Every request due, in order, without answering any.
    fn drain(store: &mut Store) -> Vec<StoreRequest> {
        std::iter::from_fn(|| store.next_request()).collect()
    }

    /// Answer every request as the store would, until none is left.
    fn answer_all(store: &mut Store) {
        while let Some(fetch) = store.next_request() {
            let reply = match fetch.url.rsplit('/').next().unwrap() {
                "listApps" => catalogue(&["a", "b"]),
                "fetchMediaImageRefs" => refs(),
                "fetchMediaImages" => program(),
                _ => b"\x89PNG".to_vec(),
            };
            store.done(fetch.ticket, Ok(reply));
        }
    }

    /// A title the catalogue lists twice is one title, fetched once. Looked up by id, the
    /// first copy took every answer while the queue kept picking the second, so the second
    /// was asked for again each time a slot freed, for ever, and no title after it was fetched.
    #[test]
    fn a_title_listed_twice_is_fetched_once() {
        let mut store = Store::new();
        let cfg = MachineConfig::base_16k();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a", "a", "b"])));
        let mut asked = 0;
        while let Some(fetch) = store.next_request() {
            asked += 1;
            assert!(asked < 50, "still asking after {asked} requests");
            let reply = match fetch.url.rsplit('/').next().unwrap() {
                "fetchMediaImageRefs" => refs(),
                "fetchMediaImages" => program(),
                _ => b"\x89PNG".to_vec(),
            };
            store.done(fetch.ticket, Ok(reply));
        }
        assert_eq!(
            store.titles().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        for id in ["a", "b"] {
            assert!(
                matches!(store.loading(id, &cfg), Loading::Judged(_)),
                "{id}: {:?}",
                store.loading(id, &cfg)
            );
        }
    }

    /// Every request says how long it may take, as a chat request does, and the carriers read
    /// it: the window, the bridge and both apps each knew thirty seconds for themselves.
    #[test]
    fn every_request_carries_how_long_it_may_take() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        assert_eq!(first.timeout, TIMEOUT);
        assert_eq!(TIMEOUT, 30);
    }

    #[test]
    fn nothing_is_fetched_until_the_store_is_opened() {
        let mut store = Store::new();
        assert_eq!(store.next_request(), None);
        assert_eq!(store.status(), Status::Closed);
        store.open();
        assert_eq!(store.status(), Status::Fetching);
        assert!(store.next_request().is_some());
    }

    /// The catalogue is asked for first, and alone: nothing else is due until it answers.
    #[test]
    fn the_catalogue_comes_first_and_alone() {
        let mut store = Store::new();
        store.open();
        let fetched = drain(&mut store);
        assert_eq!(fetched.len(), 1);
        assert_eq!(fetched[0].url, "https://retrostore.org/api/listApps");
        assert_eq!(fetched[0].body, Request::catalogue().body);
        store.done(fetched[0].ticket, Ok(catalogue(&["a", "b"])));
        assert_eq!(store.status(), Status::Ready);
        assert_eq!(
            store.titles().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn no_more_than_four_requests_are_out_at_once() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a", "b", "c", "d", "e", "f"])));
        let out = drain(&mut store);
        assert_eq!(out.len(), 4);
        // One answer makes room for one more.
        store.done(out[0].ticket, Ok(refs()));
        assert_eq!(drain(&mut store).len(), 1);
    }

    /// Each title's list of files comes before any file, and every file before any picture.
    #[test]
    fn titles_are_listed_then_fetched_then_pictured() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a", "b"])));
        let mut order = Vec::new();
        while let Some(fetch) = store.next_request() {
            let call = fetch.url.rsplit('/').next().unwrap().to_string();
            let reply = match call.as_str() {
                "fetchMediaImageRefs" => refs(),
                "fetchMediaImages" => program(),
                _ => b"png".to_vec(),
            };
            order.push(call);
            store.done(fetch.ticket, Ok(reply));
        }
        assert_eq!(
            order,
            [
                "fetchMediaImageRefs",
                "fetchMediaImageRefs",
                "fetchMediaImages",
                "fetchMediaImages",
                "pica=s160-rp",
                "picb=s160-rp",
            ]
        );
    }

    /// Only the file chosen to load a title is fetched: the program, not the disk.
    #[test]
    fn only_the_chosen_file_is_fetched() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a"])));
        let listed = store.next_request().unwrap();
        store.done(listed.ticket, Ok(refs()));
        let file = store.next_request().unwrap();
        assert_eq!(file.body, Request::files("a", crate::Kind::Command).body);
    }

    #[test]
    fn a_title_is_judged_once_its_file_is_in() {
        let mut store = Store::new();
        let cfg = MachineConfig::base_16k();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a"])));
        assert_eq!(store.loading("a", &cfg), Loading::Waiting);
        let listed = store.next_request().unwrap();
        store.done(listed.ticket, Ok(refs()));
        assert_eq!(store.size("a"), Some(9));
        assert_eq!(store.loading("a", &cfg), Loading::Waiting);
        assert_eq!(store.file("a"), None);
        let file = store.next_request().unwrap();
        store.done(file.ticket, Ok(program()));
        assert_eq!(
            store.loading("a", &cfg),
            Loading::Judged(Verdict::Ready(Action::Run))
        );
        let (name, bytes) = store.file("a").unwrap();
        assert_eq!(name, "Game a.cmd");
        assert_eq!(bytes.len(), 12);
        // Judged against whatever the machine is when asked.
        let small = MachineConfig::preset("base-4k").unwrap();
        assert!(matches!(
            store.loading("a", &small),
            Loading::Judged(Verdict::Blocked { .. })
        ));
    }

    /// A failure says "could not" once. Every one was prefixed "the store could not be
    /// reached", so a server's error read "could not be reached: could not fetch …: 500".
    #[test]
    fn a_failure_says_could_not_once() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(
            first.ticket,
            Err(String::from("could not fetch https://x: 500")),
        );
        let Status::Failed(why) = store.status() else {
            panic!("{:?}", store.status());
        };
        assert_eq!(why, "RetroStore: could not fetch https://x: 500");
    }

    #[test]
    fn a_failed_catalogue_can_be_retried() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Err(String::from("no network")));
        assert_eq!(
            store.status(),
            Status::Failed(String::from("RetroStore: no network"))
        );
        assert!(store.failed());
        assert_eq!(store.next_request(), None, "not again until asked");
        store.retry();
        let again = store.next_request().unwrap();
        assert!(again.url.ends_with("listApps"));
        store.done(again.ticket, Ok(catalogue(&["a"])));
        assert_eq!(store.status(), Status::Ready);
        assert!(!store.failed());
    }

    /// A store that answers with something other than a reply has failed too.
    #[test]
    fn an_unreadable_catalogue_is_a_failure() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(b"<html>500</html>".to_vec()));
        assert!(matches!(store.status(), Status::Failed(why) if why.contains("could not be read")));
    }

    #[test]
    fn a_failed_title_leaves_the_others_alone() {
        let mut store = Store::new();
        let cfg = MachineConfig::base_16k();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(catalogue(&["a", "b"])));
        let a = store.next_request().unwrap();
        let b = store.next_request().unwrap();
        store.done(a.ticket, Err(String::from("timed out")));
        store.done(b.ticket, Ok(refs()));
        answer_all(&mut store);
        assert_eq!(
            store.loading("a", &cfg),
            Loading::Failed(String::from("RetroStore: timed out"))
        );
        assert_eq!(
            store.loading("b", &cfg),
            Loading::Judged(Verdict::Ready(Action::Run))
        );
        assert!(store.picture("b").is_some());
        store.retry();
        answer_all(&mut store);
        assert_eq!(
            store.loading("a", &cfg),
            Loading::Judged(Verdict::Ready(Action::Run))
        );
    }

    #[test]
    fn a_title_with_no_picture_never_asks_for_one() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket, Ok(worked(&[app("a", false)])));
        let mut urls = Vec::new();
        while let Some(fetch) = store.next_request() {
            urls.push(fetch.url.clone());
            let reply = if fetch.url.ends_with("Refs") {
                refs()
            } else {
                program()
            };
            store.done(fetch.ticket, Ok(reply));
        }
        assert!(urls.iter().all(|u| u.starts_with(crate::API)), "{urls:?}");
        assert_eq!(store.picture("a"), None);
        assert!(!store.failed());
    }

    #[test]
    fn an_answer_to_no_question_is_ignored() {
        let mut store = Store::new();
        store.open();
        let first = store.next_request().unwrap();
        store.done(first.ticket + 7, Ok(catalogue(&["a"])));
        assert_eq!(store.status(), Status::Fetching);
        store.done(first.ticket, Ok(catalogue(&["a"])));
        // The same ticket twice: the second is not a question either.
        store.done(first.ticket, Err(String::from("late")));
        assert_eq!(store.status(), Status::Ready);
    }
}

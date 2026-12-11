//! The RetroStore: what to fetch, the rows that came back, and loading or booting a title.

use super::*;

impl Emu {
    /// Start fetching the store's catalogue. Called the first time its tab is shown: nothing
    /// is fetched before that.
    pub fn store_open(&mut self) {
        self.store.open();
    }

    /// Ask again for whatever failed, and nothing that worked.
    pub fn store_retry(&mut self) {
        self.store.retry();
    }

    /// The next request for the app to make, as JSON, or `None` while there is nothing to ask
    /// or enough is already out.
    ///
    /// `{"ticket": 3, "url": "https://...", "body": "EOgH", "max_bytes": 67108864}`, with the body
    /// in base64, and null for a GET. `max_bytes` is the most of an answer the app may read: past
    /// it the request fails, as the desktop's does. What to fetch, in what order and how many at
    /// once are the store's to decide.
    /// The app carries the bytes over its platform's own HTTP, because this library links no
    /// TLS, and hands the answer to [`Emu::store_done`] with the ticket.
    ///
    /// In the shape of the chat's requests (see [`Emu::chat_next`]), with no key, so each app
    /// carries both with one carrier: a POST when it has a body, a GET when it has none, and the
    /// time the store gives a request. Each app had a carrier of its own for the store, and
    /// Android's let any scheme through.
    pub fn store_next(&mut self) -> Option<String> {
        let fetch = self.store.next_request()?;
        let host = fetch
            .url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("the store")
            .to_string();
        self.store_hosts.insert(fetch.ticket, host);
        let (method, headers) = match &fetch.body {
            Some(_) => ("POST", vec![["content-type", "application/octet-stream"]]),
            None => ("GET", Vec::new()),
        };
        let json = serde_json::json!({
            "ticket": fetch.ticket,
            "kind": "fetch",
            "method": method,
            "url": fetch.url,
            "headers": headers,
            "body": fetch.body.as_deref().map(trs80_agent::encode::base64),
            "timeout": fetch.timeout,
            "follow": true,
            "cleartext": false,
            "max_bytes": trs80_host::fetch::FETCH_MOST,
            "auth": null,
            "key": "none",
            "provider": null,
        });
        Some(json.to_string())
    }

    /// The answer to a request: its status and what came back, or why nothing did. Anything
    /// but a 200 is a refusal, named by the host it came from: the store answers a request it
    /// cannot read with a 500 and a page of HTML.
    pub fn store_done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        let host = self
            .store_hosts
            .remove(&ticket)
            .unwrap_or_else(|| "the store".into());
        let answer = answer.and_then(|(status, body)| match status {
            200 => Ok(body),
            _ => Err(format!("{host} answered {status}")),
        });
        self.store.done(ticket, answer);
    }

    /// What the store's tab shows, as JSON, with each title judged against this machine.
    ///
    /// `status` is `fetching`, `failed` with `why`, or `ready`, and `retry` says whether
    /// anything failed that [`Emu::store_retry`] would ask for again. Each title's `state` is
    /// `waiting`; `ready`, with the `button` that loads it; `blocked`, with `why` and the
    /// `switch` that would let it load; or `failed` or `never`, with `why`. The wording is the
    /// store crate's, so this tab says what the desktop's does.
    pub fn store_rows(&self) -> String {
        use trs80_retrostore::{Loading, Status, Verdict};
        let cfg = self.config();
        let titles: Vec<serde_json::Value> = self
            .store
            .titles()
            .map(|t| {
                let (state, why, button, switch) = match self.store.loading(&t.id, &cfg) {
                    Loading::Waiting => ("waiting", None, None, None),
                    Loading::Failed(why) => ("failed", Some(why), None, None),
                    Loading::Judged(Verdict::Ready(action)) => {
                        ("ready", None, Some(action.label()), None)
                    }
                    Loading::Judged(Verdict::Blocked { why, switch }) => {
                        ("blocked", Some(why), None, Some(switch.label()))
                    }
                    Loading::Judged(Verdict::Never(why)) => ("never", Some(why), None, None),
                };
                serde_json::json!({
                    "id": t.id,
                    "name": t.name,
                    "version": t.version,
                    "author": t.author,
                    "year": t.year,
                    "description": t.description,
                    "size": self.store.size(&t.id),
                    // The line under its name, from the store crate, as the window says it.
                    "about": t.about(
                        self.store
                            .size(&t.id)
                            .map(|s| trs80_host::media::human_size(u64::from(s)))
                            .as_deref()
                    ),
                    "picture": self.store.picture(&t.id).is_some(),
                    "state": state,
                    "why": why,
                    "button": button,
                    "switch": switch,
                })
            })
            .collect();
        let (status, why) = match self.store.status() {
            Status::Closed | Status::Fetching => ("fetching", None),
            Status::Failed(why) => ("failed", Some(why)),
            Status::Ready => ("ready", None),
        };
        serde_json::json!({
            "status": status,
            "why": why,
            "retry": self.store.failed(),
            // The tab's words, the store crate's: while it asks, and how many came.
            "asking": trs80_retrostore::ASKING,
            "heading": trs80_retrostore::titles_line(titles.len()),
            "titles": titles,
        })
        .to_string()
    }

    /// A title's picture, as PNG bytes, once it has come.
    pub fn store_picture(&self, id: &str) -> Option<Vec<u8>> {
        self.store.picture(id).map(<[u8]>::to_vec)
    }

    /// Add a file the person picked, or opened from another app, to the library, and say what
    /// it is called there: the path to hand back, and what to tell the person.
    ///
    /// Through [`trs80_host::media::place`], as a store title is: a file of that name holding
    /// these bytes is used as it is, and a different one is never replaced. The new one goes in
    /// as "name (2)" instead, so a disk the machine has written to keeps its writes.
    pub fn add_to_library(&self, name: &str, bytes: &[u8]) -> Result<(String, String), String> {
        let media = self.root.join("media");
        let already = std::fs::read(media.join(name)).is_ok_and(|there| there == bytes);
        let placed = trs80_host::media::place(&media, name, bytes)
            .map_err(|e| format!("{name} could not be added: {e}"))?;
        let saved = placed
            .file_name()
            .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
        let said = if already {
            format!("{saved} is already in the library")
        } else if saved == name {
            format!("added {saved}")
        } else {
            format!("added {saved}; the library already had a different {name}")
        };
        Ok((format!("media/{saved}"), said))
    }

    /// Load a title this machine can run, and say what happened.
    ///
    /// Its file is saved into `media/` first, beside whatever is there and never over it: a
    /// disk the machine has written to keeps its name, and the store's copy goes in as
    /// "Name (2)". Then a program is loaded and started, as a library row's is. A disk goes in
    /// drive 0, after whatever was there has been written back and taken out, and RESET boots
    /// it.
    pub fn store_load(&mut self, id: &str) -> Result<String, String> {
        use trs80_retrostore::{Action, Loading, Verdict};
        let action = match self.store.loading(id, &self.config()) {
            Loading::Judged(Verdict::Ready(action)) => action,
            Loading::Judged(Verdict::Blocked { why, .. } | Verdict::Never(why))
            | Loading::Failed(why) => return Err(why),
            Loading::Waiting => return Err("that title is still being fetched".into()),
        };
        let (name, bytes) = self
            .store
            .file(id)
            .ok_or("that title is still being fetched")?;
        let saved = trs80_host::media::place(&self.root.join("media"), &name, bytes)
            .map_err(|e| format!("{name} could not be saved: {e}"))?;
        let saved = match saved.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => name,
        };
        let path = format!("media/{saved}");
        match action {
            Action::Run => {
                let (said, entry) = self.load_program(&path)?;
                let Some(at) = entry else {
                    return Ok(said);
                };
                self.start_at(at)?;
                // Bare hex, as every other address the apps show.
                Ok(format!("{saved}: started at {at:04X}"))
            }
            Action::Boot => {
                self.eject_disk(0)?;
                self.insert_disk(0, &path)?;
                self.reset(false);
                Ok(format!("drive 0: {saved}, booting"))
            }
            Action::Insert => {
                self.insert_tape(0, &path)?;
                Ok(format!("deck 0: {saved}; {}", self.tape_hint(0)))
            }
            Action::Inject => Ok(self.load_program(&path)?.0),
        }
    }

    /// Rebuild the machine as a title's switch says, so the title can load, and say what
    /// happened.
    ///
    /// A power cycle, like Apply in the settings. So every disk is written back first, and when
    /// one cannot be, nothing is switched: what the machine wrote to it would go with the old
    /// machine. What the new machine can hold goes back in, and the message says what came back
    /// and names what did not. The app saves the new machine as it does after Apply.
    pub fn store_switch(&mut self, id: &str) -> Result<String, String> {
        use trs80_retrostore::{Loading, Verdict};
        let now = self.config();
        let Loading::Judged(Verdict::Blocked { switch, .. }) = self.store.loading(id, &now) else {
            return Err("that title needs no switch".into());
        };
        self.flush_disks().map_err(|e| {
            format!("nothing was switched, because a disk could not be written back: {e}")
        })?;
        self.reconfigure(switch.apply(&now))
    }
}

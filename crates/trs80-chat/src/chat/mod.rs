//! The conversation: a question, the model's replies, and the calls it makes, round after round
//! until it is done.
//!
//! A [`Chat`] does nothing by itself. It hands the front end [`Job`]s: requests to carry, with
//! whose key goes in them, and calls on the editor's source, which only the front end holds. The
//! front end hands back what came of each, and the chat decides what happens next. Calls on the
//! machine run on a worker thread of the chat's own, which owns the conversation's agent, so
//! screen deltas and label overlays carry from one call to the next.
//!
//! Stop moves a generation counter. Everything still out when it moves is void: a late reply, or
//! a machine call that finishes afterwards, is dropped when it comes back.

use crate::history::{Call, Conversation, Outcome, Stop, Turn, CUT_OFF};
use crate::providers::{Provider, MAX_TOKENS};
use crate::skills::{SkillFetch, Skills, Status};
use crate::tools::{self, Kind, Seen};
use crate::transcript::{self, said, summary, Row};
use crate::wire::{Failure, Request};
use crate::worker::{Factory, Worker};
use std::collections::{HashMap, VecDeque};

/// How many rounds of calls one question may take before the chat stops and says so.
pub const ROUNDS: u32 = 24;

/// The most calls one reply may have made; the rest are answered as not run. Every call of a
/// round went to the worker at once, so one reply could queue hundreds on the machine.
pub const MAX_CALLS: usize = 32;

/// Which provider, which model, and where Ollama is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub provider: Provider,
    pub model: String,
    /// Ollama's address; the other providers' are fixed.
    pub address: String,
}

/// Whose key a request carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// None: the request goes without one.
    None,
    /// The key kept for this provider.
    Kept(Provider),
    /// The key the person has just typed for this provider, being checked before it is kept.
    Typed(Provider),
}

/// Why a request never went: the key it needed could not be had. Passed to [`Chat::not_sent`],
/// which says so in these words on every front end, where a transport error passed to
/// [`Chat::done`] is said as "No answer came".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyTrouble {
    /// None is kept for the provider.
    NotKept,
    /// The key typed in the settings, which was being checked, is no longer there.
    TypedGone,
    /// The store the keys are kept in would not give it up, and said this.
    Unreadable(String),
}

impl std::fmt::Display for KeyTrouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyTrouble::NotKept => {
                f.write_str("No key is kept; add one in the settings (the gear)")
            }
            KeyTrouble::TypedGone => {
                f.write_str("The key typed in the settings has gone; type it again")
            }
            KeyTrouble::Unreadable(why) => write!(f, "The key could not be read: {why}"),
        }
    }
}

/// Why a request got no answer.
#[derive(Debug)]
enum Missed {
    /// It went, and nothing came back: the front end's words for why.
    Unreachable(String),
    /// It never went.
    Unsent(KeyTrouble),
}

impl Missed {
    /// As a person is told it.
    fn said(&self) -> String {
        match self {
            Missed::Unreachable(why) => Failure::Unreachable(why.clone()).to_string(),
            Missed::Unsent(trouble) => trouble.to_string(),
        }
    }
}

/// What a request came to: its status and body, or why there was none.
type Answer = Result<(u16, Vec<u8>), Missed>;

/// Something only the front end can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Carry `request`, with the key `key` says, and pass what came of it to [`Chat::done`].
    Fetch {
        ticket: u64,
        request: Request,
        key: Key,
    },
    /// Pass the editor's source to [`Chat::editor`], and take back what the call made of it.
    Editor { ticket: u64 },
}

/// What a ticket is waiting for.
#[derive(Debug)]
enum Waiting {
    /// The model's next reply, from the provider it was asked of, which the settings may have
    /// changed since.
    Reply { generation: u64, provider: Provider },
    /// A call of the current round, answered by the worker or the editor.
    Call { generation: u64, index: usize },
    /// A fetch for the skills.
    Skills(SkillFetch),
    /// A key being checked.
    Check(Provider),
    /// A provider's models, as asked for in a generation of lists.
    List(Provider, u64),
    /// What one of Ollama's models can do, for a generation of lists.
    Show(String, u64),
}

impl Waiting {
    /// Whether it outlasts the conversation: the skills and the settings go on through Stop and
    /// Clear.
    fn lasting(&self) -> bool {
        !matches!(self, Waiting::Reply { .. } | Waiting::Call { .. })
    }
}

/// The calls of the round under way, and what each has come to so far.
#[derive(Debug, Default)]
struct Round {
    calls: Vec<Call>,
    outcomes: Vec<Option<Outcome>>,
}

/// A conversation.
pub struct Chat {
    setup: Setup,
    turns: Vec<Turn>,
    rows: Vec<Row>,
    generation: u64,
    next_ticket: u64,
    jobs: VecDeque<Job>,
    waiting: HashMap<u64, Waiting>,
    round: Option<Round>,
    rounds: u32,
    busy: bool,
    skills: Skills,
    seen: Seen,
    /// The source as it was before the model's first change since the person last typed.
    undo: Option<String>,
    /// How many of the oldest turns the last request left out to fit the model's context,
    /// and whether this question has said so.
    left_out: usize,
    left_out_said: bool,
    checked: Check,
    check_ticket: Option<u64>,
    listing: Listing,
    list_generation: u64,
    survey: settings::Survey,
    version: u64,
    worker: Worker,
}

impl Chat {
    /// A chat whose machine calls are made with agents from `factory`.
    pub fn new(setup: Setup, factory: Factory) -> Chat {
        Chat {
            setup,
            turns: Vec::new(),
            rows: Vec::new(),
            generation: 0,
            next_ticket: 1,
            jobs: VecDeque::new(),
            waiting: HashMap::new(),
            round: None,
            rounds: 0,
            busy: false,
            skills: Skills::new(),
            seen: Seen::default(),
            undo: None,
            left_out: 0,
            left_out_said: false,
            checked: Check::Idle,
            check_ticket: None,
            listing: Listing::Idle,
            list_generation: 0,
            survey: settings::Survey::default(),
            // Never 0, which a front end can keep for no chat at all.
            version: 1,
            worker: Worker::spawn(factory),
        }
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// Change provider, model or address. A conversation goes on with the new one, which is sent
    /// each earlier reply in the plain form, since only its own replies go back as they came.
    pub fn set_setup(&mut self, setup: Setup) {
        if setup != self.setup {
            self.setup = setup;
            self.touch();
        }
    }

    /// The conversation, as the providers are sent it.
    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    /// The transcript.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether a question is being answered.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// Moves on whenever anything a front end shows changes, so it knows when to look again.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// What the settings say about the skills.
    pub fn skills_note(&self) -> String {
        self.skills.note()
    }

    /// What the settings show of the skills: the line, and which buttons there are.
    pub fn skills_status(&self) -> Status {
        self.skills.status()
    }

    /// Ask GitHub whether there are newer skills than the ones kept. Nothing is downloaded.
    pub fn skills_check(&mut self) {
        for (fetch, request) in self.skills.check() {
            self.fetch_for_skills(fetch, request);
        }
        self.touch();
    }

    /// Download the skills Check found, or the latest, to be used and kept in place of the ones
    /// kept. Only ever done when the person says so.
    pub fn skills_download(&mut self) {
        for (fetch, request) in self.skills.download() {
            self.fetch_for_skills(fetch, request);
        }
        self.touch();
    }

    /// Use the skills kept from an earlier run. Refused, with why, when the copy is not whole;
    /// the settings then say so.
    pub fn load_skills(&mut self, text: &str) -> Result<(), String> {
        let loaded = self.skills.load(text);
        self.touch();
        loaded
    }

    /// Use the skills kept at `file` from an earlier run, if there are any. Only a copy that is
    /// not there is no copy: one that cannot be read says why, as `name: error`, where it was
    /// taken for none. `name` is what the settings call the copy: a path on the desktop, words
    /// on a phone, whose paths are the app's own.
    pub fn load_kept_skills(&mut self, file: &std::path::Path, name: &str) {
        match std::fs::read_to_string(file) {
            Ok(text) => {
                let _ = self.load_skills(&text);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => self.skills_unreadable(format!("{name}: {e}")),
        }
    }

    /// Write the skills a download has just brought to `file`, making its folder, and whether
    /// there were any. A copy that cannot be written is still used for the session, and the
    /// settings say why it was not kept, as `name: error`.
    pub fn keep_downloaded_skills(&mut self, file: &std::path::Path, name: &str) -> bool {
        let Some(text) = self.take_skills() else {
            return false;
        };
        let kept = match file.parent() {
            Some(folder) => std::fs::create_dir_all(folder),
            None => Ok(()),
        }
        .and_then(|()| trs80_host::files::replace(file, text.as_bytes()));
        if let Err(e) = kept {
            self.skills_not_kept(format!("{name}: {e}"));
        }
        true
    }

    /// Skills a download has just brought, as the text to keep, once.
    pub fn take_skills(&mut self) -> Option<String> {
        self.skills.take_unsaved()
    }

    /// Say where the skills are kept, for the settings: a path, or `None` for nowhere.
    pub fn skills_keep_at(&mut self, place: Option<String>) {
        self.skills.keep_at(place);
        self.touch();
    }

    /// The skills could not be kept, and why. They are still used for the session.
    pub fn skills_not_kept(&mut self, why: String) {
        self.skills.not_kept(why);
        self.touch();
    }

    fn touch(&mut self) {
        self.version += 1;
    }

    fn ticket(&mut self) -> u64 {
        let t = self.next_ticket;
        self.next_ticket += 1;
        t
    }

    /// Hand the front end a fetch to carry, remembering what its answer is for: the one place a
    /// [`Job::Fetch`] is made. Its ticket, for an answer that must be matched to the latest ask.
    fn fetch_job(&mut self, waiting: Waiting, request: Request, key: Key) -> u64 {
        let ticket = self.ticket();
        self.waiting.insert(ticket, waiting);
        self.jobs.push_back(Job::Fetch {
            ticket,
            request,
            key,
        });
        ticket
    }

    /// Hand the front end a fetch for the skills, which goes without a key.
    fn fetch_for_skills(&mut self, fetch: SkillFetch, request: Request) {
        self.fetch_job(Waiting::Skills(fetch), request, Key::None);
    }

    /// Ask the model `prompt`. Refused while a question is being answered.
    pub fn ask(&mut self, prompt: &str) -> bool {
        let prompt = prompt.trim();
        if self.busy || prompt.is_empty() {
            return false;
        }
        self.turns.push(Turn::User(prompt.to_string()));
        self.rows.push(Row::You(prompt.to_string()));
        self.busy = true;
        self.rounds = 0;
        self.left_out_said = false;
        self.send();
        self.touch();
        true
    }

    /// The next thing the front end has to do, if there is one.
    ///
    /// Also where machine calls that have finished are taken in, so a front end calls this often
    /// while [`Chat::busy`].
    pub fn next_job(&mut self) -> Option<Job> {
        for (generation, ticket, outcome, trouble) in self.worker.answered() {
            if let Some(Waiting::Call { index, .. }) = self.waiting.remove(&ticket) {
                if generation == self.generation {
                    // The worker's own failure is the person's to see too: the model reads the
                    // refusal, and the transcript showed only the call.
                    if let Some(said) = trouble {
                        self.rows.push(Row::Note(said));
                    }
                    self.answer(index, outcome);
                }
            }
        }
        self.jobs.pop_front()
    }

    /// Send the conversation, and wait for the reply.
    fn send(&mut self) {
        let provider = self.setup.provider;
        if self.setup.model.trim().is_empty() {
            return self.fail("choose a model in the settings first".into());
        }
        if provider == Provider::Ollama && !crate::ollama::address_ok(&self.setup.address) {
            return self.fail(crate::text::BAD_OLLAMA_ADDRESS.into());
        }
        let mut offered = tools::tools(provider.format());
        let index = self.skills.index();
        if index.is_some() {
            offered.push(Skills::tool());
        }
        let system = tools::system(index.as_deref().unwrap_or(""));
        let fixed = system.len()
            + offered
                .iter()
                .map(|t| t.name.len() + t.description.len() + t.schema.to_string().len())
                .sum::<usize>();
        let from = transcript::kept_from(&self.turns, transcript::budget(provider, fixed));
        // The model forgets what is left out while the transcript still shows it, so the person
        // is told, once a question, when more is left out than before. It went without a word.
        if from > self.left_out && !self.left_out_said {
            self.rows.push(Row::Note(format!(
                "earlier parts of this conversation were left out to fit {}'s context; the \
                 model no longer sees them",
                self.setup.model.trim()
            )));
            self.left_out_said = true;
        }
        self.left_out = from;
        let conversation = Conversation {
            model: &self.setup.model,
            system: &system,
            tools: &offered,
            turns: &self.turns[from..],
            max_tokens: MAX_TOKENS,
            to: provider.id(),
        };
        let body = provider.body(&conversation);
        let request = provider.chat(&body, &self.setup.address);
        let key = if provider.keyed() {
            Key::Kept(provider)
        } else {
            Key::None
        };
        let waiting = Waiting::Reply {
            generation: self.generation,
            provider,
        };
        self.fetch_job(waiting, request, key);
        self.touch();
    }

    /// End the turn with something gone wrong.
    fn fail(&mut self, why: String) {
        self.rows.push(Row::Error(why));
        self.end();
    }

    fn end(&mut self) {
        self.busy = false;
        self.round = None;
        self.touch();
    }

    /// A request has been carried: `Ok` with its status and body, or `Err` with why it never
    /// got an answer.
    pub fn done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        self.answered(ticket, answer.map_err(Missed::Unreachable));
    }

    /// Why a request got no answer, as a person is told it. For Ollama, which runs where the
    /// settings say, it asks whether it is running there: "No answer came" alone did not say
    /// what to check.
    fn missed_said(&self, provider: Provider, missed: &Missed) -> String {
        let said = missed.said();
        match missed {
            Missed::Unreachable(_) if provider == Provider::Ollama => {
                format!("{said}; is Ollama running at {}?", self.setup.address)
            }
            _ => said,
        }
    }

    /// The kept skills could not be read, for a reason that is not their absence.
    pub fn skills_unreadable(&mut self, why: String) {
        self.skills.unreadable(why);
        self.touch();
    }

    /// A request could not be sent, because the key it needed could not be had.
    pub fn not_sent(&mut self, ticket: u64, trouble: KeyTrouble) {
        self.answered(ticket, Err(Missed::Unsent(trouble)));
    }

    fn answered(&mut self, ticket: u64, answer: Answer) {
        match self.waiting.remove(&ticket) {
            Some(Waiting::Reply {
                generation,
                provider,
            }) if generation == self.generation => self.reply(provider, answer),
            Some(Waiting::Skills(fetch)) => {
                let answer = answer.map_err(|missed| match missed {
                    Missed::Unreachable(why) => why,
                    Missed::Unsent(trouble) => trouble.to_string(),
                });
                for (next, request) in self.skills.done(fetch, answer) {
                    self.fetch_for_skills(next, request);
                }
                self.touch();
            }
            Some(Waiting::Check(provider)) => self.answer_check(ticket, provider, answer),
            Some(Waiting::List(provider, generation)) => {
                self.answer_list(provider, generation, answer)
            }
            Some(Waiting::Show(name, generation)) => self.answer_show(name, generation, answer),
            _ => {}
        }
    }

    /// What the model sent back, read as `provider`, which it was asked of.
    fn reply(&mut self, provider: Provider, answer: Answer) {
        let name = provider.name();
        let body = match answer {
            Ok((status, body)) => match crate::wire::succeeded(status, &body, provider.keyed()) {
                Ok(()) => body,
                Err(why) => return self.fail(format!("{name}: {why}")),
            },
            Err(missed) => {
                let said = self.missed_said(provider, &missed);
                return self.fail(format!("{name}: {said}"));
            }
        };
        let answer = match provider.read(&body) {
            Ok(answer) => answer,
            Err(why) => return self.fail(format!("{name}: {why}")),
        };
        self.turns.push(answer.turn());
        self.rows.extend(said(&answer.text));
        if answer.calls.is_empty() {
            if answer.stop == Stop::Refused {
                self.rows
                    .push(Row::Note("the model declined to answer".into()));
            } else if answer.stop == Stop::CutOff {
                self.rows.push(Row::Note(
                    "the reply was cut off at the output limit".into(),
                ));
            }
            return self.end();
        }
        self.rounds += 1;
        let calls = answer.calls.clone();
        self.round = Some(Round {
            outcomes: vec![None; calls.len()],
            calls: calls.clone(),
        });
        for (index, call) in calls.iter().enumerate() {
            self.rows.push(Row::Tool(summary(call)));
            if answer.stop == Stop::CutOff {
                // Its arguments may have been cut off with the rest, so it is not run.
                self.answer(index, Outcome::failed(call, CUT_OFF));
                continue;
            }
            // Answered, so the history stays one every provider accepts.
            if index >= MAX_CALLS {
                let why = format!("not run: one reply may make at most {MAX_CALLS} calls");
                self.answer(index, Outcome::failed(call, &why));
                continue;
            }
            self.dispatch(index, call);
        }
        self.touch();
    }

    /// Start answering one call of the round.
    fn dispatch(&mut self, index: usize, call: &Call) {
        let generation = self.generation;
        match tools::kind(&call.name) {
            Kind::Machine => {
                let ticket = self.ticket();
                self.waiting
                    .insert(ticket, Waiting::Call { generation, index });
                if let Err(call) = self.worker.call(generation, ticket, call.clone()) {
                    self.answer(index, Outcome::failed(&call, trs80_host::MACHINE_STOPPED));
                }
            }
            Kind::Editor => {
                let ticket = self.ticket();
                self.waiting
                    .insert(ticket, Waiting::Call { generation, index });
                self.jobs.push_back(Job::Editor { ticket });
            }
            Kind::Guide => self.answer(index, tools::guide(call)),
            Kind::Skill => self.answer(index, self.skills.read(call)),
            Kind::Unknown => {
                let o = Outcome::failed(call, &format!("there is no tool {}", call.name));
                self.answer(index, o)
            }
        }
    }

    /// Answer the editor's job with the source as it is now. The new source comes back when the
    /// call changed it; the front end puts it in the editor.
    pub fn editor(&mut self, ticket: u64, source: &str) -> Option<String> {
        let Some(Waiting::Call { generation, index }) = self.waiting.remove(&ticket) else {
            return None;
        };
        if generation != self.generation {
            return None;
        }
        let call = self.round.as_ref()?.calls.get(index)?.clone();
        let (outcome, changed) = tools::editor(&call, source, &mut self.seen);
        if changed.is_some() && self.undo.is_none() {
            self.undo = Some(source.to_string());
        }
        self.answer(index, outcome);
        changed
    }

    /// Whether there is a change of the model's to undo.
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    /// Undo the model's changes to the source: the source as it was before the first of them
    /// since the person last typed, for the front end to put back in the editor.
    pub fn undo(&mut self) -> Option<String> {
        let source = self.undo.take();
        if source.is_some() {
            self.touch();
        }
        source
    }

    /// The person has typed in the editor. The model's changes before it are theirs now, and can
    /// no longer be undone apart from what they typed. A front end calls this for the person's
    /// own typing only, not for a change [`Chat::editor`] gave it.
    pub fn edited(&mut self) {
        if self.undo.take().is_some() {
            self.touch();
        }
    }

    /// Start again: the conversation, the transcript and the undo are emptied, everything still
    /// out is void, and the machine's calls are made with a fresh agent. The skills stay.
    pub fn clear(&mut self) {
        self.generation += 1;
        self.worker.void(self.generation);
        self.drop_jobs();
        self.turns.clear();
        self.rows.clear();
        self.rounds = 0;
        self.left_out = 0;
        self.left_out_said = false;
        self.seen.clear();
        self.undo = None;
        self.worker.fresh();
        self.end();
    }

    /// Drop the jobs not taken yet, and stop waiting for the ones that were, but for those of
    /// the skills and the settings, which go on whatever happens to the conversation.
    fn drop_jobs(&mut self) {
        self.jobs.retain(|job| match job {
            Job::Fetch { ticket, .. } | Job::Editor { ticket } => {
                self.waiting.get(ticket).is_some_and(Waiting::lasting)
            }
        });
        self.waiting.retain(|_, w| w.lasting());
    }

    /// A call of the round has its outcome. Once they all have, the results go back.
    fn answer(&mut self, index: usize, outcome: Outcome) {
        let Some(round) = &mut self.round else {
            return;
        };
        if let Some(slot) = round.outcomes.get_mut(index) {
            *slot = Some(outcome);
        }
        if round.outcomes.iter().any(Option::is_none) {
            self.touch();
            return;
        }
        let outcomes = round.outcomes.drain(..).flatten().collect();
        self.round = None;
        self.turns.push(Turn::Results(outcomes));
        if self.rounds >= ROUNDS {
            self.rows.push(Row::Note(format!(
                "stopped after {ROUNDS} rounds of calls; ask again to go on"
            )));
            return self.end();
        }
        self.send();
    }

    /// Stop answering. The calls still out are answered as stopped, so the conversation stays
    /// one the provider accepts, and whatever comes back for them later is dropped.
    pub fn stop(&mut self) {
        if !self.busy {
            return;
        }
        self.generation += 1;
        self.worker.void(self.generation);
        if let Some(round) = self.round.take() {
            let outcomes = round
                .calls
                .iter()
                .zip(round.outcomes)
                .map(|(call, done)| {
                    done.unwrap_or_else(|| Outcome::failed(call, "stopped by the person"))
                })
                .collect();
            self.turns.push(Turn::Results(outcomes));
        }
        self.drop_jobs();
        self.rows.push(Row::Note("stopped".into()));
        self.end();
    }

    /// The machine is about to be replaced: run `shutdown`, the old one's, once the call under way
    /// is done. The caller never waits for it, and a call in flight never finds its machine gone.
    pub fn retire(&mut self, shutdown: Box<dyn FnOnce() + Send>) {
        self.worker.retire(shutdown);
    }

    /// Make machine calls with agents from `factory` from now on: the machine that replaced the
    /// one [`Chat::retire`] was given.
    pub fn set_tools(&mut self, factory: Factory) {
        self.worker.set_tools(factory);
    }
}

mod settings;
pub use settings::{Check, Listing};

#[cfg(test)]
mod tests;

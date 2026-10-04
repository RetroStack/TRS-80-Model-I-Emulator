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
use crate::skills::{Fetch, Read, Skills};
use crate::tools::{self, failed, Kind, Seen};
use crate::transcript::{self, said, summary, Row};
use crate::wire::{failure, Failure, Request};
use crate::worker::{Factory, Worker};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// How many rounds of calls one question may take before the chat stops and says so.
pub const ROUNDS: u32 = 24;
/// How long the first question waits for the skills before it goes without them.
pub const SKILLS_WAIT: Duration = Duration::from_secs(10);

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
    /// The model's next reply.
    Reply { generation: u64 },
    /// A call of the current round, answered by the worker or the editor.
    Call { generation: u64, index: usize },
    /// A fetch for the skills.
    Skills(Fetch),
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
    /// Calls waiting on a skill file being fetched.
    blocked: Vec<(usize, Fetch)>,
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
    /// When a question is held for the skills: until when.
    holding: Option<Instant>,
    /// Whether a question has been held for them yet. Only the first one ever is.
    held: bool,
    skills: Skills,
    seen: Seen,
    /// The source as it was before the model's first change since the person last typed.
    undo: Option<String>,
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
            holding: None,
            held: false,
            skills: Skills::new(),
            seen: Seen::default(),
            undo: None,
            checked: Check::Idle,
            check_ticket: None,
            listing: Listing::Idle,
            list_generation: 0,
            survey: settings::Survey::default(),
            version: 0,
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

    fn touch(&mut self) {
        self.version += 1;
    }

    fn ticket(&mut self) -> u64 {
        let t = self.next_ticket;
        self.next_ticket += 1;
        t
    }

    /// Fetch the skills, if they are not here and not on their way. Done when the chat is first
    /// opened, and at a question after they failed.
    pub fn open(&mut self) {
        for (fetch, request) in self.skills.start() {
            self.fetch_for_skills(fetch, request);
        }
        self.touch();
    }

    /// Hand the front end a fetch for the skills, which goes without a key.
    fn fetch_for_skills(&mut self, fetch: Fetch, request: Request) {
        let ticket = self.ticket();
        self.waiting.insert(ticket, Waiting::Skills(fetch));
        let key = Key::None;
        self.jobs.push_back(Job::Fetch {
            ticket,
            request,
            key,
        });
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
        // Fetched when the chat was opened, or now; and tried again after a failure, though only
        // the first question ever waits for them.
        self.open();
        if self.skills.settled() || self.held {
            self.send();
        } else {
            self.held = true;
            self.holding = Some(Instant::now() + SKILLS_WAIT);
        }
        self.touch();
        true
    }

    /// The next thing the front end has to do, if there is one.
    ///
    /// Also where machine calls that have finished are taken in, and where a question held for
    /// the skills goes on without them once it has waited long enough; so a front end calls this
    /// often while [`Chat::busy`].
    pub fn next_job(&mut self) -> Option<Job> {
        for (generation, ticket, outcome) in self.worker.answered() {
            if let Some(Waiting::Call { index, .. }) = self.waiting.remove(&ticket) {
                if generation == self.generation {
                    self.answer(index, outcome);
                }
            }
        }
        if let Some(until) = self.holding {
            if self.skills.settled() || Instant::now() >= until {
                self.holding = None;
                if !self.skills.settled() {
                    self.rows.push(Row::Note(
                        "going on without the skills, which are slow to come".into(),
                    ));
                }
                self.send();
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
            return self.fail(
                "Ollama's address must be http:// or https://, a host and a port, and no more"
                    .into(),
            );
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
        let ticket = self.ticket();
        self.waiting.insert(
            ticket,
            Waiting::Reply {
                generation: self.generation,
            },
        );
        let key = if provider.keyed() {
            Key::Kept(provider)
        } else {
            Key::None
        };
        self.jobs.push_back(Job::Fetch {
            ticket,
            request,
            key,
        });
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
        self.holding = None;
        self.touch();
    }

    /// A request has been carried: `Ok` with its status and body, or `Err` with why it never
    /// got an answer.
    pub fn done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        match self.waiting.remove(&ticket) {
            Some(Waiting::Reply { generation }) if generation == self.generation => {
                self.reply(answer)
            }
            Some(Waiting::Skills(fetch)) => {
                for (next, request) in self.skills.done(fetch.clone(), answer) {
                    self.fetch_for_skills(next, request);
                }
                self.unblock(&fetch);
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

    /// What the model sent back.
    fn reply(&mut self, answer: Result<(u16, Vec<u8>), String>) {
        let provider = self.setup.provider;
        let name = provider.name();
        let body = match answer {
            Ok((status, body)) if (200..300).contains(&status) => body,
            Ok((status, body)) => return self.fail(format!("{name}: {}", failure(status, &body))),
            Err(why) => return self.fail(format!("{name}: {}", Failure::Unreachable(why))),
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
            blocked: Vec::new(),
        });
        for (index, call) in calls.iter().enumerate() {
            self.rows.push(Row::Tool(summary(call)));
            if answer.stop == Stop::CutOff {
                // Its arguments may have been cut off with the rest, so it is not run.
                self.answer(index, failed(call, CUT_OFF));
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
                    self.answer(index, failed(&call, "the machine's worker has stopped"));
                }
            }
            Kind::Editor => {
                let ticket = self.ticket();
                self.waiting
                    .insert(ticket, Waiting::Call { generation, index });
                self.jobs.push_back(Job::Editor { ticket });
            }
            Kind::Guide => self.answer(index, tools::guide(call)),
            Kind::Skill => self.read_skill(index, call),
            Kind::Unknown => {
                let o = failed(call, &format!("there is no tool {}", call.name));
                self.answer(index, o)
            }
        }
    }

    fn read_skill(&mut self, index: usize, call: &Call) {
        match self.skills.read(call) {
            Read::Done(outcome) => self.answer(index, outcome),
            Read::Fetch(fetch, request) => {
                self.fetch_for_skills(fetch.clone(), request);
                self.block(index, fetch);
            }
            Read::Waiting(fetch) => self.block(index, fetch),
        }
    }

    fn block(&mut self, index: usize, fetch: Fetch) {
        if let Some(round) = &mut self.round {
            round.blocked.push((index, fetch));
        }
    }

    /// Calls that were waiting on `fetch` are read again, now it has come.
    fn unblock(&mut self, fetch: &Fetch) {
        let Some(round) = &mut self.round else {
            return;
        };
        let (ready, still): (Vec<_>, Vec<_>) =
            round.blocked.drain(..).partition(|(_, f)| f == fetch);
        round.blocked = still;
        for (index, _) in ready {
            let Some(call) = self.round.as_ref().map(|r| r.calls[index].clone()) else {
                return;
            };
            self.read_skill(index, &call);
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
        self.drop_jobs();
        self.turns.clear();
        self.rows.clear();
        self.rounds = 0;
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
        if let Some(round) = self.round.take() {
            let outcomes = round
                .calls
                .iter()
                .zip(round.outcomes)
                .map(|(call, done)| done.unwrap_or_else(|| failed(call, "stopped by the person")))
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

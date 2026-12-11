//! The thread that makes the conversation's calls on the machine.
//!
//! It owns the conversation's agent, one for the whole conversation, so screen deltas and the
//! labels of a loaded program carry from one call to the next, and it makes calls one at a time,
//! in the order they were made. A front end replacing the machine hands the old one's shutdown
//! here rather than running it: it runs once the call under way is done, so no call ever finds
//! its machine gone, and the front end never waits for it.

use crate::history::{Call, Outcome};
use crate::tools;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use trs80_agent::Agent;

/// Makes the agent the calls are made with, for the machine as it is now. Called on the worker's
/// thread, the first time a call needs one and again after `Worker::set_tools`.
pub type Factory = Box<dyn FnMut() -> Result<Agent, String> + Send>;

/// A call's outcome, with the generation and ticket it was made under.
///
/// The fourth is for the person, set only when the worker itself failed (no agent could be made,
/// or the machine panicked under the call), since an ordinary refusal is the model's to read.
pub type Answered = (u64, u64, Outcome, Option<String>);

enum Order {
    Call {
        generation: u64,
        ticket: u64,
        call: Call,
    },
    /// Run this once the call under way is done: the old machine's shutdown.
    Retire(Box<dyn FnOnce() + Send>),
    /// Make agents with this from now on.
    Tools(Factory),
    /// Forget the agent; the next call makes a new one.
    Fresh,
}

/// The handle on the worker. Dropping it ends the thread once its last call is done, and once the
/// machines it was handed to retire are shut down.
pub struct Worker {
    orders: mpsc::Sender<Order>,
    answered: mpsc::Receiver<Answered>,
    /// What the worker is told not to bother with. See [`Worker::void`].
    stop: Arc<Stopping>,
}

/// Shared with the worker's thread: the oldest generation still worth a call, and how to cut
/// short the call under way, if one is.
#[derive(Default)]
struct Stopping {
    from: AtomicU64,
    under_way: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Worker {
    /// Start the thread, which makes its first agent with `factory` when the first call comes.
    pub fn spawn(factory: Factory) -> Worker {
        let (orders, inbox) = mpsc::channel::<Order>();
        let (outbox, answered) = mpsc::channel::<Answered>();
        let stop = Arc::new(Stopping::default());
        let theirs = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("trs80-chat".into())
            .spawn(move || work(factory, inbox, outbox, theirs))
            .expect("spawn the chat's worker");
        Worker {
            orders,
            answered,
            stop,
        }
    }

    /// Drop every call made under a generation before `generation`: those still queued are not
    /// made, and the one under way, if it is one of them, is cut short on its machine.
    ///
    /// A front end's Stop or Clear only moved its own generation, so the worker went on making
    /// every call of the round, each driving the machine after the person had asked it to
    /// stop, and a call such as a paced hour-long run could not be ended at all.
    pub fn void(&self, generation: u64) {
        self.stop.from.fetch_max(generation, Ordering::SeqCst);
        let under_way = self
            .stop
            .under_way
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(cancel) = under_way.as_ref() {
            cancel();
        }
    }

    /// Make `call`, after those already asked for. Its outcome comes back from
    /// [`Worker::answered`] with `generation` and `ticket`. The call comes back if the worker has
    /// gone.
    pub fn call(&self, generation: u64, ticket: u64, call: Call) -> Result<(), Call> {
        self.orders
            .send(Order::Call {
                generation,
                ticket,
                call,
            })
            .map_err(|mpsc::SendError(order)| match order {
                Order::Call { call, .. } => call,
                _ => unreachable!("sent a call"),
            })
    }

    /// The outcomes that have come back since last asked.
    pub fn answered(&self) -> Vec<Answered> {
        self.answered.try_iter().collect()
    }

    /// Run `shutdown` once the call under way, and those asked for before it, are done.
    pub fn retire(&self, shutdown: Box<dyn FnOnce() + Send>) {
        if let Err(mpsc::SendError(Order::Retire(shutdown))) =
            self.orders.send(Order::Retire(shutdown))
        {
            shutdown();
        }
    }

    /// Make the calls asked for from now on with agents from `factory`.
    pub fn set_tools(&self, factory: Factory) {
        let _ = self.orders.send(Order::Tools(factory));
    }

    /// Forget the agent, as at the start of a new conversation: the next call makes a new one,
    /// with nothing remembered from the calls before.
    pub fn fresh(&self) {
        let _ = self.orders.send(Order::Fresh);
    }
}

fn work(
    mut factory: Factory,
    inbox: mpsc::Receiver<Order>,
    outbox: mpsc::Sender<Answered>,
    stop: Arc<Stopping>,
) {
    let mut agent: Option<Agent> = None;
    // Whether anyone still takes the outcomes. Once nobody does, the calls left are not made, but
    // a machine handed over to be retired is still shut down: the conversation going away, as when
    // the app frees the machine, is exactly when one has been.
    let mut heard = true;
    for order in inbox {
        match order {
            Order::Call { .. } if !heard => {}
            // Voided while it waited: not made, and not answered, since nobody waits for it.
            Order::Call { generation, .. } if generation < stop.from.load(Ordering::SeqCst) => {}
            Order::Call {
                generation,
                ticket,
                call,
            } => {
                if agent.is_none() {
                    match factory() {
                        Ok(a) => agent = Some(a),
                        Err(why) => {
                            let said = trouble(&call, "could not run", &why);
                            heard = outbox
                                .send((
                                    generation,
                                    ticket,
                                    Outcome::failed(&call, &why),
                                    Some(said),
                                ))
                                .is_ok();
                            continue;
                        }
                    }
                }
                let Some(a) = agent.as_mut() else { continue };
                // Held while the call runs, so a `void` can cut it short on its machine.
                let session = a.session.clone();
                *stop.under_way.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(Box::new(move || session.cancel_run()));
                // A machine that dies under a call takes the agent with it; the next call makes
                // a new one, rather than the conversation losing its worker.
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    tools::machine(a, &call)
                }));
                *stop.under_way.lock().unwrap_or_else(|e| e.into_inner()) = None;
                let (outcome, said) = match run {
                    Ok(outcome) => (outcome, None),
                    Err(payload) => {
                        agent = None;
                        let why = format!(
                            "{} during that call ({})",
                            trs80_host::MACHINE_STOPPED,
                            panic_text(&*payload)
                        );
                        let said = trouble(&call, "did not finish", &why);
                        (Outcome::failed(&call, &why), Some(said))
                    }
                };
                heard = outbox.send((generation, ticket, outcome, said)).is_ok();
            }
            Order::Retire(shutdown) => shutdown(),
            Order::Tools(f) => {
                factory = f;
                agent = None;
            }
            Order::Fresh => agent = None,
        }
    }
}

/// What a panic said, for the call's failure and the transcript: the payload `panic!` carries,
/// which was thrown away for a fixed sentence.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".to_string())
}

/// The transcript's note for a call the worker itself could not make: the tool, what happened
/// and the first line of why, cut near 120 characters to sit on one line.
fn trouble(call: &Call, what: &str, why: &str) -> String {
    let first = why.lines().next().unwrap_or("");
    let said = format!("{} {what}: {first}", call.name);
    match said.char_indices().nth(120) {
        Some((at, _)) => format!("{}…", &said[..at]),
        None => said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use trs80_core::{MachineConfig, Roms};
    use trs80_host::{Session, Speed};

    fn machine(speed: Speed) -> Session {
        Session::spawn(MachineConfig::base_16k(), Roms::embedded(), speed).unwrap()
    }

    fn factory(session: &Session) -> Factory {
        let session = session.clone();
        Box::new(move || Agent::new(session.clone(), &Roms::embedded()).map_err(|e| e.to_string()))
    }

    fn call(name: &str, input: serde_json::Value) -> Call {
        Call {
            id: name.into(),
            name: name.into(),
            input,
        }
    }

    fn wait(worker: &Worker, n: usize) -> Vec<Answered> {
        let until = Instant::now() + Duration::from_secs(30);
        let mut got = Vec::new();
        while got.len() < n {
            got.extend(worker.answered());
            assert!(
                Instant::now() < until,
                "only {} of {n} came back",
                got.len()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    /// A panic under a call is said with what it said, which was thrown away for "the machine
    /// stopped during that call" and left only in stderr, which an app has nowhere to show.
    #[test]
    fn a_panic_is_said_with_its_own_words() {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let text = std::panic::catch_unwind(|| panic!("boom at 7D00")).unwrap_err();
        let owned =
            std::panic::catch_unwind(|| panic!("{} at {:04X}", "boom", 0x7D00)).unwrap_err();
        std::panic::set_hook(hook);
        assert_eq!(panic_text(&*text), "boom at 7D00");
        assert_eq!(panic_text(&*owned), "boom at 7D00");
        let call = call("trs80_run", json!({}));
        let long = "x".repeat(400);
        let said = trouble(&call, "did not finish", &format!("{long}\nsecond line"));
        assert!(said.starts_with("trs80_run did not finish: xxx"), "{said}");
        assert!(
            said.chars().count() <= 121 && !said.contains("second"),
            "{said}"
        );
    }

    #[test]
    fn calls_are_made_in_order_on_one_agent() {
        let session = machine(Speed::Unthrottled);
        let worker = Worker::spawn(factory(&session));
        worker
            .call(1, 10, call("trs80_screen", json!({"region": "top"})))
            .unwrap();
        // The second asks for a delta since the first's screen version, which only the same
        // agent can answer as one.
        worker
            .call(1, 11, call("trs80_screen", json!({"since": 0})))
            .unwrap();
        worker
            .call(2, 12, call("trs80_state", json!({"what": ["cpu"]})))
            .unwrap();
        let got = wait(&worker, 3);
        let order: Vec<(u64, u64)> = got.iter().map(|(g, t, _, _)| (*g, *t)).collect();
        assert_eq!(order, [(1, 10), (1, 11), (2, 12)]);
        assert!(got[2].2.text.contains("PC="), "{}", got[2].2.text);
        session.shutdown();
    }

    /// The machine is replaced while a slow call runs on it. The old one is shut down only once
    /// the call is done, without the caller waiting, and the next call is made on the new one.
    #[test]
    fn a_machine_retired_during_a_slow_call_is_shut_down_after_it() {
        let old = machine(Speed::AUTHENTIC);
        let new = machine(Speed::Unthrottled);
        let worker = Worker::spawn(factory(&old));
        let started = Instant::now();
        worker
            .call(1, 1, call("trs80_run", json!({"ms": 1000, "watch": true})))
            .unwrap();
        let shut = Arc::new(Mutex::new(None));
        let at = shut.clone();
        let retiring = old.clone();
        worker.retire(Box::new(move || {
            retiring.shutdown();
            *at.lock().unwrap() = Some(Instant::now());
        }));
        worker.set_tools(factory(&new));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the caller never waits"
        );
        assert_eq!(*shut.lock().unwrap(), None);

        worker
            .call(1, 2, call("trs80_state", json!({"what": ["cpu"]})))
            .unwrap();
        let got = wait(&worker, 2);
        assert!(!got[0].2.error, "the slow call finished: {}", got[0].2.text);
        assert!(*shut.lock().unwrap() >= Some(started + Duration::from_millis(900)));
        assert!(
            !got[1].2.error && got[1].2.text.contains("PC="),
            "{}",
            got[1].2.text
        );
        assert!(old.try_with(|_| ()).is_err(), "the old machine is gone");
        new.shutdown();
    }

    /// The conversation goes away while a slow call runs, as when the app frees the machine. The
    /// call finishes, and the machine handed over to be retired is still shut down after it.
    #[test]
    fn a_machine_retired_as_the_conversation_ends_is_still_shut_down() {
        let session = machine(Speed::AUTHENTIC);
        let worker = Worker::spawn(factory(&session));
        worker
            .call(1, 1, call("trs80_run", json!({"ms": 500, "watch": true})))
            .unwrap();
        let retiring = session.clone();
        let shut = Arc::new(Mutex::new(false));
        let done = shut.clone();
        worker.retire(Box::new(move || {
            retiring.shutdown();
            *done.lock().unwrap() = true;
        }));
        drop(worker);
        let until = Instant::now() + Duration::from_secs(30);
        while !*shut.lock().unwrap() {
            assert!(Instant::now() < until, "the machine was never shut down");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(session.try_with(|_| ()).is_err(), "the machine is gone");
    }

    /// No machine to call is a call that failed, not a worker that died; a new factory mends it.
    #[test]
    fn a_machine_that_cannot_be_reached_is_an_outcome() {
        let worker = Worker::spawn(Box::new(|| Err("the machine is not running".into())));
        worker.call(1, 1, call("trs80_state", json!({}))).unwrap();
        let got = wait(&worker, 1);
        assert!(got[0].2.error && got[0].2.text == "the machine is not running");
        let session = machine(Speed::Unthrottled);
        worker.set_tools(factory(&session));
        worker
            .call(1, 2, call("trs80_state", json!({"what": ["cpu"]})))
            .unwrap();
        let got = wait(&worker, 1);
        assert!(!got[0].2.error, "{}", got[0].2.text);
        session.shutdown();
    }
}

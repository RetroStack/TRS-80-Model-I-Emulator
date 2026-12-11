//! A conversation with a language model about the program in the assembler, in which the model
//! can work the machine and edit the source.
//!
//! This crate decides and does no I/O of its own. It builds each request as data, reads each
//! reply, and says what has to happen next; carrying a request is the front end's job, because
//! the front end is where the key is. Rust names the header a key goes in, each platform's own
//! HTTP code adds the key, and so a key never enters this crate and cannot leak out of it.
//!
//! [`wire`] is a request and what can go wrong with one. [`history`] is the conversation, kept in
//! a form that belongs to no provider. `messages` and `completions` are the two formats almost
//! every provider speaks, and `ollama` is Ollama's own. [`providers`] says what is particular to
//! each provider: where it is, where the key goes, and which of its models can call tools.
//! `tools` is what the model can call, and what it is told before it starts, and `skills` the
//! RetroStack plugin's skills, for whichever model it is: downloaded from GitHub only when the
//! person asks (Check, then Download), and kept as one copy the front end writes and hands back.
//!
//! [`Chat`] is the conversation itself, and what a front end drives; `transcript` is what the
//! person sees of it, and how much of it is sent.

pub mod chat;
pub(crate) mod completions;
pub mod form;
pub mod history;
pub(crate) mod messages;
pub(crate) mod ollama;
pub mod providers;
pub(crate) mod skills;
pub(crate) mod text;
pub(crate) mod tools;
pub(crate) mod transcript;
pub mod wire;
pub(crate) mod worker;

pub use chat::{Chat, Check, Job, Key, KeyTrouble, Listing, Setup};
pub use transcript::Row;
pub use worker::Factory;

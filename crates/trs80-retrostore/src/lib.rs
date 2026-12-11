//! The RetroStore: an online catalogue of TRS-80 software, and what it takes to load a title
//! from it.
//!
//! The store (<https://retrostore.org>) keeps games and applications for several TRS-80
//! models, with screenshots and the files each comes as: disk images, `/CMD` programs, tapes
//! and BASIC. Its API answers anyone, with no key; each call is a POST of a protobuf message,
//! and each reply is another.
//!
//! This crate is the store's whole behaviour as this emulator uses it, and nothing that moves
//! bytes. A front end asks it what to fetch, fetches that however it can, and hands the reply
//! back, so every front end lists the same titles and decides the same things about them.
//!
//! - [`Request`] is a call to make, and [`catalogue`], [`refs`] and [`files`] read the replies.
//! - Only Model I titles are listed, since that is the machine this emulates.
//! - [`Title::thumbnail`] is a small picture of a title, from a URL checked before it is used.
//! - [`choose`], [`needs`] and [`judge`] say which file loads a title, what that takes, and
//!   whether this machine has it, with a [`Switch`] to the machine that would.
//! - [`file_name`] is what the file is called once it is in the library.
//! - [`Store`] puts it together: it decides what to fetch next and keeps what has come, so a
//!   front end only carries requests and draws what the store knows.
//!
//! The front end's half is the same shape as the chat's skills (`trs80_chat::skills`): the
//! crate hands out a request with something to answer it by, the front end carries it over
//! whatever HTTP its platform has, and hands back the bytes or why there are none. Here that is
//! [`Store::next_request`], a [`StoreRequest`] with a ticket, and [`Store::done`] with the
//! ticket.

mod api;
mod load;
mod store;
mod wire;

pub use api::{catalogue, files, refs, File, FileRef, Kind, Request, StoreError, Title, API};
pub use load::{choose, file_name, judge, needs, Action, Needs, Switch, Verdict};
pub use store::{Loading, Status, Store, StoreRequest, TIMEOUT};

/// What the store tab says while the catalogue is asked for.
pub const ASKING: &str = "Asking retrostore.org for its Model I titles…";

/// What the store tab says of its titles, with the noun agreeing: it said "1 titles".
pub fn titles_line(n: usize) -> String {
    let noun = if n == 1 { "title" } else { "titles" };
    format!("{n} {noun} for the Model I, from retrostore.org")
}

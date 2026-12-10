//! A control surface over a TRS-80 Model I designed for an LLM to drive, where the
//! scarce resource is tokens rather than cycles.
//!
//! Three decisions do nearly all of the work, in descending order of impact:
//!
//! 1. **Run until something happens, rather than polling.** Watching a program with
//!    fifty full-screen reads costs thousands of tokens; one `trs80_run` with
//!    `until_text` costs about thirty-five.
//! 2. **Read a region, and read only what changed.** A whole trimmed screen is about
//!    seventy-five tokens, a three-row delta twenty-three, and an unchanged screen
//!    exactly one.
//! 3. **Send a PNG when real pixels are wanted.** An image is priced by its
//!    dimensions, so the entire 384x192 screen costs less than two text reads —
//!    against roughly three thousand tokens for ASCII art and twenty-seven thousand
//!    for full-resolution braille.
//!
//! See [`encode`] for the measurements these rest on, including the two candidate
//! optimisations that turned out to cost *more* than they saved.

pub mod asm;
pub mod browse;
pub mod encode;
pub mod inspect;
pub mod root;
pub mod symbols;
pub mod tools;

pub use encode::PixelStyle;
pub use root::{Root, RootError};
pub use tools::{
    file_at, folder_and_name, maximal_requests, snapshot_from, Agent, Body, DebugReq, FileReq,
    KeyReq, MemReq, RegionSpec, Request, Response, RunReq, ScreenReq, StateReq, ToolError,
};

/// The reference material an agent needs once, offered as a resource rather than
/// repeated in every tool description.
///
/// Tool descriptions are re-sent on every request; a resource is fetched when it is
/// wanted. Putting this text in the descriptions instead would cost more over a long
/// session than every screen read in it.
pub const GUIDE: &str = include_str!("guide.md");

/// What an MCP client shows the model at the start of every session: the rules of
/// engagement, the boot recipe and the two injection calls, in a couple of dozen
/// lines.
///
/// The detail stays in [`GUIDE`], but a resource is only read when a client asks for
/// it, and by default none does. This is the part that has to arrive unasked, so it
/// points at the guide for everything it leaves out.
pub const INSTRUCTIONS: &str = include_str!("instructions.md");

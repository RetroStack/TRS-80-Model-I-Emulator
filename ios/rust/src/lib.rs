//! The TRS-80 Model I, for iPhone and iPad.
//!
//! Two halves. The portable one is ordinary Rust with no Apple in it, and is where every
//! decision about what the app *does* is made; it builds and tests on a development
//! machine with no simulator and no device. The other half is a set of C entry points that
//! convert types and nothing else.
//!
//! Keeping the split sharp is what makes the port testable: what a control *means* is
//! decided where `cargo test` can reach it, and what is left to go wrong on a device is
//! type conversion, which a compiler checks.
//!
//! # A static library, not a dynamic one
//!
//! `crate-type = ["staticlib"]` — the emulator links into the app binary. There is no
//! framework to embed, nothing extra to sign, and no dynamic library for App Review to
//! ask about. It also means the linker can drop what the app does not call.

pub mod audio;
pub mod emu;
pub mod frame;
pub mod keys;
pub mod lamps;

pub use emu::{Emu, Status};
pub use frame::Look;

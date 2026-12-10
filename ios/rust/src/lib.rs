//! The TRS-80 Model I, for iPhone and iPad.
//!
//! Two halves. The portable one is ordinary Rust with no Apple in it, and is where every
//! decision about what the app *does* is made: it is `trs80_mobile`, shared with the
//! Android app, and re-exported here module by module. It builds and tests on a development
//! machine with no simulator and no device. The other half is [`ffi`]: C entry points that
//! convert types and nothing else.
//!
//! Keeping the split sharp is what makes the port testable. `cargo test -p trs80-mobile`
//! exercises the sandbox rule, the frame cache, the keyboard layout, the lamps and the audio
//! ring on the host, and `cargo test` in this directory the ABI's null-handle behaviour.
//! What is left to go wrong on a device is the Swift side's use of a header, which the
//! compiler checks.
//!
//! # A static library, not a dynamic one
//!
//! `crate-type = ["staticlib"]` — the emulator links into the app binary. There is no
//! framework to embed, nothing extra to sign, and no dynamic library for App Review to
//! ask about. It also means the linker can drop what the app does not call.

// Every unsafe block says why it is sound, and no safe function takes a raw pointer it
// reads: the C entries that dereference a handle are `unsafe`, and say what they need.
#![warn(clippy::undocumented_unsafe_blocks, clippy::not_unsafe_ptr_arg_deref)]

pub use trs80_mobile::abi;
pub use trs80_mobile::audio;
pub use trs80_mobile::emu;
pub mod ffi;
pub use trs80_mobile::frame;
pub use trs80_mobile::keys;
pub use trs80_mobile::lamps;
pub use trs80_mobile::pad;
pub use trs80_mobile::panics;
pub use trs80_mobile::said;
pub use trs80_mobile::syntax;

pub use emu::{Emu, Status};
pub use frame::Look;

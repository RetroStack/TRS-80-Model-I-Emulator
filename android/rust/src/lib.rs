//! The TRS-80 Model I, for Android.
//!
//! Two halves. The portable one is ordinary Rust with no Android in it, and is where
//! every decision about what the app *does* is made: it is `trs80_mobile`, shared with the
//! iOS app, and re-exported here module by module. It builds and tests on a development
//! machine with no device and no NDK. The other half, this crate, is a set of JNI entry
//! points that convert types and nothing else.
//!
//! Keeping the split sharp is what makes the port testable. `cargo test -p trs80-mobile`
//! exercises the sandbox rule, the frame cache, the keyboard layout, the lamps and the audio
//! ring on the host; what is left to go wrong on a device is the type conversion, which is
//! the part a compiler checks.

// Every unsafe block says why it is sound, and no safe function takes a raw pointer it
// reads: the C entries that dereference a handle are `unsafe`, and say what they need.
#![warn(clippy::undocumented_unsafe_blocks, clippy::not_unsafe_ptr_arg_deref)]

pub use trs80_mobile::abi;
pub use trs80_mobile::audio;
pub use trs80_mobile::emu;
pub use trs80_mobile::frame;
pub use trs80_mobile::keys;
pub use trs80_mobile::panics;
pub use trs80_mobile::said;
pub use trs80_mobile::syntax;

mod jni_bridge;

//! The portable half of the Android and iOS apps.
//!
//! Each phone app has a Rust bridge crate, `android/rust` and `ios/rust`, and each bridge is
//! two halves. One converts types at the platform's boundary, JNI on Android and a C ABI on
//! iOS, and nothing else. The other is ordinary Rust with no platform in it, and is where every
//! decision about what an app *does* is made. That second half is this crate.
//!
//! It used to be two copies, one in each bridge, kept in step by hand: four modules
//! byte-identical and three that differed only in comments. Every mobile change was made twice,
//! and since each bridge is its own Cargo workspace, CI built neither copy. Here it is one, a
//! member of the root workspace, so it builds and tests with everything else. The bridges
//! depend on it by path and re-export its modules, so their own code reads as it did.

pub mod abi;
pub mod audio;
pub mod emu;
pub mod frame;
pub mod keys;
pub mod lamps;
pub mod pad;
pub mod panics;
pub mod said;
pub mod setup;
pub mod syntax;
#[cfg(test)]
mod testutil;
pub mod theme;

pub use emu::{Emu, Status};
pub use frame::Look;

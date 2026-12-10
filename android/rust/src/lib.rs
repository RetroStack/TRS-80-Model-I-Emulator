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
pub use trs80_mobile::lamps;
pub use trs80_mobile::pad;
pub use trs80_mobile::panics;
pub use trs80_mobile::said;
pub use trs80_mobile::syntax;

pub use emu::{Emu, Status};
pub use frame::Look;

mod jni_bridge;

/// Send Rust panics to logcat.
///
/// Called once from `Native`'s static initialiser, straight after `System.loadLibrary`.
/// A panic inside an entry point reaches Kotlin as a `RuntimeException` with one sentence,
/// the same as on iOS; its thread, place and message would otherwise go to stderr, which
/// Android does not collect. The hook is the mobile crate's, which keeps the same line for
/// the app to read; here it is written to logcat as well, from whichever thread panicked.
///
/// `debug` is the app's `Diag.verbose`, which `adb shell setprop log.tag.trs80 DEBUG` turns
/// on: the same switch for both languages. The panic line names the thread, because the
/// machine thread and the chat's worker panic for different reasons.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeInstallLogging(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
    debug: jni::sys::jboolean,
) {
    // Like every entry point, no panic may leave this one; there is nowhere to say one yet.
    let _ = std::panic::catch_unwind(|| {
        let level = if debug != 0 {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        };
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(level)
                .with_tag("trs80"),
        );
        panics::install(|line| log::error!("{line}"));
    });
}

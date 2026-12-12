//! The JNI surface. Type conversion, and nothing else.
//!
//! Every method here does the same three things: take the handle back as a reference,
//! call one method on [`Emu`], and turn the answer into something Java can hold. No
//! decision about what the emulator *does* is made in this file — that is all in
//! [`crate::emu`], where it can be tested on a development machine with no device
//! attached.
//!
//! # The handle
//!
//! Kotlin holds a `long`: a `Box<Emu>` leaked by [`nativeNew`] and reclaimed by
//! [`nativeFree`]. That is the only arrangement that works when the Java side owns the
//! lifetime and can drop its reference at a moment the Rust side does not choose.
//!
//! [`nativeNew`]: Java_org_retrostack_trs80_Native_nativeNew
//! [`nativeFree`]: Java_org_retrostack_trs80_Native_nativeFree
//!
//! A zero handle means "already freed" and every entry point returns a default rather
//! than dereferencing it. `Machine.close()` frees it from the activity's `onDestroy`, once
//! the audio pump has stopped and been joined, and zeroes its own copy; a call that still
//! arrives after that, from a coroutine finishing late, gets the default.
//!
//! # Errors
//!
//! A failure is thrown as a `java.lang.RuntimeException` carrying the message the
//! emulator produced, because Kotlin's `try`/`catch` is what the app already uses and a
//! sentinel return would have to be checked at forty call sites. Anything that returns a
//! string returns `null` on failure *and* throws, so a caller that forgets to catch
//! still gets a null rather than a plausible-looking empty answer.

use crate::abi;
use crate::audio::AudioPort;
use crate::emu::Emu;
use crate::frame::Look;
use crate::keys;
use crate::said;
use jni::objects::{JByteArray, JClass, JFloatArray, JIntArray, JObject, JString};
use jni::sys::{jboolean, jdouble, jfloat, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

/// Borrow the machine behind a handle, or do nothing.
///
/// A macro rather than a function because the "do nothing" value differs per entry point
/// and a closure would have to be generic over it anyway.
///
/// What this hands out is a `&mut Emu`, so only one thread may be in here with a handle at a
/// time: the app's own. A rebuild replaces the machine behind it whole. The audio pump pulls
/// from a port of its own instead, from `nativeAudioPort`, and never comes through here.
macro_rules! emu {
    // The `void` entry points, which need a bare `return` rather than `return ()`.
    ($handle:expr) => {
        // SAFETY: `handle` is 0 or a pointer from `nativeNew` that Kotlin has not freed, used by
        // the app's own thread alone (above). Zero is `None`, and returns.
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return,
        }
    };
    ($handle:expr, $fallback:expr) => {
        // SAFETY: as above.
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return $fallback,
        }
    };
}

/// Throw, and return the fallback.
fn throw<T>(env: &mut JNIEnv, message: &str, fallback: T) -> T {
    // An exception already pending is the one Kotlin sees, and the cause: `ThrowNew` with one
    // pending is not a call JNI allows. None of the paths here leaves one today.
    if env.exception_check().unwrap_or(false) {
        return fallback;
    }
    // If throwing itself fails there is nothing useful left to do: the JVM is in a state
    // where it cannot accept an exception, which it reports on its own.
    let _ = env.throw_new("java/lang/RuntimeException", message);
    fallback
}

/// Run an entry point's body, turning a panic into a `RuntimeException` and the default value,
/// as every entry of the C binding does.
///
/// Unwinding across the JNI boundary is undefined behaviour, so no panic may leave an entry
/// point, and every one runs inside this. The release profile aborted on a panic, so one in the
/// shared code took the app down without writing its disks back; now Kotlin's `guard` shows the
/// sentence, and the panic's thread, place and message are in logcat from the hook.
fn guarded<'l, T: Default>(env: &mut JNIEnv<'l>, body: impl FnOnce(&mut JNIEnv<'l>) -> T) -> T {
    match caught(|| body(env)) {
        Ok(v) => v,
        Err(said) => throw(env, said, T::default()),
    }
}

/// A body's answer, or for a panic, what to throw. Apart from [`guarded`] so it can be tested
/// with no JVM.
fn caught<T>(body: impl FnOnce() -> T) -> Result<T, &'static str> {
    catch_unwind(AssertUnwindSafe(body)).map_err(|_| crate::panics::SAID)
}

/// A string from Java, or `None` when it cannot be read: every entry reads its strings through
/// this, and decides for itself what `None` means (an empty string, or a throw).
fn rust_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    env.get_string(s).ok().map(|s| s.into())
}

/// A Rust string back to Java, or null.
fn java_string<'a>(env: &mut JNIEnv<'a>, s: &str) -> JString<'a> {
    match env.new_string(s) {
        Ok(j) => j,
        // Out of memory in the JVM's string table. Null is the honest answer and the
        // pending exception the JVM raised is left in place.
        Err(_) => null_string(),
    }
}

/// A string to Java, or null for none.
fn opt_string<'a>(env: &mut JNIEnv<'a>, s: Option<String>) -> JString<'a> {
    match s {
        Some(s) => java_string(env, &s),
        None => null_string(),
    }
}

/// Java's null, as a string: the answer for nothing, and beside a thrown exception.
fn null_string<'a>() -> JString<'a> {
    JString::from(JObject::null())
}

/// Java's null, as a byte array.
fn null_bytes<'a>() -> JByteArray<'a> {
    JByteArray::from(JObject::null())
}

// ---- lifetime -----------------------------------------------------------------------

/// Start a machine. `configJson` may be empty for the default, or a preset's name, or a
/// whole `MachineConfig` as JSON.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeNew(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    config: JString,
    green: jboolean,
    scanlines: jboolean,
) -> jlong {
    guarded(&mut env, |env| {
        let Some(root) = rust_string(env, &root) else {
            return throw(env, said::NO_STORAGE, 0);
        };
        let spec = rust_string(env, &config).unwrap_or_default();
        // A saved machine is read leniently: one from an earlier build may lack fields this one
        // has, which are filled in from the default, and the app is told so once.
        let (cfg, note) = match abi::config_of_spec(&spec, true) {
            Ok(c) => c,
            Err(e) => return throw(env, &e, 0),
        };
        let look = Look {
            green: green == JNI_TRUE,
            scanlines: scanlines == JNI_TRUE,
        };
        match Emu::new(cfg, PathBuf::from(root), look) {
            Ok(mut e) => {
                e.note(note);
                Box::into_raw(Box::new(e)) as jlong
            }
            Err(e) => throw(env, &e, 0),
        }
    })
}

/// Stop the machine thread and free everything.
///
/// Idempotent: a zero handle is a no-op. The app zeroes its own field immediately after,
/// which is what stops a *second* non-zero call — this side cannot, because it is given the
/// handle by value.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFree(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        if handle == 0 {
            return;
        }
        // SAFETY: a pointer from `nativeNew`, which Kotlin frees once, with nothing using it
        // after; it is taken back as the box it was made from.
        let emu = unsafe { Box::from_raw(handle as *mut Emu) };
        emu.shutdown();
    })
}

/// Power-cycle with a different configuration, keeping the handle.
///
/// Returns what to tell the person: that the machine was rebuilt, and what went back in and
/// what did not. A failure is thrown. A power cycle, not a reconfiguration — a Model I cannot
/// gain RAM while it is running, because the ROM sizes memory once at power-on.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReconfigure<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    config: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let Some(text) = rust_string(env, &config) else {
            return throw(env, said::NO_MACHINE, null_string());
        };
        // What to tell the person: that it was rebuilt, what went back in and what did not.
        match emu.reconfigure_spec(&text) {
            Ok(said) => java_string(env, &said),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

// ---- drawing ------------------------------------------------------------------------

/// Copy the current picture into a direct `ByteBuffer`.
///
/// A direct buffer, allocated once by the app and reused, so a frame is one `memcpy`
/// into memory the Java heap does not own. The alternative — returning a `byte[]` — is a
/// 590 KB allocation and a garbage collection sixty times a second, which on a phone is
/// a visible battery cost before it is a stutter.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFrame(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    buffer: JObject,
) -> jboolean {
    guarded(&mut env, |env| {
        let emu = emu!(handle, JNI_FALSE);
        // Converted once: `JByteBuffer` is not `Copy`, and both questions have to be asked
        // of the same object.
        let buffer = jni::objects::JByteBuffer::from(buffer);
        let Ok(out) = env.get_direct_buffer_address(&buffer) else {
            return throw(
                env,
                "the frame buffer is not a direct ByteBuffer",
                JNI_FALSE,
            );
        };
        let Ok(len) = env.get_direct_buffer_capacity(&buffer) else {
            return throw(env, "the frame buffer has no capacity", JNI_FALSE);
        };
        let pixels = emu.frame();
        if len < pixels.len() {
            return throw(
                env,
                "the frame buffer is too small for a picture",
                JNI_FALSE,
            );
        }
        // SAFETY: sound by the two checks above: the buffer is direct — `get_direct_buffer_address`
        // fails otherwise — and it is at least as long as what is being written. The JVM
        // guarantees a direct buffer's address is stable for the buffer's life, so nothing
        // can move underneath this while it runs.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, pixels.len()) };
        JNI_TRUE
    })
}

/// Fill a `long[8]` and a `double[3]` with the numbers the app reads every frame.
///
/// Two arrays rather than a boxed object, because this is the one call on the draw path
/// and allocating a `Status` per frame would put the same garbage pressure back that the
/// direct buffer above avoids.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStatus(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    longs: JObject,
    doubles: JObject,
) -> jboolean {
    guarded(&mut env, |env| {
        let emu = emu!(handle, JNI_FALSE);
        let (l, d) = emu.status_packed();
        let longs = jni::objects::JLongArray::from(longs);
        let doubles = jni::objects::JDoubleArray::from(doubles);
        let l: [jlong; 8] = l.map(|n| n as jlong);
        if env.set_long_array_region(&longs, 0, &l).is_err()
            || env.set_double_array_region(&doubles, 0, &d).is_err()
        {
            return throw(env, "the status arrays are too small", JNI_FALSE);
        }
        JNI_TRUE
    })
}

/// The seven lamps, a byte each: level in the low two bits, flashing in bit 2.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeLamps<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JByteArray<'a> {
    guarded(&mut env, |env| {
        let empty = null_bytes();
        let emu = emu!(handle, empty);
        match env.byte_array_from_slice(&emu.lamps()) {
            Ok(arr) => arr,
            // Said, not handed back as zeros: the lamps would read as all off.
            Err(e) => throw(
                env,
                &format!("the lamps could not be handed over: {e}"),
                null_bytes(),
            ),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetLook(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    green: jboolean,
    scanlines: jboolean,
) {
    guarded(&mut env, |_env| {
        let emu = emu!(handle);
        emu.set_look(Look {
            green: green == JNI_TRUE,
            scanlines: scanlines == JNI_TRUE,
        });
    })
}

// ---- input --------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeKey(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    code: jint,
    down: jboolean,
    source: jint,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let Some(source) = keys::Source::from_code(source) else {
            throw(env, &format!("no input source {source}"), ());
            return;
        };
        if let Err(e) = abi::key_code(code).and_then(|code| emu.key(code, down == JNI_TRUE, source))
        {
            throw(env, &e, ());
        }
    })
}

/// One key pressed and let go after the ROM has seen it, for a screen reader's double-tap: see
/// `Emu::tap`.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeTap(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    code: jint,
    shift_up: jboolean,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        if let Err(e) = abi::key_code(code).and_then(|code| emu.tap(code, shift_up == JNI_TRUE)) {
            throw(env, &e, ());
        }
    })
}

// ---- writing assembly ---------------------------------------------------------------

/// Assemble a buffer, and optionally put it in the machine. Returns the report as JSON.
///
/// Never throws for a failed assembly: the problems are the result, each with its own line
/// and column, rather than one flattened sentence.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAssemble<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
    src: JString<'a>,
    origin: jint,
    inject: jboolean,
    run: jboolean,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let text = rust_string(env, &src).unwrap_or_default();
        let emu = emu!(handle, null_string());
        let json = emu.assemble(
            &text,
            origin.clamp(0, 0xFFFF) as u16,
            inject == JNI_TRUE,
            run == JNI_TRUE,
        );
        java_string(env, &json)
    })
}

/// Classify one line of assembly, as flat `start, length, kind` triples.
///
/// Static — no handle — because it describes the language rather than a running machine, the
/// same way the keyboard layout does. That also means an editor can colour a file before any
/// machine has been started.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeHighlight<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    line: JString<'a>,
) -> JIntArray<'a> {
    guarded(&mut env, |env| {
        let empty = || JIntArray::from(JObject::null());
        let Some(text) = rust_string(env, &line) else {
            return empty();
        };
        let flat = crate::syntax::spans(&text);
        let Ok(array) = env.new_int_array(flat.len() as i32) else {
            return empty();
        };
        if env.set_int_array_region(&array, 0, &flat).is_err() {
            return empty();
        }
        array
    })
}

/// Read a source file out of the app's storage.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReadSource<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
    name: JString<'a>,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let Some(name) = rust_string(env, &name) else {
            return throw(env, said::NO_FILE, null_string());
        };
        let emu = emu!(handle, null_string());
        match emu.read_source(&name) {
            Ok(text) => java_string(env, &text),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

/// Write one back.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeWriteSource(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    name: JString,
    text: JString,
) {
    guarded(&mut env, |env| {
        let (Some(name), Some(text)) = (rust_string(env, &name), rust_string(env, &text)) else {
            throw(env, said::NAME_AND_TEXT, ());
            return;
        };
        let emu = emu!(handle);
        if let Err(e) = emu.write_source(&name, &text) {
            throw(env, &e, ());
        }
    })
}

// ---- the game pad -------------------------------------------------------------------

/// Store a pad, and return what had to be put right as one line per repair.
///
/// A blob that makes no sense is repaired rather than refused — see `pad::Pad::repair`.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetPad<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
    json: JString<'a>,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let text = rust_string(env, &json).unwrap_or_default();
        let emu = emu!(handle, null_string());
        java_string(env, &emu.set_pad(&text).join("\n"))
    })
}

/// How the pad is configured now, as the same JSON `nativeSetPad` takes.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadJson<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let json = emu.pad().to_json();
        java_string(env, &json)
    })
}

/// Where the thumb is on the stick, as a fraction of its radius. `dy` is negative upwards.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadStick(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    dx: jfloat,
    dy: jfloat,
) {
    guarded(&mut env, |_env| {
        emu!(handle).pad_stick(dx, dy);
    })
}

/// One of the right-hand buttons. Index 0 is the bottom one.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadButton(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    index: jint,
    down: jboolean,
) {
    guarded(&mut env, |_env| {
        emu!(handle).pad_button(index.max(0) as usize, down == JNI_TRUE);
    })
}

/// Everything the pad is holding, released.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadRelease(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).pad_release();
    })
}

/// What the pad is holding, as a mask of matrix positions, for the app to draw pressed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadLit(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    guarded(&mut env, |_env| emu!(handle, 0).pad_lit() as jlong)
}

/// A game controller's control pressed or let go, by its number (`abi::PAD_CONTROL_*`).
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadControl(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    control: jint,
    down: jboolean,
) {
    guarded(&mut env, |_env| {
        abi::pad_control(emu!(handle), control, down == JNI_TRUE);
    })
}

/// A game controller's axes: each stick's across and down, the hat's, and both triggers.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadAxes(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    axes: JFloatArray,
) {
    guarded(&mut env, |env| {
        let mut given = [0f32; abi::PAD_AXES as usize];
        let n = env
            .get_array_length(&axes)
            .unwrap_or(0)
            .clamp(0, abi::PAD_AXES) as usize;
        if env
            .get_float_array_region(&axes, 0, &mut given[..n])
            .is_ok()
        {
            abi::pad_axes(emu!(handle), &given[..n]);
        }
    })
}

/// Make, switch to, rename or delete a game-pad profile (`abi::PAD_PROFILE_*`): the sentence to
/// show, or null after throwing why not.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadProfile<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    op: jint,
    index: jint,
    name: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let null = null_string();
        let emu = emu!(handle, null);
        let name = rust_string(env, &name).unwrap_or_default();
        match abi::pad_profile(emu, op, index, &name) {
            Ok(said) => java_string(env, &said),
            Err(e) => throw(env, &e, null),
        }
    })
}

/// Where the ROM's cursor is, as `row << 8 | column`, or -1 when `4020` does not point into
/// video RAM. The drawn keyboard lifts that row above itself when it covers it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeCursor(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    guarded(&mut env, |_env| {
        abi::cursor_packed(emu!(handle, -1).cursor())
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReleaseAll(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).release_all();
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeType<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    text: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let Some(text) = rust_string(env, &text) else {
            return throw(env, said::NO_TEXT, null_string());
        };
        match emu.type_text(&text) {
            Ok(said) => java_string(env, &said),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

// ---- running ------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReset(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    hard: jboolean,
) {
    guarded(&mut env, |_env| {
        emu!(handle).reset(hard == JNI_TRUE);
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePause(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).pause();
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeResume(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).resume();
    })
}

/// `0.0` is Max; anything else is a multiple of the original machine's 1.774 MHz.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetSpeed(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    ratio: jdouble,
) {
    guarded(&mut env, |_env| {
        emu!(handle).set_speed(ratio);
    })
}

// ---- sound --------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetAudio(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    on: jboolean,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        if let Err(e) = emu.set_audio(on == JNI_TRUE) {
            throw(env, &e, ());
        }
    })
}

/// A share of the machine's sound port, for the audio pump to pull from with
/// `nativeAudioPull`, or 0 for a closed handle. Let it go with `nativeAudioPortFree` once the
/// pump has stopped.
///
/// The pump pulled through the machine's handle, and the UI thread replaces the machine whole
/// on a rebuild: two threads on one machine, and the old ring dropped under a pull in flight.
/// The port is the same one through every rebuild, and lives until both the machine and the
/// app have let it go.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAudioPort(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    guarded(&mut env, |_env| {
        let emu = emu!(handle, 0);
        Arc::into_raw(emu.audio_port()) as jlong
    })
}

/// Let go of a port from `nativeAudioPort`. 0 is ignored.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAudioPortFree(
    mut env: JNIEnv,
    _class: JClass,
    port: jlong,
) {
    guarded(&mut env, |_env| {
        if port != 0 {
            // SAFETY: a port from `nativeAudioPort`, which the app frees once, after its last pull.
            drop(unsafe { Arc::from_raw(port as *const AudioPort) });
        }
    })
}

thread_local! {
    /// The audio pump's buffer, kept between pulls. The pump asks for the same number of
    /// frames every time, so only its first pull allocates.
    static PULLED: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// `want` frames from `port` into `buf`, silence where nothing came and all of it for a dead
/// port. Returns how many frames were real. `buf` only grows, so a steady pump reuses it.
fn pull_into(port: Option<&AudioPort>, buf: &mut Vec<f32>, want: usize) -> usize {
    buf.resize(want, 0.0);
    match port {
        Some(port) => port.pull(buf),
        None => {
            buf.fill(0.0);
            0
        }
    }
}

/// Fill an audio callback's buffer from a port. Returns how many frames were real.
///
/// Called from `AudioTrack`'s writer thread, not the UI thread, and it must not block or
/// allocate — which is why the ring behind it is lock-free and why this does nothing but
/// copy, through a buffer kept from one pull to the next (`jfloat` is `f32`, so it goes over
/// as it is). Whatever is not filled is silence, never a repeat of the last frames: a repeat
/// is a burst of whatever the game last played, at full volume, on every underrun. That holds
/// for a dead port too, as it does for the C binding: the array is zeroed, not left as it was.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAudioPull(
    mut env: JNIEnv,
    _class: JClass,
    port: jlong,
    out: JFloatArray,
    frames: jint,
) -> jint {
    guarded(&mut env, |env| {
        // SAFETY: 0 or a port from `nativeAudioPort` not yet freed.
        let port = unsafe { (port as *const AudioPort).as_ref() };
        // No more than the array holds: writing past its end would leave an exception pending on
        // the pump's thread.
        let room = env.get_array_length(&out).unwrap_or(0).max(0) as usize;
        let want = (frames.max(0) as usize).min(room);
        PULLED.with_borrow_mut(|buf| {
            let got = pull_into(port, buf, want);
            let floats: &[jfloat] = &buf[..want];
            match env.set_float_array_region(&out, 0, floats) {
                Ok(()) => got as jint,
                Err(_) => 0,
            }
        })
    })
}

// ---- media, files and panels --------------------------------------------------------

/// Every call that takes one name, answered with the sentence to show, or null after throwing.
///
/// A table rather than sixteen near-identical functions. The operation crosses as a
/// small integer because it is the app's own enum on the other side, and a string would
/// have to be parsed on the hot side of a boundary for no benefit.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFile<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    op: jint,
    index: jint,
    name: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let null = null_string();
        let emu = emu!(handle, null);
        let name = rust_string(env, &name).unwrap_or_default();
        match emu.file_op(op, index, &name) {
            Ok(said) => java_string(env, &said),
            Err(e) => throw(env, &e, null),
        }
    })
}

/// Load a `.cmd`, `.bas` or `.asm`. Returns JSON: what happened, and where to start.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeLoadProgram<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    name: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let null = null_string();
        let emu = emu!(handle, null);
        let Some(name) = rust_string(env, &name) else {
            return throw(env, said::NO_PROGRAM, null_string());
        };
        match emu.load_program(&name) {
            Ok((said, entry)) => {
                let json = serde_json::json!({ "said": said, "entry": entry }).to_string();
                java_string(env, &json)
            }
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

/// Add a file to the library without replacing one that is there. Returns JSON: its path in
/// the library, and what to tell the person.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAddToLibrary<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    name: JString,
    bytes: JByteArray,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let null = null_string();
        let emu = emu!(handle, null);
        let Some(name) = rust_string(env, &name) else {
            return throw(env, said::NO_FILE, null_string());
        };
        let bytes = match env.convert_byte_array(&bytes) {
            Ok(bytes) => bytes,
            Err(e) => {
                let why = format!("{name} could not be read: {e}");
                return throw(env, &why, null_string());
            }
        };
        match emu.add_to_library(&name, &bytes) {
            Ok((path, said)) => {
                let json = serde_json::json!({ "path": path, "said": said }).to_string();
                java_string(env, &json)
            }
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

/// Move one Setup control on a machine being edited; see `trs80_mobile::setup::edit_config`.
/// Needs no machine.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeEditConfig<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    config: JString,
    edit: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let (Some(config), Some(edit)) = (rust_string(env, &config), rust_string(env, &edit))
        else {
            return throw(env, "no machine or no control was given", null_string());
        };
        match trs80_mobile::setup::edit_config(&config, &edit) {
            Ok(json) => java_string(env, &json),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStartAt(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    addr: jint,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        if let Err(e) = emu.start_at(addr as u16) {
            throw(env, &e, ());
        }
    })
}

/// Write the screen out as a PNG and return where it landed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeScreenshot<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    name: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let null = null_string();
        let emu = emu!(handle, null);
        let Some(name) = rust_string(env, &name) else {
            return throw(env, said::NO_FILE, null_string());
        };
        match emu.screenshot(&name) {
            Ok(p) => java_string(env, &p.display().to_string()),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

/// What the word at a place in the editor's source holds, as JSON, or `null`. Places are UTF-16
/// units, as a Java string counts them.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeInspect<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
    source: JString<'a>,
    at: jint,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let text = rust_string(env, &source).unwrap_or_default();
        let emu = emu!(handle, null_string());
        let json = emu.inspect(&text, at.max(0) as usize);
        java_string(env, &json)
    })
}

/// Every call that takes nothing and returns a string.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeText<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    what: jint,
    addr: jint,
    count: jint,
) -> JString<'a> {
    guarded(&mut env, |env| {
        // Those that are static describe the build rather than a machine, so they answer with no
        // handle at all and the app can ask before it starts one.
        if let Some(text) = abi::static_readout(what) {
            return java_string(env, &text);
        }
        let emu = emu!(handle, null_string());
        match emu.readout(what, addr, count) {
            Ok(text) => java_string(env, &text),
            Err(e) => throw(env, &e, null_string()),
        }
    })
}

// ---- the chat -------------------------------------------------------------------------

/// Begin the chat with what the app remembered: the provider (by id), model and Ollama address,
/// and the Ollama addresses off the device confirmed on an earlier run, as a JSON array. Throws
/// for a provider there is none of.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatBegin(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    provider: JString,
    model: JString,
    address: JString,
    confirmed: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let provider = rust_string(env, &provider).unwrap_or_default();
        let model = rust_string(env, &model).unwrap_or_default();
        let address = rust_string(env, &address).unwrap_or_default();
        let confirmed = rust_string(env, &confirmed).unwrap_or_default();
        if let Err(e) = emu.chat_begin(&provider, &model, &address, &confirmed) {
            throw(env, &e, ());
        }
    })
}

/// Moves on whenever anything the Chat tab shows changes.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatVersion(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    guarded(&mut env, |_env| {
        let emu = emu!(handle, 0);
        emu.chat_version() as jlong
    })
}

/// Ask the model. False while a question is being answered.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatAsk(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    prompt: JString,
) -> jboolean {
    guarded(&mut env, |env| {
        let emu = emu!(handle, JNI_FALSE);
        let prompt = rust_string(env, &prompt).unwrap_or_default();
        match emu.chat_ask(&prompt) {
            true => JNI_TRUE,
            false => JNI_FALSE,
        }
    })
}

/// The next job, as JSON, or null while there is none. Never holds a key.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatNext<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        opt_string(env, emu.chat_next())
    })
}

/// The answer to request `ticket`: its `status` and `body`, whatever the status; or with `body`
/// null, `why` no answer came, and `status` which kind of none: `CHAT_NO_ANSWER`, or one of the
/// `CHAT_` reasons the key could not be had, when the request never went.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatDone(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    ticket: jlong,
    status: jint,
    body: JByteArray,
    why: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let answer = match body.is_null() {
            true => {
                let why = rust_string(env, &why).unwrap_or_else(|| "the request failed".into());
                abi::missed(status, why).map(Err)
            }
            false => Ok(env
                .convert_byte_array(&body)
                .map(|body| (status.clamp(0, u16::MAX as jint) as u16, body))
                .map_err(|e| format!("the answer could not be read: {e}"))),
        };
        match answer {
            Ok(answer) => emu.chat_done(ticket as u64, answer),
            Err(trouble) => emu.chat_unsent(ticket as u64, trouble),
        }
    })
}

/// Answer an editor job with the source as it is. The new source, when the call changed it, or
/// null.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatEditor<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    ticket: jlong,
    source: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let source = rust_string(env, &source).unwrap_or_default();
        opt_string(env, emu.chat_editor(ticket as u64, &source))
    })
}

/// The source as it was before the model's edits, or null when there is nothing to undo.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatUndo<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        opt_string(env, emu.chat_undo())
    })
}

/// What there is to tell the person once the app is up, once, or null: that the machine it saved
/// came from an earlier version and was filled in.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeTakeNote<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        opt_string(env, emu.take_note())
    })
}

/// Keep the chat's downloaded skills in the file at `path`, and use the ones kept there. The app
/// chooses it, in its own storage and outside the folder the model's file tool works in.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatKeep(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    path: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        // Refused, not ignored: the skills would otherwise go unkept with nothing said.
        match rust_string(env, &path) {
            Some(path) => emu.chat_keep(PathBuf::from(path)),
            None => throw(env, said::NO_FILE, ()),
        }
    })
}

/// The person typed in the editor; Stop; Clear; the skills' Check and Download. One call, as the
/// app has a button for each.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatDo(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    what: jint,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        // Refused out loud, as on iOS and as every other call here does: it was ignored here alone.
        if let Err(e) = emu.chat_do(what) {
            throw(env, &e, ());
        }
    })
}

/// Change the chat's settings: `action` and its `value`, as `Emu::chat_settings_do` takes them.
/// Throws for an action there is none of, or before the chat has begun.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatSettings(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    action: JString,
    value: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let action = rust_string(env, &action).unwrap_or_default();
        let value = rust_string(env, &value).unwrap_or_default();
        if let Err(e) = emu.chat_settings_do(&action, &value) {
            throw(env, &e, ());
        }
    })
}

/// The next thing the chat's settings ask of the app, as JSON, or null when there is nothing.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatWant<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        opt_string(env, emu.chat_settings_want())
    })
}

/// The app's answer to one of the settings' wants, as `Emu::chat_settings_answer` takes it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatAnswer(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    want: JString,
    provider: JString,
    outcome: JString,
    why: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let want = rust_string(env, &want).unwrap_or_default();
        let provider = rust_string(env, &provider).unwrap_or_default();
        let outcome = rust_string(env, &outcome).unwrap_or_default();
        let why = rust_string(env, &why).unwrap_or_default();
        if let Err(e) = emu.chat_settings_answer(&want, &provider, &outcome, &why) {
            throw(env, &e, ());
        }
    })
}

/// The key typed for `provider` that its check carries, or null once the form is not checking.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatTypedKey<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    provider: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let provider = rust_string(env, &provider).unwrap_or_default();
        opt_string(env, emu.chat_typed_key(&provider))
    })
}

// ---- the debugger -------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStep(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).step();
    })
}

/// One line: a call, a restart or a block move runs to the instruction after it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStepOver(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    guarded(&mut env, |_env| {
        emu!(handle).step_over();
    })
}

// ---- the debugger in the editor -----------------------------------------------------

/// The editor's buffer changed; `newDocument` when it is a different file altogether.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeEdited(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    new_document: jboolean,
) {
    guarded(&mut env, |_env| {
        emu!(handle).edited(new_document == JNI_TRUE);
    })
}

/// A tap on a line number. Returns the line that changed, which is the next line that emits
/// anything when the tap was on one that does not.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeToggleBreak(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    line: jint,
) -> jint {
    guarded(&mut env, |_env| {
        emu!(handle, 0).toggle_break(line.max(1) as u32) as jint
    })
}

/// Watch a range for writes or reads, or stop watching it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeWatch(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    lo: jint,
    hi: jint,
    write: jboolean,
    on: jboolean,
) {
    guarded(&mut env, |_env| {
        emu!(handle).watch(
            lo.clamp(0, 0xFFFF) as u16,
            hi.clamp(0, 0xFFFF) as u16,
            write == JNI_TRUE,
            on == JNI_TRUE,
        );
    })
}

/// A page of memory as JSON, with what the bytes at `cursor` read as.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeMemory<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    at: jint,
    rows: jint,
    width: jint,
    cursor: jint,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let json = emu.memory(
            at as u16,
            rows.clamp(1, 0xFFFF) as u16,
            width.clamp(1, 0xFFFF) as u16,
            cursor as u16,
        );
        java_string(env, &json)
    })
}

/// Where `needle` next appears at or after `from`, or -1 for nowhere. Throws when the needle
/// cannot be read, with the reason — which says how to write one. The C binding returns -2 with
/// the reason left to be read instead; the two differ only in how the refusal reaches the app.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFind(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    needle: JString,
    from: jint,
) -> jint {
    guarded(&mut env, |env| {
        let Some(needle) = rust_string(env, &needle) else {
            return throw(env, said::NOTHING_TO_FIND, -1);
        };
        let emu = emu!(handle, -1);
        match emu.find(&needle, from as u16) {
            Ok(Some(at)) => at as jint,
            Ok(None) => -1,
            Err(e) => throw(env, &e, -1),
        }
    })
}

// ---- the RetroStore -----------------------------------------------------------------

/// Start fetching the store's catalogue, or with `again`, ask again for whatever failed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreOpen(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    again: jboolean,
) {
    guarded(&mut env, |_env| {
        let emu = emu!(handle);
        match again == JNI_TRUE {
            true => emu.store_retry(),
            false => emu.store_open(),
        }
    })
}

/// The next request to make, as JSON, or null when there is none to make yet.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreNext<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        opt_string(env, emu.store_next())
    })
}

/// The answer to request `ticket`. With `why` null, it is `bytes`, null read as empty. Otherwise
/// `why` none came. As with the chat, a reason is what says nothing came, never a null array.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreDone(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    ticket: jlong,
    status: jint,
    bytes: JByteArray,
    why: JString,
) {
    guarded(&mut env, |env| {
        let emu = emu!(handle);
        let status = status.clamp(0, u16::MAX as jint) as u16;
        let answer = match (why.is_null(), bytes.is_null()) {
            (false, _) => {
                Err(rust_string(env, &why).unwrap_or_else(|| "the request failed".into()))
            }
            (true, true) => Ok((status, Vec::new())),
            (true, false) => env
                .convert_byte_array(&bytes)
                .map(|body| (status, body))
                .map_err(|e| format!("the answer could not be read: {e}")),
        };
        emu.store_done(ticket as u64, answer);
    })
}

/// What the store's tab shows, as JSON.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreRows<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let json = emu.store_rows();
        java_string(env, &json)
    })
}

/// A title's picture as PNG bytes, or null until it has come.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStorePicture<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    id: JString,
) -> JByteArray<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_bytes());
        let picture = rust_string(env, &id).and_then(|id| emu.store_picture(&id));
        match picture.map(|png| env.byte_array_from_slice(&png)) {
            Some(Ok(arr)) => arr,
            _ => null_bytes(),
        }
    })
}

/// Load a title. Returns what to tell the person, or throws and returns null.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreLoad<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    id: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let done = rust_string(env, &id)
            .ok_or_else(|| String::from("no title was named"))
            .and_then(|id| emu.store_load(&id));
        said(env, done)
    })
}

/// Rebuild the machine so a title can load. Returns what to tell the person, or throws and
/// returns null.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreSwitch<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    id: JString,
) -> JString<'a> {
    guarded(&mut env, |env| {
        let emu = emu!(handle, null_string());
        let done = rust_string(env, &id)
            .ok_or_else(|| String::from("no title was named"))
            .and_then(|id| emu.store_switch(&id));
        said(env, done)
    })
}

/// What to tell the person, or the reason thrown and null returned.
fn said<'a>(env: &mut JNIEnv<'a>, done: Result<String, String>) -> JString<'a> {
    match done {
        Ok(said) => java_string(env, &said),
        Err(e) => throw(env, &e, null_string()),
    }
}

// ---- logging ------------------------------------------------------------------------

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
    _env: JNIEnv,
    _class: JClass,
    debug: jboolean,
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
        crate::panics::install(|line| log::error!("{line}"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic inside an entry's body is caught and said with the one sentence both phones use,
    /// and the machine it was holding still answers. The release profile aborted, so the same
    /// panic took the app down, where iOS showed the sentence.
    #[test]
    fn a_panic_in_a_body_is_said_and_the_machine_still_answers() {
        let root = std::env::temp_dir().join(format!("trs80-android-panic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let emu = Emu::new(Default::default(), root.clone(), Look::default()).unwrap();
        let answer = caught(|| -> jint {
            let _ = emu.status();
            panic!("an internal mistake, on purpose")
        });
        assert_eq!(answer, Err(crate::panics::SAID));
        assert_eq!(
            emu.find("F3 AF", 0),
            Ok(Some(0)),
            "it still answers: the ROM opens with DI, XOR A"
        );
        assert_eq!(
            caught(|| 5),
            Ok(5),
            "a body that does not panic answers as it is"
        );
        drop(emu);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A pull through a closed port is silence over the whole buffer, as the C binding gives:
    /// it returned before touching the array, so the pump played whatever its last pull left
    /// there, on a loop.
    #[test]
    fn a_dead_port_pulls_silence() {
        let mut buf = vec![0.5f32; 8];
        assert_eq!(pull_into(None, &mut buf, 8), 0);
        assert_eq!(buf, [0.0; 8]);
    }

    /// The pump's buffer is made once: every pull of the same size reuses it, where each pull
    /// made two new vectors on the audio thread.
    #[test]
    fn a_steady_pump_reuses_its_buffer() {
        let port = AudioPort::new(44_100);
        let mut buf = Vec::new();
        assert_eq!(pull_into(Some(&port), &mut buf, 256), 0, "sound is off");
        assert_eq!(buf, [0.0; 256]);
        let made = buf.as_ptr();
        buf[0] = 1.0;
        pull_into(Some(&port), &mut buf, 256);
        assert_eq!(buf.as_ptr(), made, "no new buffer");
        assert_eq!(buf[0], 0.0, "and what nothing filled is silence");
        pull_into(Some(&port), &mut buf, 128);
        assert_eq!(
            (buf.len(), buf.as_ptr()),
            (128, made),
            "a shorter pull keeps it too"
        );
    }
}

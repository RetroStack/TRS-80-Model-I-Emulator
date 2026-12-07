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
//! than dereferencing it. This is not defensive padding: `Activity.onDestroy` and a
//! finaliser both run, in an order the runtime picks, and a configuration change —
//! rotating the phone — destroys and recreates the activity while the process lives on.
//!
//! # Errors
//!
//! A failure is thrown as a `java.lang.RuntimeException` carrying the message the
//! emulator produced, because Kotlin's `try`/`catch` is what the app already uses and a
//! sentinel return would have to be checked at forty call sites. Anything that returns a
//! string returns `null` on failure *and* throws, so a caller that forgets to catch
//! still gets a null rather than a plausible-looking empty answer.

use crate::audio::AudioPort;
use crate::emu::{Emu, KeyTrouble};
use crate::frame::Look;
use crate::keys;
use jni::objects::{JByteArray, JClass, JFloatArray, JIntArray, JObject, JString};
use jni::sys::{jboolean, jbyte, jdouble, jfloat, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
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
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return,
        }
    };
    ($handle:expr, $fallback:expr) => {
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return $fallback,
        }
    };
}

/// Throw, and return the fallback.
fn throw<T>(env: &mut JNIEnv, message: &str, fallback: T) -> T {
    // If throwing itself fails there is nothing useful left to do: the JVM is in a state
    // where it cannot accept an exception, which it reports on its own.
    let _ = env.throw_new("java/lang/RuntimeException", message);
    fallback
}

fn rust_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    env.get_string(s).ok().map(|s| s.into())
}

/// A Rust string back to Java, or null.
fn java_string<'a>(env: &mut JNIEnv<'a>, s: &str) -> JString<'a> {
    match env.new_string(s) {
        Ok(j) => j,
        // Out of memory in the JVM's string table. Null is the honest answer and the
        // pending exception the JVM raised is left in place.
        Err(_) => JString::from(JObject::null()),
    }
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
    let Some(root) = rust_string(&mut env, &root) else {
        return throw(&mut env, "no storage directory was given", 0);
    };
    let spec = rust_string(&mut env, &config).unwrap_or_default();
    let (cfg, note) = match spec.trim() {
        "" => (trs80_core::MachineConfig::base_16k(), None),
        // A name or a document. The distinction is the first character, because a
        // machine is always an object and a preset never starts with a brace. A saved machine
        // is read leniently: one from an earlier build may lack fields this one has, which are
        // filled in from the default, and the app is told so once.
        s if s.starts_with('{') => match Emu::stored_config(s) {
            Ok(c) => c,
            Err(e) => return throw(&mut env, &e, 0),
        },
        name => match Emu::preset(name) {
            Ok(c) => (c, None),
            Err(e) => return throw(&mut env, &e, 0),
        },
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
        Err(e) => throw(&mut env, &e, 0),
    }
}

/// Stop the machine thread and free everything.
///
/// Idempotent: a zero handle is a no-op, so `onDestroy` and a finaliser can both call it.
/// The app zeroes its own field immediately after, which is what stops a *second*
/// non-zero call — this side cannot, because it is given the handle by value.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFree(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    let emu = unsafe { Box::from_raw(handle as *mut Emu) };
    emu.shutdown();
}

/// Replace the machine with one built from a different configuration.
///
/// Returns the new handle; the old one is freed and must not be used again. A power
/// cycle, not a reconfiguration — a Model I cannot gain RAM while it is running, because
/// the ROM sizes memory once at power-on.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReconfigure<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    config: JString,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    let Some(text) = rust_string(&mut env, &config) else {
        return throw(
            &mut env,
            "no machine was given",
            JString::from(JObject::null()),
        );
    };
    let cfg = match text.trim() {
        s if s.starts_with('{') => Emu::config_of_json(s),
        name => Emu::preset(name),
    };
    // What to tell the person: that it was rebuilt, what went back in and what did not.
    match cfg.and_then(|c| emu.reconfigure(c)) {
        Ok(said) => java_string(&mut env, &said),
        Err(e) => throw(&mut env, &e, JString::from(JObject::null())),
    }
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
    let emu = emu!(handle, JNI_FALSE);
    // Converted once: `JByteBuffer` is not `Copy`, and both questions have to be asked
    // of the same object.
    let buffer = jni::objects::JByteBuffer::from(buffer);
    let Ok(out) = env.get_direct_buffer_address(&buffer) else {
        return throw(
            &mut env,
            "the frame buffer is not a direct ByteBuffer",
            JNI_FALSE,
        );
    };
    let Ok(len) = env.get_direct_buffer_capacity(&buffer) else {
        return throw(&mut env, "the frame buffer has no capacity", JNI_FALSE);
    };
    let pixels = emu.frame();
    if len < pixels.len() {
        return throw(
            &mut env,
            "the frame buffer is too small for a picture",
            JNI_FALSE,
        );
    }
    // Sound by the two checks above: the buffer is direct — `get_direct_buffer_address`
    // fails otherwise — and it is at least as long as what is being written. The JVM
    // guarantees a direct buffer's address is stable for the buffer's life, so nothing
    // can move underneath this while it runs.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, pixels.len()) };
    JNI_TRUE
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
    let emu = emu!(handle, JNI_FALSE);
    let s = emu.status();
    let longs = jni::objects::JLongArray::from(longs);
    let doubles = jni::objects::JDoubleArray::from(doubles);
    let l: [jlong; 8] = [
        s.cycles as jlong,
        s.pc as jlong,
        s.sp as jlong,
        s.halted as jlong,
        s.paused as jlong,
        s.wide as jlong,
        s.vram_version as jlong,
        emu.audio_dropped() as jlong,
    ];
    let d: [jdouble; 3] = [s.millis, s.measured_mhz, s.speed];
    if env.set_long_array_region(&longs, 0, &l).is_err()
        || env.set_double_array_region(&doubles, 0, &d).is_err()
    {
        return throw(&mut env, "the status arrays are too small", JNI_FALSE);
    }
    JNI_TRUE
}

/// The seven lamps, a byte each: level in the low two bits, flashing in bit 2.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeLamps<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JByteArray<'a> {
    let empty = JByteArray::from(JObject::null());
    let emu = emu!(handle, empty);
    let row = emu.lamps();
    let signed: [jbyte; 7] = std::array::from_fn(|i| row[i] as jbyte);
    match env.new_byte_array(7) {
        Ok(arr) => {
            let _ = env.set_byte_array_region(&arr, 0, &signed);
            arr
        }
        Err(_) => JByteArray::from(JObject::null()),
    }
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetLook(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    green: jboolean,
    scanlines: jboolean,
) {
    let emu = emu!(handle);
    emu.set_look(Look {
        green: green == JNI_TRUE,
        scanlines: scanlines == JNI_TRUE,
    });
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
    let emu = emu!(handle);
    let Some(source) = keys::Source::from_code(source) else {
        throw(&mut env, &format!("no input source {source}"), ());
        return;
    };
    if let Err(e) = emu.key(code as u8, down == JNI_TRUE, source) {
        throw(&mut env, &e, ());
    }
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
    let text = match env.get_string(&src) {
        Ok(s) => String::from(s),
        Err(_) => String::new(),
    };
    let emu = emu!(handle, JString::from(JObject::null()));
    let json = emu.assemble(
        &text,
        origin.clamp(0, 0xFFFF) as u16,
        inject == JNI_TRUE,
        run == JNI_TRUE,
    );
    java_string(&mut env, &json)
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
    let empty = || JIntArray::from(JObject::null());
    let Ok(text) = env.get_string(&line) else {
        return empty();
    };
    let flat = crate::syntax::spans(&String::from(text));
    let Ok(array) = env.new_int_array(flat.len() as i32) else {
        return empty();
    };
    if env.set_int_array_region(&array, 0, &flat).is_err() {
        return empty();
    }
    array
}

/// Read a source file out of the app's storage.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReadSource<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
    name: JString<'a>,
) -> JString<'a> {
    let name = match env.get_string(&name) {
        Ok(s) => String::from(s),
        Err(_) => return JString::from(JObject::null()),
    };
    let emu = emu!(handle, JString::from(JObject::null()));
    match emu.read_source(&name) {
        Ok(text) => java_string(&mut env, &text),
        Err(e) => throw(&mut env, &e, JString::from(JObject::null())),
    }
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
    let (Ok(name), Ok(text)) = (env.get_string(&name), env.get_string(&text)) else {
        throw(&mut env, "a name and some text are both needed", ());
        return;
    };
    let emu = emu!(handle);
    if let Err(e) = emu.write_source(&String::from(name), &String::from(text)) {
        throw(&mut env, &e, ());
    }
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
    let text = match env.get_string(&json) {
        Ok(s) => String::from(s),
        Err(_) => String::new(),
    };
    let emu = emu!(handle, JString::from(JObject::null()));
    java_string(&mut env, &emu.set_pad(&text).join("\n"))
}

/// How the pad is configured now, as the same JSON `nativeSetPad` takes.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadJson<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    let json = emu.pad().to_json();
    java_string(&mut env, &json)
}

/// Where the thumb is on the stick, as a fraction of its radius. `dy` is negative upwards.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadStick(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    dx: jfloat,
    dy: jfloat,
) {
    emu!(handle).pad_stick(dx, dy);
}

/// One of the right-hand buttons. Index 0 is the bottom one.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadButton(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    index: jint,
    down: jboolean,
) {
    emu!(handle).pad_button(index.max(0) as usize, down == JNI_TRUE);
}

/// Everything the pad is holding, released.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadRelease(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).pad_release();
}

/// What the pad is holding, as a mask of matrix positions, for the app to draw pressed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePadLit(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    emu!(handle, 0).pad_lit() as jlong
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReleaseAll(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).release_all();
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeType(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    text: JString,
) {
    let emu = emu!(handle);
    let Some(text) = rust_string(&mut env, &text) else {
        return;
    };
    if let Err(e) = emu.type_text(&text) {
        throw(&mut env, &e, ());
    }
}

// ---- running ------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeReset(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    hard: jboolean,
) {
    emu!(handle).reset(hard == JNI_TRUE);
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePause(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).pause();
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeResume(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).resume();
}

/// `0.0` is Max; anything else is a multiple of the original machine's 1.774 MHz.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetSpeed(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    ratio: jdouble,
) {
    emu!(handle).set_speed(ratio);
}

// ---- sound --------------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeSetAudio(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    on: jboolean,
) {
    let emu = emu!(handle);
    if let Err(e) = emu.set_audio(on == JNI_TRUE) {
        throw(&mut env, &e, ());
    }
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
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    let emu = emu!(handle, 0);
    Arc::into_raw(emu.audio_port()) as jlong
}

/// Let go of a port from `nativeAudioPort`. 0 is ignored.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAudioPortFree(
    _env: JNIEnv,
    _class: JClass,
    port: jlong,
) {
    if port != 0 {
        // SAFETY: a port from `nativeAudioPort`, which the app frees once, after its last pull.
        drop(unsafe { Arc::from_raw(port as *const AudioPort) });
    }
}

/// Fill an audio callback's buffer from a port. Returns how many frames were real.
///
/// Called from `AudioTrack`'s writer thread, not the UI thread, and it must not block or
/// allocate — which is why the ring behind it is lock-free and why this does nothing but
/// copy. Whatever is not filled is silence, never a repeat of the last frames: a repeat
/// is a burst of whatever the game last played, at full volume, on every underrun.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeAudioPull(
    env: JNIEnv,
    _class: JClass,
    port: jlong,
    out: JFloatArray,
    frames: jint,
) -> jint {
    // SAFETY: 0 or a port from `nativeAudioPort` not yet freed.
    let Some(port) = (unsafe { (port as *const AudioPort).as_ref() }) else {
        return 0;
    };
    let want = frames.max(0) as usize;
    let mut buf = vec![0.0f32; want];
    let got = port.pull(&mut buf);
    let floats: Vec<jfloat> = buf.into_iter().map(|f| f as jfloat).collect();
    match env.set_float_array_region(&out, 0, &floats) {
        Ok(()) => got as jint,
        Err(_) => 0,
    }
}

// ---- media, files and panels --------------------------------------------------------

/// Every call that takes one name and returns nothing.
///
/// A table rather than sixteen near-identical functions. The operation crosses as a
/// small integer because it is the app's own enum on the other side, and a string would
/// have to be parsed on the hot side of a boundary for no benefit.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFile(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    op: jint,
    index: jint,
    name: JString,
) -> jboolean {
    let emu = emu!(handle, JNI_FALSE);
    let name = rust_string(&mut env, &name).unwrap_or_default();
    let slot = index.max(0) as usize;
    let done = match op {
        OP_INSERT_DISK => emu.insert_disk(slot, &name).map(|_| ()),
        OP_EJECT_DISK => emu.eject_disk(slot).map(|_| ()),
        OP_FLUSH_DISKS => emu.flush_disks().map(|_| ()),
        OP_INSERT_TAPE => emu.insert_tape(slot, &name),
        OP_EJECT_TAPE => {
            emu.eject_tape(slot);
            Ok(())
        }
        OP_RECORD => {
            emu.record(slot);
            Ok(())
        }
        OP_STOP_RECORDING => {
            emu.stop_recording();
            Ok(())
        }
        OP_SAVE_TAPE => emu.save_tape(&name).map(|_| ()),
        OP_SAVE_STATE => emu.save_state(&name),
        OP_LOAD_STATE => emu.load_state(&name),
        other => Err(format!("no file operation numbered {other}")),
    };
    match done {
        Ok(()) => JNI_TRUE,
        Err(e) => throw(&mut env, &e, JNI_FALSE),
    }
}

/// Must match `Native.Op` in Kotlin. Checked by a test on the Kotlin side rather than
/// here, because here they are only numbers.
const OP_INSERT_DISK: jint = 0;
const OP_EJECT_DISK: jint = 1;
const OP_FLUSH_DISKS: jint = 2;
const OP_INSERT_TAPE: jint = 3;
const OP_EJECT_TAPE: jint = 4;
const OP_RECORD: jint = 5;
const OP_STOP_RECORDING: jint = 6;
const OP_SAVE_TAPE: jint = 7;
const OP_SAVE_STATE: jint = 8;
const OP_LOAD_STATE: jint = 9;

/// Load a `.cmd`, `.bas` or `.asm`. Returns JSON: what happened, and where to start.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeLoadProgram<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    name: JString,
) -> JString<'a> {
    let null = JString::from(JObject::null());
    let emu = emu!(handle, null);
    let Some(name) = rust_string(&mut env, &name) else {
        return throw(
            &mut env,
            "no program was named",
            JString::from(JObject::null()),
        );
    };
    match emu.load_program(&name) {
        Ok((said, entry)) => {
            let json = serde_json::json!({ "said": said, "entry": entry }).to_string();
            java_string(&mut env, &json)
        }
        Err(e) => throw(&mut env, &e, JString::from(JObject::null())),
    }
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
    let null = JString::from(JObject::null());
    let emu = emu!(handle, null);
    let Some(name) = rust_string(&mut env, &name) else {
        return throw(
            &mut env,
            "no file was named",
            JString::from(JObject::null()),
        );
    };
    let bytes = match env.convert_byte_array(&bytes) {
        Ok(bytes) => bytes,
        Err(e) => {
            let why = format!("{name} could not be read: {e}");
            return throw(&mut env, &why, JString::from(JObject::null()));
        }
    };
    match emu.add_to_library(&name, &bytes) {
        Ok((path, said)) => {
            let json = serde_json::json!({ "path": path, "said": said }).to_string();
            java_string(&mut env, &json)
        }
        Err(e) => throw(&mut env, &e, JString::from(JObject::null())),
    }
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStartAt(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    addr: jint,
) {
    let emu = emu!(handle);
    if let Err(e) = emu.start_at(addr as u16) {
        throw(&mut env, &e, ());
    }
}

/// Write the screen out as a PNG and return where it landed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeScreenshot<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    name: JString,
) -> JString<'a> {
    let null = JString::from(JObject::null());
    let emu = emu!(handle, null);
    let Some(name) = rust_string(&mut env, &name) else {
        return throw(
            &mut env,
            "no file was named",
            JString::from(JObject::null()),
        );
    };
    match emu.screenshot(&name) {
        Ok(p) => java_string(&mut env, &p.display().to_string()),
        Err(e) => throw(&mut env, &e, JString::from(JObject::null())),
    }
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
    let text = match env.get_string(&source) {
        Ok(s) => String::from(s),
        Err(_) => String::new(),
    };
    let emu = emu!(handle, JString::from(JObject::null()));
    let json = emu.inspect(&text, at.max(0) as usize);
    java_string(&mut env, &json)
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
    // The two that are static: they describe the build rather than a machine, so they
    // answer with no handle at all and the app can ask before it starts one.
    let text = match what {
        TEXT_PRESETS => return java_string(&mut env, &Emu::presets_json()),
        TEXT_KEYBOARD => return java_string(&mut env, &Emu::keyboard_json()),
        TEXT_PAD_KEYS => return java_string(&mut env, &crate::pad::assignable_json()),
        TEXT_SYNTAX => return java_string(&mut env, &crate::syntax::palette_json()),
        TEXT_CHAT_PROVIDERS => return java_string(&mut env, &Emu::chat_providers_json()),
        TEXT_FITTINGS => return java_string(&mut env, &Emu::fittings_json()),
        TEXT_MEDIA => return java_string(&mut env, &Emu::media_json()),
        TEXT_EDITOR => return java_string(&mut env, &Emu::editor_json()),
        _ => {
            let emu = emu!(handle, JString::from(JObject::null()));
            match what {
                TEXT_DETAILS => emu.details(),
                TEXT_CONFIG => emu.config_json(),
                TEXT_SCREEN => emu.screen_text(),
                TEXT_REGISTERS => emu.registers(),
                TEXT_DISASM => emu.disassemble(addr as u16, count.max(1) as usize),
                TEXT_DEBUG => emu.debug_json(),
                TEXT_CHAT => emu.chat_state(),
                TEXT_TAPE_HINT => emu.tape_hint(addr.max(0) as usize),
                other => {
                    return throw(
                        &mut env,
                        &format!("no readout numbered {other}"),
                        JString::from(JObject::null()),
                    )
                }
            }
        }
    };
    java_string(&mut env, &text)
}

/// Must match `Native.Text` in Kotlin.
const TEXT_DETAILS: jint = 0;
const TEXT_CONFIG: jint = 1;
const TEXT_SCREEN: jint = 2;
const TEXT_REGISTERS: jint = 3;
const TEXT_DISASM: jint = 4;
const TEXT_PRESETS: jint = 5;
const TEXT_KEYBOARD: jint = 6;
/// Every key a game-pad control can be given. Static, like the keyboard: it describes the
/// machine, not a running one.
const TEXT_PAD_KEYS: jint = 7;
/// The two syntax palettes. Static: it describes the language, not a machine.
const TEXT_SYNTAX: jint = 8;
/// What the editor draws while debugging: its breakpoints, the line the processor is on, why it
/// stopped or where it is in words, which stop this is, the registers and the watches.
const TEXT_DEBUG: jint = 9;
/// Every provider the chat can talk to, with what each is sent. Static: it describes the build.
const TEXT_CHAT_PROVIDERS: jint = 10;
/// What the Chat tab and its settings show: the transcript, whether an answer is coming, and
/// where a key check and a list of models have got.
const TEXT_CHAT: jint = 11;
/// What Setup inserts when the Expansion Interface or the floppy controller is switched on: a
/// bare interface, and the drives of a two-drive system. Static: it describes the build.
const TEXT_FITTINGS: jint = 12;
/// What each kind of file is and what its button says, by extension, from the host's own
/// classifier. Static: it describes the build.
const TEXT_MEDIA: jint = 13;
/// Where the editor starts: the assembler's default origin and the template. Static: it
/// describes the build.
const TEXT_EDITOR: jint = 14;
/// How the machine loads the tape in the deck named by the first argument: CLOAD or SYSTEM and
/// its name, from the tape itself. Empty for an empty deck.
const TEXT_TAPE_HINT: jint = 15;

// ---- the chat -------------------------------------------------------------------------

/// Talk to `provider`, by its id, with `model`, and find Ollama at `address`. The first call
/// begins the conversation.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatSetup(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    provider: JString,
    model: JString,
    address: JString,
) {
    let emu = emu!(handle);
    let provider = rust_string(&mut env, &provider).unwrap_or_default();
    let model = rust_string(&mut env, &model).unwrap_or_default();
    let address = rust_string(&mut env, &address).unwrap_or_default();
    if let Err(e) = emu.chat_setup(&provider, &model, &address) {
        throw(&mut env, &e, ());
    }
}

/// Moves on whenever anything the Chat tab shows changes.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatVersion(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    let emu = emu!(handle, 0);
    emu.chat_version() as jlong
}

/// Ask the model. False while a question is being answered.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatAsk(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    prompt: JString,
) -> jboolean {
    let emu = emu!(handle, JNI_FALSE);
    let prompt = rust_string(&mut env, &prompt).unwrap_or_default();
    match emu.chat_ask(&prompt) {
        true => JNI_TRUE,
        false => JNI_FALSE,
    }
}

/// The next job, as JSON, or null while there is none. Never holds a key.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatNext<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    match emu.chat_next() {
        Some(json) => java_string(&mut env, &json),
        None => JString::from(JObject::null()),
    }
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
    let emu = emu!(handle);
    let answer = match body.is_null() {
        true => {
            let why = rust_string(&mut env, &why).unwrap_or_else(|| "the request failed".into());
            match status {
                CHAT_NO_ANSWER => Ok(Err(why)),
                CHAT_NO_KEY => Err(KeyTrouble::NotKept),
                CHAT_TYPED_KEY_GONE => Err(KeyTrouble::TypedGone),
                CHAT_KEY_UNREADABLE => Err(KeyTrouble::Unreadable(why)),
                // A number this build does not know: no answer, in the words it came with.
                _ => Ok(Err(why)),
            }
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
}

/// Why a request got no answer, in `nativeChatDone`'s `status` when `body` is null. Must match
/// `Native.ChatMissed` in Kotlin.
const CHAT_NO_ANSWER: jint = 0;
const CHAT_NO_KEY: jint = 1;
const CHAT_TYPED_KEY_GONE: jint = 2;
const CHAT_KEY_UNREADABLE: jint = 3;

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
    let emu = emu!(handle, JString::from(JObject::null()));
    let source = rust_string(&mut env, &source).unwrap_or_default();
    match emu.chat_editor(ticket as u64, &source) {
        Some(text) => java_string(&mut env, &text),
        None => JString::from(JObject::null()),
    }
}

/// The source as it was before the model's edits, or null when there is nothing to undo.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatUndo<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    match emu.chat_undo() {
        Some(text) => java_string(&mut env, &text),
        None => JString::from(JObject::null()),
    }
}

/// What there is to tell the person once the app is up, once, or null: that the machine it saved
/// came from an earlier version and was filled in.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeTakeNote<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    match emu.take_note() {
        Some(text) => java_string(&mut env, &text),
        None => JString::from(JObject::null()),
    }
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
    let emu = emu!(handle);
    if let Some(path) = rust_string(&mut env, &path) {
        emu.chat_keep(PathBuf::from(path));
    }
}

/// The person typed in the editor; Stop; Clear; the skills' Check and Download. One call, as the
/// app has a button for each.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatDo(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    what: jint,
) {
    let emu = emu!(handle);
    match what {
        CHAT_EDITED => emu.chat_edited(),
        CHAT_STOP => emu.chat_stop(),
        CHAT_CLEAR => emu.chat_clear(),
        CHAT_SKILLS_CHECK => emu.chat_skills_check(),
        CHAT_SKILLS_DOWNLOAD => emu.chat_skills_download(),
        _ => {}
    }
}

/// Must match `Native.ChatDo` in Kotlin.
const CHAT_EDITED: jint = 0;
const CHAT_STOP: jint = 1;
const CHAT_CLEAR: jint = 2;
const CHAT_SKILLS_CHECK: jint = 3;
const CHAT_SKILLS_DOWNLOAD: jint = 4;

/// Check the key typed for `provider` before it is kept, or with `list`, list its models.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeChatAskProvider(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    provider: JString,
    address: JString,
    list: jboolean,
) {
    let emu = emu!(handle);
    let provider = rust_string(&mut env, &provider).unwrap_or_default();
    let address = rust_string(&mut env, &address).unwrap_or_default();
    let asked = match list == JNI_TRUE {
        true => emu.chat_list(&provider, &address),
        false => emu.chat_check(&provider, &address),
    };
    if let Err(e) = asked {
        throw(&mut env, &e, ());
    }
}

// ---- the debugger -------------------------------------------------------------------

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePeek<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    addr: jint,
    len: jint,
) -> JByteArray<'a> {
    let null = JByteArray::from(JObject::null());
    let emu = emu!(handle, null);
    let bytes = emu.peek(addr as u16, len.clamp(0, 0x10000) as usize);
    let signed: Vec<jbyte> = bytes.iter().map(|b| *b as jbyte).collect();
    match env.new_byte_array(signed.len() as i32) {
        Ok(arr) => {
            let _ = env.set_byte_array_region(&arr, 0, &signed);
            arr
        }
        Err(_) => JByteArray::from(JObject::null()),
    }
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativePoke(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    addr: jint,
    data: JByteArray,
) {
    let emu = emu!(handle);
    let Ok(len) = env.get_array_length(&data) else {
        return;
    };
    let mut signed = vec![0i8; len as usize];
    if env.get_byte_array_region(&data, 0, &mut signed).is_err() {
        return;
    }
    emu.poke(addr as u16, signed.into_iter().map(|b| b as u8).collect());
}

#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStep(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).step();
}

/// One line: a call, a restart or a block move runs to the instruction after it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStepOver(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    emu!(handle).step_over();
}

// ---- the debugger in the editor -----------------------------------------------------

/// The editor's buffer changed; `newDocument` when it is a different file altogether.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeEdited(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    new_document: jboolean,
) {
    emu!(handle).edited(new_document == JNI_TRUE);
}

/// A tap on a line number. Returns the line that changed, which is the next line that emits
/// anything when the tap was on one that does not.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeToggleBreak(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    line: jint,
) -> jint {
    emu!(handle, 0).toggle_break(line.max(1) as u32) as jint
}

/// Watch a range for writes or reads, or stop watching it.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeWatch(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    lo: jint,
    hi: jint,
    write: jboolean,
    on: jboolean,
) {
    emu!(handle).watch(
        lo.clamp(0, 0xFFFF) as u16,
        hi.clamp(0, 0xFFFF) as u16,
        write == JNI_TRUE,
        on == JNI_TRUE,
    );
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
    let emu = emu!(handle, JString::from(JObject::null()));
    let json = emu.memory(
        at as u16,
        rows.clamp(1, 0xFFFF) as u16,
        width.clamp(1, 0xFFFF) as u16,
        cursor as u16,
    );
    java_string(&mut env, &json)
}

/// Where `needle` next appears at or after `from`, or -1 for nowhere. Throws when the needle
/// cannot be read, with the reason — which says how to write one.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeFind(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    needle: JString,
    from: jint,
) -> jint {
    let Some(needle) = rust_string(&mut env, &needle) else {
        return throw(&mut env, "nothing to look for", -1);
    };
    let emu = emu!(handle, -1);
    match emu.find(&needle, from as u16) {
        Ok(Some(at)) => at as jint,
        Ok(None) => -1,
        Err(e) => throw(&mut env, &e, -1),
    }
}

// ---- the RetroStore -----------------------------------------------------------------

/// Start fetching the store's catalogue, or with `again`, ask again for whatever failed.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreOpen(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    again: jboolean,
) {
    let emu = emu!(handle);
    match again == JNI_TRUE {
        true => emu.store_retry(),
        false => emu.store_open(),
    }
}

/// The next request to make, as JSON, or null when there is none to make yet.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreNext<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    match emu.store_next() {
        Some(json) => java_string(&mut env, &json),
        None => JString::from(JObject::null()),
    }
}

/// The answer to request `ticket`: its bytes, or with `bytes` null, `why` there are none.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreDone(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    ticket: jlong,
    bytes: JByteArray,
    why: JString,
) {
    let emu = emu!(handle);
    let answer = match bytes.is_null() {
        true => Err(rust_string(&mut env, &why).unwrap_or_else(|| "the request failed".into())),
        false => env
            .convert_byte_array(&bytes)
            .map_err(|e| format!("the answer could not be read: {e}")),
    };
    emu.store_done(ticket as u64, answer);
}

/// What the store's tab shows, as JSON.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreRows<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    let json = emu.store_rows();
    java_string(&mut env, &json)
}

/// A title's picture as PNG bytes, or null until it has come.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStorePicture<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    id: JString,
) -> JByteArray<'a> {
    let emu = emu!(handle, JByteArray::from(JObject::null()));
    let picture = rust_string(&mut env, &id).and_then(|id| emu.store_picture(&id));
    match picture.map(|png| env.byte_array_from_slice(&png)) {
        Some(Ok(arr)) => arr,
        _ => JByteArray::from(JObject::null()),
    }
}

/// Load a title. Returns what to tell the person, or throws and returns null.
#[no_mangle]
pub extern "system" fn Java_org_retrostack_trs80_Native_nativeStoreLoad<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass,
    handle: jlong,
    id: JString,
) -> JString<'a> {
    let emu = emu!(handle, JString::from(JObject::null()));
    let done = rust_string(&mut env, &id)
        .ok_or_else(|| String::from("no title was named"))
        .and_then(|id| emu.store_load(&id));
    said(&mut env, done)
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
    let emu = emu!(handle, JString::from(JObject::null()));
    let done = rust_string(&mut env, &id)
        .ok_or_else(|| String::from("no title was named"))
        .and_then(|id| emu.store_switch(&id));
    said(&mut env, done)
}

/// What to tell the person, or the reason thrown and null returned.
fn said<'a>(env: &mut JNIEnv<'a>, done: Result<String, String>) -> JString<'a> {
    match done {
        Ok(said) => java_string(env, &said),
        Err(e) => throw(env, &e, JString::from(JObject::null())),
    }
}

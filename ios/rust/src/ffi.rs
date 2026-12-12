//! The C ABI. Type conversion, and nothing else.
//!
//! Every function here does the same three things: take the handle back as a reference,
//! call one method on [`Emu`], and turn the answer into something C can hold. No decision
//! about what the emulator *does* is made in this file — that is all in [`crate::emu`],
//! where it can be tested on a development machine with no device attached.
//!
//! # The handle
//!
//! Swift holds an `OpaquePointer`: a `Box<Emu>` leaked by [`trs80_new`] and reclaimed by
//! [`trs80_free`]. That is the only arrangement that works when the Swift side owns the
//! lifetime and can drop its reference at a moment this side does not choose.
//!
//! A null handle means "already freed" and every function returns a default rather than
//! dereferencing it. This is not defensive padding: a SwiftUI view's `onDisappear` and an
//! object's `deinit` both run, in an order the runtime picks.
//!
//! # Strings
//!
//! Anything that returns text returns a `char *` the caller **must** pass back to
//! [`trs80_string_free`]. Swift cannot free a Rust allocation — they are different
//! allocators, and `free()` on a pointer from Rust's is undefined behaviour that usually
//! works, which is the worst kind. The Swift wrapper does this in one place so no call
//! site has to remember.
//!
//! # Panics
//!
//! Every entry point that reaches the machine is wrapped in `catch_unwind`. Those that
//! cannot panic are not: the build's constants, freeing a string or an audio port, reading
//! the last error or a panic's detail, and the audio pull, which must not take the lock that
//! recording an error needs. Unwinding across an FFI boundary is undefined behaviour, and a `staticlib` linked into a Swift binary would take the whole
//! process with it — so a panic becomes a returned error, which the app shows on the
//! status bar. The last message is kept so the app can ask what happened, and the panic's own
//! thread, place and message are kept apart from it, for the app's log.

use crate::abi;
use crate::audio::AudioPort;
use crate::emu::Emu;
use crate::frame::{Look, FRAME_BYTES};
use crate::keys;
use crate::panics;
use crate::said;
use std::cell::RefCell;
use std::ffi::{c_char, c_double, c_float, c_int, c_uchar, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

thread_local! {
    /// Why the last call on this thread failed, for [`trs80_last_error`].
    ///
    /// The thread's own, and cleared as every call starts, so it is always the reason for the
    /// call just made. It was one global slot that only reading emptied: a reason the app did
    /// not read, from a call that answers nothing, stayed there and was shown later against an
    /// unrelated failure. The app makes its calls and reads the reason on its main thread; the
    /// audio render block, the one other thread, records nothing.
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn remember(message: impl Into<String>) {
    LAST_ERROR.with_borrow_mut(|slot| *slot = Some(message.into()));
}

/// Run an entry point, starting with no reason left over, and turning a panic into a recorded
/// error and the fallback value.
///
/// The error is the one sentence both phones say. The panic's thread, place and message are
/// kept by the hook [`trs80_new`] installs, for [`trs80_panic_detail`]: reading them out of
/// the payload here would miss every panic on a thread that is not an entry point's.
fn guarded<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    LAST_ERROR.with_borrow_mut(|slot| *slot = None);
    keeping(fallback, body)
}

/// [`guarded`] without clearing the reason, for the two calls that read what the last one left.
fn keeping<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(v) => v,
        Err(_) => {
            remember(panics::SAID);
            fallback
        }
    }
}

/// Borrow the machine behind a handle, or return the fallback.
///
/// What this hands out is a `&mut Emu`, so only one thread may be in here with a handle at a
/// time: the app's own. A rebuild replaces the machine behind it whole. The audio render block
/// pulls from a port of its own instead, from `trs80_audio_port`, and never comes through here.
macro_rules! emu {
    ($handle:expr) => {
        // SAFETY: every entry that uses this is `unsafe`, and its caller promises the
        // handle is null or live and used by one thread at a time (trs80.h). Null is
        // `None`, and returns.
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return,
        }
    };
    ($handle:expr, $fallback:expr) => {
        // SAFETY: every entry that uses this is `unsafe`, and its caller promises the
        // handle is null or live and used by one thread at a time (trs80.h). Null is
        // `None`, and returns.
        match unsafe { ($handle as *mut Emu).as_mut() } {
            Some(e) => e,
            None => return $fallback,
        }
    };
}

/// A `&str` from a C string, or `None` for null or invalid UTF-8.
///
/// # Safety
///
/// `p` must be null or a valid NUL-terminated string that outlives the call.
unsafe fn borrow<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

/// A Rust string as a `char *` the caller frees. Null on failure.
fn hand_over(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(c) => c.into_raw(),
        // Only if the string contained an interior NUL, which none of ours can — but
        // returning null beats panicking inside a conversion.
        Err(_) => std::ptr::null_mut(),
    }
}

/// Free a string this library handed out.
///
/// # Safety
///
/// `p` must be null, or a pointer returned by this library and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn trs80_string_free(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}

/// Why the last call on this thread failed, or null. Takes it, and the next call clears it
/// anyway. The caller frees it.
#[no_mangle]
pub extern "C" fn trs80_last_error() -> *mut c_char {
    keeping(std::ptr::null_mut(), || {
        LAST_ERROR
            .with_borrow_mut(Option::take)
            .map_or(std::ptr::null_mut(), hand_over)
    })
}

/// The last panic's thread, place and message, from any thread, or null. Takes it: a second call
/// returns null. The caller frees it. The app logs it; what a person is shown is the sentence in
/// [`trs80_last_error`].
#[no_mangle]
pub extern "C" fn trs80_panic_detail() -> *mut c_char {
    keeping(std::ptr::null_mut(), || {
        panics::take().map_or(std::ptr::null_mut(), hand_over)
    })
}

// ---- lifetime -----------------------------------------------------------------------

/// Start a machine.
///
/// `config` may be null or empty for the default, a preset's name, or a whole machine as
/// JSON. Returns null on failure, with the reason in [`trs80_last_error`].
///
/// # Safety
///
/// `root` and `config` must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn trs80_new(
    root: *const c_char,
    config: *const c_char,
    green: bool,
    scanlines: bool,
) -> *mut c_void {
    // The first machine installs the hook that keeps a panic's detail. Nothing is written
    // anywhere by it: the app asks.
    panics::install(|_| {});
    guarded(std::ptr::null_mut(), || {
        let Some(root) = borrow(root) else {
            remember(said::NO_STORAGE);
            return std::ptr::null_mut();
        };
        let spec = borrow(config).unwrap_or("").trim();
        // A name or a document: the first character tells them apart, because a machine
        // is always an object and no preset starts with a brace.
        // A saved machine is read leniently: one from an earlier build may lack fields this
        // one has, which are filled in from the default, and the app is told so once.
        let (cfg, note) = match abi::config_of_spec(spec, true) {
            Ok(c) => c,
            Err(e) => {
                remember(e);
                return std::ptr::null_mut();
            }
        };
        match Emu::new(cfg, PathBuf::from(root), Look { green, scanlines }) {
            Ok(mut e) => {
                e.note(note);
                Box::into_raw(Box::new(e)) as *mut c_void
            }
            Err(e) => {
                remember(e);
                std::ptr::null_mut()
            }
        }
    })
}

/// Stop the machine thread and free everything.
///
/// Idempotent for a null handle. The caller must not use the handle afterwards, and must
/// not call this while another thread is inside any other function here — which the app
/// guarantees by tearing the audio engine down first.
///
/// # Safety
///
/// `handle` must be null, or a handle from [`trs80_new`] that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn trs80_free(handle: *mut c_void) {
    if handle.is_null() {
        return;
    }
    let emu = Box::from_raw(handle as *mut Emu);
    // Not `guarded`: this is the teardown path, and a panic here would be caught only to
    // leak the session's thread. Letting it abort is the honest outcome.
    emu.shutdown();
}

/// Power-cycle with a different configuration. `true` on success.
///
/// A Model I cannot gain RAM while it is running — the ROM sizes memory once, at
/// power-on — so this is a power cycle and the app says so.
///
/// # Safety
///
/// `handle` must be valid or null; `config` a valid NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn trs80_reconfigure(
    handle: *mut c_void,
    config: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(text) = borrow(config) else {
            remember(said::NO_MACHINE);
            return std::ptr::null_mut();
        };
        // What to tell the person: that it was rebuilt, what went back in and what did not.
        handed(emu.reconfigure_spec(text))
    })
}

// ---- drawing --------------------------------------------------------------------------

/// Copy the current picture into `out`, which must hold at least [`trs80_frame_bytes`].
///
/// A buffer the caller allocates once and reuses, so a frame is one `memcpy`. Allocating
/// 590 KB per frame is a visible battery cost on a phone before it is a stutter.
///
/// # Safety
///
/// `out` must be writable for `len` bytes and must not alias anything else in use.
#[no_mangle]
pub unsafe extern "C" fn trs80_frame(handle: *mut c_void, out: *mut c_uchar, len: usize) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        let pixels = emu.frame();
        // Against what is copied, not the size a frame should be: the two agree today, and a
        // check on one guarding a copy of the other would stop meaning anything if they did not.
        if out.is_null() || len < pixels.len() {
            remember("the frame buffer is too small for a picture");
            return false;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, pixels.len());
        true
    })
}

/// How many bytes a frame needs, so the app can size its buffer without repeating the
/// arithmetic — and cannot get it wrong.
#[no_mangle]
pub extern "C" fn trs80_frame_bytes() -> usize {
    FRAME_BYTES
}

/// The picture's dimensions, in texture rows rather than emulated dot rows.
#[no_mangle]
pub extern "C" fn trs80_frame_width() -> c_int {
    crate::frame::SCREEN_W as c_int
}

#[no_mangle]
pub extern "C" fn trs80_frame_height() -> c_int {
    (crate::frame::SCREEN_H * crate::frame::ROWS_PER_DOT) as c_int
}

/// The numbers the app reads every frame: eight integers and three reals.
///
/// Two plain arrays rather than a struct, so the ABI carries no layout the two sides have
/// to agree on beyond "eight and three" — a struct field reordered on one side only is
/// silent, and this is the call on the draw path.
///
/// `longs` is cycles, PC, SP, halted, paused, wide, vramVersion, audioDropped.
/// `doubles` is emulated milliseconds, measured MHz, speed (0.0 meaning Max).
///
/// # Safety
///
/// `longs` must be writable for 8 `u64` and `doubles` for 3 `f64`.
#[no_mangle]
pub unsafe extern "C" fn trs80_status(
    handle: *mut c_void,
    longs: *mut u64,
    doubles: *mut c_double,
) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        if longs.is_null() || doubles.is_null() {
            return false;
        }
        let (l, d) = emu.status_packed();
        std::ptr::copy_nonoverlapping(l.as_ptr(), longs, l.len());
        std::ptr::copy_nonoverlapping(d.as_ptr(), doubles, d.len());
        true
    })
}

/// The seven lamps, a byte each: level in the low two bits, flashing in bit 2.
///
/// # Safety
///
/// `out` must be writable for seven bytes.
#[no_mangle]
pub unsafe extern "C" fn trs80_lamps(handle: *mut c_void, out: *mut c_uchar) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        if out.is_null() {
            return false;
        }
        let row = emu.lamps();
        std::ptr::copy_nonoverlapping(row.as_ptr(), out, row.len());
        true
    })
}

/// How many lamps there are, so the app's buffer cannot be short.
#[no_mangle]
pub extern "C" fn trs80_lamp_count() -> c_int {
    crate::lamps::Which::ALL.len() as c_int
}

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_set_look(handle: *mut c_void, green: bool, scanlines: bool) {
    guarded((), || {
        let emu = emu!(handle);
        emu.set_look(Look { green, scanlines });
    })
}

// ---- input ----------------------------------------------------------------------------

/// One matrix position, down or up. `code` is `row * 8 + bit`.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_key(handle: *mut c_void, code: c_int, down: bool, source: c_int) {
    guarded((), || {
        let emu = emu!(handle);
        let Some(source) = keys::Source::from_code(source) else {
            remember(format!("no input source {source}"));
            return;
        };
        if let Err(e) = abi::key_code(code).and_then(|code| emu.key(code, down, source)) {
            remember(e);
        }
    })
}

/// One key pressed and let go after the ROM has seen it, for a screen reader's double-tap: see
/// `Emu::tap`.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_tap(handle: *mut c_void, code: c_int, shift_up: bool) {
    guarded((), || {
        let emu = emu!(handle);
        if let Err(e) = abi::key_code(code).and_then(|code| emu.tap(code, shift_up)) {
            remember(e);
        }
    })
}

// ---- writing assembly ---------------------------------------------------------------

/// Assemble a buffer, and optionally put it in the machine. Returns the report as JSON.
///
/// Never fails for a failed assembly: the problems are the result, each with its own line and
/// column, rather than one flattened sentence. The caller owns the string and frees it with
/// `trs80_string_free`.
///
/// # Safety
///
/// `handle` must be valid or null; `src` a valid NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn trs80_assemble(
    handle: *mut c_void,
    src: *const c_char,
    origin: c_int,
    inject: bool,
    run: bool,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let text = borrow(src).unwrap_or("");
        hand_over(emu.assemble(text, origin.clamp(0, 0xFFFF) as u16, inject, run))
    })
}

/// Classify one line of assembly into flat `start, length, kind` triples.
///
/// Writes at most `cap` ints into `out` and returns how many it *would* have written, so a
/// caller can size a buffer once and know when a line outgrew it. Static — no handle —
/// because it describes the language rather than a running machine.
///
/// # Safety
///
/// `line` must be null or a valid NUL-terminated string; `out` must be null or point at
/// `cap` writable `int32_t`s.
#[no_mangle]
pub unsafe extern "C" fn trs80_highlight(line: *const c_char, out: *mut i32, cap: usize) -> usize {
    guarded(0, || {
        let Some(text) = borrow(line) else { return 0 };
        let flat = crate::syntax::spans(text);
        if !out.is_null() && cap > 0 {
            let n = flat.len().min(cap);
            std::ptr::copy_nonoverlapping(flat.as_ptr(), out, n);
        }
        flat.len()
    })
}

/// Read a source file out of the app's storage. Null on failure, with the reason in
/// [`trs80_last_error`].
///
/// # Safety
///
/// `handle` must be valid or null; `name` a valid NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn trs80_read_source(
    handle: *mut c_void,
    name: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(name) = borrow(name) else {
            remember(said::NO_FILE);
            return std::ptr::null_mut();
        };
        handed(emu.read_source(name))
    })
}

/// Write one back.
///
/// # Safety
///
/// `handle` must be valid or null; `name` and `text` valid NUL-terminated strings or null.
#[no_mangle]
pub unsafe extern "C" fn trs80_write_source(
    handle: *mut c_void,
    name: *const c_char,
    text: *const c_char,
) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        let (Some(name), Some(text)) = (borrow(name), borrow(text)) else {
            remember(said::NAME_AND_TEXT);
            return false;
        };
        told(emu.write_source(name, text))
    })
}

// ---- the game pad -------------------------------------------------------------------

/// Store a pad, and return what had to be put right as one line per repair.
///
/// A blob that makes no sense is repaired rather than refused — see `pad::Pad::repair`.
/// The caller owns the string and frees it with `trs80_string_free`.
///
/// # Safety
///
/// `handle` must be valid or null; `json` a valid NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn trs80_set_pad(handle: *mut c_void, json: *const c_char) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let text = borrow(json).unwrap_or("").to_string();
        hand_over(emu.set_pad(&text).join("\n"))
    })
}

/// How the pad is configured now, as the same JSON `trs80_set_pad` takes.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_json(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        hand_over(emu.pad().to_json())
    })
}

/// Where the thumb is on the stick, as a fraction of its radius. `dy` is negative upwards.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_stick(handle: *mut c_void, dx: c_float, dy: c_float) {
    guarded((), || emu!(handle).pad_stick(dx, dy))
}

/// One of the right-hand buttons. Index 0 is the bottom one.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_button(handle: *mut c_void, index: c_int, down: bool) {
    guarded((), || emu!(handle).pad_button(index.max(0) as usize, down))
}

/// Everything the pad is holding, released.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_release(handle: *mut c_void) {
    guarded((), || emu!(handle).pad_release())
}

/// What the pad is holding, as a mask of matrix positions, for the app to draw pressed.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_lit(handle: *mut c_void) -> u64 {
    guarded(0, || emu!(handle, 0).pad_lit())
}

/// A game controller's control pressed or let go, by its number (`TRS80_PAD_CONTROL_*`).
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_control(handle: *mut c_void, control: c_int, down: bool) {
    guarded((), || abi::pad_control(emu!(handle), control, down))
}

/// A game controller's axes: each stick's across and down, the hat's, and both triggers, `count`
/// of them at most `TRS80_PAD_AXES`.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time, and
/// `axes` null or readable for `count` floats.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_axes(handle: *mut c_void, axes: *const c_float, count: c_int) {
    guarded((), || {
        if axes.is_null() {
            return;
        }
        let n = (count.max(0) as usize).min(abi::PAD_AXES as usize);
        // SAFETY: the caller promises `count` readable floats, and no more than that are read.
        let given = unsafe { std::slice::from_raw_parts(axes, n) };
        abi::pad_axes(emu!(handle), given)
    })
}

/// Make, switch to, rename or delete a game-pad profile (`TRS80_PAD_PROFILE_*`): the sentence
/// to show, or null with the reason in [`trs80_last_error`]. The caller frees it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time, and
/// `name` null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_pad_profile(
    handle: *mut c_void,
    op: c_int,
    index: c_int,
    name: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let name = borrow(name).unwrap_or("");
        handed(abi::pad_profile(emu, op, index, name))
    })
}

/// Where the ROM's cursor is, as `row << 8 | column`, or -1 when `4020` does not point into
/// video RAM. The drawn keyboard lifts that row above itself when it covers it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_cursor(handle: *mut c_void) -> i32 {
    guarded(-1, || abi::cursor_packed(emu!(handle, -1).cursor()))
}

/// Release everything held.
///
/// Called when the app loses focus: without it, backgrounding with a finger on a key
/// leaves that key down for ever, and the machine comes back repeating it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_release_all(handle: *mut c_void) {
    guarded((), || emu!(handle).release_all())
}

/// Type a string with the ROM's own key timings — for paste, not for the drawn keys.
///
/// # Safety
///
/// `text` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_type(handle: *mut c_void, text: *const c_char) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(text) = borrow(text) else {
            remember(said::NO_TEXT);
            return std::ptr::null_mut();
        };
        handed(emu.type_text(text))
    })
}

// ---- running --------------------------------------------------------------------------

/// `hard` false is the RESET button, wired to the Z80's NMI, which warm-starts BASIC with
/// the program intact. True is the power switch, which clears the RAM. They are genuinely
/// different and the app offers both.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_reset(handle: *mut c_void, hard: bool) {
    guarded((), || emu!(handle).reset(hard))
}

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_pause(handle: *mut c_void) {
    guarded((), || emu!(handle).pause())
}

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_resume(handle: *mut c_void) {
    guarded((), || emu!(handle).resume())
}

/// A multiple of 1.774 MHz. `0.0` is Max.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_set_speed(handle: *mut c_void, ratio: c_double) {
    guarded((), || emu!(handle).set_speed(ratio))
}

// ---- sound ------------------------------------------------------------------------------

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_set_audio(handle: *mut c_void, on: bool) {
    guarded((), || {
        let emu = emu!(handle);
        if let Err(e) = emu.set_audio(on) {
            remember(e);
        }
    })
}

/// A share of the machine's sound port, for the audio render block to pull from with
/// `trs80_audio_pull`. Null for a null handle. Taken on the app's thread when sound starts, and
/// let go with `trs80_audio_port_free` once the engine has stopped.
///
/// The render block pulled through the machine's handle, and the app's thread replaces the
/// machine whole on a rebuild: two threads on one machine, and the old ring dropped under a
/// pull in flight. The port is the same one through every rebuild, and lives until both the
/// machine and the app have let it go.
///
/// # Safety
///
/// `handle` must be null or a live handle.
#[no_mangle]
pub unsafe extern "C" fn trs80_audio_port(handle: *mut c_void) -> *mut c_void {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        Arc::into_raw(emu.audio_port()) as *mut c_void
    })
}

/// Fill a render block's buffer from a port. Returns how many frames were real; the rest is
/// silence, as is all of it for a null port or while sound is off.
///
/// Deliberately *not* wrapped in `catch_unwind`, unlike everything else here. The
/// wrapping itself is cheap, but recording an error takes a mutex, and a lock on the
/// audio thread is a priority inversion against a thread the scheduler has promised the
/// CPU to. Nothing on this path can panic: it is a bounds-checked copy out of a
/// preallocated ring.
///
/// # Safety
///
/// `port` must be null or a port from `trs80_audio_port` not yet freed, and `out` writable
/// for `frames` floats.
#[no_mangle]
pub unsafe extern "C" fn trs80_audio_pull(
    port: *const c_void,
    out: *mut c_float,
    frames: usize,
) -> usize {
    if out.is_null() {
        return 0;
    }
    let out = std::slice::from_raw_parts_mut(out, frames);
    match (port as *const AudioPort).as_ref() {
        Some(port) => port.pull(out),
        None => {
            // Silence rather than whatever was in the buffer: a caller that got a stale
            // buffer back would play the last thing the game produced, on a loop.
            out.fill(0.0);
            0
        }
    }
}

/// Let go of a port from `trs80_audio_port`. Null is ignored.
///
/// # Safety
///
/// `port` must be null or a port from `trs80_audio_port`, freed once, after the last pull.
#[no_mangle]
pub unsafe extern "C" fn trs80_audio_port_free(port: *mut c_void) {
    if !port.is_null() {
        drop(Arc::from_raw(port as *const AudioPort));
    }
}

// ---- files --------------------------------------------------------------------------

/// Every one-name file operation, dispatched on `op`. See the `TRS80_OP_` constants. Returns
/// the sentence to show, which the caller frees, or null with the reason in
/// `trs80_last_error`.
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_file(
    handle: *mut c_void,
    op: c_int,
    index: c_int,
    name: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let name = borrow(name).unwrap_or("");
        handed(emu.file_op(op, index, name))
    })
}

/// Load a `.cmd`, `.bas` or `.asm`. Returns JSON — `{"said": "...", "entry": 32512}` — or
/// null. The caller frees it.
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_load_program(
    handle: *mut c_void,
    name: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(name) = borrow(name) else {
            remember(said::NO_PROGRAM);
            return std::ptr::null_mut();
        };
        match emu.load_program(name) {
            Ok((said, entry)) => {
                hand_over(serde_json::json!({ "said": said, "entry": entry }).to_string())
            }
            Err(e) => {
                remember(e);
                std::ptr::null_mut()
            }
        }
    })
}

/// Add a file to the library without replacing one that is there. Returns JSON, which the
/// caller frees: `{"path": "media/x (2).dsk", "said": "…"}`. NULL on failure, with the reason
/// in `trs80_last_error`.
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated string, and `bytes` null or readable for
/// `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn trs80_add_to_library(
    handle: *mut c_void,
    name: *const c_char,
    bytes: *const c_uchar,
    len: usize,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(name) = borrow(name) else {
            remember(said::NO_FILE);
            return std::ptr::null_mut();
        };
        let bytes = match bytes.is_null() {
            true => &[][..],
            false => std::slice::from_raw_parts(bytes, len),
        };
        match emu.add_to_library(name, bytes) {
            Ok((path, said)) => {
                hand_over(serde_json::json!({ "path": path, "said": said }).to_string())
            }
            Err(e) => {
                remember(e);
                std::ptr::null_mut()
            }
        }
    })
}

/// Move one Setup control on a machine being edited: `config` is the machine as JSON, `edit` the
/// control and its value. Answers the machine it makes, with notes, as JSON. Needs no machine.
///
/// # Safety
///
/// `config` and `edit` must each be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_edit_config(
    config: *const c_char,
    edit: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let (Some(config), Some(edit)) = (borrow(config), borrow(edit)) else {
            remember("no machine or no control was given");
            return std::ptr::null_mut();
        };
        handed(trs80_mobile::setup::edit_config(config, edit))
    })
}

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_start_at(handle: *mut c_void, addr: c_int) {
    guarded((), || {
        let emu = emu!(handle);
        if let Err(e) = emu.start_at(addr as u16) {
            remember(e);
        }
    })
}

/// Write the screen out as a PNG and return where it landed. An empty name is a new file in
/// `shots/`, never one already there. The caller frees it.
///
/// # Safety
///
/// `name` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_screenshot(handle: *mut c_void, name: *const c_char) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(name) = borrow(name) else {
            remember(said::NO_FILE);
            return std::ptr::null_mut();
        };
        match emu.screenshot(name) {
            Ok(p) => hand_over(p.display().to_string()),
            Err(e) => {
                remember(e);
                std::ptr::null_mut()
            }
        }
    })
}

/// Every readout that comes back as text. The caller frees it.
#[no_mangle]
pub extern "C" fn trs80_text(
    handle: *mut c_void,
    what: c_int,
    addr: c_int,
    count: c_int,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        // Those that describe the build rather than a machine answer with no handle at all,
        // which is what lets a first-run screen offer a choice before starting one.
        if let Some(text) = abi::static_readout(what) {
            return hand_over(text);
        }
        let emu = emu!(handle, std::ptr::null_mut());
        handed(emu.readout(what, addr, count))
    })
}

// ---- the debugger ---------------------------------------------------------------------

/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_step(handle: *mut c_void) {
    guarded((), || emu!(handle).step())
}

/// One line: a call, a restart or a block move runs to the instruction after it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_step_over(handle: *mut c_void) {
    guarded((), || emu!(handle).step_over())
}

// ---- the debugger in the editor ---------------------------------------------------------

/// The editor's buffer changed; `new_document` when it is a different file altogether.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_edited(handle: *mut c_void, new_document: bool) {
    guarded((), || emu!(handle).edited(new_document))
}

/// A tap on a line number. Returns the line that changed, which is the next line that emits
/// anything when the tap was on one that does not; 0 for a freed machine.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_toggle_break(handle: *mut c_void, line: c_int) -> c_int {
    guarded(0, || {
        emu!(handle, 0).toggle_break(line.max(1) as u32) as c_int
    })
}

/// What the word at a place in the editor's source holds, as JSON, or `null`. Places are UTF-16
/// units, as an `NSString` counts them. The caller frees it.
///
/// # Safety
///
/// `source` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_inspect(
    handle: *mut c_void,
    source: *const c_char,
    at: c_int,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        hand_over(emu.inspect(borrow(source).unwrap_or(""), at.max(0) as usize))
    })
}

/// Watch a range for writes or reads, or stop watching it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_watch(
    handle: *mut c_void,
    lo: c_int,
    hi: c_int,
    write: bool,
    on: bool,
) {
    guarded((), || {
        emu!(handle).watch(
            lo.clamp(0, 0xFFFF) as u16,
            hi.clamp(0, 0xFFFF) as u16,
            write,
            on,
        )
    })
}

/// A page of memory as JSON, with what the bytes at `cursor` read as. The caller frees it.
#[no_mangle]
pub extern "C" fn trs80_memory(
    handle: *mut c_void,
    at: c_int,
    rows: c_int,
    width: c_int,
    cursor: c_int,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        hand_over(emu.memory(
            at as u16,
            rows.clamp(1, 0xFFFF) as u16,
            width.clamp(1, 0xFFFF) as u16,
            cursor as u16,
        ))
    })
}

/// Where `needle` next appears at or after `from`.
///
/// -1 for nowhere. -2 when the needle cannot be read, with the reason — which says how to write
/// one — in `trs80_last_error`. Android's binding throws the reason instead, so it has no -2:
/// the two differ only in how the refusal reaches the app.
///
/// # Safety
///
/// `needle` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_find(
    handle: *mut c_void,
    needle: *const c_char,
    from: c_int,
) -> c_int {
    guarded(-1, || {
        let emu = emu!(handle, -1);
        let Some(needle) = borrow(needle) else {
            remember(said::NOTHING_TO_FIND);
            return -2;
        };
        match emu.find(needle, from as u16) {
            Ok(Some(at)) => at as c_int,
            Ok(None) => -1,
            Err(e) => {
                remember(e);
                -2
            }
        }
    })
}

// ---- the RetroStore ---------------------------------------------------------------------

/// Start fetching the store's catalogue, or with `again`, ask again for whatever failed.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_open(handle: *mut c_void, again: bool) {
    guarded((), || {
        let emu = emu!(handle);
        match again {
            true => emu.store_retry(),
            false => emu.store_open(),
        }
    })
}

/// The next request to make, as JSON, or null when there is none to make yet. The caller
/// frees it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_next(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.store_next().map_or(std::ptr::null_mut(), hand_over)
    })
}

/// The answer to request `ticket`, as [`trs80_chat_done`]'s is: with `why` null, `status` and
/// the `len` bytes at `bytes`, which may be null when `len` is 0, whatever the status. Otherwise
/// `why` none came. An empty answer is told apart by `why` rather than by a null `bytes`, which
/// is what an empty buffer can arrive as.
///
/// # Safety
///
/// `bytes` must be null or readable for `len` bytes, and `why` null or a valid
/// NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_done(
    handle: *mut c_void,
    ticket: u64,
    status: c_int,
    bytes: *const c_uchar,
    len: usize,
    why: *const c_char,
) {
    guarded((), || {
        let emu = emu!(handle);
        let status = status.clamp(0, u16::MAX as c_int) as u16;
        let answer = match (why.is_null(), bytes.is_null()) {
            (false, _) => Err(borrow(why).unwrap_or("the request failed").to_string()),
            (true, true) => Ok((status, Vec::new())),
            (true, false) => Ok((status, std::slice::from_raw_parts(bytes, len).to_vec())),
        };
        emu.store_done(ticket, answer);
    })
}

/// What the store's tab shows, as JSON. The caller frees it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_rows(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        hand_over(emu.store_rows())
    })
}

/// A title's picture, as PNG bytes. Returns its length, and copies it into `out` when `cap`
/// is at least that, so a caller asks once with no buffer to learn the size. 0 until it has
/// come.
///
/// # Safety
///
/// `id` must be null or a valid NUL-terminated string, and `out` null or writable for `cap`
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_picture(
    handle: *mut c_void,
    id: *const c_char,
    out: *mut c_uchar,
    cap: usize,
) -> usize {
    guarded(0, || {
        let emu = emu!(handle, 0);
        let Some(png) = borrow(id).and_then(|id| emu.store_picture(id)) else {
            return 0;
        };
        if !out.is_null() && cap >= png.len() {
            std::ptr::copy_nonoverlapping(png.as_ptr(), out, png.len());
        }
        png.len()
    })
}

/// Load a title. Returns what to tell the person, or null with the reason in
/// [`trs80_last_error`]. The caller frees it.
///
/// # Safety
///
/// `id` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_load(handle: *mut c_void, id: *const c_char) -> *mut c_char {
    said(handle, id, Emu::store_load)
}

/// Rebuild the machine so a title can load. Returns what to tell the person, or null with
/// the reason in [`trs80_last_error`]. The caller frees it.
///
/// # Safety
///
/// `id` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_store_switch(handle: *mut c_void, id: *const c_char) -> *mut c_char {
    said(handle, id, Emu::store_switch)
}

/// What to tell the person after `act` on title `id`, or null with the reason remembered.
///
/// # Safety
///
/// `id` must be null or a valid NUL-terminated string.
unsafe fn said(
    handle: *mut c_void,
    id: *const c_char,
    act: fn(&mut Emu, &str) -> Result<String, String>,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let Some(id) = borrow(id) else {
            remember(said::NO_TITLE);
            return std::ptr::null_mut();
        };
        handed(act(emu, id))
    })
}

// ---- the chat ---------------------------------------------------------------------------

/// Moves on whenever anything the Chat tab shows changes. 0 before the chat has begun.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_version(handle: *mut c_void) -> u64 {
    guarded(0, || {
        let emu = emu!(handle, 0);
        emu.chat_version()
    })
}

/// Ask the model. False while a question is being answered, or before the chat has begun.
///
/// # Safety
///
/// `prompt` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_ask(handle: *mut c_void, prompt: *const c_char) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        emu.chat_ask(borrow(prompt).unwrap_or(""))
    })
}

/// The next job, as JSON, or null while there is none. Never holds a key. The caller frees it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_next(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.chat_next().map_or(std::ptr::null_mut(), hand_over)
    })
}

/// The answer to request `ticket`. With `why` null, it is `status` and the `len` bytes at
/// `body`, whatever the status: an error's body says what went wrong. Otherwise `why` no answer
/// came, and `status` says which kind of none: `CHAT_NO_ANSWER`, or one of the `CHAT_` reasons
/// the key could not be had, when the request never went. An empty body is an answer, so it is
/// told apart by `why` rather than by a null `body`, which is what an empty buffer can arrive as.
///
/// # Safety
///
/// `body` must be null or readable for `len` bytes, and `why` null or a valid NUL-terminated
/// string.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_done(
    handle: *mut c_void,
    ticket: u64,
    status: c_int,
    body: *const c_uchar,
    len: usize,
    why: *const c_char,
) {
    guarded((), || {
        let emu = emu!(handle);
        let answer = match why.is_null() {
            true => {
                let body = match body.is_null() {
                    true => Vec::new(),
                    false => std::slice::from_raw_parts(body, len).to_vec(),
                };
                Ok(Ok((status.clamp(0, u16::MAX as c_int) as u16, body)))
            }
            false => {
                let why = borrow(why).unwrap_or("the request failed").to_string();
                abi::missed(status, why).map(Err)
            }
        };
        match answer {
            Ok(answer) => emu.chat_done(ticket, answer),
            Err(trouble) => emu.chat_unsent(ticket, trouble),
        }
    })
}

/// Answer an editor job with the source as it is. The new source, when the call changed it, or
/// null. The caller frees it.
///
/// # Safety
///
/// `source` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_editor(
    handle: *mut c_void,
    ticket: u64,
    source: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.chat_editor(ticket, borrow(source).unwrap_or(""))
            .map_or(std::ptr::null_mut(), hand_over)
    })
}

/// The source as it was before the model's edits, or null when there is nothing to undo. The
/// caller frees it.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_undo(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.chat_undo().map_or(std::ptr::null_mut(), hand_over)
    })
}

/// What there is to tell the person once the app is up, once, or null: that the machine it
/// saved came from an earlier version and was filled in.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_take_note(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.take_note().map_or(std::ptr::null_mut(), hand_over)
    })
}

/// Keep the chat's downloaded skills in the file at `path`, and use the ones kept there. The app
/// chooses it, in its own container and outside the Documents folder the model's file tool works
/// in. Nothing is fetched: only the skills' Check and Download go to GitHub.
///
/// # Safety
///
/// `path` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_keep(handle: *mut c_void, path: *const c_char) {
    guarded((), || {
        let emu = emu!(handle);
        if let Some(path) = borrow(path) {
            emu.chat_keep(PathBuf::from(path));
        }
    })
}

/// The person typed in the editor, pressed Stop, Clear, or one of the skills' Check and Download:
/// one call, for the five buttons.
///
/// # Safety
///
/// `handle` must be null or a live handle from [`trs80_new`], used by one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_do(handle: *mut c_void, what: c_int) {
    guarded((), || {
        let emu = emu!(handle);
        if let Err(e) = emu.chat_do(what) {
            remember(e);
        }
    })
}

/// Begin the chat with what the app remembered: the provider (by id), model and Ollama address,
/// and the Ollama addresses off the device confirmed on an earlier run, as a JSON array. False,
/// with the reason in `trs80_last_error`, for a provider there is no such thing as.
///
/// # Safety
/// `handle` is null or a live handle from `trs80_new`; each string is null or a NUL-terminated
/// C string that outlives the call.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_begin(
    handle: *mut c_void,
    provider: *const c_char,
    model: *const c_char,
    address: *const c_char,
    confirmed: *const c_char,
) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        let text = |p| borrow(p).unwrap_or("");
        told(emu.chat_begin(text(provider), text(model), text(address), text(confirmed)))
    })
}

/// Change the chat's settings: `action` and its `value`, as `Emu::chat_settings_do` takes them.
/// False, with the reason in `trs80_last_error`, for an action there is none of, or before the
/// chat has begun.
///
/// # Safety
/// `handle` is null or a live handle from `trs80_new`; each string is null or a NUL-terminated
/// C string that outlives the call.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_settings(
    handle: *mut c_void,
    action: *const c_char,
    value: *const c_char,
) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        let text = |p| borrow(p).unwrap_or("");
        told(emu.chat_settings_do(text(action), text(value)))
    })
}

/// The next thing the chat's settings ask of the app, as JSON, or NULL when there is nothing.
/// Caller frees.
///
/// # Safety
/// `handle` is null or a live handle from `trs80_new`.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_want(handle: *mut c_void) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        emu.chat_settings_want()
            .map_or(std::ptr::null_mut(), hand_over)
    })
}

/// The app's answer to one of the settings' wants, as `Emu::chat_settings_answer` takes it.
///
/// # Safety
/// `handle` is null or a live handle from `trs80_new`; each string is null or a NUL-terminated
/// C string that outlives the call.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_answer(
    handle: *mut c_void,
    want: *const c_char,
    provider: *const c_char,
    outcome: *const c_char,
    why: *const c_char,
) -> bool {
    guarded(false, || {
        let emu = emu!(handle, false);
        let text = |p| borrow(p).unwrap_or("");
        told(emu.chat_settings_answer(text(want), text(provider), text(outcome), text(why)))
    })
}

/// The key typed for `provider` that its check carries, or NULL once the form is not checking.
/// Caller frees.
///
/// # Safety
/// `handle` is null or a live handle from `trs80_new`; `provider` is null or a NUL-terminated C
/// string that outlives the call.
#[no_mangle]
pub unsafe extern "C" fn trs80_chat_typed_key(
    handle: *mut c_void,
    provider: *const c_char,
) -> *mut c_char {
    guarded(std::ptr::null_mut(), || {
        let emu = emu!(handle, std::ptr::null_mut());
        let provider = borrow(provider).unwrap_or("");
        emu.chat_typed_key(provider)
            .map_or(std::ptr::null_mut(), hand_over)
    })
}

/// True for done, or false with the reason remembered.
fn told(done: Result<(), String>) -> bool {
    match done {
        Ok(()) => true,
        Err(e) => {
            remember(e);
            false
        }
    }
}

/// A string handed over, or null with the reason remembered.
fn handed(answer: Result<String, String>) -> *mut c_char {
    match answer {
        Ok(s) => hand_over(s),
        Err(e) => {
            remember(e);
            std::ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::*;
    use std::ffi::CString;

    fn root(name: &str) -> CString {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-ffi-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        CString::new(p.display().to_string()).unwrap()
    }

    /// A null handle is answered, not dereferenced.
    ///
    /// **This is the test that keeps ordinary teardown from being a crash report.** A
    /// SwiftUI view's `onDisappear` and an object's `deinit` both run, in an order the
    /// runtime picks, and a frame already in flight can reach any of these after the free.
    #[test]
    fn a_freed_machine_answers_instead_of_crashing() {
        let null = std::ptr::null_mut();
        let mut pixels = vec![0u8; FRAME_BYTES];
        let mut lamps = [0u8; 7];
        let mut longs = [0u64; 8];
        let mut doubles = [0f64; 3];

        // SAFETY: a null handle, which every entry answers without reading anything, and
        // buffers and strings that outlive the calls.
        unsafe {
            assert!(!trs80_frame(null, pixels.as_mut_ptr(), pixels.len()));
            assert!(!trs80_lamps(null, lamps.as_mut_ptr()));
            assert!(!trs80_status(
                null,
                longs.as_mut_ptr(),
                doubles.as_mut_ptr()
            ));
            assert!(trs80_file(null, OP_FLUSH_DISKS, 0, std::ptr::null()).is_null());
            assert!(trs80_text(null, TEXT_DETAILS, 0, 0).is_null());
            assert!(trs80_text(null, TEXT_DEBUG, 0, 0).is_null());
            assert!(trs80_memory(null, 0, 8, 8, 0).is_null());
            let needle = CString::new("3E 05").unwrap();
            assert_eq!(trs80_find(null, needle.as_ptr(), 0), -1);
            assert_eq!(trs80_toggle_break(null, 3), 0);
            assert_eq!(trs80_cursor(null), -1);
            trs80_pad_control(null, 4, true);
            assert!(trs80_pad_profile(null, 1, 0, std::ptr::null()).is_null());
            trs80_pad_axes(null, [0f32; 8].as_ptr(), 8);
            let source = CString::new("LD A,(HL)").unwrap();
            assert!(trs80_inspect(null, source.as_ptr(), 6).is_null());
            let id = CString::new("g").unwrap();
            assert!(trs80_store_next(null).is_null());
            assert!(trs80_store_rows(null).is_null());
            assert_eq!(
                trs80_store_picture(null, id.as_ptr(), std::ptr::null_mut(), 0),
                0
            );
            assert!(trs80_store_load(null, id.as_ptr()).is_null());
            assert!(trs80_store_switch(null, id.as_ptr()).is_null());
            assert!(!trs80_chat_begin(
                null,
                id.as_ptr(),
                id.as_ptr(),
                id.as_ptr(),
                id.as_ptr()
            ));
            assert!(!trs80_chat_settings(null, id.as_ptr(), id.as_ptr()));
            assert!(trs80_chat_want(null).is_null());
            assert!(!trs80_chat_answer(
                null,
                id.as_ptr(),
                id.as_ptr(),
                id.as_ptr(),
                id.as_ptr()
            ));
            assert!(trs80_chat_typed_key(null, id.as_ptr()).is_null());
            assert_eq!(trs80_chat_version(null), 0);
            assert!(!trs80_chat_ask(null, id.as_ptr()));
            assert!(trs80_chat_next(null).is_null());
            assert!(trs80_chat_editor(null, 1, id.as_ptr()).is_null());
            assert!(trs80_chat_undo(null).is_null());
            assert!(trs80_text(null, TEXT_CHAT, 0, 0).is_null());
            // And the ones that return nothing simply return.
            trs80_key(null, 0, true, 0);
            trs80_tap(null, 0, false);
            trs80_reset(null, false);
            trs80_step(null);
            trs80_step_over(null);
            trs80_edited(null, true);
            trs80_watch(null, 0x3C00, 0x3FFF, true, true);
            trs80_store_open(null, false);
            trs80_store_done(null, 1, 200, std::ptr::null(), 0, std::ptr::null());
            trs80_chat_done(null, 1, 200, std::ptr::null(), 0, std::ptr::null());
            trs80_chat_do(null, CHAT_STOP);
            trs80_chat_do(null, CHAT_SKILLS_DOWNLOAD);
            trs80_chat_keep(null, std::ptr::null());
            trs80_free(null);
        }
    }

    /// The audio pull on a dead handle is silence, not whatever was in the buffer.
    ///
    /// A caller that got its buffer back untouched would play the last thing the game
    /// produced, on a loop, at full volume — which is what happens at exactly the moment
    /// the app is being torn down.
    #[test]
    fn a_freed_machine_plays_silence() {
        let mut buf = [0.75f32; 64];
        // SAFETY: a live port, and a buffer writable for the length given.
        let got = unsafe { trs80_audio_pull(std::ptr::null(), buf.as_mut_ptr(), buf.len()) };
        assert_eq!(got, 0);
        assert_eq!(buf, [0.0; 64], "a dead machine handed back stale audio");
        // SAFETY: a null handle, which the entry answers with null.
        assert!(unsafe { trs80_audio_port(std::ptr::null_mut()) }.is_null());
        // SAFETY: a port from `trs80_audio_port`, or null, freed once.
        unsafe { trs80_audio_port_free(std::ptr::null_mut()) };
    }

    /// The render block's port outlives the machine it came from: freeing the machine first
    /// leaves a port that plays silence, not freed memory.
    #[test]
    fn an_audio_port_outlives_its_machine() {
        let root = root("audio-port");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let port = unsafe { trs80_audio_port(handle) };
        assert!(!port.is_null());
        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
        let mut buf = [0.75f32; 32];
        assert_eq!(
            // SAFETY: a live port, and a buffer writable for the length given.
            unsafe { trs80_audio_pull(port, buf.as_mut_ptr(), buf.len()) },
            0
        );
        assert_eq!(buf, [0.0; 32]);
        // SAFETY: a port from `trs80_audio_port`, or null, freed once.
        unsafe { trs80_audio_port_free(port) };
    }

    /// A machine starts, draws, and frees.
    #[test]
    fn a_machine_starts_and_draws_through_the_abi() {
        let root = root("start");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null(), "the machine would not start");

        assert_eq!(trs80_frame_bytes(), FRAME_BYTES);
        let mut pixels = vec![0u8; trs80_frame_bytes()];
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_frame(handle, pixels.as_mut_ptr(), pixels.len()) });

        // A buffer one byte short is refused rather than overflowed.
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(!unsafe { trs80_frame(handle, pixels.as_mut_ptr(), FRAME_BYTES - 1) });

        let mut lamps = vec![0u8; trs80_lamp_count() as usize];
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_lamps(handle, lamps.as_mut_ptr()) });

        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// A configuration that cannot exist is refused, with the reason readable afterwards.
    ///
    /// Built the way the settings sheet builds one — read the machine back as JSON, change
    /// two fields, hand it in — rather than from a hand-written fragment. That is not
    /// incidental: `MachineConfig`'s serde has no field defaults, so a *partial* document
    /// is refused for missing a field rather than for describing an impossible machine,
    /// and a test written the short way would pass on the wrong error. The app always
    /// sends a whole machine, and this checks that path.
    #[test]
    fn a_machine_nobody_can_build_is_refused_with_a_reason() {
        let root = root("refuse");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let good = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!good.is_null());
        let json = trs80_text(good, TEXT_CONFIG, 0, 0);
        let mut cfg: serde_json::Value =
            // SAFETY: a non-null string this library returned, not yet freed.
            serde_json::from_str(unsafe { CStr::from_ptr(json) }.to_str().unwrap()).unwrap();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(json) };
        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(good) };

        // 48K with no Expansion Interface. Everything above 7FFF is on the EI bus, so this
        // is two switches the sheet can offer and a machine nobody can build.
        cfg["ram"] = serde_json::json!("K48");
        cfg["ei"] = serde_json::Value::Null;
        let bad = CString::new(cfg.to_string()).unwrap();

        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), bad.as_ptr(), false, false) };
        assert!(handle.is_null(), "an impossible machine started");

        let err = trs80_last_error();
        assert!(!err.is_null(), "no reason was recorded");
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(err) }.to_str().unwrap().to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(err) };
        assert!(
            text.contains("Expansion Interface"),
            "the reason should name what is missing: {text}"
        );

        // And it is taken, not left to be reported twice — the app clears the status bar
        // by reading, so a sticky error would follow it around.
        let again = trs80_last_error();
        assert!(again.is_null(), "the error was reported a second time");
    }

    /// A machine round-trips through JSON unchanged.
    ///
    /// The settings sheet's whole mechanism: read the machine out, change a field, hand it
    /// back. If the two directions are not exact, opening the sheet and pressing Apply
    /// without touching anything would quietly rebuild a different machine.
    #[test]
    fn a_machine_survives_the_trip_through_the_settings_sheet() {
        let root = root("roundtrip");
        let preset = CString::new("ei-48k-disk").unwrap();
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), preset.as_ptr(), false, false) };
        assert!(!handle.is_null());

        let json = trs80_text(handle, TEXT_CONFIG, 0, 0);
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(json) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(json) };

        let back = CString::new(text.clone()).unwrap();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let said = unsafe { trs80_reconfigure(handle, back.as_ptr()) };
        assert!(
            !said.is_null(),
            "the machine would not accept its own description"
        );
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(said) };

        let after = trs80_text(handle, TEXT_CONFIG, 0, 0);
        // SAFETY: a non-null string this library returned, not yet freed.
        let same = unsafe { CStr::from_ptr(after) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(after) };
        assert_eq!(text, same, "a machine changed by being written down");

        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// The text readouts that describe the build work with no machine at all.
    ///
    /// Which is what lets a first-run screen offer a choice of machines before one has
    /// been started.
    #[test]
    fn the_presets_and_the_keyboard_need_no_machine() {
        // The presets are a list; the keyboard is an object, because it carries the scale
        // every row shares and the machine's colours as well as the rows themselves.
        for (what, opens) in [
            (TEXT_PRESETS, '['),
            (TEXT_KEYBOARD, '{'),
            (TEXT_CHAT_PROVIDERS, '['),
        ] {
            let p = trs80_text(std::ptr::null_mut(), what, 0, 0);
            assert!(!p.is_null(), "readout {what} needed a machine");
            // SAFETY: a non-null string this library returned, not yet freed.
            let text = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
            // SAFETY: a string this library returned, freed once and not used again.
            unsafe { trs80_string_free(p) };
            assert!(
                text.starts_with(opens),
                "readout {what} should start with {opens:?}: {text}"
            );
            assert!(text.len() > 10, "readout {what} is empty");
        }
    }

    /// The debugger's calls work through the ABI: a mark, a load, the readout, and a search.
    ///
    /// The behaviour is `emu/`'s and tested there; this checks the crossing — that each call
    /// reaches it, and that an unreadable search is a -2 with a sentence rather than a -1 that
    /// would read as "not found".
    #[test]
    fn the_debugger_crosses_the_abi() {
        let root = root("debug");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());

        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert_eq!(unsafe { trs80_toggle_break(handle, 3) }, 3);
        let src = CString::new("\tORG\t7D00h\nGO:\tDI\n\tLD\tA,5\n\tEND\tGO\n").unwrap();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let out = unsafe { trs80_assemble(handle, src.as_ptr(), 0x7D00, true, false) };
        assert!(!out.is_null());
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(out) };

        let json = trs80_text(handle, TEXT_DEBUG, 0, 0);
        assert!(
            !json.is_null(),
            "the debug readout needs a machine and has one"
        );
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(json) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(json) };
        let debug: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(debug["breaks"], serde_json::json!([3]), "{debug}");

        let page = trs80_memory(handle, 0x7D00, 1, 8, 0x7D00);
        assert!(!page.is_null());
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(page) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(page) };
        let page: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(page["rows"][0]["bytes"][0], 0xF3, "the DI that was loaded");

        let found = CString::new("3E 05").unwrap();
        assert_eq!(
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe { trs80_find(handle, found.as_ptr(), 0x7000) },
            0x7D01
        );
        let nonsense = CString::new("not hex").unwrap();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert_eq!(unsafe { trs80_find(handle, nonsense.as_ptr(), 0) }, -2);
        let why = trs80_last_error();
        assert!(!why.is_null(), "an unreadable search leaves its reason");
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(why) };

        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// The panic detail is one slot for the process, and tests run side by side: the two that
    /// read it take turns, or one takes the other's.
    static PANIC_SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Every call starts with no reason left over. A reason the app did not read stayed in the
    /// one global slot and was shown later, against an unrelated failure, while a call that
    /// answers nothing had its own reason dropped.
    #[test]
    fn a_reason_lasts_until_the_next_call() {
        let _turn = PANIC_SLOT.lock().unwrap_or_else(|e| e.into_inner());
        let root = root("reason");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());
        let (mut longs, mut doubles) = ([0u64; 8], [0f64; 3]);

        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_key(handle, 0, true, 99) };
        // SAFETY: a live handle, and arrays of eight and three.
        assert!(unsafe { trs80_status(handle, longs.as_mut_ptr(), doubles.as_mut_ptr()) });
        assert!(
            trs80_last_error().is_null(),
            "the next call cleared the reason nobody read"
        );

        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_key(handle, 0, true, 99) };
        assert!(
            trs80_panic_detail().is_null(),
            "asking for a panic first, as Swift does"
        );
        let why = trs80_last_error();
        assert!(!why.is_null(), "a void call's reason waits to be read");
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(why) }.to_str().unwrap().to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(why) };
        assert_eq!(text, "no input source 99");
        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// A panic inside an entry point says the one sentence, and leaves its place and message to
    /// be read: it was the sentence alone, and the default hook wrote the rest to a stderr a
    /// phone does not keep.
    #[test]
    fn a_panic_leaves_its_sentence_and_its_detail() {
        let _turn = PANIC_SLOT.lock().unwrap_or_else(|e| e.into_inner());
        let root = root("panic");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null(), "starting a machine installs the hook");
        let answer = guarded(7, || -> i32 { panic!("an internal mistake, on purpose") });
        assert_eq!(answer, 7, "the fallback comes back");
        let said = trs80_last_error();
        assert_eq!(
            // SAFETY: a non-null string this library returned, not yet freed.
            unsafe { CStr::from_ptr(said) }.to_str().unwrap(),
            crate::panics::SAID
        );
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(said) };
        let detail = trs80_panic_detail();
        assert!(!detail.is_null(), "the detail was kept");
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(detail) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(detail) };
        assert!(text.contains("ffi.rs:"), "it names the place: {text}");
        assert!(
            text.ends_with(": an internal mistake, on purpose"),
            "{text}"
        );
        assert!(trs80_panic_detail().is_null(), "reading it took it");
        let (mut longs, mut doubles) = ([0u64; 8], [0f64; 3]);
        assert!(
            // SAFETY: a live handle, and arrays of eight and three.
            unsafe { trs80_status(handle, longs.as_mut_ptr(), doubles.as_mut_ptr()) },
            "the machine still answers"
        );
        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// An answer that came back empty is still an answer. It was told from a failure by a null
    /// pointer, which is what an empty buffer can cross as, so Swift had to make up a byte to
    /// point at; now, as with the chat, only a reason means nothing came.
    #[test]
    fn an_empty_store_answer_is_an_answer() {
        let root = root("store-empty");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_store_open(handle, false) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let next = unsafe { trs80_store_next(handle) };
        assert!(!next.is_null(), "the catalogue is asked for");
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(next) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(next) };
        let ticket = serde_json::from_str::<serde_json::Value>(&text).unwrap()["ticket"]
            .as_u64()
            .unwrap();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_store_done(handle, ticket, 200, std::ptr::null(), 0, std::ptr::null()) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let rows = unsafe { trs80_store_rows(handle) };
        // SAFETY: a non-null string this library returned, not yet freed.
        let text = unsafe { CStr::from_ptr(rows) }
            .to_str()
            .unwrap()
            .to_string();
        // SAFETY: a string this library returned, freed once and not used again.
        unsafe { trs80_string_free(rows) };
        assert!(
            !text.contains("could not be reached"),
            "an empty answer is not a failure: {text}"
        );
        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// The store's calls carry what they say: a request as JSON, an answer as bytes or as a
    /// reason, a picture asked for by its size first, and a refusal left to be read.
    #[test]
    fn the_store_answers_through_the_abi() {
        let root = root("store");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());
        let take = |p: *mut c_char| -> String {
            assert!(!p.is_null(), "nothing came back");
            // SAFETY: a non-null string this library returned, not yet freed.
            let text = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
            // SAFETY: a string this library returned, freed once and not used again.
            unsafe { trs80_string_free(p) };
            text
        };
        let json =
            |p: *mut c_char| -> serde_json::Value { serde_json::from_str(&take(p)).unwrap() };

        assert!(
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe { trs80_store_next(handle) }.is_null(),
            "nothing is fetched before the tab opens"
        );
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_store_open(handle, false) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let next = json(unsafe { trs80_store_next(handle) });
        assert_eq!(next["body"], "EOgH");
        let ticket = next["ticket"].as_u64().unwrap();
        let why = CString::new("no network").unwrap();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_store_done(handle, ticket, 0, std::ptr::null(), 0, why.as_ptr()) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let rows = json(unsafe { trs80_store_rows(handle) });
        assert_eq!(rows["why"], "RetroStore: no network");

        // A catalogue of one Model I title with a picture, written out by hand: field 3 of the
        // reply is an app, whose fields 1, 2, 6 and 8 are its id, name, picture and model.
        let field = |n: u8, v: &[u8]| [&[n << 3 | 2, v.len() as u8][..], v].concat();
        let picture: &[u8] = b"https://lh3.googleusercontent.com/p";
        let app = [
            field(1, b"g"),
            field(2, b"Game"),
            field(6, picture),
            field(8, &[0x08, 0x01]),
        ]
        .concat();
        let catalogue = [&[0x08, 0x01][..], &field(3, &app)].concat();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_store_open(handle, true) };
        loop {
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            let next = unsafe { trs80_store_next(handle) };
            if next.is_null() {
                break;
            }
            let next = json(next);
            let url = next["url"].as_str().unwrap();
            let reply = match url {
                u if u.ends_with("listApps") => catalogue.clone(),
                u if u.starts_with("https://lh3.googleusercontent.com/") => b"png!".to_vec(),
                // Every other answer worked, and holds nothing: the title has no files.
                _ => vec![0x08, 0x01],
            };
            let ticket = next["ticket"].as_u64().unwrap();
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe {
                trs80_store_done(
                    handle,
                    ticket,
                    200,
                    reply.as_ptr(),
                    reply.len(),
                    std::ptr::null(),
                )
            };
        }
        assert_eq!(
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            json(unsafe { trs80_store_rows(handle) })["titles"][0]["name"],
            "Game"
        );

        let id = CString::new("g").unwrap();
        // SAFETY: a live handle, an id that outlives the call, and no buffer, which asks only
        // for the size.
        let size = unsafe { trs80_store_picture(handle, id.as_ptr(), std::ptr::null_mut(), 0) };
        assert_eq!(
            size, 4,
            "asked with no buffer, it says how big the picture is"
        );
        let mut short = [0u8; 3];
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let said = unsafe { trs80_store_picture(handle, id.as_ptr(), short.as_mut_ptr(), 3) };
        assert_eq!(
            (said, short),
            (4, [0; 3]),
            "a buffer too small is left alone"
        );
        let mut png = vec![0u8; size];
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let got = unsafe { trs80_store_picture(handle, id.as_ptr(), png.as_mut_ptr(), size) };
        assert_eq!((got, png.as_slice()), (4, &b"png!"[..]));

        // A title with no files cannot load, and the reason is left to be read.
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_store_load(handle, id.as_ptr()) }.is_null());
        assert!(!take(trs80_last_error()).is_empty());

        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }

    /// The chat's calls carry what they say: a request as JSON naming whose key it needs, an
    /// answer as a status and a body or as the reason there is none, an empty body as an answer
    /// rather than as no answer, and a provider nobody offers refused with its reason left to be
    /// read.
    #[test]
    fn the_chat_crosses_the_abi() {
        use std::time::{Duration, Instant};
        let root = root("chat");
        // SAFETY: NUL-terminated strings that outlive the call, or null.
        let handle = unsafe { trs80_new(root.as_ptr(), std::ptr::null(), false, false) };
        assert!(!handle.is_null());
        let take = |p: *mut c_char| -> String {
            assert!(!p.is_null(), "nothing came back");
            // SAFETY: a non-null string this library returned, not yet freed.
            let text = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
            // SAFETY: a string this library returned, freed once and not used again.
            unsafe { trs80_string_free(p) };
            text
        };
        let json =
            |p: *mut c_char| -> serde_json::Value { serde_json::from_str(&take(p)).unwrap() };
        let c = |s: &str| CString::new(s).unwrap();
        let last_row = || json(trs80_text(handle, TEXT_CHAT, 0, 0))["rows"][1].clone();
        let ticket = |job: &serde_json::Value| job["ticket"].as_u64().unwrap();
        // The next job. Nothing goes to GitHub unasked.
        let next = || -> serde_json::Value {
            let give_up = Instant::now() + Duration::from_secs(30);
            loop {
                // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
                let job = unsafe { trs80_chat_next(handle) };
                if job.is_null() {
                    assert!(Instant::now() < give_up, "no job came");
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                let job = json(job);
                assert!(
                    !job["url"].as_str().unwrap_or("").contains("github"),
                    "{job}"
                );
                return job;
            }
        };

        assert_eq!(
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe { trs80_chat_version(handle) },
            0,
            "nothing before it begins"
        );
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_next(handle) }.is_null());
        let nobody = c("nobody");
        let none = std::ptr::null();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(!unsafe { trs80_chat_begin(handle, nobody.as_ptr(), none, none, none) });
        assert!(take(trs80_last_error()).contains("nobody"));

        let (claude, model) = (c("anthropic"), c("claude-test"));
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_begin(handle, claude.as_ptr(), model.as_ptr(), none, none) });
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_version(handle) } > 0);

        // A refusal comes back with its status and its body, which says why.
        let hello = c("hello");
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_ask(handle, hello.as_ptr()) });
        let job = next();
        assert_eq!(
            (&job["key"], &job["provider"], &job["auth"]["header"]),
            (&"kept".into(), &"anthropic".into(), &"x-api-key".into())
        );
        let refusal = br#"{"type":"error","error":{"message":"invalid x-api-key"}}"#;
        let len = refusal.len();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_chat_done(handle, ticket(&job), 401, refusal.as_ptr(), len, none) };
        let refused = "Claude (Anthropic): The key was refused: invalid x-api-key (HTTP 401)";
        assert_eq!(
            last_row(),
            serde_json::json!({ "kind": "error", "text": refused })
        );

        // An empty body is an answer, unreadable as a reply, and not the same as no answer.
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_chat_do(handle, CHAT_CLEAR) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_ask(handle, hello.as_ptr()) });
        let job = next();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_chat_done(handle, ticket(&job), 200, std::ptr::null(), 0, none) };
        let row = last_row();
        assert_eq!(row["kind"], "error");
        assert!(
            !row["text"].as_str().unwrap().contains("No answer came"),
            "{row}"
        );

        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_chat_do(handle, CHAT_CLEAR) };
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_ask(handle, hello.as_ptr()) });
        let job = next();
        let gone = c("Could not resolve host");
        let empty = std::ptr::null();
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe { trs80_chat_done(handle, ticket(&job), 0, empty, 0, gone.as_ptr()) };
        let unreachable = "Claude (Anthropic): No answer came: Could not resolve host";
        assert_eq!(
            last_row(),
            serde_json::json!({ "kind": "error", "text": unreachable })
        );

        // A key that could not be had is said as that: nothing went, so nothing failed to come.
        for (missed, why, said) in [
            (
                CHAT_KEY_UNREADABLE,
                "denied",
                "The key could not be read: denied",
            ),
            (
                CHAT_NO_KEY,
                "",
                "No key is kept; add one in the chat's settings",
            ),
            (
                CHAT_TYPED_KEY_GONE,
                "",
                "The key typed in the settings has gone; type it again",
            ),
        ] {
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe { trs80_chat_do(handle, CHAT_CLEAR) };
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            assert!(unsafe { trs80_chat_ask(handle, hello.as_ptr()) });
            let job = next();
            let why = c(why);
            // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
            unsafe { trs80_chat_done(handle, ticket(&job), missed, empty, 0, why.as_ptr()) };
            let text = format!("Claude (Anthropic): {said}");
            assert_eq!(
                last_row(),
                serde_json::json!({ "kind": "error", "text": text })
            );
        }

        // Nothing to undo, and an editor job that was never asked for changes nothing.
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_undo(handle) }.is_null());
        let source = c("\tLD\tA,5\n");
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe { trs80_chat_editor(handle, 999, source.as_ptr()) }.is_null());

        // The settings run on the shared controller: the form opens, a key typed is checked
        // carrying that key, and the key comes back for the check to carry.
        let (open, key, save, empty) = (c("open"), c("key"), c("save"), c(""));
        let typed = c("sk-ant-test");
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        unsafe {
            assert!(trs80_chat_settings(handle, open.as_ptr(), empty.as_ptr()));
            assert!(trs80_chat_settings(handle, key.as_ptr(), typed.as_ptr()));
            assert!(trs80_chat_settings(handle, save.as_ptr(), empty.as_ptr()));
        }
        assert_eq!(next()["key"], "typed");
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let carried = take(unsafe { trs80_chat_typed_key(handle, claude.as_ptr()) });
        assert_eq!(carried, "sk-ant-test");
        // What the settings ask of the app comes as JSON: first, whether a key is kept.
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        let want = take(unsafe { trs80_chat_want(handle) });
        assert!(want.contains("look_up"), "{want}");
        let (look_up, kept) = (c("look_up"), c("none"));
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(unsafe {
            trs80_chat_answer(
                handle,
                look_up.as_ptr(),
                claude.as_ptr(),
                kept.as_ptr(),
                empty.as_ptr(),
            )
        });
        let dance = c("dance");
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(!unsafe { trs80_chat_settings(handle, dance.as_ptr(), empty.as_ptr()) });
        assert!(take(trs80_last_error()).contains("dance"));
        // SAFETY: a live handle from `trs80_new`, and C strings and buffers that outlive the call.
        assert!(!unsafe { trs80_chat_settings(handle, nobody.as_ptr(), none) });
        assert!(take(trs80_last_error()).contains("nobody"));

        // SAFETY: a handle from `trs80_new`, freed once and not used again.
        unsafe { trs80_free(handle) };
    }
}

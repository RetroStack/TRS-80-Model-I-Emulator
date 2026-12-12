/*
 * The TRS-80 Model I emulator, as C.
 *
 * Hand-written rather than generated. A generator would be one more tool to install and
 * one more thing to be out of date, and this surface is small enough to read in one
 * sitting — which matters, because it is the only description of the boundary that the
 * Swift compiler actually sees.
 *
 * Everything here is pinned against `rust/src/ffi.rs`, and its numbers against the mobile
 * crate's `abi.rs`, by `NativeContractTests`, which reads the files. That is not belt and braces: a C header that disagrees with the
 * library it describes is not a compile error, it is a wrong call at run time.
 *
 * ## Rules
 *
 * - A `trs80_t *` comes from `trs80_new` and goes to `trs80_free`, once. NULL is
 *   accepted everywhere and means "already freed": every function answers with a default
 *   rather than dereferencing it, because a view's teardown and an object's deinit both
 *   run in an order nobody chooses.
 * - Every `char *` returned here must go back to `trs80_string_free`. Swift cannot free a
 *   Rust allocation — different allocators, and `free()` on one of ours is undefined
 *   behaviour that usually appears to work.
 * - A function that can fail leaves a sentence in `trs80_last_error`, which takes it. One
 *   that returns a value says so by it; one that returns nothing (a key, typing, sound, a
 *   start address, a chat action) cannot, so ask after every such call. Each call clears
 *   what the one before it left on its thread, so ask straight after. Errors are prose
 *   because they come from six crates with six error types, and nothing above would do
 *   anything with a code except look up the same sentence.
 * - The machine runs on a thread of its own. What a frame reads (the status, the frame, the
 *   lamps, the pad's lit buttons, and the chat's and the store's polls) is what it last
 *   published, and never waits. Most other calls hand that thread a job and wait for its
 *   answer, which can take as long as one slice of emulation, a frame at most; creating,
 *   rebuilding and freeing a machine wait for its thread to start or stop. None of them may
 *   be called from the audio render block, which has trs80_audio_pull and its port.
 */

#ifndef TRS80_H
#define TRS80_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** An opaque machine. */
typedef void trs80_t;

/* ---- strings and errors ------------------------------------------------------------ */

/** Free a string this library returned. Safe on NULL. */
void trs80_string_free(char *s);

/** What went wrong last, or NULL. Takes it: a second call returns NULL. Caller frees. */
char *trs80_last_error(void);

/**
 * The last panic's thread, place and message, from any thread, once a machine has been started,
 * or NULL. For the log: a panic inside a call leaves only one sentence in trs80_last_error.
 * Takes it, as trs80_last_error does. Caller frees.
 */
char *trs80_panic_detail(void);

/* ---- lifetime ---------------------------------------------------------------------- */

/**
 * Start a machine in `root`, which is where every file it reads or writes must live.
 *
 * `config` may be NULL or empty for the default 16K machine, a preset's name such as
 * "ei-48k-disk", or a whole machine as the JSON `TRS80_TEXT_CONFIG` returns — which is
 * what lets the settings sheet read one, change a field and hand it back.
 *
 * NULL on failure, with the reason in `trs80_last_error`.
 */
trs80_t *trs80_new(const char *root, const char *config, bool green, bool scanlines);

/** Stop the machine's thread and free it. Safe on NULL; must be called at most once. */
void trs80_free(trs80_t *handle);

/**
 * Power-cycle with a different configuration.
 *
 * A Model I sizes its memory once, at power-on, so this is a power cycle rather than a
 * reconfiguration — and the app says so rather than pretending a running machine could
 * gain RAM. The disks are written back first, and what the new machine can hold goes back
 * in.
 *
 * Returns what to tell the person: that it was rebuilt, what went back in and what did
 * not. Caller frees. NULL when it was refused, with the reason in trs80_last_error.
 */
char *trs80_reconfigure(trs80_t *handle, const char *config);

/* ---- drawing ------------------------------------------------------------------------ */

/** Bytes a frame needs. Ask rather than compute: this is the only place it is decided. */
size_t trs80_frame_bytes(void);

/** The texture's width in pixels. */
int trs80_frame_width(void);

/**
 * The texture's height in pixels, which is **twice** the machine's 192 dot rows.
 *
 * A scanline has to be half a dot tall. At one row per dot the dimming could only darken
 * whole rows of dots, which at four screen pixels per dot is a four-pixel bar under every
 * four-pixel dot — half the picture, in stripes. The extra rows are resolution, not
 * geometry: the view still lays out one unit per dot.
 */
int trs80_frame_height(void);

/** Copy the current picture, RGBA, into a buffer of at least `trs80_frame_bytes()`. */
bool trs80_frame(trs80_t *handle, unsigned char *out, size_t len);

/**
 * The numbers read every frame.
 *
 * `longs` takes 8: cycles, PC, SP, halted, paused, wide, vramVersion, audioDropped.
 * `doubles` takes 3: emulated milliseconds, measured MHz, speed (0.0 meaning Max).
 *
 * Two arrays rather than a struct, so the ABI carries no layout both sides must agree on
 * beyond "eight and three". A struct field reordered on one side only is silent, and this
 * is the call on the draw path.
 */
bool trs80_status(trs80_t *handle, uint64_t *longs, double *doubles);

/** How many lamps there are, so a buffer cannot be short. */
int trs80_lamp_count(void);

/** The lamps: level in the low two bits, flashing in bit 2. */
bool trs80_lamps(trs80_t *handle, unsigned char *out);

/** The green tint and the scanlines. Both take effect on the next frame. */
void trs80_set_look(trs80_t *handle, bool green, bool scanlines);

/* ---- input --------------------------------------------------------------------------- */

/**
 * One key of the matrix, down or up. `code` is `row * 8 + bit`, as TRS80_TEXT_KEYBOARD
 * gives it.
 *
 * Posted as it happens rather than synthesised with a typing delay: a finger really is on
 * the key, and the ROM's debounce should see exactly that. SHIFT goes through here too —
 * it is a position in the matrix, not a modifier this layer applies.
 *
 * `source` says which control is pressing it: TRS80_SOURCE_KEYBOARD for the drawn keys,
 * TRS80_SOURCE_PAD for the game pad over the screen. The two reach different planes of the
 * matrix and are wire-OR'd together, exactly as two parallel switches on one key would be —
 * so a thumb lifting off the pad's SPACE cannot release the space bar the other hand is
 * holding. An unknown source, or a code past the matrix, is refused, with the reason left in
 * trs80_last_error rather than the key silently treated as another.
 */
void trs80_key(trs80_t *handle, int code, bool down, int source);

/**
 * One key pressed and let go after the ROM has seen it, for a screen reader's double-tap on a
 * drawn key: a down and an up in the same instant is a key the ROM never sees. The hold is in
 * emulated time, so it works at any speed. With `shift_up`, the SHIFT the drawn keyboard latched
 * comes up after the key. A code that is no key is recorded for trs80_last_error.
 */
void trs80_tap(trs80_t *handle, int code, bool shift_up);

/**
 * Which control presses a key, in `trs80_key`'s `source`. Pinned against the mobile crate's
 * keys.rs by NativeContractTests.
 */
enum {
    /** The drawn keyboard, and anything else a finger presses directly. */
    TRS80_SOURCE_KEYBOARD = 0,
    /** The game pad drawn over the screen. */
    TRS80_SOURCE_PAD = 1,
};

/* ---- writing assembly -------------------------------------------------------------- */

/**
 * Assemble a buffer, and optionally put it in the machine. Returns the report as JSON.
 *
 * One call rather than three, because *which button was pressed* is a decision: with
 * `inject` false nothing in the machine changes at all, and with it true a program that
 * would not all arrive is refused whole rather than half-loaded — which would turn a
 * readable message into a hung machine.
 *
 * Never fails for a failed assembly. A file somebody is halfway through typing does not
 * assemble, and that is the normal case, so the problems come back as data — each with its
 * own line, column and extent — rather than as one flattened sentence.
 *
 * The caller owns the string and frees it with trs80_string_free.
 */
char *trs80_assemble(trs80_t *handle, const char *src, int origin, bool inject, bool run);

/**
 * Classify one line of assembly into flat `start, length, kind` triples.
 *
 * UTF-16 units into the line, as a text view counts, and an index into the palette
 * TRS80_TEXT_SYNTAX gives.
 *
 * Writes at most `cap` ints into `out` and returns how many it *would* have written, so a
 * caller can size a buffer once and still know when a line outgrew it.
 *
 * Static — no handle — because it describes the language rather than a running machine, the
 * same way the keyboard layout does. An editor can colour a file before any machine exists.
 *
 * A line at a time, because the language is: a comment runs to the end of its line, an
 * unterminated string is an error rather than a continuation, and nothing spans two lines. So
 * an editor colours the forty lines it is showing and ignores the other two thousand six
 * hundred.
 */
size_t trs80_highlight(const char *line, int32_t *out, size_t cap);

/**
 * Read a source file out of the app's storage. Null on failure, with the reason in
 * trs80_last_error.
 *
 * Only assembly, and only inside the sandbox — both enforced below this, not here.
 */
char *trs80_read_source(trs80_t *handle, const char *name);

/** Write one back. False on failure, with the reason in trs80_last_error. */
bool trs80_write_source(trs80_t *handle, const char *name, const char *text);

/* ---- the game pad ---------------------------------------------------------------- */

/**
 * Store a pad, and return what had to be put right as one line per repair.
 *
 * A stored pad may have been written by an older version, hand-edited or truncated, so a
 * blob that makes no sense is **repaired rather than refused**: an unmappable key falls back
 * to its default and a slider value out of range is clamped. Refusing it would leave someone
 * with an overlay that does nothing and no way to find out why.
 *
 * Returns "" when nothing had to change. The caller owns the string and frees it with
 * trs80_string_free.
 */
char *trs80_set_pad(trs80_t *handle, const char *json);

/** How the pad is configured now, as the same JSON trs80_set_pad takes. */
char *trs80_pad_json(trs80_t *handle);

/**
 * Where the thumb is on the stick, as a fraction of its radius from the centre. `dy` is
 * negative upwards, which is what UIKit hands over.
 *
 * Only the gesture crosses: the dead zone, the sector geometry and the hysteresis that stops
 * a thumb on a boundary chattering the matrix all live in Rust, where they can be tested.
 */
void trs80_pad_stick(trs80_t *handle, float dx, float dy);

/** One of the right-hand buttons. Index 0 is the bottom one, where the thumb rests. */
void trs80_pad_button(trs80_t *handle, int index, bool down);

/** Everything the pad is holding, released. */
void trs80_pad_release(trs80_t *handle);

/**
 * What the pad is holding, as a mask of matrix positions, for the app to draw pressed.
 *
 * Read back rather than tracked in the app, so what is drawn held is what is actually
 * posted — including the second key of a diagonal, which no gesture handler would know
 * about on its own.
 */
uint64_t trs80_pad_lit(trs80_t *handle);

/**
 * Where the ROM's cursor is, as `row << 8 | column`, or -1 when `4020` does not point into video
 * RAM. The drawn keyboard lifts that row above itself when it covers it.
 */
int32_t trs80_cursor(trs80_t *handle);

/**
 * A game controller's control pressed or let go, by its number. What it posts is decided by how
 * the pad binds it: the drawn pad's matching control, nothing, or a key.
 */
void trs80_pad_control(trs80_t *handle, int control, bool down);

/**
 * A game controller's axes, `count` of them at most TRS80_PAD_AXES: the left stick's across and
 * down, the right's, the hat's, each from -1 to 1 and negative upwards, then each trigger from 0
 * to 1. The sticks' directions and the triggers are pressed from these.
 */
void trs80_pad_axes(trs80_t *handle, const float *axes, int count);

/**
 * Make (TRS80_PAD_PROFILE_NEW, from the profile in use, under `name`), switch to, rename or
 * delete the game-pad profile `index`. Returns the sentence to show, which the caller frees, or
 * NULL with the reason in trs80_last_error. The pad's JSON then holds the profiles as they are.
 */
char *trs80_pad_profile(trs80_t *handle, int op, int index, const char *name);

/** What `trs80_pad_profile` does. Pinned against abi.rs by NativeContractTests. */
enum {
    TRS80_PAD_PROFILE_NEW = 0,
    TRS80_PAD_PROFILE_SWITCH = 1,
    TRS80_PAD_PROFILE_RENAME = 2,
    TRS80_PAD_PROFILE_DELETE = 3,
};

/**
 * Each control of a game controller, in `trs80_pad_control` and in the pad's `controller` list.
 * The sticks' directions come from `trs80_pad_axes`. Pinned against abi.rs by NativeContractTests.
 */
enum {
    TRS80_PAD_CONTROL_DPAD_UP = 0,
    TRS80_PAD_CONTROL_DPAD_DOWN = 1,
    TRS80_PAD_CONTROL_DPAD_LEFT = 2,
    TRS80_PAD_CONTROL_DPAD_RIGHT = 3,
    TRS80_PAD_CONTROL_A = 4,
    TRS80_PAD_CONTROL_B = 5,
    TRS80_PAD_CONTROL_X = 6,
    TRS80_PAD_CONTROL_Y = 7,
    TRS80_PAD_CONTROL_LEFT_SHOULDER = 8,
    TRS80_PAD_CONTROL_RIGHT_SHOULDER = 9,
    TRS80_PAD_CONTROL_LEFT_TRIGGER = 10,
    TRS80_PAD_CONTROL_RIGHT_TRIGGER = 11,
    TRS80_PAD_CONTROL_LEFT_STICK_PRESS = 12,
    TRS80_PAD_CONTROL_RIGHT_STICK_PRESS = 13,
    TRS80_PAD_CONTROL_MENU = 14,
    TRS80_PAD_CONTROL_OPTIONS = 15,
    TRS80_PAD_CONTROL_LEFT_STICK_UP = 16,
    TRS80_PAD_CONTROL_LEFT_STICK_DOWN = 17,
    TRS80_PAD_CONTROL_LEFT_STICK_LEFT = 18,
    TRS80_PAD_CONTROL_LEFT_STICK_RIGHT = 19,
    TRS80_PAD_CONTROL_RIGHT_STICK_UP = 20,
    TRS80_PAD_CONTROL_RIGHT_STICK_DOWN = 21,
    TRS80_PAD_CONTROL_RIGHT_STICK_LEFT = 22,
    TRS80_PAD_CONTROL_RIGHT_STICK_RIGHT = 23,
    TRS80_PAD_CONTROLS = 24,
    TRS80_PAD_AXES = 8,
};

/**
 * Release everything held, on every source. Call when the app loses focus, or a key sticks
 * down for ever.
 *
 * Every source, because releasing only the keyboard's plane would bring the app back from
 * the background with the game pad still holding whatever it was holding.
 */
void trs80_release_all(trs80_t *handle);

/**
 * Type a string with the ROM's own key timings. For paste, not for the drawn keys. What has
 * no key on a Model I is left out and counted. Answers what to tell the person, or NULL with
 * trs80_last_error when nothing in it can be typed. Caller frees.
 */
char *trs80_type(trs80_t *handle, const char *text);

/* ---- running -------------------------------------------------------------------------- */

/**
 * `hard == false` is the RESET button, wired to the Z80's NMI: on a cassette machine it
 * warm-starts BASIC with the program still in memory. `true` is the power switch, which
 * clears the RAM and re-sizes memory. They are genuinely different and the app offers both.
 */
void trs80_reset(trs80_t *handle, bool hard);

void trs80_pause(trs80_t *handle);
void trs80_resume(trs80_t *handle);

/** A multiple of the original 1.774 MHz. 0.0 is as fast as the device can go. */
void trs80_set_speed(trs80_t *handle, double ratio);

/* ---- sound ----------------------------------------------------------------------------- */

/**
 * Open or close the audio path. Closed when a machine starts; the app opens it again if the
 * person left sound on, and the sound lamp is the switch.
 */
void trs80_set_audio(trs80_t *handle, bool on);

/**
 * A share of the machine's sound port, for the audio render block to pull from. NULL for a
 * NULL handle. Take it when sound starts, and let it go with trs80_audio_port_free once the
 * engine has stopped. The port is the same one through every rebuild of the machine, and
 * outlives the handle, so the render block never touches the machine itself.
 */
void *trs80_audio_port(trs80_t *handle);

/**
 * Fill a render block's buffer with mono frames from a port. Returns how many were real; the
 * rest is silence, as is all of it for a NULL port or while sound is off.
 *
 * **Call this only from the audio render block.** It does not block, allocate or take a
 * lock — a lock there is a priority inversion against a thread the scheduler has promised
 * the CPU to, and the symptom is a dropout rather than a delay.
 *
 * Silence rather than a repeat on an underrun: a repeat is a burst of whatever the game
 * last played, at full volume, every time the machine is paused.
 */
size_t trs80_audio_pull(const void *port, float *out, size_t frames);

/** Let go of a port from trs80_audio_port, after the last pull. NULL is ignored. */
void trs80_audio_port_free(void *port);

/* ---- files ------------------------------------------------------------------------------ */

/** Operations for `trs80_file`. Pinned against the mobile crate's abi.rs by NativeContractTests. */
enum {
    TRS80_OP_INSERT_DISK = 0,
    TRS80_OP_EJECT_DISK = 1,
    TRS80_OP_FLUSH_DISKS = 2,
    TRS80_OP_INSERT_TAPE = 3,
    TRS80_OP_EJECT_TAPE = 4,
    TRS80_OP_RECORD = 5,
    TRS80_OP_STOP_RECORDING = 6,
    TRS80_OP_SAVE_TAPE = 7,
    TRS80_OP_SAVE_STATE = 8,
    TRS80_OP_LOAD_STATE = 9,
    TRS80_OP_REWIND_TAPE = 10,
    TRS80_OP_PROTECT_DISK = 11,
    TRS80_OP_UNPROTECT_DISK = 12,
    TRS80_OP_NEW_BLANK_DISK = 13,
    TRS80_OP_UNDO = 14,
    TRS80_OP_CLEAR_PRINTOUT = 15,
};

/**
 * Every one-name file operation. Returns the sentence to show, which the caller frees, or
 * null with the reason in `trs80_last_error`.
 *
 * `name` is relative to the machine's root and **may not leave it**. That is checked in
 * Rust rather than left to the sandbox: the sandbox's refusal is a permission error that
 * says nothing useful, and on a jailbroken device there is no refusal at all.
 */
char *trs80_file(trs80_t *handle, int op, int index, const char *name);

/** Load a .cmd, .bas or .asm. Returns JSON `{"said": ..., "entry": ...}`. Caller frees. */
char *trs80_load_program(trs80_t *handle, const char *name);

/**
 * Add a file to the library without replacing one that is there: a file of that name with
 * these bytes is used as it is, and a different one makes this "name (2)". JSON
 * `{"path": "media/...", "said": "..."}`, or NULL with the reason in `trs80_last_error`.
 * Caller frees.
 */
char *trs80_add_to_library(trs80_t *handle, const char *name, const unsigned char *bytes,
                           size_t len);

/** Jump to an address and leave the machine running there. Nothing is pushed or restored. */
void trs80_start_at(trs80_t *handle, int addr);

/** Write the screen as a PNG and return its path. An empty name is a new file in shots/,
 * never one already there. Caller frees. */
char *trs80_screenshot(trs80_t *handle, const char *name);

/** Readouts for `trs80_text`. Pinned against the mobile crate's abi.rs by NativeContractTests. */
enum {
    TRS80_TEXT_DETAILS = 0,
    TRS80_TEXT_CONFIG = 1,
    TRS80_TEXT_SCREEN = 2,
    /* 3 is retired: it was the registers as text, which nothing read. */
    TRS80_TEXT_DISASM = 4,
    /** Static: describes the build, so a NULL handle is fine. */
    TRS80_TEXT_PRESETS = 5,
    /** Static, likewise: the drawn keyboard's layout. */
    TRS80_TEXT_KEYBOARD = 6,
    /** Every key a game-pad control can be given. Static, like the keyboard. */
    TRS80_TEXT_PAD_KEYS = 7,
    /** The two syntax palettes. Static: it describes the language, not a machine. */
    TRS80_TEXT_SYNTAX = 8,
    /** What the editor draws while debugging, as JSON. `Emu::debug_json` lists its fields. */
    TRS80_TEXT_DEBUG = 9,
    /**
     * Every provider the chat can talk to, as JSON: each one's id, name, whether it needs a key,
     * what a key looks like, what it is sent, and whether its models can be listed without a
     * key. Static: it describes the build.
     */
    TRS80_TEXT_CHAT_PROVIDERS = 10,
    /** What the Chat tab and its settings draw, as JSON. `Emu::chat_state` lists its fields. */
    TRS80_TEXT_CHAT = 11,
    /**
     * What Setup inserts when the Expansion Interface or the floppy controller is switched on,
     * as JSON: `{"ei": a bare interface, "drives": the drives of a two-drive system}`. From the
     * core's own values, so no app builds these shapes by hand. Static: it describes the build.
     */
    TRS80_TEXT_FITTINGS = 12,
    /**
     * What each kind of file is and what its button says, by lower-case extension, as JSON:
     * `kind` (program, disk, tape or raw), and `button` and `hint`, or `why_not` for a raw
     * image. From the host's own classifier; an extension it does not read is left out.
     * Static: it describes the build.
     */
    TRS80_TEXT_MEDIA = 13,
    /**
     * Where the editor starts, as JSON: `origin`, where a source with no ORG of its own is
     * assembled, and `template`, the source a new buffer holds. The assembler's and the agent's
     * own. Static: it describes the build.
     */
    TRS80_TEXT_EDITOR = 14,
    /**
     * How the machine loads the tape in the deck given as the first argument, as a sentence:
     * CLOAD for BASIC, SYSTEM and the program's name for machine code, from the tape itself.
     * Empty for an empty deck.
     */
    TRS80_TEXT_TAPE_HINT = 15,
    /** What Setup offers that is not on or off, as JSON. Static: no machine needed. */
    TRS80_TEXT_SETUP_CHOICES = 16,
    /**
     * Which engine this is, as JSON: its name, version, commit, snapshot format, target, report
     * link and the copyright lines. Static.
     */
    TRS80_TEXT_ABOUT = 17,
    /** What "Copy Diagnostics" carries after the app's own lines, as text. */
    TRS80_TEXT_DIAGNOSTICS = 18,
    /** What a hardware keyboard's keys press on this machine, as JSON. */
    TRS80_TEXT_KEYS = 19,
    /** The end of what the printer printed, as text. */
    TRS80_TEXT_PRINTOUT = 20,
    /** The colours the lamps and the highlights are drawn in, by role, as JSON. Static. */
    TRS80_TEXT_THEME = 21,
    /** The chat's settings as the Chat page draws them, as JSON. */
    TRS80_TEXT_CHAT_SETTINGS = 22,
    /** The project's licence and NOTICE.md, as JSON: `{"licences": [{"title", "text"}]}`. Static. */
    TRS80_TEXT_LICENCES = 23,
};

/** A readout, as text. Caller frees. `addr` and `count` are only used by DISASM. */
char *trs80_text(trs80_t *handle, int what, int addr, int count);

/**
 * Move one Setup control on a machine being edited, by the desktop's rules. `config` is the
 * machine as JSON and `edit` `{"field":…,"value":…,"drive":…}`. Answers
 * `{"config":…,"notes":[…],"problem":…,"printer":…}`, or NULL with trs80_last_error. Needs no
 * machine. Caller frees.
 */
char *trs80_edit_config(const char *config, const char *edit);

/* ---- the debugger ------------------------------------------------------------------------- */

/**
 * One instruction, and stay stopped. Pauses first, so a step pressed while the machine runs
 * stops it rather than nudging a running machine.
 */
void trs80_step(trs80_t *handle);

/**
 * One line: a call, a restart or a block move runs to the instruction after it, rather than
 * diving into the routine. The machine may run while it does.
 */
void trs80_step_over(trs80_t *handle);

/* ---- the debugger in the editor ----------------------------------------------------------- */

/*
 * The editor's breakpoints are lines of its source, kept here rather than in the app: where a
 * tap on a comment lands, when a mark becomes a breakpoint in the machine and which breakpoints
 * are the editor's own are all decided below this. The app says which line was tapped and when
 * the buffer changed, and reads back TRS80_TEXT_DEBUG to draw.
 *
 * `trs80_assemble` with `inject` and not `run` is Load: the bytes go in, the processor is
 * pointed at the entry, and the machine waits there.
 */

/** The buffer changed. `new_document` when it is a different file, which forgets the marks. */
void trs80_edited(trs80_t *handle, bool new_document);

/**
 * A tap on a line number: set a breakpoint there or take one away. Returns the line that
 * changed — the next line that emits anything, when the tap was on one that does not.
 */
int trs80_toggle_break(trs80_t *handle, int line);

/**
 * What the word at `at` in the editor's source holds — a register, an address in use or a label
 * from the last build — as JSON {"start", "len", "text"}, or "null" when it holds nothing worth
 * saying. Places are UTF-16 units both ways, as an NSString counts them. Caller frees; null for a
 * freed machine.
 */
char *trs80_inspect(trs80_t *handle, const char *source, int at);

/**
 * Watch a range for writes or reads, or stop watching it. The machine stops on the
 * instruction after the one that touched it. Watches are part of a saved state, so loading
 * one replaces them; breakpoints are not, and are left alone.
 */
void trs80_watch(trs80_t *handle, int lo, int hi, bool write, bool on);

/**
 * A page of `rows` rows of `width` bytes from `at`, as JSON, with what the bytes at `cursor`
 * read as — unsigned, signed, both byte orders, and what the word points at. The character
 * column is the machine's own set. Caller frees.
 */
char *trs80_memory(trs80_t *handle, int at, int rows, int width, int cursor);

/**
 * Where `needle` next appears at or after `from`, wrapping once. `3E 05` is bytes, `"SCORE"`
 * in quotes is text as the machine draws it, `=7D00` is a 16-bit word. -1 for nowhere; -2 when
 * the needle cannot be read, with the reason in trs80_last_error (Android's binding throws it).
 */
int trs80_find(trs80_t *handle, const char *needle, int from);

/* ---- the RetroStore ---------------------------------------------------------------------- */

/*
 * What to fetch from the store, in what order, and what each title needs from this machine
 * are all decided below this. The app carries each request over its own HTTP, because this
 * library links no TLS, and hands the answer back on the thread it makes every other call
 * from.
 */

/**
 * Start fetching the catalogue, the first time the tab is shown; nothing is fetched before.
 * With `again`, ask again for whatever failed, and nothing that worked.
 */
void trs80_store_open(trs80_t *handle, bool again);

/**
 * The next request to make, as JSON `{"ticket": 3, "url": "https://...", "body": "EOgH"}`,
 * the body in base64 and null for a GET. NULL while there is nothing to ask yet. Caller frees.
 */
char *trs80_store_next(trs80_t *handle);

/**
 * The answer to `ticket`, as trs80_chat_done's is: with `why` NULL, `status` and the `len` bytes
 * at `bytes`, whatever the status, and an empty answer is still an answer, so `bytes` may be NULL
 * when `len` is 0. Otherwise `why` none came.
 */
void trs80_store_done(trs80_t *handle, uint64_t ticket, int status, const unsigned char *bytes,
                      size_t len, const char *why);

/**
 * What the tab shows, as JSON: the catalogue's `status`, and each title judged against this
 * machine, with its `state` and the words for its button, its reason and its switch. Caller
 * frees.
 */
char *trs80_store_rows(trs80_t *handle);

/**
 * A title's picture, as PNG bytes. Returns its length, and copies it into `out` only when
 * `cap` is at least that, so ask with NULL first to learn the size. 0 until it has come.
 */
size_t trs80_store_picture(trs80_t *handle, const char *id, unsigned char *out, size_t cap);

/**
 * Save a title into the library and start it, or boot it from drive 0. Returns what to tell
 * the person, or NULL with the reason in trs80_last_error. Caller frees.
 */
char *trs80_store_load(trs80_t *handle, const char *id);

/**
 * Rebuild the machine as the title's switch says, after writing every disk back, and refuse
 * when one cannot be. Returns what to tell the person, naming whatever came out of the drives
 * and decks, or NULL with the reason in trs80_last_error. The app saves the new machine as it
 * does after Apply. Caller frees.
 */
char *trs80_store_switch(trs80_t *handle, const char *id);

/* ---- the chat ---------------------------------------------------------------------------- */

/*
 * The editor's chat. What to send, what came back and what happens next are all decided below
 * this, the model's calls on the machine included. The app carries each request over its own
 * HTTP, because this library links no TLS, and adds the key where the request names its header:
 * **no key ever crosses into the library.** It answers the model's calls on the source with the
 * source as it is, and puts back what comes out.
 */

/**
 * Keep the chat's downloaded skills in the file at `path`, and use the ones kept there. Nothing is
 * fetched: only TRS80_CHAT_SKILLS_CHECK and TRS80_CHAT_SKILLS_DOWNLOAD go to GitHub.
 */
void trs80_chat_keep(trs80_t *handle, const char *path);

/** Moves on whenever anything the Chat tab shows changes. 0 before the chat has begun. */
uint64_t trs80_chat_version(trs80_t *handle);

/** Ask the model. False while a question is being answered, or before the chat has begun. */
bool trs80_chat_ask(trs80_t *handle, const char *prompt);

/**
 * The next job, as JSON, or NULL while there is none. A request to carry:
 * `{"ticket", "kind": "fetch", "method", "url", "headers": [[name, value]], "body"` in base64 or
 * null, `"timeout"` in seconds, `"follow"`, `"cleartext"`, `"auth": {"header", "prefix"}` or null,
 * `"key": "none" | "kept" | "typed", "provider"}`. `key` says whose key goes in `auth`'s header:
 * the one kept for `provider`, or the one typed in the settings, being checked. A redirect may be
 * followed only when `follow` says so, which it never does with a key; plain http only when
 * `cleartext` says so. Or a call on the source, `{"ticket", "kind": "editor"}`, answered with
 * trs80_chat_editor. Caller frees.
 */
char *trs80_chat_next(trs80_t *handle);

/**
 * The answer to `ticket`. With `why` NULL, it is `status` and the `len` bytes at `body`, whatever
 * the status: an error's body says what went wrong, and an empty body is still an answer, so
 * `body` may be NULL when `len` is 0. Otherwise `why` no answer came, and `status` is one of the
 * TRS80_CHAT_ reasons below.
 */
void trs80_chat_done(trs80_t *handle, uint64_t ticket, int status, const unsigned char *body,
                     size_t len, const char *why);

/** Why a request got no answer, in `trs80_chat_done`'s `status`. Pinned against abi.rs. */
enum {
    /** It went, and nothing came back: `why` says what the system said. */
    TRS80_CHAT_NO_ANSWER = 0,
    /** It never went: no key is kept for the provider. */
    TRS80_CHAT_NO_KEY = 1,
    /** It never went: the key typed in the settings, being checked, has gone. */
    TRS80_CHAT_TYPED_KEY_GONE = 2,
    /** It never went: the keychain would not give the key up, and `why` says what it said. */
    TRS80_CHAT_KEY_UNREADABLE = 3,
};

/**
 * Answer an editor job with the source as it is. Returns the new source when the call changed
 * it, or NULL. Caller frees.
 */
char *trs80_chat_editor(trs80_t *handle, uint64_t ticket, const char *source);

/** The source as it was before the model's edits, or NULL when there is none. Caller frees. */
char *trs80_chat_undo(trs80_t *handle);

/**
 * What there is to tell the person once the app is up, or NULL; answered once. Today: that the
 * machine the app saved came from an earlier version, and which of its fields took the default.
 * Caller frees.
 */
char *trs80_take_note(trs80_t *handle);

/** What `trs80_chat_do` does. Pinned against the mobile crate's abi.rs by NativeContractTests. */
enum {
    /** The person typed in the source, so the model's edits before it are theirs now. */
    TRS80_CHAT_EDITED = 0,
    /** Stop the question being answered. */
    TRS80_CHAT_STOP = 1,
    /** Start a new conversation. */
    TRS80_CHAT_CLEAR = 2,
    /** Ask GitHub whether there are newer skills. Nothing is downloaded. */
    TRS80_CHAT_SKILLS_CHECK = 3,
    /** Download the skills the settings offer, to be used and kept. */
    TRS80_CHAT_SKILLS_DOWNLOAD = 4,
};

void trs80_chat_do(trs80_t *handle, int what);

/**
 * The chat's settings, on the desktop's controller (the mobile crate's emu/chat_settings.rs).
 * trs80_chat_begin begins the chat with what the app remembered and the Ollama addresses off the
 * device confirmed on an earlier run, as a JSON array. trs80_chat_settings changes the form:
 * `open`, `close`, `toggle` or `confirm`; `provider`, `key`, `address` or `model`, set to `value`;
 * `save`, `forget` or `list_again`. What they say is TEXT_CHAT_SETTINGS. Each is false, with the
 * reason in trs80_last_error, for what it cannot do.
 */
bool trs80_chat_begin(trs80_t *handle, const char *provider, const char *model,
                      const char *address, const char *confirmed);
bool trs80_chat_settings(trs80_t *handle, const char *action, const char *value);

/**
 * The next thing the settings ask of the app, as JSON, or NULL: `look_up`, `keep` or `forget` a
 * provider's key, answered with trs80_chat_answer; `confirmed` Ollama addresses and `remember`
 * what is in use, to be kept for the next run. Caller frees.
 */
char *trs80_chat_want(trs80_t *handle);

/**
 * The answer to a want: `want` is `look_up`, `keep` or `forget`, for `provider`; `outcome` is
 * `kept` or `none` for a look-up, `done` for a key kept or forgotten, or `failed` with `why`.
 */
bool trs80_chat_answer(trs80_t *handle, const char *want, const char *provider,
                       const char *outcome, const char *why);

/** The key typed for `provider` that its check carries, or NULL. Caller frees. */
char *trs80_chat_typed_key(trs80_t *handle, const char *provider);

#ifdef __cplusplus
}
#endif

#endif /* TRS80_H */

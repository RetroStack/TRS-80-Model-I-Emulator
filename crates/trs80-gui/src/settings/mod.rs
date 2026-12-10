//! What machine to build, and the rules that keep it buildable.
//!
//! This was a 260px strip down the right-hand side of the window — 30% of the screen
//! given up whether or not anyone was using it, and too narrow to lay a form out in. It
//! is now a window of its own ([`setup`]), driven by a model that has no `egui` in it at
//! all ([`model`]) so the hardware dependency rules can be tested without a GL context,
//! and a plan for what a rebuild costs ([`trs80_host::restart`]).
//!
//! What the machine *is* lives in that window, because changing any of it means building
//! a new machine. What the machine is *doing* — speed, pause, reset — is on the main
//! window's toolbar, where it can be read against the screen; the status bar underneath
//! is a readout.
//!
//! # Which tab a setting belongs on
//!
//! The window grew by accretion and three settings ended up filed by when they were
//! added rather than by what they are. This is the rule they were sorted against, written
//! down so the next addition has somewhere obvious to go:
//!
//! - **Machine**, **Video** — what the machine *is*. Changing any of it needs Apply and
//!   restart, and `RestartPlan` says what that costs.
//! - **Storage**, **Program** — things you *do* to the machine now: mount, eject, load,
//!   save a state. Actions, not configuration.
//! - **General**, **Display**, **Input** — how the *emulator* behaves for you. Immediate,
//!   and the part that is worth remembering between launches.
//!
//! Two things that look misplaced and are not:
//!
//! - **The audio tick is in the cassette panel on Storage**, not with the picture
//!   settings on Display. It is not a "sound" preference: it sends the *cassette port* to
//!   the speakers, and the port is the thing it belongs to. Someone looking for it will
//!   look at the deck.
//! - **Write-back has a button on Storage and a tick on General.** Saving disks now and
//!   saving them on the way out are different wants — the button is an action on the
//!   disks, the tick is one of the two things that happen when the window closes, and it
//!   sits beside the other one.
//!
//! The arrangement is pinned by `setup::tests::every_tab_holds_what_it_is_supposed_to`,
//! which renders each tab and compares what it holds against `settings/tabs.snapshot`. A
//! setting that moves tabs, loses its caption or disappears behind a `#[cfg]` fails that
//! test with the new text printed ready to read — so a deliberate move is one paste, and
//! an accidental one is not silent.

/// The machine being edited and its rules, kept in `trs80-host` so a phone can use them too.
pub use trs80_host::setup as model;
pub mod apply;
pub mod saved;
pub mod setup;
pub mod state;

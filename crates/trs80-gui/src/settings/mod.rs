//! What machine to build, and the rules that keep it buildable.
//!
//! This was a 260px strip down the right-hand side of the window — 30% of the screen
//! given up whether or not anyone was using it, and too narrow to lay a form out in. It
//! is now a window of its own ([`setup`]), driven by a model that has no `egui` in it at
//! all ([`model`]) so the hardware dependency rules can be tested without a GL context,
//! and a plan for what a rebuild costs ([`restart`]).
//!
//! What the machine *is* lives in that window, because changing any of it means building
//! a new machine. What the machine is *doing* — speed, pause, reset — stayed in the main
//! window's status bar, where it can be read against the screen.

pub mod model;
pub mod restart;
pub mod saved;
pub mod setup;
pub mod state;

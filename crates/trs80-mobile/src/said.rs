//! What both bindings say when an app hands over too little, each sentence written once.
//!
//! `jni_bridge.rs` throws these and `ffi.rs` records them for `trs80_last_error`; each typed its
//! own copy. The sentences an operation says about itself are in [`crate::emu`] and
//! [`crate::abi`].

pub const NO_STORAGE: &str = "no storage directory was given";
pub const NO_MACHINE: &str = "no machine was given";
pub const NO_FILE: &str = "no file was named";
pub const NO_TEXT: &str = "no text was given";
pub const NO_PROGRAM: &str = "no program was named";
pub const NO_TITLE: &str = "no title was named";
pub const NAME_AND_TEXT: &str = "a name and some text are both needed";
pub const NOTHING_TO_FIND: &str = "nothing to look for";

/// A provider id the chat does not know, as both bindings and the bridge say it.
pub fn no_provider(id: &str) -> String {
    format!("there is no provider {id:?}")
}

//! Sentences the chat says in more than one place, each written once.
//!
//! The reply and list parsers, the tool runner and the settings each typed their own copy, and
//! the Ollama address had two wordings: one that said what to type, and one that did not.

/// A reply that carried no message for the transcript.
pub(crate) const NO_MESSAGE: &str = "the reply had no message";
/// A model list with no models in it.
pub(crate) const NO_MODELS: &str = "the list held no models";
/// A model's tool call whose arguments were not an object.
pub(crate) const NOT_AN_OBJECT: &str =
    "the arguments were not a JSON object; send them again as one";
/// An Ollama address [`crate::ollama::address_ok`] refuses, said as what to type instead.
pub(crate) const BAD_OLLAMA_ADDRESS: &str =
    "Ollama's address must be http:// or https://, a host and a port, and no more";

/// `what` (the reply, the list) did not parse, and why.
pub(crate) fn not_json(what: &str, e: impl std::fmt::Display) -> String {
    format!("the {what} was not JSON: {e}")
}

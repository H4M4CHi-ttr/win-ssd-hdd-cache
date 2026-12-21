//! Standalone replay fork for the cancel105 experiment. Not a product crate.
#![forbid(unsafe_code)]
#[path = "../../../crates/cache-model/src/completion.rs"]
pub mod completion;
mod oracle;
pub mod replay;

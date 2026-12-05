//! dclint: lint controlled documents and report review dates.
//!
//! Rust port of the Python project doc-control-linter. Same rule IDs, messages, and exit codes.

pub mod cli;
pub mod csvfile;
pub mod dates;
pub mod json;
pub mod parse;
pub mod register;
pub mod rules;
pub mod xml;
pub mod zip;

//! Interact with and control the terminal.
//!
//! - [`Terminal`] is the terminal the program runs in: raw mode, events,
//!   queries and modes (Unix only).
//! - [`ansi`] builds the sequences that tell a terminal what to do.
//! - [`Parser`] turns what a terminal sends back into [`Event`]s. It does no
//!   I/O.
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod ansi;
mod event;
mod parser;
#[cfg(unix)]
mod terminal;

pub use event::*;
pub use parser::{MAX_CSI, MAX_PASTE, MAX_STRING, Parser};
#[cfg(unix)]
pub use terminal::Terminal;

#[cfg(all(doctest, unix))]
#[doc = include_str!("../README.md")]
struct Readme;

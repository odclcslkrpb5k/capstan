//! What sound looks like, as numbers that can be trusted: how loud it is over any stretch of it, and how much of which tone is in it. Nothing here
//! knows of files, windows or colours.
//!
//! Samples are parts of the loudest that there is, which is 1. What is no number, as a file may have it, counts as silence.

mod layout;
mod levels;
mod spectrum;

pub use layout::{FAINTEST, LOWEST, Layout, SECONDS};
pub use levels::{Level, Levels};
pub use spectrum::{QUIETEST, Spectrum, decibels};

/// There was no memory for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoMemory;

/// A sample as it is counted.
fn sound(own: f32) -> f32 {
    if own.is_finite() { own } else { 0.0 }
}

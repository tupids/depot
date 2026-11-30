//! A library for a board with no operating system, built on core and alloc.
#![no_std]

extern crate alloc;

use alloc::vec::Vec;

/// The readings above a threshold.
pub fn above(readings: &[u16], threshold: u16) -> Vec<u16> {
    readings
        .iter()
        .copied()
        .filter(|reading| *reading > threshold)
        .collect()
}

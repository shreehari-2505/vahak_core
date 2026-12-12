//! `vahak_core` — Foundational Vahak Protocol & Transport Library
//!
//! Environment boundary:
//! - Compiles as `#![no_std]` when built with `--no-default-features` (e.g. ESP32).
//! - Enables OS/network transports when `std` / `udp` features are active.

#![cfg_attr(not(feature = "std"), no_std)]
// Enforce our zero-panic rule from RULES.md at compile time in library code.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod error;
pub mod protocol;

#[cfg(any(feature = "udp", feature = "tcp", feature = "ble"))]
pub mod transport;

#[cfg(any(feature = "python", feature = "c-abi"))]
pub mod ffi;

pub use error::VahakError;

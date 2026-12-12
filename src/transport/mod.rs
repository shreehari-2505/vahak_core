//! Platform I/O transport layer.
//!
//! Environment boundary:
//! - Requires `std` (OS sockets / radios).
//! - Each transport is isolated behind its own Cargo feature flag (`udp`, `ble`, etc.).

#[cfg(feature = "ble")]
pub mod ble;
#[cfg(feature = "udp")]
pub mod smart_lan;
#[cfg(feature = "tcp")]
pub mod tcp;
#[cfg(feature = "udp")]
pub mod udp;

//! Thin Foreign Function Interface (FFI) bindings layer.
//!
//! Environment boundary:
//! - Contains **zero** business logic; only translates types and errors between
//!   `vahak_core` and target languages (Python via `PyO3`, Dart via FRB).

#[cfg(feature = "c-abi")]
pub mod c_abi;
#[cfg(feature = "python")]
pub mod python;

//! Unified error type for `vahak_core`.
//!
//! Environment boundary: 100% `no_std` compatible (uses `core::fmt`).

use core::fmt;

/// All errors that can occur when encoding, decoding, or transporting Vahak frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VahakError {
    /// Incoming buffer is shorter than the minimum required header or payload length.
    PacketTooShort { expected: usize, actual: usize },

    /// Packet or destination buffer exceeds the safe MTU/frame limit.
    PacketTooLarge { max: usize, actual: usize },

    /// Frame does not start with the Vahak magic bytes (`b"VHK1"`).
    InvalidMagic,

    /// Protocol version byte is not supported by this build.
    UnsupportedVersion(u8),

    /// Device role byte is not a recognized `DeviceRole` variant.
    InvalidRole(u8),

    /// Device name bytes are not valid UTF-8.
    InvalidUtf8,

    /// Device name exceeds the fixed `MAX_DEVICE_NAME_LEN` limit.
    NameTooLong { max: usize, actual: usize },

    /// Underlying OS socket / I/O error (`std` only).
    #[cfg(feature = "std")]
    Io(std::io::ErrorKind),

    /// No Bluetooth adapter found on this machine (`ble` feature only).
    #[cfg(feature = "ble")]
    BleAdapterNotFound,

    /// Bluetooth LE scan or radio operation failed (`ble` feature only).
    #[cfg(feature = "ble")]
    BleOperationFailed,
}

impl fmt::Display for VahakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PacketTooShort { expected, actual } => {
                write!(
                    f,
                    "packet too short: expected >= {expected} B, got {actual} B"
                )
            }
            Self::PacketTooLarge { max, actual } => {
                write!(f, "packet too large: max {max} B, got {actual} B")
            }
            Self::InvalidMagic => write!(f, "invalid magic bytes (expected VHK1)"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version: {v}"),
            Self::InvalidRole(r) => write!(f, "invalid device role byte: {r}"),
            Self::InvalidUtf8 => write!(f, "device name is not valid UTF-8"),
            Self::NameTooLong { max, actual } => {
                write!(f, "device name too long: max {max} B, got {actual} B")
            }
            #[cfg(feature = "std")]
            Self::Io(kind) => write!(f, "socket I/O error: {kind:?}"),
            #[cfg(feature = "ble")]
            Self::BleAdapterNotFound => write!(f, "no Bluetooth LE adapter found"),
            #[cfg(feature = "ble")]
            Self::BleOperationFailed => write!(f, "Bluetooth LE operation failed"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for VahakError {}

#[cfg(feature = "std")]
impl From<std::io::Error> for VahakError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.kind())
    }
}

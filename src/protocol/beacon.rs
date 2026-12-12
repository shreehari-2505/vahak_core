//! Vahak Discovery Beacon Wire Format (`no_std`, zero-allocation).
//!
//! Environment boundary:
//! - 100% `no_std`. Operates strictly on stack-allocated byte slices.
//!
//! # Wire Layout (Big-Endian / Network Byte Order)
//! ```text
//! Offset  Size  Field         Description
//! ------  ----  ------------  -----------------------------------------
//! 0..4    4     magic         b"VHK1" (rejects unrelated LAN noise)
//! 4       1     version       Protocol version (currently 1)
//! 5       1     role          DeviceRole (1 = Hub, 2 = Client, 3 = Relay)
//! 6..8    2     service_port  u16 big-endian (e.g. 8000 for HTTP Vault)
//! 8..12   4     capabilities  u32 big-endian bitmask (UDP/TCP/BLE/etc.)
//! 12      1     name_len      Byte length of device_name (0..=64)
//! 13..    N     device_name   UTF-8 device name bytes (N = name_len)
//! ```

use core::str;

use crate::error::VahakError;

/// Magic bytes identifying every Vahak wire frame.
pub const PROTOCOL_MAGIC: [u8; 4] = *b"VHK1";

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u8 = 1;

/// Fixed header size in bytes before the variable-length `device_name`.
pub const BEACON_HEADER_LEN: usize = 13;

/// Maximum UTF-8 byte length for a device name inside a beacon.
pub const MAX_DEVICE_NAME_LEN: usize = 64;

/// Maximum encoded beacon size in bytes (77 B — well under Ethernet 1500 B MTU).
pub const MAX_BEACON_LEN: usize = BEACON_HEADER_LEN + MAX_DEVICE_NAME_LEN;

/// Role advertised by a device on the Vahak mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DeviceRole {
    /// Serves files/streams (e.g., laptop or spare Android Hub).
    Hub = 1,
    /// Browses/syncs from a Hub (e.g., phone or desktop client).
    Client = 2,
    /// Relays discovery/control packets (e.g., low-power ESP32 node).
    Relay = 3,
}

impl DeviceRole {
    /// Convert a raw wire byte into a `DeviceRole`.
    ///
    /// # Errors
    /// Returns [`VahakError::InvalidRole`] if the byte is not `1`, `2`, or `3`.
    pub const fn from_u8(value: u8) -> Result<Self, VahakError> {
        match value {
            1 => Ok(Self::Hub),
            2 => Ok(Self::Client),
            3 => Ok(Self::Relay),
            _ => Err(VahakError::InvalidRole(value)),
        }
    }
}

/// Bitmask of transport capabilities advertised by a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities(pub u32);

impl Capabilities {
    /// Node accepts HTTP/TCP Vault transfers on `service_port`.
    pub const TCP_VAULT: u32 = 1 << 0;
    /// Node participates in UDP broadcast/multicast discovery.
    pub const UDP_BEACON: u32 = 1 << 1;
    /// Node has a BLE radio for low-power wakeups.
    pub const BLE: u32 = 1 << 2;
    /// Node supports HTTP Range (`206`) live media streaming.
    pub const STREAMING: u32 = 1 << 3;

    /// Create a new `Capabilities` bitmask from raw `u32` flags.
    #[must_use]
    pub const fn new(bits: u32) -> Self {
        Self(bits)
    }

    /// Returns `true` if all bits in `flag` are set.
    #[must_use]
    pub const fn has(self, flag: u32) -> bool {
        (self.0 & flag) == flag
    }
}

/// Stack-allocated discovery beacon packet.
///
/// Uses a fixed `[u8; 64]` buffer instead of `String` so it works identically
/// on Linux/Android/iOS and `no_std` microcontrollers like ESP32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeaconPacket {
    /// Protocol version (always [`PROTOCOL_VERSION`] on encode).
    pub version: u8,
    /// Role of the advertising device.
    pub role: DeviceRole,
    /// TCP port where the device serves Vahak HTTP/streaming endpoints (0 if none).
    pub service_port: u16,
    /// Bitmask of supported transports and features.
    pub capabilities: Capabilities,
    name_len: u8,
    name_buf: [u8; MAX_DEVICE_NAME_LEN],
}

impl BeaconPacket {
    /// Construct a new [`BeaconPacket`] with a validated UTF-8 device name.
    ///
    /// # Errors
    /// Returns [`VahakError::NameTooLong`] if `device_name.len() > MAX_DEVICE_NAME_LEN`.
    pub fn new(
        role: DeviceRole,
        service_port: u16,
        capabilities: Capabilities,
        device_name: &str,
    ) -> Result<Self, VahakError> {
        let name_bytes = device_name.as_bytes();
        if name_bytes.len() > MAX_DEVICE_NAME_LEN {
            return Err(VahakError::NameTooLong {
                max: MAX_DEVICE_NAME_LEN,
                actual: name_bytes.len(),
            });
        }

        let mut name_buf = [0u8; MAX_DEVICE_NAME_LEN];
        // Safe copy: we just verified `name_bytes.len() <= MAX_DEVICE_NAME_LEN`.
        if let Some(dst) = name_buf.get_mut(..name_bytes.len()) {
            dst.copy_from_slice(name_bytes);
        }

        Ok(Self {
            version: PROTOCOL_VERSION,
            role,
            service_port,
            capabilities,
            name_len: name_bytes.len() as u8,
            name_buf,
        })
    }

    /// Return the device name as a `&str`.
    #[must_use]
    pub fn device_name(&self) -> &str {
        let len = usize::from(self.name_len).min(MAX_DEVICE_NAME_LEN);
        let slice = self.name_buf.get(..len).unwrap_or(&[]);
        // Invariant: `name_buf[..name_len]` is always validated UTF-8 via `new` or `decode`.
        str::from_utf8(slice).unwrap_or("")
    }

    /// Encode this beacon into `out`, returning the number of bytes written.
    ///
    /// # Errors
    /// Returns [`VahakError::PacketTooShort`] if `out` is smaller than the encoded frame.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, VahakError> {
        let name_len = usize::from(self.name_len).min(MAX_DEVICE_NAME_LEN);
        let total_len = BEACON_HEADER_LEN + name_len;

        if out.len() < total_len {
            return Err(VahakError::PacketTooShort {
                expected: total_len,
                actual: out.len(),
            });
        }

        let Some(dst) = out.get_mut(..total_len) else {
            return Err(VahakError::PacketTooShort {
                expected: total_len,
                actual: out.len(),
            });
        };

        dst[0..4].copy_from_slice(&PROTOCOL_MAGIC);
        dst[4] = self.version;
        dst[5] = self.role as u8;
        dst[6..8].copy_from_slice(&self.service_port.to_be_bytes());
        dst[8..12].copy_from_slice(&self.capabilities.0.to_be_bytes());
        dst[12] = name_len as u8;

        if let (Some(src), Some(name_dst)) = (
            self.name_buf.get(..name_len),
            dst.get_mut(BEACON_HEADER_LEN..total_len),
        ) {
            name_dst.copy_from_slice(src);
        }

        Ok(total_len)
    }

    /// Decode and validate a [`BeaconPacket`] from untrusted wire bytes.
    ///
    /// # Errors
    /// Returns:
    /// - [`VahakError::PacketTooShort`] if the buffer is smaller than [`BEACON_HEADER_LEN`] or truncated.
    /// - [`VahakError::InvalidMagic`] if the first 4 bytes are not `b"VHK1"`.
    /// - [`VahakError::UnsupportedVersion`] if the version byte is not [`PROTOCOL_VERSION`].
    /// - [`VahakError::InvalidRole`] if the role byte is unknown.
    /// - [`VahakError::NameTooLong`] if `name_len > MAX_DEVICE_NAME_LEN`.
    /// - [`VahakError::InvalidUtf8`] if the name bytes are not valid UTF-8.
    pub fn decode(bytes: &[u8]) -> Result<Self, VahakError> {
        let Some(hdr) = bytes.get(..BEACON_HEADER_LEN) else {
            return Err(VahakError::PacketTooShort {
                expected: BEACON_HEADER_LEN,
                actual: bytes.len(),
            });
        };

        if hdr[0..4] != PROTOCOL_MAGIC {
            return Err(VahakError::InvalidMagic);
        }

        let version = hdr[4];
        if version != PROTOCOL_VERSION {
            return Err(VahakError::UnsupportedVersion(version));
        }

        let role = DeviceRole::from_u8(hdr[5])?;
        let service_port = u16::from_be_bytes([hdr[6], hdr[7]]);
        let capabilities = Capabilities(u32::from_be_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]));
        let name_len = usize::from(hdr[12]);

        if name_len > MAX_DEVICE_NAME_LEN {
            return Err(VahakError::NameTooLong {
                max: MAX_DEVICE_NAME_LEN,
                actual: name_len,
            });
        }

        let total_len = BEACON_HEADER_LEN + name_len;
        let Some(name_slice) = bytes.get(BEACON_HEADER_LEN..total_len) else {
            return Err(VahakError::PacketTooShort {
                expected: total_len,
                actual: bytes.len(),
            });
        };

        // Validate UTF-8 before copying into our fixed stack buffer.
        if str::from_utf8(name_slice).is_err() {
            return Err(VahakError::InvalidUtf8);
        }

        let mut name_buf = [0u8; MAX_DEVICE_NAME_LEN];
        if let Some(dst) = name_buf.get_mut(..name_len) {
            dst.copy_from_slice(name_slice);
        }

        Ok(Self {
            version,
            role,
            service_port,
            capabilities,
            name_len: name_len as u8,
            name_buf,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encode_decode() {
        let caps = Capabilities::new(Capabilities::TCP_VAULT | Capabilities::UDP_BEACON);
        let pkt = BeaconPacket::new(DeviceRole::Hub, 8000, caps, "shreehari-laptop")
            .expect("valid beacon");

        let mut buf = [0u8; MAX_BEACON_LEN];
        let len = pkt.encode(&mut buf).expect("encode fits");
        assert_eq!(len, BEACON_HEADER_LEN + "shreehari-laptop".len());

        let decoded = BeaconPacket::decode(&buf[..len]).expect("decode succeeds");
        assert_eq!(decoded, pkt);
        assert_eq!(decoded.device_name(), "shreehari-laptop");
        assert_eq!(decoded.service_port, 8000);
        assert!(decoded.capabilities.has(Capabilities::TCP_VAULT));
        assert!(!decoded.capabilities.has(Capabilities::BLE));
    }

    #[test]
    fn rejects_bad_magic() {
        let mut buf = [0u8; MAX_BEACON_LEN];
        buf[0..4].copy_from_slice(b"NOPE");
        assert_eq!(BeaconPacket::decode(&buf), Err(VahakError::InvalidMagic));
    }

    #[test]
    fn rejects_truncated_header() {
        let buf = [0u8; 5];
        assert_eq!(
            BeaconPacket::decode(&buf),
            Err(VahakError::PacketTooShort {
                expected: BEACON_HEADER_LEN,
                actual: 5,
            })
        );
    }

    #[test]
    fn rejects_invalid_utf8_name() {
        let pkt =
            BeaconPacket::new(DeviceRole::Client, 0, Capabilities::default(), "ok").expect("valid");
        let mut buf = [0u8; MAX_BEACON_LEN];
        let len = pkt.encode(&mut buf).expect("encode");
        buf[BEACON_HEADER_LEN] = 0xFF; // invalid UTF-8 byte
        assert_eq!(
            BeaconPacket::decode(&buf[..len]),
            Err(VahakError::InvalidUtf8)
        );
    }

    #[test]
    fn rejects_oversized_name() {
        let long_name = "a".repeat(MAX_DEVICE_NAME_LEN + 1);
        let err = BeaconPacket::new(DeviceRole::Hub, 8000, Capabilities::default(), &long_name);
        assert_eq!(
            err,
            Err(VahakError::NameTooLong {
                max: MAX_DEVICE_NAME_LEN,
                actual: MAX_DEVICE_NAME_LEN + 1,
            })
        );
    }
}

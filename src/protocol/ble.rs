//! Compact BLE Legacy Advertising Payload (`no_std`, zero-allocation).
//!
//! Environment boundary:
//! - 100% `no_std`, zero OS/network/heap dependencies.
//!
//! # Why a Separate BLE Format?
//! Standard BLE 4.x legacy advertising packets allow at most **31 bytes total**
//! (and ~26–27 bytes of Manufacturer Specific Data after AD flags). Our UDP
//! [`BeaconPacket`](crate::protocol::BeaconPacket) can reach 77 bytes, so BLE
//! uses this ultra-compact frame instead:
//!
//! ```text
//! Offset  Size  Field         Description
//! ------  ----  ------------  -----------------------------------------
//! 0..4    4     magic         b"VHK1"
//! 4       1     version       Protocol version (1)
//! 5       1     role          DeviceRole (1 = Hub, 2 = Client, 3 = Relay)
//! 6..8    2     service_port  u16 big-endian (e.g. 8000)
//! 8..10   2     caps_low      Low 16 bits of Capabilities bitmask
//! 10      1     name_len      Byte length of short_name (0..=15)
//! 11..    N     short_name    UTF-8 short device name (max 15 B)
//! ```
//! Total size: **11..=26 bytes** — fits inside a single BLE legacy advertisement.

use core::str;

use crate::error::VahakError;
use crate::protocol::beacon::{Capabilities, DeviceRole, PROTOCOL_MAGIC, PROTOCOL_VERSION};

/// Fixed header size for a BLE advertising beacon.
pub const BLE_HEADER_LEN: usize = 11;

/// Maximum UTF-8 byte length for the short name inside a BLE advertisement.
pub const MAX_BLE_NAME_LEN: usize = 15;

/// Maximum encoded BLE beacon payload size (26 B — fits in 31 B legacy AD frame).
pub const MAX_BLE_BEACON_LEN: usize = BLE_HEADER_LEN + MAX_BLE_NAME_LEN;

/// Ultra-compact discovery beacon designed for BLE Manufacturer Specific Data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BleBeaconAd {
    /// Protocol version (always [`PROTOCOL_VERSION`] on encode).
    pub version: u8,
    /// Role of the advertising device.
    pub role: DeviceRole,
    /// TCP port where the device serves Vahak HTTP/streaming endpoints.
    pub service_port: u16,
    /// Compact 16-bit capability flags.
    pub capabilities: Capabilities,
    name_len: u8,
    name_buf: [u8; MAX_BLE_NAME_LEN],
}

impl BleBeaconAd {
    /// Construct a new [`BleBeaconAd`] with a short UTF-8 device name (max 15 bytes).
    ///
    /// # Errors
    /// Returns [`VahakError::NameTooLong`] if `short_name.len() > MAX_BLE_NAME_LEN`.
    pub fn new(
        role: DeviceRole,
        service_port: u16,
        capabilities: Capabilities,
        short_name: &str,
    ) -> Result<Self, VahakError> {
        let name_bytes = short_name.as_bytes();
        if name_bytes.len() > MAX_BLE_NAME_LEN {
            return Err(VahakError::NameTooLong {
                max: MAX_BLE_NAME_LEN,
                actual: name_bytes.len(),
            });
        }

        let mut name_buf = [0u8; MAX_BLE_NAME_LEN];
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

    /// Return the short device name as a `&str`.
    #[must_use]
    pub fn short_name(&self) -> &str {
        let len = usize::from(self.name_len).min(MAX_BLE_NAME_LEN);
        let slice = self.name_buf.get(..len).unwrap_or(&[]);
        str::from_utf8(slice).unwrap_or("")
    }

    /// Encode this BLE advertisement into `out`, returning the byte count written.
    ///
    /// # Errors
    /// Returns [`VahakError::PacketTooShort`] if `out` is smaller than the encoded frame.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, VahakError> {
        let name_len = usize::from(self.name_len).min(MAX_BLE_NAME_LEN);
        let total_len = BLE_HEADER_LEN + name_len;

        let Some(dst) = out.get_mut(..total_len) else {
            return Err(VahakError::PacketTooShort {
                expected: total_len,
                actual: out.len(),
            });
        };

        let caps_low = (self.capabilities.0 & 0xFFFF) as u16;

        dst[0..4].copy_from_slice(&PROTOCOL_MAGIC);
        dst[4] = self.version;
        dst[5] = self.role as u8;
        dst[6..8].copy_from_slice(&self.service_port.to_be_bytes());
        dst[8..10].copy_from_slice(&caps_low.to_be_bytes());
        dst[10] = name_len as u8;

        if let (Some(src), Some(name_dst)) = (
            self.name_buf.get(..name_len),
            dst.get_mut(BLE_HEADER_LEN..total_len),
        ) {
            name_dst.copy_from_slice(src);
        }

        Ok(total_len)
    }

    /// Decode a [`BleBeaconAd`] from raw BLE Manufacturer Specific Data bytes.
    ///
    /// # Errors
    /// Returns [`VahakError`] if magic, version, role, length, or UTF-8 validation fails.
    pub fn decode(bytes: &[u8]) -> Result<Self, VahakError> {
        let Some(hdr) = bytes.get(..BLE_HEADER_LEN) else {
            return Err(VahakError::PacketTooShort {
                expected: BLE_HEADER_LEN,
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
        let caps_low = u16::from_be_bytes([hdr[8], hdr[9]]);
        let name_len = usize::from(hdr[10]);

        if name_len > MAX_BLE_NAME_LEN {
            return Err(VahakError::NameTooLong {
                max: MAX_BLE_NAME_LEN,
                actual: name_len,
            });
        }

        let total_len = BLE_HEADER_LEN + name_len;
        let Some(name_slice) = bytes.get(BLE_HEADER_LEN..total_len) else {
            return Err(VahakError::PacketTooShort {
                expected: total_len,
                actual: bytes.len(),
            });
        };

        if str::from_utf8(name_slice).is_err() {
            return Err(VahakError::InvalidUtf8);
        }

        let mut name_buf = [0u8; MAX_BLE_NAME_LEN];
        if let Some(dst) = name_buf.get_mut(..name_len) {
            dst.copy_from_slice(name_slice);
        }

        Ok(Self {
            version,
            role,
            service_port,
            capabilities: Capabilities::new(u32::from(caps_low)),
            name_len: name_len as u8,
            name_buf,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ble_ad_roundtrip_fits_under_27_bytes() {
        let caps = Capabilities::new(Capabilities::TCP_VAULT | Capabilities::BLE);
        let ad = BleBeaconAd::new(DeviceRole::Hub, 8000, caps, "vahak-lap").expect("valid");

        let mut buf = [0u8; MAX_BLE_BEACON_LEN];
        let len = ad.encode(&mut buf).expect("encode");
        assert!(len <= MAX_BLE_BEACON_LEN);

        let decoded = BleBeaconAd::decode(&buf[..len]).expect("decode");
        assert_eq!(decoded, ad);
        assert_eq!(decoded.short_name(), "vahak-lap");
        assert!(decoded.capabilities.has(Capabilities::BLE));
    }

    #[test]
    fn ble_ad_rejects_name_over_15_bytes() {
        let err = BleBeaconAd::new(
            DeviceRole::Client,
            0,
            Capabilities::default(),
            "this-name-is-way-too-long",
        );
        assert_eq!(
            err,
            Err(VahakError::NameTooLong {
                max: MAX_BLE_NAME_LEN,
                actual: 25,
            })
        );
    }
}

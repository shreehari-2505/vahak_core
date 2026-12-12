//! Pure wire protocol definitions (`no_std`).
//!
//! Environment boundary:
//! - 100% `no_std`, zero heap allocation, zero OS/network imports.
//! - Safe to compile directly into embedded firmware (e.g. ESP32) as well as desktop/mobile.

pub mod beacon;
pub mod ble;
pub mod compress;

pub use beacon::{
    BeaconPacket, Capabilities, DeviceRole, BEACON_HEADER_LEN, MAX_BEACON_LEN, MAX_DEVICE_NAME_LEN,
    PROTOCOL_MAGIC, PROTOCOL_VERSION,
};
pub use ble::{BleBeaconAd, BLE_HEADER_LEN, MAX_BLE_BEACON_LEN, MAX_BLE_NAME_LEN};
pub use compress::{compress_rle, decompress_rle, COMPRESS_HEADER_LEN, COMPRESS_MAGIC};

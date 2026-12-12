//! Bluetooth Low Energy (BLE) Discovery Transport (`feature = "ble"`).
//!
//! Environment boundary:
//! - Requires `std` + `ble` feature (`btleplug` + `tokio`).
//! - Linux Peripheral advertising additionally requires `feature = "ble-advertise-linux"` (`bluer`).
//!
//! # How BLE Fits Into Vahak
//! BLE is Vahak's **low-power wake-up / whisper layer**:
//! - Devices advertise a compact [`BleBeaconAd`] (11–26 bytes) inside BLE
//!   Manufacturer Specific Data under [`VAHAK_BLE_COMPANY_ID`].
//! - Nearby scanners decode the advertisement without needing a Wi-Fi router
//!   or pairing prompt, then wake up Wi-Fi/TCP only when transferring files.

use std::time::Duration;

use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
use btleplug::platform::Manager;

use crate::error::VahakError;
use crate::protocol::{BleBeaconAd, MAX_BLE_BEACON_LEN};

/// Bluetooth SIG reserved testing/development Company Identifier (`0xFFFF`).
///
/// Replace with an officially assigned Bluetooth SIG Company ID before store release.
pub const VAHAK_BLE_COMPANY_ID: u16 = 0xFFFF;

/// A nearby Vahak node discovered over BLE advertising.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlePeer {
    /// OS-reported BLE peripheral identifier or MAC address.
    pub address: String,
    /// Optional local device name reported by the OS BLE stack.
    pub local_name: Option<String>,
    /// Signal strength in dBm (closer to 0 means stronger signal).
    pub rssi: Option<i16>,
    /// Decoded Vahak [`BleBeaconAd`] payload.
    pub beacon: BleBeaconAd,
}

/// Summary of a BLE scan window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BleScanReport {
    /// Total number of raw BLE peripherals observed during the scan window.
    pub total_devices_seen: usize,
    /// Subset of peripherals advertising a valid `VHK1` [`BleBeaconAd`].
    pub vahak_peers: Vec<BlePeer>,
}

/// Scan the local BLE airspace for `duration` and decode any Vahak advertisements.
///
/// # Errors
/// - Returns [`VahakError::BleAdapterNotFound`] if no Bluetooth radio is present.
/// - Returns [`VahakError::BleOperationFailed`] if the OS BLE stack rejects the scan.
pub async fn scan_ble(duration: Duration) -> Result<BleScanReport, VahakError> {
    let manager = Manager::new()
        .await
        .map_err(|_| VahakError::BleOperationFailed)?;
    let adapters = manager
        .adapters()
        .await
        .map_err(|_| VahakError::BleOperationFailed)?;
    let Some(adapter) = adapters.into_iter().next() else {
        return Err(VahakError::BleAdapterNotFound);
    };

    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(|_| VahakError::BleOperationFailed)?;

    tokio::time::sleep(duration).await;

    let _ = adapter.stop_scan().await;

    let peripherals = adapter
        .peripherals()
        .await
        .map_err(|_| VahakError::BleOperationFailed)?;
    let total_devices_seen = peripherals.len();
    let mut vahak_peers = Vec::new();

    for peripheral in peripherals {
        let Ok(Some(props)) = peripheral.properties().await else {
            continue;
        };

        let Some(raw_ad) = props.manufacturer_data.get(&VAHAK_BLE_COMPANY_ID) else {
            continue;
        };

        if let Ok(beacon) = BleBeaconAd::decode(raw_ad) {
            vahak_peers.push(BlePeer {
                address: props.address.to_string(),
                local_name: props.local_name,
                rssi: props.rssi,
                beacon,
            });
        }
    }

    Ok(BleScanReport {
        total_devices_seen,
        vahak_peers,
    })
}

/// Linux BlueZ Peripheral advertiser (`feature = "ble-advertise-linux"`).
///
/// Keeps the BLE advertisement active until this struct is dropped.
#[cfg(feature = "ble-advertise-linux")]
pub struct BleAdvertiser {
    _session: bluer::Session,
    _adapter: bluer::Adapter,
    _handle: bluer::adv::AdvertisementHandle,
}

#[cfg(feature = "ble-advertise-linux")]
impl BleAdvertiser {
    /// Register and broadcast `ad` via Linux BlueZ until the returned handle is dropped.
    ///
    /// # Errors
    /// - Returns [`VahakError::PacketTooShort`] if encoding `ad` fails.
    /// - Returns [`VahakError::BleAdapterNotFound`] if no default BlueZ adapter exists.
    /// - Returns [`VahakError::BleOperationFailed`] if BlueZ refuses the advertisement.
    pub async fn start(ad: &BleBeaconAd) -> Result<Self, VahakError> {
        let mut buf = [0u8; MAX_BLE_BEACON_LEN];
        let len = ad.encode(&mut buf)?;
        let payload = buf.get(..len).ok_or(VahakError::PacketTooShort {
            expected: len,
            actual: buf.len(),
        })?;

        let session = bluer::Session::new()
            .await
            .map_err(|_| VahakError::BleOperationFailed)?;
        let adapter = session
            .default_adapter()
            .await
            .map_err(|_| VahakError::BleAdapterNotFound)?;

        adapter
            .set_powered(true)
            .await
            .map_err(|_| VahakError::BleOperationFailed)?;

        let mut manufacturer_data = std::collections::BTreeMap::new();
        manufacturer_data.insert(VAHAK_BLE_COMPANY_ID, payload.to_vec());

        let adv = bluer::adv::Advertisement {
            advertisement_type: bluer::adv::Type::Broadcast,
            manufacturer_data,
            ..Default::default()
        };

        let handle = adapter
            .advertise(adv)
            .await
            .map_err(|_| VahakError::BleOperationFailed)?;

        Ok(Self {
            _session: session,
            _adapter: adapter,
            _handle: handle,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Capabilities, DeviceRole};

    #[test]
    fn manufacturer_payload_roundtrip_matches_ble_ad() {
        let ad = BleBeaconAd::new(
            DeviceRole::Hub,
            8000,
            Capabilities::new(Capabilities::BLE | Capabilities::TCP_VAULT),
            "vahak-ble",
        )
        .expect("valid");

        let mut buf = [0u8; MAX_BLE_BEACON_LEN];
        let len = ad.encode(&mut buf).expect("encode");
        let decoded = BleBeaconAd::decode(&buf[..len]).expect("decode");
        assert_eq!(decoded, ad);
        assert_eq!(VAHAK_BLE_COMPANY_ID, 0xFFFF);
    }
}

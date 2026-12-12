//! Python bindings for `vahak_core` via `PyO3` (`feature = "python"`).
//!
//! Environment boundary:
//! - Thin wrapper only: delegates all discovery/protocol work to `transport::smart_lan`.
//! - Build `.so` for Python:
//!   `cargo build --release --features python,pyo3/extension-module`

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;

use crate::error::VahakError;
use crate::protocol::{BeaconPacket, Capabilities, DeviceRole};
use crate::transport::smart_lan::{PeerEvent, SmartLanReceiver, SmartLanTransmitter};
use crate::transport::udp::DEFAULT_DISCOVERY_PORT;

fn to_py_err(err: VahakError) -> PyErr {
    match err {
        VahakError::NameTooLong { .. }
        | VahakError::InvalidMagic
        | VahakError::InvalidRole(_)
        | VahakError::InvalidUtf8
        | VahakError::UnsupportedVersion(_) => PyValueError::new_err(err.to_string()),
        _ => PyRuntimeError::new_err(err.to_string()),
    }
}

/// Python wrapper around [`SmartLanTransmitter`].
#[pyclass(name = "SmartLanTransmitter")]
pub struct PySmartLanTransmitter {
    inner: SmartLanTransmitter,
}

#[pymethods]
impl PySmartLanTransmitter {
    /// Create a Smart-LAN transmitter targeting all active subnets + multicast.
    #[new]
    #[pyo3(signature = (port = DEFAULT_DISCOVERY_PORT))]
    fn new(port: u16) -> PyResult<Self> {
        let inner = SmartLanTransmitter::discover(port).map_err(to_py_err)?;
        Ok(Self { inner })
    }

    /// Return the list of target `ip:port` strings currently configured.
    fn targets(&self) -> Vec<String> {
        self.inner
            .targets()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Re-scan OS network interfaces for new/changed subnets.
    fn refresh(&mut self) {
        self.inner.refresh_targets();
    }

    /// Broadcast a Hub beacon and return `(sent_count, failed_count)`.
    fn send_hub_beacon(&self, name: &str, service_port: u16) -> PyResult<(usize, usize)> {
        let caps = Capabilities::new(
            Capabilities::TCP_VAULT | Capabilities::UDP_BEACON | Capabilities::STREAMING,
        );
        let pkt =
            BeaconPacket::new(DeviceRole::Hub, service_port, caps, name).map_err(to_py_err)?;
        let report = self.inner.send_beacon(&pkt).map_err(to_py_err)?;
        Ok((report.sent_count, report.failed_count))
    }
}

/// Python wrapper around [`SmartLanReceiver`].
#[pyclass(name = "SmartLanReceiver")]
pub struct PySmartLanReceiver {
    inner: SmartLanReceiver,
}

#[pymethods]
impl PySmartLanReceiver {
    /// Bind a deduplicating LAN receiver on `0.0.0.0:<port>`.
    #[new]
    #[pyo3(signature = (port = DEFAULT_DISCOVERY_PORT, timeout_ms = 1000, ttl_secs = 10))]
    fn new(port: u16, timeout_ms: u64, ttl_secs: u64) -> PyResult<Self> {
        let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
        let inner = SmartLanReceiver::bind(
            addr,
            Some(Duration::from_millis(timeout_ms)),
            Duration::from_secs(ttl_secs),
        )
        .map_err(to_py_err)?;
        Ok(Self { inner })
    }

    /// Poll for the next peer event.
    ///
    /// Returns `None` on timeout/duplicate echo, or `(event, ip, service_port, name)`.
    fn poll(&mut self) -> PyResult<Option<(String, String, u16, String)>> {
        let event = self.inner.poll().map_err(to_py_err)?;
        Ok(event.map(|ev| match ev {
            PeerEvent::Discovered(p) => (
                "discovered".to_owned(),
                p.addr.ip().to_string(),
                p.packet.service_port,
                p.packet.device_name().to_owned(),
            ),
            PeerEvent::Updated(p) => (
                "updated".to_owned(),
                p.addr.ip().to_string(),
                p.packet.service_port,
                p.packet.device_name().to_owned(),
            ),
            PeerEvent::Expired(p) => (
                "expired".to_owned(),
                p.addr.ip().to_string(),
                p.packet.service_port,
                p.packet.device_name().to_owned(),
            ),
        }))
    }
}

/// Python module entrypoint (`import vahak_core`).
#[pymodule]
fn vahak_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PySmartLanTransmitter>()?;
    m.add_class::<PySmartLanReceiver>()?;
    Ok(())
}

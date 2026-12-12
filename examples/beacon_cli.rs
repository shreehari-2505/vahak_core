//! Minimal CLI example to watch `vahak_core` UDP beacons live on your machine or LAN.
//!
//! Usage:
//!   Terminal 1 (Listener):
//!     cargo run --example beacon_cli -- scan
//!   Terminal 2 (Broadcaster):
//!     cargo run --example beacon_cli -- advertise my-laptop
//!   Or loopback-only (works with Wi-Fi off):
//!     cargo run --example beacon_cli -- advertise-local my-laptop

use std::env;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::thread;
use std::time::Duration;

use vahak_core::protocol::{BeaconPacket, Capabilities, DeviceRole};
use vahak_core::transport::smart_lan::{PeerEvent, SmartLanReceiver, SmartLanTransmitter};
use vahak_core::transport::udp::{UdpReceiver, UdpTransmitter, DEFAULT_DISCOVERY_PORT};
use vahak_core::VahakError;

fn main() -> Result<(), VahakError> {
    let mut args = env::args().skip(1);
    let mode = args.next().unwrap_or_default();

    match mode.as_str() {
        "scan" => run_scan(),
        "smart-scan" => run_smart_scan(),
        "advertise" => {
            let name = args.next().unwrap_or_else(|| "vahak-hub".to_owned());
            let tx = UdpTransmitter::broadcast(DEFAULT_DISCOVERY_PORT)?;
            run_advertise(&tx, &name)
        }
        "smart-advertise" => {
            let name = args.next().unwrap_or_else(|| "vahak-hub".to_owned());
            let tx = SmartLanTransmitter::discover(DEFAULT_DISCOVERY_PORT)?;
            run_smart_advertise(&tx, &name)
        }
        #[cfg(feature = "ble")]
        "ble-scan" => run_ble_scan(),
        #[cfg(feature = "ble-advertise-linux")]
        "ble-advertise" => {
            let name = args.next().unwrap_or_else(|| "vahak-ble".to_owned());
            run_ble_advertise(&name)
        }
        "advertise-local" => {
            let name = args.next().unwrap_or_else(|| "vahak-hub-local".to_owned());
            let target = SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::LOCALHOST,
                DEFAULT_DISCOVERY_PORT,
            ));
            let tx = UdpTransmitter::new(target)?;
            run_advertise(&tx, &name)
        }
        _ => {
            println!("Usage:");
            println!("  cargo run --example beacon_cli -- scan");
            println!("  cargo run --example beacon_cli -- smart-scan");
            println!("  cargo run --example beacon_cli -- advertise [device-name]");
            println!("  cargo run --example beacon_cli -- smart-advertise [device-name]");
            println!("  cargo run --example beacon_cli -- advertise-local [device-name]");
            println!("  cargo run --all-features --example beacon_cli -- ble-scan");
            println!(
                "  cargo run --all-features --example beacon_cli -- ble-advertise [short-name]"
            );
            Ok(())
        }
    }
}

fn run_scan() -> Result<(), VahakError> {
    let bind_addr = SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        DEFAULT_DISCOVERY_PORT,
    ));
    let receiver = UdpReceiver::bind(bind_addr, Some(Duration::from_secs(3)))?;
    println!("Listening for Vahak UDP beacons on {bind_addr} (Ctrl+C to stop)...");

    loop {
        match receiver.recv_beacon() {
            Ok((pkt, sender)) => {
                println!(
                    "[FOUND] from={} | name={:?} | role={:?} | port={} | caps=0x{:02x}",
                    sender.ip(),
                    pkt.device_name(),
                    pkt.role,
                    pkt.service_port,
                    pkt.capabilities.0,
                );
            }
            Err(VahakError::Io(ErrorKind::WouldBlock | ErrorKind::TimedOut)) => {
                println!("...still scanning (no beacon in last 3s)");
            }
            Err(err) => {
                println!("[IGNORED] {err}");
            }
        }
    }
}

fn run_smart_scan() -> Result<(), VahakError> {
    let bind_addr = SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        DEFAULT_DISCOVERY_PORT,
    ));
    let mut receiver = SmartLanReceiver::bind(
        bind_addr,
        Some(Duration::from_secs(3)),
        Duration::from_secs(10),
    )?;
    println!("Smart-scanning on {bind_addr} (deduplicated, TTL=10s, Ctrl+C to stop)...");

    loop {
        match receiver.poll() {
            Ok(Some(PeerEvent::Discovered(p))) => {
                println!(
                    "[+ DISCOVERED] {} | name={:?} | role={:?} | port={}",
                    p.addr.ip(),
                    p.packet.device_name(),
                    p.packet.role,
                    p.packet.service_port,
                );
            }
            Ok(Some(PeerEvent::Updated(p))) => {
                println!(
                    "[~ UPDATED] {} | name={:?} | port={}",
                    p.addr.ip(),
                    p.packet.device_name(),
                    p.packet.service_port,
                );
            }
            Ok(Some(PeerEvent::Expired(p))) => {
                println!(
                    "[- EXPIRED] {} | name={:?}",
                    p.addr.ip(),
                    p.packet.device_name(),
                );
            }
            Ok(None) => {}
            Err(err) => println!("[IGNORED] {err}"),
        }
    }
}

fn run_advertise(tx: &UdpTransmitter, name: &str) -> Result<(), VahakError> {
    let caps = Capabilities::new(
        Capabilities::TCP_VAULT | Capabilities::UDP_BEACON | Capabilities::STREAMING,
    );
    let beacon = BeaconPacket::new(DeviceRole::Hub, 8000, caps, name)?;

    println!(
        "Broadcasting Vahak beacon for {:?} -> {} every 2s (Ctrl+C to stop)...",
        beacon.device_name(),
        tx.target(),
    );

    loop {
        let sent = tx.send_beacon(&beacon)?;
        println!("[SENT] {sent} bytes -> {}", tx.target());
        thread::sleep(Duration::from_secs(2));
    }
}

fn run_smart_advertise(tx: &SmartLanTransmitter, name: &str) -> Result<(), VahakError> {
    let caps = Capabilities::new(
        Capabilities::TCP_VAULT | Capabilities::UDP_BEACON | Capabilities::STREAMING,
    );
    let beacon = BeaconPacket::new(DeviceRole::Hub, 8000, caps, name)?;

    println!(
        "Smart-LAN broadcasting {:?} to {} target(s): {:?}",
        beacon.device_name(),
        tx.targets().len(),
        tx.targets(),
    );

    loop {
        let report = tx.send_beacon(&beacon)?;
        println!(
            "[SENT] ok={} failed={}",
            report.sent_count, report.failed_count
        );
        thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(feature = "ble")]
fn run_ble_scan() -> Result<(), VahakError> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        println!("Scanning BLE airspace for 4 seconds...");
        let report = vahak_core::transport::ble::scan_ble(Duration::from_secs(4)).await?;
        println!(
            "BLE scan complete: {} raw device(s) seen, {} Vahak peer(s) found.",
            report.total_devices_seen,
            report.vahak_peers.len()
        );
        for peer in report.vahak_peers {
            println!(
                "[BLE FOUND] {} | name={:?} | rssi={:?} | role={:?} | port={}",
                peer.address,
                peer.beacon.short_name(),
                peer.rssi,
                peer.beacon.role,
                peer.beacon.service_port,
            );
        }
        Ok(())
    })
}

#[cfg(feature = "ble-advertise-linux")]
fn run_ble_advertise(name: &str) -> Result<(), VahakError> {
    use vahak_core::protocol::BleBeaconAd;
    use vahak_core::transport::ble::BleAdvertiser;

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let caps = Capabilities::new(Capabilities::TCP_VAULT | Capabilities::BLE);
        let ad = BleBeaconAd::new(DeviceRole::Hub, 8000, caps, name)?;
        let _adv = BleAdvertiser::start(&ad).await?;
        println!(
            "Advertising Vahak BLE beacon {:?} (Ctrl+C to stop)...",
            ad.short_name()
        );
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    })
}

//! Smart LAN Multi-Target Discovery Transmitter (`feature = "udp"`).
//!
//! Environment boundary:
//! - Requires `std` + `udp` feature.
//! - Zero external crate dependencies.
//!
//! # Why Smart LAN Instead of `255.255.255.255` Alone?
//! Limited broadcast (`255.255.255.255`) only exits the default-route interface
//! and is often dropped by multi-NIC setups (Wi-Fi + USB tethering) or strict
//! routers. `SmartLanTransmitter` encodes the beacon **once** and fans it out to:
//! 1. Limited broadcast (`255.255.255.255`)
//! 2. Scoped LAN multicast (`239.255.77.77`, TTL = 1)
//! 3. Every active directed subnet broadcast (e.g. `10.97.250.255`, `192.168.1.255`)

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use crate::error::VahakError;
use crate::protocol::{BeaconPacket, MAX_BEACON_LEN};
use crate::transport::udp::UdpReceiver;

/// Scoped organization-local IPv4 multicast group reserved for Vahak discovery.
///
/// Using `239.255.77.77` avoids colliding with mDNS (`224.0.0.251`) or LocalSend (`224.0.0.167`).
pub const DEFAULT_MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 77);

/// Summary returned by [`SmartLanTransmitter::send_beacon`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastReport {
    /// Number of targets that accepted the datagram.
    pub sent_count: usize,
    /// Number of targets that returned a socket error (e.g. interface down).
    pub failed_count: usize,
}

/// Fans out [`BeaconPacket`]s across all active LAN broadcast & multicast targets.
pub struct SmartLanTransmitter {
    socket: UdpSocket,
    port: u16,
    targets: Vec<SocketAddr>,
}

impl SmartLanTransmitter {
    /// Create a [`SmartLanTransmitter`] and auto-discover all active LAN targets.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if socket creation or `SO_BROADCAST` / `IP_MULTICAST_TTL` fails.
    pub fn discover(port: u16) -> Result<Self, VahakError> {
        let socket = create_smart_socket()?;
        let mut tx = Self {
            socket,
            port,
            targets: Vec::new(),
        };
        tx.refresh_targets();
        Ok(tx)
    }

    /// Create a [`SmartLanTransmitter`] with an explicit list of IPv4 targets.
    ///
    /// Useful for loopback/unit testing or targeting specific subnets.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if socket initialization fails.
    pub fn with_targets(port: u16, ips: &[Ipv4Addr]) -> Result<Self, VahakError> {
        let socket = create_smart_socket()?;
        let mut targets = Vec::with_capacity(ips.len());
        for &ip in ips {
            push_unique_target(&mut targets, SocketAddr::V4(SocketAddrV4::new(ip, port)));
        }
        Ok(Self {
            socket,
            port,
            targets,
        })
    }

    /// Re-scan OS routing tables for active subnet broadcast addresses.
    ///
    /// Call this periodically (or on network change) so switching between Wi-Fi,
    /// phone hotspot, and USB tethering picks up new subnets automatically.
    pub fn refresh_targets(&mut self) {
        self.targets.clear();

        // 1. Limited broadcast (default interface)
        push_unique_target(
            &mut self.targets,
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, self.port)),
        );

        // 2. Scoped LAN multicast (TTL = 1)
        push_unique_target(
            &mut self.targets,
            SocketAddr::V4(SocketAddrV4::new(DEFAULT_MULTICAST_ADDR, self.port)),
        );

        // 3. Directed subnet broadcasts from every active interface
        for bcast_ip in subnet_broadcast_addrs() {
            push_unique_target(
                &mut self.targets,
                SocketAddr::V4(SocketAddrV4::new(bcast_ip, self.port)),
            );
        }
    }

    /// Return the current list of destination socket addresses.
    #[must_use]
    pub fn targets(&self) -> &[SocketAddr] {
        &self.targets
    }

    /// Encode `packet` once and send it to every target in [`Self::targets`].
    ///
    /// Individual target errors (for example, a disconnected interface) are counted
    /// in [`BroadcastReport::failed_count`] instead of aborting the remaining targets.
    ///
    /// # Errors
    /// Returns [`VahakError::PacketTooShort`] if encoding `packet` fails.
    pub fn send_beacon(&self, packet: &BeaconPacket) -> Result<BroadcastReport, VahakError> {
        let mut buf = [0u8; MAX_BEACON_LEN];
        let len = packet.encode(&mut buf)?;

        let payload = buf.get(..len).ok_or(VahakError::PacketTooShort {
            expected: len,
            actual: buf.len(),
        })?;

        let mut sent_count = 0;
        let mut failed_count = 0;

        for &target in &self.targets {
            match self.socket.send_to(payload, target) {
                Ok(_) => sent_count += 1,
                Err(_) => failed_count += 1,
            }
        }

        Ok(BroadcastReport {
            sent_count,
            failed_count,
        })
    }
}

fn create_smart_socket() -> Result<UdpSocket, VahakError> {
    let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
    let socket = UdpSocket::bind(bind_addr)?;
    socket.set_broadcast(true)?;
    // TTL = 1 keeps multicast strictly on the local L2 LAN segment.
    socket.set_multicast_ttl_v4(1)?;
    Ok(socket)
}

fn push_unique_target(targets: &mut Vec<SocketAddr>, addr: SocketAddr) {
    if !targets.contains(&addr) {
        targets.push(addr);
    }
}

/// Discover directed IPv4 broadcast addresses for all active non-loopback subnets.
#[must_use]
pub fn subnet_broadcast_addrs() -> Vec<Ipv4Addr> {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_to_string("/proc/net/route") {
            Ok(contents) => parse_proc_net_route(&contents),
            Err(_) => Vec::new(),
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// Return `true` if the interface name is a virtual/container bridge rather than
/// a physical LAN, hotspot, or USB-tether link.
#[must_use]
pub fn is_virtual_interface(iface: &str) -> bool {
    iface == "lo"
        || iface.starts_with("docker")
        || iface.starts_with("veth")
        || iface.starts_with("br-")
        || iface.starts_with("virbr")
}

/// Parse Linux `/proc/net/route` text into directed subnet broadcast addresses.
///
/// Only directly-connected subnet routes (`Gateway == 00000000`) on non-virtual
/// interfaces with a valid non-host, non-default netmask are included.
#[must_use]
pub fn parse_proc_net_route(contents: &str) -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();

    // Skip the header line ("Iface Destination Gateway Flags ... Mask ...")
    for line in contents.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let Some(iface) = cols.next() else { continue };
        if is_virtual_interface(iface) {
            continue;
        }
        let Some(dest_hex) = cols.next() else {
            continue;
        };
        let Some(gw_hex) = cols.next() else { continue };

        // Skip Flags, RefCnt, Use, Metric (columns 3..=6) to reach Mask (column 7).
        let Some(mask_hex) = cols.nth(4) else {
            continue;
        };

        // Only consider direct on-link subnet routes (gateway == 0).
        let Ok(gw) = u32::from_str_radix(gw_hex, 16) else {
            continue;
        };
        if gw != 0 {
            continue;
        }

        let (Ok(dest_raw), Ok(mask_raw)) = (
            u32::from_str_radix(dest_hex, 16),
            u32::from_str_radix(mask_hex, 16),
        ) else {
            continue;
        };

        // `/proc/net/route` stores 32-bit values in host byte order.
        let dest_ip = Ipv4Addr::from(dest_raw.to_ne_bytes());
        let mask_ip = Ipv4Addr::from(mask_raw.to_ne_bytes());

        let net_u32 = u32::from(dest_ip);
        let mask_u32 = u32::from(mask_ip);

        // Ignore default route (0.0.0.0/0), /32 host routes, and loopback (127.x.x.x).
        if mask_u32 == 0 || mask_u32 == u32::MAX || dest_ip.is_loopback() {
            continue;
        }

        let bcast_ip = Ipv4Addr::from(net_u32 | !mask_u32);
        if !addrs.contains(&bcast_ip) {
            addrs.push(bcast_ip);
        }
    }

    addrs
}

/// Metadata for a discovered peer currently alive on the LAN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerInfo {
    /// Sender's IP address and ephemeral UDP source port.
    pub addr: SocketAddr,
    /// Latest decoded [`BeaconPacket`] from this peer.
    pub packet: BeaconPacket,
    /// Monotonic timestamp of the most recent beacon received from this peer.
    pub last_seen: Instant,
}

/// Event emitted by [`SmartLanReceiver::poll`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerEvent {
    /// A brand-new `(ip, service_port)` peer appeared on the LAN.
    Discovered(PeerInfo),
    /// An already-known peer changed its advertised role, capabilities, or name.
    Updated(PeerInfo),
    /// A known peer has not been heard from within `peer_ttl` and was pruned.
    Expired(PeerInfo),
}

/// Deduplicating LAN receiver that joins both broadcast and Vahak multicast.
///
/// Because [`SmartLanTransmitter`] fans out to multiple paths (limited broadcast,
/// directed subnet, multicast), the same peer often arrives 2–3 times per tick.
/// `SmartLanReceiver` collapses those echoes into clean [`PeerEvent`]s.
pub struct SmartLanReceiver {
    receiver: UdpReceiver,
    peers: Vec<PeerInfo>,
    peer_ttl: Duration,
}

impl SmartLanReceiver {
    /// Bind to `addr`, join [`DEFAULT_MULTICAST_ADDR`] when available, and deduplicate peers.
    ///
    /// If the host has no multicast-capable interface (for example, offline loopback),
    /// it falls back cleanly to standard UDP broadcast/unicast listening.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if binding the UDP socket or setting timeout fails.
    pub fn bind(
        addr: SocketAddr,
        read_timeout: Option<Duration>,
        peer_ttl: Duration,
    ) -> Result<Self, VahakError> {
        let receiver = match UdpReceiver::bind_multicast(addr, DEFAULT_MULTICAST_ADDR, read_timeout)
        {
            Ok(rx) => rx,
            Err(_) => UdpReceiver::bind(addr, read_timeout)?,
        };
        Ok(Self {
            receiver,
            peers: Vec::new(),
            peer_ttl,
        })
    }

    /// Return the actual local socket address (useful when bound to port `0` in tests).
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if querying the OS socket address fails.
    pub fn local_addr(&self) -> Result<SocketAddr, VahakError> {
        self.receiver.local_addr()
    }

    /// Return the slice of currently active, deduplicated peers.
    #[must_use]
    pub fn peers(&self) -> &[PeerInfo] {
        &self.peers
    }

    /// Remove any peers that haven't sent a beacon within `peer_ttl`, returning
    /// the first expired peer (if any) as [`PeerEvent::Expired`].
    pub fn prune_expired(&mut self) -> Option<PeerEvent> {
        let now = Instant::now();
        if let Some(idx) = self
            .peers
            .iter()
            .position(|p| now.duration_since(p.last_seen) > self.peer_ttl)
        {
            let removed = self.peers.swap_remove(idx);
            return Some(PeerEvent::Expired(removed));
        }
        None
    }

    /// Wait for the next beacon (up to `read_timeout`) and deduplicate it.
    ///
    /// Returns:
    /// - `Ok(Some(PeerEvent::Discovered(..)))` the first time a `(ip, service_port)` appears.
    /// - `Ok(Some(PeerEvent::Updated(..)))` if an existing peer's metadata changed.
    /// - `Ok(None)` on socket timeout or when an identical echo is refreshed silently.
    ///
    /// # Errors
    /// Returns non-timeout socket errors or malformed-packet [`VahakError`] variants.
    pub fn poll(&mut self) -> Result<Option<PeerEvent>, VahakError> {
        if let Some(expired) = self.prune_expired() {
            return Ok(Some(expired));
        }

        match self.receiver.recv_beacon() {
            Ok((packet, addr)) => Ok(self.record_peer(addr, packet)),
            Err(VahakError::Io(ErrorKind::WouldBlock | ErrorKind::TimedOut)) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn record_peer(&mut self, addr: SocketAddr, packet: BeaconPacket) -> Option<PeerEvent> {
        let now = Instant::now();
        let ip: IpAddr = addr.ip();

        if let Some(existing) = self
            .peers
            .iter_mut()
            .find(|p| p.addr.ip() == ip && p.packet.service_port == packet.service_port)
        {
            existing.last_seen = now;
            existing.addr = addr;
            if existing.packet != packet {
                existing.packet = packet;
                return Some(PeerEvent::Updated(*existing));
            }
            return None;
        }

        let info = PeerInfo {
            addr,
            packet,
            last_seen: now,
        };
        self.peers.push(info);
        Some(PeerEvent::Discovered(info))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Capabilities, DeviceRole};
    use crate::transport::udp::UdpReceiver;
    use std::time::Duration;

    #[test]
    fn parses_linux_proc_net_route_subnets() {
        // Real-world /proc/net/route sample (little-endian x86_64 host byte order):
        // - wlp4s0 default gw (ignored)
        // - wlp4s0 subnet 10.97.250.0/24 -> 00FA610A / 00FFFFFF -> bcast 10.97.250.255
        // - usb0   subnet 192.168.42.0/24 -> 002AA8C0 / 00FFFFFF -> bcast 192.168.42.255
        let sample = "\
Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT
wlp4s0\t00000000\t01FA610A\t0003\t0\t0\t600\t00000000\t0\t0\t0
wlp4s0\t00FA610A\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0
usb0\t002AA8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0
veth99a\t000112AC\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
";

        let expected = if cfg!(target_endian = "little") {
            vec![
                Ipv4Addr::new(10, 97, 250, 255),
                Ipv4Addr::new(192, 168, 42, 255),
            ]
        } else {
            // On big-endian hosts, /proc/net/route hex is big-endian.
            vec![
                Ipv4Addr::new(0, 250, 97, 255),
                Ipv4Addr::new(0, 42, 168, 255),
            ]
        };

        assert_eq!(parse_proc_net_route(sample), expected);
    }

    #[test]
    fn smart_transmitter_fans_out_to_multiple_receivers() {
        let rx1 = UdpReceiver::bind(
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
            Some(Duration::from_secs(2)),
        )
        .expect("bind rx1");
        let port1 = rx1.local_addr().expect("addr1").port();

        let tx = SmartLanTransmitter::with_targets(port1, &[Ipv4Addr::LOCALHOST])
            .expect("create smart tx");

        let beacon = BeaconPacket::new(
            DeviceRole::Hub,
            8000,
            Capabilities::new(Capabilities::TCP_VAULT | Capabilities::UDP_BEACON),
            "smart-hub",
        )
        .expect("beacon");

        let report = tx.send_beacon(&beacon).expect("send");
        assert_eq!(report.sent_count, 1);
        assert_eq!(report.failed_count, 0);

        let (decoded, _) = rx1.recv_beacon().expect("recv");
        assert_eq!(decoded, beacon);
    }

    #[test]
    fn smart_receiver_deduplicates_echoes_and_detects_updates() {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        let mut rx = SmartLanReceiver::bind(
            bind_addr,
            Some(Duration::from_millis(200)),
            Duration::from_secs(10),
        )
        .expect("bind smart rx");
        let port = rx.local_addr().expect("local addr").port();

        let tx = SmartLanTransmitter::with_targets(port, &[Ipv4Addr::LOCALHOST]).expect("tx");
        let beacon_v1 =
            BeaconPacket::new(DeviceRole::Hub, 8000, Capabilities::default(), "hub-1").expect("b1");

        // Send twice: first triggers Discovered, second is silently deduplicated.
        tx.send_beacon(&beacon_v1).expect("send 1");
        assert!(matches!(rx.poll(), Ok(Some(PeerEvent::Discovered(_)))));

        tx.send_beacon(&beacon_v1).expect("send 2");
        assert_eq!(rx.poll(), Ok(None));
        assert_eq!(rx.peers().len(), 1);

        // Changing name triggers Updated without creating a duplicate peer entry.
        let beacon_v2 = BeaconPacket::new(
            DeviceRole::Hub,
            8000,
            Capabilities::default(),
            "hub-1-renamed",
        )
        .expect("b2");
        tx.send_beacon(&beacon_v2).expect("send 3");
        assert!(matches!(rx.poll(), Ok(Some(PeerEvent::Updated(_)))));
        assert_eq!(rx.peers().len(), 1);
        assert_eq!(rx.peers()[0].packet.device_name(), "hub-1-renamed");
    }
}

//! UDP Beacon Transmitter & Receiver (`feature = "udp"`).
//!
//! Environment boundary:
//! - Requires `std` + `udp` feature.
//! - Uses `std::net::UdpSocket` (zero external crate dependencies).

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use crate::error::VahakError;
use crate::protocol::{BeaconPacket, MAX_BEACON_LEN};

/// Default UDP port used by Vahak for LAN discovery beacons.
pub const DEFAULT_DISCOVERY_PORT: u16 = 55430;

/// Sends encoded [`BeaconPacket`]s over a UDP socket.
///
/// Works for both LAN broadcast (`255.255.255.255`), directed subnet broadcast
/// (e.g. `10.97.250.255`), and direct unicast targets (e.g. `127.0.0.1`).
pub struct UdpTransmitter {
    socket: UdpSocket,
    target: SocketAddr,
}

impl UdpTransmitter {
    /// Create a new [`UdpTransmitter`] aimed at `target`.
    ///
    /// Binds to an ephemeral local port (`0.0.0.0:0`) and enables `SO_BROADCAST`
    /// so the OS kernel allows sending to broadcast addresses.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if socket creation or `set_broadcast(true)` fails.
    pub fn new(target: SocketAddr) -> Result<Self, VahakError> {
        // Port 0 tells the OS to pick any free ephemeral outbound port.
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        let socket = UdpSocket::bind(bind_addr)?;

        // Without SO_BROADCAST, Linux/macOS/Windows reject send_to(255.255.255.255) with EACCES.
        socket.set_broadcast(true)?;

        Ok(Self { socket, target })
    }

    /// Convenience constructor that targets limited broadcast (`255.255.255.255:<port>`).
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if the underlying UDP socket cannot be initialized.
    pub fn broadcast(port: u16) -> Result<Self, VahakError> {
        let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, port));
        Self::new(addr)
    }

    /// Return the configured destination address for this transmitter.
    #[must_use]
    pub const fn target(&self) -> SocketAddr {
        self.target
    }

    /// Encode `packet` on the stack and transmit it as a single UDP datagram.
    ///
    /// Returns the number of bytes sent on the wire.
    ///
    /// # Errors
    /// - Returns [`VahakError::PacketTooShort`] if encoding fails.
    /// - Returns [`VahakError::Io`] if the OS `send_to` syscall fails.
    pub fn send_beacon(&self, packet: &BeaconPacket) -> Result<usize, VahakError> {
        let mut buf = [0u8; MAX_BEACON_LEN];
        let len = packet.encode(&mut buf)?;

        let payload = buf.get(..len).ok_or(VahakError::PacketTooShort {
            expected: len,
            actual: buf.len(),
        })?;

        let sent = self.socket.send_to(payload, self.target)?;
        Ok(sent)
    }
}

/// Listens on a UDP port and decodes incoming [`BeaconPacket`]s.
pub struct UdpReceiver {
    socket: UdpSocket,
}

impl UdpReceiver {
    /// Bind a UDP receiver to `addr` with an optional read timeout.
    ///
    /// Passing `Some(timeout)` prevents [`Self::recv_beacon`] from blocking forever.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if binding or setting the read timeout fails.
    pub fn bind(addr: SocketAddr, read_timeout: Option<Duration>) -> Result<Self, VahakError> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_read_timeout(read_timeout)?;
        Ok(Self { socket })
    }

    /// Bind a UDP receiver and join an IPv4 multicast group so it receives both
    /// standard LAN broadcasts and multicast beacons on the same port.
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if binding, setting timeout, or joining the multicast group fails.
    pub fn bind_multicast(
        addr: SocketAddr,
        multicast_group: Ipv4Addr,
        read_timeout: Option<Duration>,
    ) -> Result<Self, VahakError> {
        let receiver = Self::bind(addr, read_timeout)?;
        receiver
            .socket
            .join_multicast_v4(&multicast_group, &Ipv4Addr::UNSPECIFIED)?;
        Ok(receiver)
    }

    /// Return the actual local socket address (useful when bound to port `0` in tests).
    ///
    /// # Errors
    /// Returns [`VahakError::Io`] if querying the OS socket address fails.
    pub fn local_addr(&self) -> Result<SocketAddr, VahakError> {
        Ok(self.socket.local_addr()?)
    }

    /// Wait for the next UDP datagram and decode it as a [`BeaconPacket`].
    ///
    /// Returns `(packet, sender_addr)`, where `sender_addr` comes directly from the
    /// OS IP/UDP header (the sender's real LAN IP).
    ///
    /// # Errors
    /// - Returns [`VahakError::Io`] on socket timeout or OS read failure.
    /// - Returns [`VahakError::PacketTooLarge`] if the datagram exceeds [`MAX_BEACON_LEN`].
    /// - Returns protocol decoding errors (`InvalidMagic`, `UnsupportedVersion`, etc.)
    ///   if the datagram is not a valid Vahak beacon.
    pub fn recv_beacon(&self) -> Result<(BeaconPacket, SocketAddr), VahakError> {
        // Allocate 1 extra byte so we can detect oversized datagrams instead of silently truncating.
        let mut buf = [0u8; MAX_BEACON_LEN + 1];
        let (len, sender) = self.socket.recv_from(&mut buf)?;

        if len > MAX_BEACON_LEN {
            return Err(VahakError::PacketTooLarge {
                max: MAX_BEACON_LEN,
                actual: len,
            });
        }

        let payload = buf.get(..len).ok_or(VahakError::PacketTooShort {
            expected: len,
            actual: buf.len(),
        })?;

        let packet = BeaconPacket::decode(payload)?;
        Ok((packet, sender))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Capabilities, DeviceRole};

    #[test]
    fn loopback_transmit_and_receive() {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        let receiver =
            UdpReceiver::bind(bind_addr, Some(Duration::from_secs(2))).expect("bind receiver");
        let listen_addr = receiver.local_addr().expect("local addr");

        let tx = UdpTransmitter::new(listen_addr).expect("create transmitter");
        let caps = Capabilities::new(Capabilities::TCP_VAULT | Capabilities::UDP_BEACON);
        let beacon =
            BeaconPacket::new(DeviceRole::Hub, 8000, caps, "vahak-test-hub").expect("beacon");

        let sent = tx.send_beacon(&beacon).expect("send beacon");
        let (received, sender) = receiver.recv_beacon().expect("receive beacon");

        assert!(sent > 0);
        assert_eq!(received, beacon);
        assert_eq!(received.device_name(), "vahak-test-hub");
        assert_eq!(sender.ip(), Ipv4Addr::LOCALHOST);
    }

    #[test]
    fn receiver_rejects_random_udp_noise() {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        let receiver =
            UdpReceiver::bind(bind_addr, Some(Duration::from_secs(2))).expect("bind receiver");
        let listen_addr = receiver.local_addr().expect("local addr");

        let raw_sock = UdpSocket::bind("127.0.0.1:0").expect("raw socket");
        raw_sock
            .send_to(b"hello-not-vahak", listen_addr)
            .expect("send noise");

        assert_eq!(receiver.recv_beacon(), Err(VahakError::InvalidMagic));
    }
}

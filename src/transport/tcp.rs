//! Bounded 64 KB Chunked TCP Stream Transfer (`feature = "tcp"`).
//!
//! Environment boundary:
//! - Requires `std` + `tcp` feature.
//! - Uses bounded 64 KB stack buffers so multi-gigabyte streams never blow RAM.
//!
//! # Wire Layout (`VHKT` Transfer Frame)
//! ```text
//! Offset  Size  Field         Description
//! ------  ----  ------------  -----------------------------------------
//! 0..4    4     magic         b"VHKT"
//! 4..12   8     payload_len   Total payload size in bytes (u64 big-endian)
//! 12..    *     payload       Raw file/stream bytes in 64 KB chunks
//! ```

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::error::VahakError;

/// Magic bytes identifying a `vahak_core` TCP transfer stream.
pub const TRANSFER_MAGIC: [u8; 4] = *b"VHKT";

/// Fixed header size for a TCP transfer frame.
pub const TRANSFER_HEADER_LEN: usize = 12;

/// Bounded 64 KB streaming chunk size (matches Vahak's backend ingestion limit).
pub const STREAM_CHUNK_SIZE: usize = 64 * 1024;

/// Streams a `Read` source to a remote [`TcpStream`] in bounded 64 KB chunks.
///
/// Returns the total payload bytes transmitted.
///
/// # Errors
/// Returns [`VahakError::Io`] on socket write, read, or timeout errors.
pub fn send_stream<R: Read>(
    stream: &mut TcpStream,
    reader: &mut R,
    total_len: u64,
    write_timeout: Option<Duration>,
) -> Result<u64, VahakError> {
    stream.set_write_timeout(write_timeout)?;

    let mut hdr = [0u8; TRANSFER_HEADER_LEN];
    hdr[0..4].copy_from_slice(&TRANSFER_MAGIC);
    hdr[4..12].copy_from_slice(&total_len.to_be_bytes());
    stream.write_all(&hdr)?;

    let mut chunk = [0u8; STREAM_CHUNK_SIZE];
    let mut sent_total = 0u64;

    while sent_total < total_len {
        let remaining = (total_len - sent_total) as usize;
        let to_read = remaining.min(STREAM_CHUNK_SIZE);
        let Some(buf) = chunk.get_mut(..to_read) else {
            break;
        };
        let n = reader.read(buf)?;
        if n == 0 {
            return Err(VahakError::PacketTooShort {
                expected: total_len as usize,
                actual: sent_total as usize,
            });
        }
        let Some(slice) = buf.get(..n) else {
            break;
        };
        stream.write_all(slice)?;
        sent_total += n as u64;
    }

    stream.flush()?;
    Ok(sent_total)
}

/// Receives a `VHKT` stream from a [`TcpStream`] into a `Write` sink in bounded 64 KB chunks.
///
/// Returns the total payload bytes received.
///
/// # Errors
/// - Returns [`VahakError::InvalidMagic`] if the stream does not start with `b"VHKT"`.
/// - Returns [`VahakError::Io`] on socket read/timeout or sink write failure.
pub fn recv_stream<W: Write>(
    stream: &mut TcpStream,
    writer: &mut W,
    read_timeout: Option<Duration>,
) -> Result<u64, VahakError> {
    stream.set_read_timeout(read_timeout)?;

    let mut hdr = [0u8; TRANSFER_HEADER_LEN];
    stream.read_exact(&mut hdr)?;

    if hdr[0..4] != TRANSFER_MAGIC {
        return Err(VahakError::InvalidMagic);
    }

    let total_len = u64::from_be_bytes([
        hdr[4], hdr[5], hdr[6], hdr[7], hdr[8], hdr[9], hdr[10], hdr[11],
    ]);

    let mut chunk = [0u8; STREAM_CHUNK_SIZE];
    let mut recv_total = 0u64;

    while recv_total < total_len {
        let remaining = (total_len - recv_total) as usize;
        let to_read = remaining.min(STREAM_CHUNK_SIZE);
        let Some(buf) = chunk.get_mut(..to_read) else {
            break;
        };
        let n = stream.read(buf)?;
        if n == 0 {
            return Err(VahakError::PacketTooShort {
                expected: total_len as usize,
                actual: recv_total as usize,
            });
        }
        let Some(slice) = buf.get(..n) else {
            break;
        };
        writer.write_all(slice)?;
        recv_total += n as u64;
    }

    writer.flush()?;
    Ok(recv_total)
}

/// Bind a local TCP listener on `addr` and return it along with its bound [`SocketAddr`].
///
/// # Errors
/// Returns [`VahakError::Io`] if binding fails.
pub fn bind_listener(addr: SocketAddr) -> Result<(TcpListener, SocketAddr), VahakError> {
    let listener = TcpListener::bind(addr)?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::thread;

    #[test]
    fn tcp_chunked_stream_transfers_multi_chunk_payload() {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        let (listener, addr) = bind_listener(bind_addr).expect("bind tcp");

        // 150 KB payload forces multiple 64 KB chunks.
        let payload: Vec<u8> = (0..150_000).map(|i| (i % 251) as u8).collect();
        let expected = payload.clone();

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept");
            let mut out = Vec::new();
            let received =
                recv_stream(&mut conn, &mut out, Some(Duration::from_secs(3))).expect("recv");
            (received, out)
        });

        let mut client = TcpStream::connect(addr).expect("connect");
        let mut cursor = Cursor::new(payload);
        let sent = send_stream(
            &mut client,
            &mut cursor,
            expected.len() as u64,
            Some(Duration::from_secs(3)),
        )
        .expect("send");

        let (received, out) = server.join().expect("join");
        assert_eq!(sent, expected.len() as u64);
        assert_eq!(received, expected.len() as u64);
        assert_eq!(out, expected);
    }
}

//! Zero-allocation `no_std` lossless byte compression (`VHKZ` PackBits-style RLE).
//!
//! Environment boundary:
//! - 100% `no_std`, zero heap allocation, zero external crates.
//! - Designed for embedded nodes (ESP32), telemetry, and repetitive payloads.
//!
//! # Wire Layout
//! ```text
//! Offset  Size  Field         Description
//! ------  ----  ------------  -----------------------------------------
//! 0..4    4     magic         b"VHKZ"
//! 4..8    4     raw_len       Original uncompressed length (u32 big-endian)
//! 8..     *     tokens        PackBits control tokens:
//!                             - header < 128: literal run of (header + 1) bytes
//!                             - header >= 128: repeat next byte (257 - header) times
//! ```

use crate::error::VahakError;

/// Magic bytes identifying a `vahak_core` compressed frame.
pub const COMPRESS_MAGIC: [u8; 4] = *b"VHKZ";

/// Fixed header size before compressed tokens.
pub const COMPRESS_HEADER_LEN: usize = 8;

/// Compress `input` into `out` using bounded PackBits-style RLE.
///
/// Returns the total number of bytes written to `out` (including the 8-byte header).
///
/// # Errors
/// - Returns [`VahakError::PacketTooLarge`] if `input.len() > u32::MAX as usize`.
/// - Returns [`VahakError::PacketTooShort`] if `out` cannot hold the compressed frame.
pub fn compress_rle(input: &[u8], out: &mut [u8]) -> Result<usize, VahakError> {
    let raw_len = u32::try_from(input.len()).map_err(|_| VahakError::PacketTooLarge {
        max: u32::MAX as usize,
        actual: input.len(),
    })?;

    let Some(hdr) = out.get_mut(..COMPRESS_HEADER_LEN) else {
        return Err(VahakError::PacketTooShort {
            expected: COMPRESS_HEADER_LEN,
            actual: out.len(),
        });
    };
    hdr[0..4].copy_from_slice(&COMPRESS_MAGIC);
    hdr[4..8].copy_from_slice(&raw_len.to_be_bytes());

    let mut in_idx = 0;
    let mut out_idx = COMPRESS_HEADER_LEN;

    while in_idx < input.len() {
        let Some(&first) = input.get(in_idx) else {
            break;
        };

        // Check for a run of identical bytes (minimum 3 to be worth encoding as a repeat).
        let mut run_len = 1usize;
        while run_len < 128 && input.get(in_idx + run_len) == Some(&first) {
            run_len += 1;
        }

        if run_len >= 3 {
            let Some(slot) = out.get_mut(out_idx..out_idx + 2) else {
                return Err(VahakError::PacketTooShort {
                    expected: out_idx + 2,
                    actual: out.len(),
                });
            };
            slot[0] = (257 - run_len) as u8;
            slot[1] = first;
            in_idx += run_len;
            out_idx += 2;
        } else {
            // Collect a literal run up to 128 bytes, stopping before any 3-byte repeat.
            let lit_start = in_idx;
            let mut lit_len = 1usize;
            while lit_len < 128 && (lit_start + lit_len) < input.len() {
                let pos = lit_start + lit_len;
                if let (Some(a), Some(b), Some(c)) =
                    (input.get(pos), input.get(pos + 1), input.get(pos + 2))
                {
                    if a == b && b == c {
                        break;
                    }
                }
                lit_len += 1;
            }

            let needed = out_idx + 1 + lit_len;
            let (Some(src), Some(dst)) = (
                input.get(lit_start..lit_start + lit_len),
                out.get_mut(out_idx..needed),
            ) else {
                return Err(VahakError::PacketTooShort {
                    expected: needed,
                    actual: out.len(),
                });
            };
            dst[0] = (lit_len - 1) as u8;
            dst[1..].copy_from_slice(src);
            in_idx += lit_len;
            out_idx = needed;
        }
    }

    Ok(out_idx)
}

/// Decompress a `VHKZ` frame from `input` into `out`, returning the decoded byte count.
///
/// # Errors
/// - Returns [`VahakError::PacketTooShort`] if `input` is truncated or `out` is smaller than `raw_len`.
/// - Returns [`VahakError::InvalidMagic`] if `input` does not start with `b"VHKZ"`.
pub fn decompress_rle(input: &[u8], out: &mut [u8]) -> Result<usize, VahakError> {
    let Some(hdr) = input.get(..COMPRESS_HEADER_LEN) else {
        return Err(VahakError::PacketTooShort {
            expected: COMPRESS_HEADER_LEN,
            actual: input.len(),
        });
    };

    if hdr[0..4] != COMPRESS_MAGIC {
        return Err(VahakError::InvalidMagic);
    }

    let expected_raw_len = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    if out.len() < expected_raw_len {
        return Err(VahakError::PacketTooShort {
            expected: expected_raw_len,
            actual: out.len(),
        });
    }

    let mut in_idx = COMPRESS_HEADER_LEN;
    let mut out_idx = 0usize;

    while in_idx < input.len() && out_idx < expected_raw_len {
        let Some(&ctrl) = input.get(in_idx) else {
            break;
        };
        in_idx += 1;

        if ctrl < 128 {
            let count = usize::from(ctrl) + 1;
            let Some(src) = input.get(in_idx..in_idx + count) else {
                return Err(VahakError::PacketTooShort {
                    expected: in_idx + count,
                    actual: input.len(),
                });
            };
            let Some(dst) = out.get_mut(out_idx..out_idx + count) else {
                return Err(VahakError::PacketTooShort {
                    expected: out_idx + count,
                    actual: out.len(),
                });
            };
            dst.copy_from_slice(src);
            in_idx += count;
            out_idx += count;
        } else {
            let count = 257usize - usize::from(ctrl);
            let Some(&val) = input.get(in_idx) else {
                return Err(VahakError::PacketTooShort {
                    expected: in_idx + 1,
                    actual: input.len(),
                });
            };
            let Some(dst) = out.get_mut(out_idx..out_idx + count) else {
                return Err(VahakError::PacketTooShort {
                    expected: out_idx + count,
                    actual: out.len(),
                });
            };
            dst.fill(val);
            in_idx += 1;
            out_idx += count;
        }
    }

    if out_idx != expected_raw_len {
        return Err(VahakError::PacketTooShort {
            expected: expected_raw_len,
            actual: out_idx,
        });
    }

    Ok(out_idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rle_roundtrip_compresses_repetitive_data() {
        let mut raw = [0u8; 256];
        for (i, b) in raw.iter_mut().enumerate() {
            *b = if i < 200 { 0xAA } else { i as u8 };
        }

        let mut compressed = [0u8; 512];
        let comp_len = compress_rle(&raw, &mut compressed).expect("compress");
        assert!(comp_len < raw.len());

        let mut decoded = [0u8; 256];
        let dec_len = decompress_rle(&compressed[..comp_len], &mut decoded).expect("decompress");
        assert_eq!(dec_len, raw.len());
        assert_eq!(decoded, raw);
    }

    #[test]
    fn decompress_rejects_bad_magic() {
        let bad = [0u8; 12];
        let mut out = [0u8; 16];
        assert_eq!(
            decompress_rle(&bad, &mut out),
            Err(VahakError::InvalidMagic)
        );
    }
}

//! Universal C-ABI bindings (`feature = "c-abi"`) for Flutter (`dart:ffi`), Go (`cgo`), and C/C++.
//!
//! Environment boundary:
//! - Thin, panic-free FFI wrapper only.
//! - Every raw pointer is null-checked before dereferencing.
//! - Return values `>= 0` indicate success (e.g. bytes written); `< 0` indicate error codes.

use core::ffi::c_void;
use core::slice;
use core::str;

use crate::protocol::{BeaconPacket, Capabilities, DeviceRole};
use crate::transport::smart_lan::SmartLanTransmitter;

/// Error code: null pointer or invalid UTF-8 / argument passed across FFI.
pub const VAHAK_ERR_INVALID_ARG: isize = -1;
/// Error code: protocol encode/decode or name-length validation failed.
pub const VAHAK_ERR_PROTOCOL: isize = -2;
/// Error code: underlying OS socket or network failure.
pub const VAHAK_ERR_IO: isize = -3;

/// Encode a `VHK1` [`BeaconPacket`] into `out_ptr[..out_cap]`.
///
/// Returns bytes written (`>= 13`) on success, or a negative `VAHAK_ERR_*` code.
///
/// # Safety
/// - `name_ptr` must be valid for `name_len` readable bytes (or null if `name_len == 0`).
/// - `out_ptr` must be valid for `out_cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn vahak_beacon_encode(
    role: u8,
    service_port: u16,
    capabilities: u32,
    name_ptr: *const u8,
    name_len: usize,
    out_ptr: *mut u8,
    out_cap: usize,
) -> isize {
    if out_ptr.is_null() || (name_len > 0 && name_ptr.is_null()) {
        return VAHAK_ERR_INVALID_ARG;
    }

    let Ok(device_role) = DeviceRole::from_u8(role) else {
        return VAHAK_ERR_PROTOCOL;
    };

    let name_bytes = if name_len == 0 {
        &[]
    } else {
        // SAFETY: Caller guarantees `name_ptr` is valid for `name_len` bytes.
        unsafe { slice::from_raw_parts(name_ptr, name_len) }
    };
    let Ok(name) = str::from_utf8(name_bytes) else {
        return VAHAK_ERR_INVALID_ARG;
    };

    let Ok(pkt) = BeaconPacket::new(
        device_role,
        service_port,
        Capabilities::new(capabilities),
        name,
    ) else {
        return VAHAK_ERR_PROTOCOL;
    };

    // SAFETY: Caller guarantees `out_ptr` is valid for `out_cap` writable bytes.
    let out = unsafe { slice::from_raw_parts_mut(out_ptr, out_cap) };
    match pkt.encode(out) {
        Ok(written) => written as isize,
        Err(_) => VAHAK_ERR_PROTOCOL,
    }
}

/// Decode a `VHK1` [`BeaconPacket`] from `in_ptr[..in_len]`.
///
/// Writes `out_role`, `out_port`, `out_caps`, and copies the UTF-8 name into
/// `out_name_ptr[..out_name_cap]`. Returns `name_len` on success, or `< 0` on error.
///
/// # Safety
/// All non-null output pointers must point to valid writable memory.
#[no_mangle]
pub unsafe extern "C" fn vahak_beacon_decode(
    in_ptr: *const u8,
    in_len: usize,
    out_role: *mut u8,
    out_port: *mut u16,
    out_caps: *mut u32,
    out_name_ptr: *mut u8,
    out_name_cap: usize,
) -> isize {
    if in_ptr.is_null() || out_role.is_null() || out_port.is_null() || out_caps.is_null() {
        return VAHAK_ERR_INVALID_ARG;
    }

    // SAFETY: Caller guarantees `in_ptr` is valid for `in_len` readable bytes.
    let input = unsafe { slice::from_raw_parts(in_ptr, in_len) };
    let Ok(pkt) = BeaconPacket::decode(input) else {
        return VAHAK_ERR_PROTOCOL;
    };

    let name = pkt.device_name().as_bytes();
    if name.len() > out_name_cap || (!name.is_empty() && out_name_ptr.is_null()) {
        return VAHAK_ERR_INVALID_ARG;
    }

    // SAFETY: Output pointers were null-checked above.
    unsafe {
        *out_role = pkt.role as u8;
        *out_port = pkt.service_port;
        *out_caps = pkt.capabilities.0;
        if !name.is_empty() {
            let dst = slice::from_raw_parts_mut(out_name_ptr, name.len());
            dst.copy_from_slice(name);
        }
    }

    name.len() as isize
}

/// Allocate a [`SmartLanTransmitter`] bound to `port` and return an opaque handle.
///
/// Returns null if socket initialization fails. Must be freed with [`vahak_smart_tx_free`].
#[no_mangle]
pub extern "C" fn vahak_smart_tx_new(port: u16) -> *mut c_void {
    match SmartLanTransmitter::discover(port) {
        Ok(tx) => Box::into_raw(Box::new(tx)).cast::<c_void>(),
        Err(_) => core::ptr::null_mut(),
    }
}

/// Broadcast a Hub beacon using an opaque [`SmartLanTransmitter`] handle.
///
/// Returns the number of targets sent (`>= 0`) or a negative `VAHAK_ERR_*` code.
///
/// # Safety
/// - `tx_ptr` must be a valid handle returned by [`vahak_smart_tx_new`].
/// - `name_ptr` must be valid for `name_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn vahak_smart_tx_send_hub(
    tx_ptr: *const c_void,
    name_ptr: *const u8,
    name_len: usize,
    service_port: u16,
) -> isize {
    if tx_ptr.is_null() || (name_len > 0 && name_ptr.is_null()) {
        return VAHAK_ERR_INVALID_ARG;
    }

    // SAFETY: `tx_ptr` was created by `Box::into_raw` in `vahak_smart_tx_new`.
    let tx = unsafe { &*tx_ptr.cast::<SmartLanTransmitter>() };
    let name_bytes = if name_len == 0 {
        &[]
    } else {
        // SAFETY: Caller guarantees `name_ptr` is valid for `name_len` bytes.
        unsafe { slice::from_raw_parts(name_ptr, name_len) }
    };
    let Ok(name) = str::from_utf8(name_bytes) else {
        return VAHAK_ERR_INVALID_ARG;
    };

    let caps = Capabilities::new(
        Capabilities::TCP_VAULT | Capabilities::UDP_BEACON | Capabilities::STREAMING,
    );
    let Ok(pkt) = BeaconPacket::new(DeviceRole::Hub, service_port, caps, name) else {
        return VAHAK_ERR_PROTOCOL;
    };

    match tx.send_beacon(&pkt) {
        Ok(report) => report.sent_count as isize,
        Err(_) => VAHAK_ERR_IO,
    }
}

/// Free a [`SmartLanTransmitter`] handle created by [`vahak_smart_tx_new`].
///
/// # Safety
/// `tx_ptr` must be null or a valid pointer returned by [`vahak_smart_tx_new`] (freed once).
#[no_mangle]
pub unsafe extern "C" fn vahak_smart_tx_free(tx_ptr: *mut c_void) {
    if !tx_ptr.is_null() {
        // SAFETY: Reconstructs the Box originally leaked by `Box::into_raw`.
        unsafe {
            drop(Box::from_raw(tx_ptr.cast::<SmartLanTransmitter>()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::MAX_BEACON_LEN;

    #[test]
    fn c_abi_encode_decode_roundtrip() {
        let name = b"flutter-phone";
        let mut buf = [0u8; MAX_BEACON_LEN];

        let encoded_len = unsafe {
            vahak_beacon_encode(
                DeviceRole::Client as u8,
                8000,
                Capabilities::UDP_BEACON,
                name.as_ptr(),
                name.len(),
                buf.as_mut_ptr(),
                buf.len(),
            )
        };
        assert!(encoded_len > 0);

        let mut role = 0u8;
        let mut port = 0u16;
        let mut caps = 0u32;
        let mut out_name = [0u8; 64];

        let decoded_name_len = unsafe {
            vahak_beacon_decode(
                buf.as_ptr(),
                encoded_len as usize,
                &mut role,
                &mut port,
                &mut caps,
                out_name.as_mut_ptr(),
                out_name.len(),
            )
        };

        assert_eq!(decoded_name_len, name.len() as isize);
        assert_eq!(role, DeviceRole::Client as u8);
        assert_eq!(port, 8000);
        assert_eq!(caps, Capabilities::UDP_BEACON);
        assert_eq!(&out_name[..name.len()], name);
    }
}

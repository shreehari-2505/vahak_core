<div align="center">

# 🦀 `vahak_core`
### Multi-transport LAN/BLE discovery, 64 KB TCP streaming, and FFI bindings in Rust

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?style=for-the-badge&logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![no_std](https://img.shields.io/badge/no__std-protocol-D96C4A?style=for-the-badge)](#architecture)
[![FFI](https://img.shields.io/badge/FFI-PyO3_%2B_C--ABI-3776AB?style=for-the-badge)](#language-bindings)
[![Tests](https://img.shields.io/badge/Tests-17_Passing-2E7D32?style=for-the-badge)](#checks)

</div>

---

## What this is

`vahak_core` is the networking core behind **Vahak**. Instead of duplicating socket logic across Python, Dart, and embedded targets, the wire format and transports live in one Rust crate:

- **`protocol/` (`no_std`, no heap):** Fixed-buffer encoders/decoders for `VHK1` UDP beacons (13–77 B), BLE legacy advertisements (11–26 B), and `VHKZ` RLE frames. Compiles with `--no-default-features` for microcontrollers (ESP32).
- **`transport/smart_lan.rs`:** Reads `/proc/net/route` on Linux, skips virtual bridges (`lo`, `docker*`, `veth*`, `br-*`, `virbr*`), and sends to `255.255.255.255`, multicast `239.255.77.77` (`TTL=1`), and each active subnet broadcast (`x.x.x.255`) on port `55430`. `SmartLanReceiver` deduplicates multi-path echoes into `Discovered` / `Updated` / `Expired` events.
- **`transport/ble.rs`:** Scans nearby BLE peripherals (`btleplug`) and advertises `VHK1` Manufacturer Specific Data (`0xFFFF`) via Linux BlueZ (`bluer`).
- **`transport/tcp.rs`:** Framed `VHKT` stream transfer (`send_stream` / `recv_stream`) reading and writing in 64 KB chunks.
- **`ffi/`:** Thin `PyO3` module (`python.rs`) and `extern "C"` ABI (`c_abi.rs`). Library code denies `unwrap()` and `expect()` at compile time.

---

## 🗺️ Layout

Dependencies flow one way (`ffi` → `transport` → `protocol`):

```text
vahak_core/src/
├── lib.rs                 # #![no_std] gate + panic lints
├── error.rs               # VahakError
├── protocol/              # no_std, stack-only
│   ├── beacon.rs          # VHK1 UDP beacon (13–77 B)
│   ├── ble.rs             # VHK1 BLE legacy ad (11–26 B)
│   └── compress.rs        # VHKZ PackBits RLE codec
├── transport/             # Feature-gated I/O
│   ├── udp.rs             # UdpTransmitter / UdpReceiver
│   ├── smart_lan.rs       # Multi-subnet fan-out + peer dedup
│   ├── ble.rs             # btleplug scanner + bluer advertiser
│   └── tcp.rs             # 64 KB chunked VHKT streams
└── ffi/                   # Thin bindings
    ├── python.rs          # PyO3 (SmartLanTransmitter, SmartLanReceiver)
    └── c_abi.rs           # extern "C" (vahak_beacon_*, vahak_smart_tx_*)
```

---

## 🚀 Usage

### CLI (`examples/beacon_cli.rs`)
```bash
# Terminal 1: listen and deduplicate peers
cargo run --example beacon_cli -- smart-scan

# Terminal 2: broadcast across all active LAN subnets + multicast
cargo run --example beacon_cli -- smart-advertise my-laptop

# BLE scan & Linux BlueZ broadcast (requires Bluetooth adapter)
cargo run --all-features --example beacon_cli -- ble-scan
cargo run --all-features --example beacon_cli -- ble-advertise vahak-lap
```

### Python (`PyO3`)
```bash
cargo rustc --release --features python,pyo3/extension-module --crate-type cdylib
cp target/release/libvahak_core.so target/release/vahak_core.so

PYTHONPATH=target/release python3 -c "
import vahak_core
tx = vahak_core.SmartLanTransmitter(55430)
print(tx.targets())
print(tx.send_hub_beacon('my-laptop', 8000))
"
```

### Embedded / `no_std`
```bash
cargo check --no-default-features
```

---

## 🛡️ Checks

All changes must pass the 5-command gate in [RULES.md](RULES.md):

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo check --no-default-features
cargo doc --no-deps --all-features
```

# `vahak_core` — Rust Development Rules & Quality Gate

> **Purpose:** Keep Vahak's foundational networking library clean, modular, `no_std`/ESP32-compatible, beginner-readable, and production-safe.
> **Scope:** Every file inside `vahak_core/` must obey these rules and pass the Verification Gate before work is considered complete.

---

## 1. Architecture & Strict Layer Boundaries (Anti-Spaghetti)

Code is split into **three isolated layers**. Dependencies may only flow **downward** (`ffi` → `transport` → `protocol`):

```text
vahak_core/src/
├── lib.rs            # Public API surface + #![no_std] gate + feature exports
├── error.rs          # Unified VahakError enum (all layers return Result<T, VahakError>)
├── protocol/         # PURE WIRE LAYER (100% no_std, zero OS/network/heap requirements)
│                     # Packet structs, magic bytes, version headers, encode/decode
├── transport/        # PLATFORM I/O LAYER (feature-gated: udp, ble, tcp)
│   ├── udp.rs        # UDP beacon transmitter & listener
│   └── ble.rs        # BLE advertiser & scanner (future)
└── ffi/              # THIN BINDINGS LAYER (feature-gated: python, flutter)
                      # Zero business logic; translates types across FFI only
```

### Layer Rules
1. **`protocol/` stays pure:** Never import `std::net`, `tokio`, `std::io`, or platform-specific crates inside `protocol/`. It must compile with `--no-default-features` so ESP32 firmware can reuse the exact same packet code.
2. **Feature-scoped Cargo flags:** Every optional transport or binding lives behind an explicit feature in `Cargo.toml` (`udp`, `ble`, `python`, `flutter`). Never pull heavy dependencies into default builds unnecessarily.
3. **Thin FFI wrappers:** `ffi/` functions only convert inputs, call `transport`/`protocol`, and map `VahakError` to target-language errors.
4. **No duplicate logic:** Shared constants, validation, and framing helpers live in one canonical place.

---

## 2. Intuitive "Better C" Rust Style

We optimize for **readability and onboarding speed**, not clever type-level tricks:

1. **Plain types first:** Prefer straightforward `struct`s, `enum`s, explicit `match` arms, and `Result<T, VahakError>` over deep generic trait bounds, nested closures, or custom macros.
2. **Keep lifetimes invisible:** Prefer owned types (`String`, `Vec<u8>`, fixed `[u8; N]` arrays) and `.clone()` on small config structs instead of scattering `'a` lifetime annotations across signatures.
3. **Small, shallow functions:** Aim for ≤ 45 lines per function and ≤ 3 levels of nesting. Use early returns and the `?` operator for error propagation.
4. **One concern per file:** Split files once they grow past ~250–300 lines or mix distinct responsibilities (e.g., never mix wire parsing with socket loops).

---

## 3. Safety & Wire Discipline ("The Bouncer" Rules)

Every byte arriving from UDP, TCP, or BLE is treated as untrusted:

1. **Zero panics in library code:**
   - **Forbidden in `src/`:** `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`.
   - Allowed only in `tests/` and `examples/`.
2. **No unchecked indexing:** Never index raw byte buffers (`buf[0]`, `&buf[4..8]`) without bounds checks. Use `.get(...)`, `split_at_checked`, or fixed-size array decoding with explicit length checks.
3. **Bounded payloads:** Keep discovery beacons strictly **≤ 1400 bytes** (fits cleanly under the 1500-byte Ethernet/Wi-Fi MTU to avoid IP fragmentation).
4. **Magic + Version header:** Every wire frame starts with magic bytes (e.g., `b"VHK1"`) and an explicit protocol version so unrelated LAN traffic is rejected in $O(1)$ time before parsing.
5. **Explicit network timeouts:** Never block indefinitely on socket I/O without a configurable timeout or cancellation check.
6. **Explicit endianness:** All multi-byte integers on the wire must use explicit `.to_be_bytes()` / `.from_be_bytes()` (network byte order / big-endian).

---

## 4. Documentation Standard (Learn-as-You-Build)

Because `vahak_core` is both a foundational library and a learning codebase:

1. **Module Doc (`//!`)** at line 1 of every `.rs` file stating:
   - What this module owns.
   - Its environment boundary (`no_std` vs `std` + feature flag).
2. **Public Item Docs (`///`)** on every `pub struct`, `pub enum`, `pub trait`, `pub fn`, and `pub const`:
   - Clear summary of behavior, parameters, return values, and `# Errors` section for fallible functions.
3. **Byte-Layout Diagrams** on every wire packet struct (showing exact byte offsets and sizes).
4. **"Why" Comments Only:** Comment non-obvious invariants, OS socket flags (`SO_BROADCAST`, `SO_REUSEADDR`), and subtle Rust concepts (like `?` or ownership transfers) — never narrate trivial syntax.

---

## 5. Mandatory Verification Gate

Every code change inside `vahak_core/` **must pass all 5 checks** with zero errors and zero warnings before it is considered complete:

```bash
cd vahak_core

# 1. Formatting
cargo fmt --check

# 2. Linter (strict mode: warnings fail the build)
cargo clippy --all-targets --all-features -- -D warnings

# 3. Unit & Integration Tests
cargo test --all-features

# 4. Embedded / no_std Compatibility Check (proves protocol layer stays pure)
cargo check --no-default-features

# 5. Documentation Build Check (catches broken doc links/comments)
cargo doc --no-deps --all-features
```

### Definition of Done for Any Feature
- [ ] Lives inside the proper layer (`protocol/`, `transport/`, or `ffi/`) and feature flag.
- [ ] Zero `.unwrap()` / `.expect()` in `src/`.
- [ ] Every `pub` item has `///` docs and module has `//!` header.
- [ ] Unit tests cover happy path + malformed/edge inputs.
- [ ] All 5 commands in the Verification Gate pass after the final edit.

# gbaemu

gbaemu is a Game Boy Advance emulator core written in safe Rust (`#![forbid(unsafe_code)]`),
part of [emuforge](https://emuforge.org). It is a port of mGBA (MPL-2.0) built on emuforge's
shared `forge-arm7tdmi` CPU crate and includes a built-in HLE BIOS so games boot directly from a
`.gba` ROM (or `.zip` archive) with no external BIOS dump required.

These pages are built from the `docs/` folder of [the repository](https://github.com/emuforge/gbaemu)
at `main`. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/), never in these pages.

## Ecosystem

gbaemu runs standalone and across the broader [emuforge](https://emuforge.org) ecosystem:

- **[emuforge frontend](https://emuforge.org/frontend/):** one multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads SHA-256-verified `forge-c` cores on demand and shares
  battery saves and savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** self-hosted server for your own game library with
  in-browser play, server streaming, cross-device save sync, and pairing with the emuforge app.
- **[wasmemu](https://emuforge.org/web/):** embeddable WebAssembly player (`<emuforge-player>`,
  `wasmemu-pack`) serving gbaemu's `stable` and `nightly` browser cores at `wasmemu.emuforge.org`.

## Using and building

- **[Using gbaemu](using.md)**: running games, controls, menu settings, extras, savestates, and libretro / `forge-c` / Wasm usage.
- **[Status](status.md)**: implemented console subsystems, apps, commandments remaining, and known gaps.
- **[Features](features.md)**: emuforge base features, Game Boy Advance hardware coverage, and optional extras.
- **[Development](development.md)**: building, `tools/check.sh`, `gbaemu-dev`, `gbaemu-lab`, libretro, WebAssembly, and test suites.
- **[Releasing](releasing.md)**: CI workflows, published artifacts per platform, provenance attestation, and local builds.
- **[Releases](releases.md)**: versioned release notes and alpha baseline highlights.

## Design

- **[Architecture](architecture.md)**: crates, timing model, event priorities, subsystem interactions, and front-end integration.
- **[Performance](performance.md)**: bit-exact safe-Rust optimizations across CPU, bus, and PPU, plus measured benchmarks.
- **[Savestates](savestates.md)**: versioned `forge-state` sections, atomic reload, and cache reconstruction.
- **[How it was made](how-it-was-made.md)**: owner decisions, agent work, build order, and verification caveats.

## Hardware and formats

- **[The hardware](hw/README.md)**: system map linking the ARM7TDMI processor, memory bus and DMA,
  PPU, APU, HLE BIOS, cartridges/saves/GPIO, and timers/input/SIO.

gbaemu is derived from mGBA and is licensed under the Mozilla Public License, version 2.0. Full
credits are in [Attribution](../ATTRIBUTION.md). No game or console BIOS data is included.

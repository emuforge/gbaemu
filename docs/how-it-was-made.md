# How it was made

gbaemu is a safe-Rust port of mGBA (MPL-2.0) built around emuforge's reusable `forge-arm7tdmi`
CPU core and shared front-end stack. This page records owner decisions versus agent work, the
build and verification order, and what those checks can and cannot prove.

## Owner decisions and agent work

| Area | Owner decided | Agents did |
|---|---|---|
| Base and license | Port from mGBA (`c0cc8c24`, MPL-2.0, no Exhibit B) under MPL-2.0; never contact upstream; keep full attribution in [Attribution](../ATTRIBUTION.md) | Audited license headers across ported mGBA files and recorded exact lineage |
| Shared CPU crate | Extract the ARM7TDMI core into `emuforge/forge` (`forge-arm7tdmi`) so GBA, Nintendo DS, and future ARM7 cores share one tested implementation | Ported ARM and Thumb execution, banking, pipeline, and `ArmBus` generic trait into `forge-arm7tdmi` and verified against SingleStepTests |
| Safety and determinism | Enforce `#![forbid(unsafe_code)]` across `forge-arm7tdmi` and `gbaemu-core`; require deterministic execution and `libm` transcendental math in HLE BIOS | Ported memory bus, waitstates, scheduler, DMA, timers, PPU, APU, HLE BIOS, saves, GPIO, SIO, and `forge-state` savestates in safe Rust |
| No external BIOS required | Ship mGBA's MPL-2.0 HLE BIOS stub ROM and SWI handlers directly in `gbaemu-core` | Wired `bios.rs`, `hle_bios.rs`, and post-BIOS boot state |
| Core purity and extras | Keep `gbaemu-core` pure; wire LCD color correction, frame blending, low-pass audio filter, CPU speed overclock, autofire, and debug layers as optional default-built extras | Integrated `forge-extra-lcd`, `forge-extra-speed`, `forge-extra-autofire`, and app-layer filters/toggles in `apps/gbaemu` |
| Multi-platform delivery | Publish standalone desktop/mobile apps, dual libretro + `forge-c` v0.2 libraries, and zero-import Wasm via `emuforge/forge` | Wired `apps/gbaemu`, `apps/gbaemu-libretro`, `apps/gbaemu-wasm`, `apps/gbaemu-dev`, `apps/gbaemu-lab`, controller SVG/layout assets, and CI workflows |

## Build order and verification

1. **License audit and reference build.** Verified mGBA commit `c0cc8c24` as pure MPL-2.0 and
   built the reference libretro core for frame-by-frame comparison.
2. **Shared ARM7TDMI core (`forge-arm7tdmi`).** Built the ARMv4T/Thumb interpreter generic over
   `ArmBus` and verified instruction semantics against SingleStepTests' ARM7TDMI suite.
3. **Complete GBA console core (`gbaemu-core`).** Ported the 11-slot priority event scheduler,
   memory map with `WAITCNT` and prefetch buffer, DMA0..DMA3, Timers 0..3, software scanline PPU
   (modes 0..5, sprites, windows, blending, mosaic), PSG + Direct Sound APU, HLE BIOS, save chips
   (SRAM, Flash 64/128K, EEPROM 512B/8K), cartridge GPIO, SIO, and deterministic `forge-state`
   savestates. Checked against `jsmolka/gba-tests`, mGBA Suite, and mGBA frame-by-frame hashes.
4. **Bit-exact performance optimizations.** Added generic wait-loop fast-forwarding, split
   L1i-friendly ARM/Thumb loops, fast-path memory/burst handlers, and tile-at-a-time Mode 0 and
   sprite rendering. Every pass was verified bit-identical against the baseline port using
   `gbaemu-dev verify`, `gbaemu-dev reload`, and `forge/tools/builds.py compare`
   ([Performance](performance.md)).
5. **Apps, extras, and multi-platform CI.** Wired `forge-app`, `forge-libretro`, `forge-c` v0.2
   (with AGB-001 controller SVG/layout assets), zero-import `forge-wasm`, default-built extras
   (including true ARM7TDMI overclock locking hardware timing at 16.78 MHz), and CI publishing
   for Linux (x86-64/arm64, glibc/musl), universal macOS, iOS, Windows, Android, and WebAssembly.

## What this can and cannot show

- **Verified:** Unit tests, `forge-state` reload determinism (`gbaemu-dev reload`), bit-exact
  optimization equivalence (`gbaemu-dev verify`), SingleStepTests, and hardware test suites
  (`gba-tests`, mGBA Suite) are repeatable locally.
- **Not verified everywhere:** CI runs without commercial ROMs or interactive GPUs/gamepads, so
  full game playthroughs and interactive device checks happen locally. Live per-game outcomes
  belong in the [compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/).

See [Attribution](../ATTRIBUTION.md) for full credits and licenses, and emuforge's
[porting guide](https://github.com/emuforge/harness/blob/main/guides/porting.md) for the process
followed here.

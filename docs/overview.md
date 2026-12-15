# Game Boy Advance games, straight from the ROM

gbaemu plays Game Boy Advance games and homebrew from `.gba` files (including inside `.zip`
archives). **No BIOS dump is needed:** games boot directly with a built-in MPL-2.0 high-level
BIOS (`bios.rs` and `hle_bios.rs`), so your game file is the only file required.

Builds are published for Linux (x86-64 and arm64, glibc and musl), macOS (universal), iOS
(arm64), Windows (x86-64), Android (arm64), and WebAssembly, as standalone apps, libretro /
`forge-c` cores, and a zero-import Wasm core. [Using gbaemu](using.md) covers controls and
settings, [Status](status.md) says what is implemented and what is missing, and
[Performance](performance.md) explains the bit-exact safe-Rust optimizations.

## Where it comes from

gbaemu is a safe-Rust port of [mGBA](https://github.com/mgba-emu/mgba) (MPL-2.0) by Jeffrey Pfau
and its contributors. The ARM7TDMI CPU, memory bus and waitstate model, event scheduler, DMA,
timers, software PPU, APU, HLE BIOS, cartridge saves, and GPIO devices follow mGBA's design and
research. [Attribution](../ATTRIBUTION.md) names the exact commit and every ported part.

## What we added

- **Reusable safe-Rust ARM7TDMI core (`forge-arm7tdmi`).** The ARMv4T / Thumb CPU lives in
  `emuforge/forge` with `#![forbid(unsafe_code)]`, shared across emuforge emulators that use an
  ARM7TDMI (such as gbaemu and dsemu).
- **Bit-exact safe-Rust optimizations.** Generic wait-loop fast-forwarding, L1i-sized split ARM and
  Thumb loops, inline `fetch32` / O(1) `memory_stall` and `LDM`/`STM` bursts, batched sequential
  DMA, cached audio resampling with idle PSG skipping, per-scanline OAM masks, and specialized
  Mode 0/3/4/5 and sprite rendering cut core frame time by 41.9% in the first pass (8 games) and a
  further 17.1% (1.207x geometric mean across 14 measured games, 1.128x to 1.306x) in the second
  pass with zero differences in memory, picture, audio, or savestates
  ([Performance](performance.md)).
- **Shared emuforge app, extras, and multi-target cores.** Standalone `forge-app` builds with
  overlay menu, ten savestate slots, rewind and fast forward, gamepad rumble, default-built
  extras (LCD color correction, frame blending, audio low-pass filter, true ARM7TDMI CPU clock
  overclock keeping master timing and audio at 16.78 MHz, deterministic A/B autofire, and
  video/audio debug layer toggles), dual libretro + `forge-c` v0.2 libraries, and zero-import
  WebAssembly ([Features](features.md)).
- **Systematic testing and compatibility lab.** Verified against SingleStepTests, hardware test
  suites, and headless `gbaemu-lab` sweeps; live per-game results belong in the
  [compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/).

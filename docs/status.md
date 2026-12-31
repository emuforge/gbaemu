# Status

What is implemented today and what is not. [Roadmap](../ROADMAP.md) describes upcoming work. What
individual games do belongs in the
[compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/), never here.

## The console

| Subsystem | Crate / Module | State |
|---|---|---|
| ARM7TDMI CPU (ARMv4T + Thumb) | `forge-arm7tdmi` (in `forge`) | Implemented: full ARM and Thumb instruction sets, 6 privilege modes with register banking, 3-stage pipeline, safe Rust (`#![forbid(unsafe_code)]`) |
| Memory bus, waitstates, prefetch | `crates/gbaemu-core/src/memory.rs`, `io.rs` | Implemented: 256 KiB EWRAM, 32 KiB IWRAM, 1 KiB I/O, `WAITCNT` and internal `0x0400_0800` waitstate tables, 8-halfword cartridge prefetch buffer, VRAM stalls, BIOS/DMA/CPU open bus |
| Event scheduler | `crates/gbaemu-core/src/timing.rs` | Implemented: zero-allocation 11-slot bitmask event scheduler with fixed mGBA tie-breaking priorities |
| DMA and timers | `crates/gbaemu-core/src/dma.rs`, `timer.rs` | Implemented: DMA0..DMA3 (immediate, VBlank, HBlank, sound FIFO, video capture) and Timers 0..3 (1/64/256/1024 prescalers, cascade mode, IRQs, FIFO clocking) |
| PPU (240x160 BGR555 LCD) | `crates/gbaemu-core/src/video.rs` | Implemented: scanline timing (1,008 HDraw + 224 HBlank, 228 lines), BG modes 0..5, 128 normal/affine sprites, `WIN0`/`WIN1`/`OBJWIN`/`WINOUT`, alpha/brighten/darken blending, mosaic, tile-at-a-time optimizations |
| APU (PSG + Direct Sound) | `crates/gbaemu-core/src/audio.rs` | Implemented: 4 DMG PSG channels (512 Hz frame sequencer), Direct Sound FIFOs A & B, `SOUNDBIAS` mixing, deterministic fixed-point 48 kHz stereo resampling |
| Built-in HLE BIOS | `crates/gbaemu-core/src/bios.rs`, `hle_bios.rs` | Implemented: MPL-2.0 stub ROM + deterministic SWI handlers (`libm` transcendental math), post-BIOS boot state, BIOS prefetch tracking |
| Cartridge saves and GPIO | `crates/gbaemu-core/src/savedata.rs`, `gpio.rs` | Implemented: SRAM/FRAM (16/32 KiB), Flash 64/128 KiB, EEPROM 512 B / 8 KiB with SDK string and runtime autodetection; S-3511A RTC, rumble motor, solar sensor, gyro, and tilt GPIO |
| Serial I/O (SIO) | `crates/gbaemu-core/src/sio.rs` | Started: Normal 8/32-bit, Multiplayer, UART, GPIO, and JOY Bus register state with single-console local completion; multi-console link cable not implemented yet |
| Savestates | `crates/gbaemu-core/src/state.rs` | Implemented: 8 versioned `forge-state` sections (`ARM7`, `TIME`, `MEM `, `DMA `, `VID `, `APU `, `CART`, `PICT`) with atomic validation and derived-cache rebuild |

## The apps

| App | Crate | State |
|---|---|---|
| Standalone app | `apps/gbaemu` | Implemented on `forge-app`: Linux (x86-64/arm64, glibc/musl), macOS (universal), iOS (arm64), Windows (x86-64), Android (arm64); overlay menu, 10 savestate slots, rewind/fast-forward, rumble, 5 default-built extras |
| Libretro and `forge-c` core | `apps/gbaemu-libretro` | Implemented on `forge-libretro` and `forge-c`: exports both `retro_*` and `emuforge_*` with AGB-001 controller SVG/layout assets and ROM header identification |
| WebAssembly core | `apps/gbaemu-wasm` | Implemented on `forge-wasm`: zero-import `wasm32-unknown-unknown` core with `wasmemu` channel publishing and native `.zip`/`.gba` loading |
| Developer CLI | `apps/gbaemu-dev` | Implemented: `run`, `verify`, `core`, `shot`, `reload` (compatible with `forge/tools/builds.py`) |
| Compatibility lab | `apps/gbaemu-lab` | Implemented on `forge-sweep`: headless sweeps and result packing |

## Commandments not kept yet

Against [emuforge's ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md):

| | Missing |
|---|---|
| 1. The interface | `gbaemu-core` exposes its own Rust API; `apps/gbaemu` and `apps/gbaemu-libretro` bridge it to `forge-app`, `forge-libretro`, and `forge-c` |
| 2. One binary | Standalone binaries and `apps/gbaemu-libretro` dynamic libraries are packaged separately |
| 3. Steps aside | Standalone app and separate libretro/`forge-c` libraries exist while unified single-binary mode switching is in forge's roadmap |
| 5. The base and settings | Settings are declared in `apps/gbaemu/src/lib.rs` rather than queried directly from `gbaemu-core` |
| 8. A standard build and speed | No automated speed benchmark gate in CI yet |
| 9. Tested in every mode | CI has no commercial ROMs or interactive GPUs, so hardware test suites and interactive display/gamepad checks run locally |

## Known gaps and guesses

- **Multiplayer link cable and SIO peripherals:** Multi-console Normal/Multiplayer/UART/JOY Bus
  link transfers, the Game Boy Player SIO/logo handshake protocol (distinct from cartridge GPIO
  rumble), and the e-Reader card scanner are not implemented yet.
- **Unlicensed mapper cartridges:** Custom unlicensed bank-switching mappers (such as VFame) are
  not implemented yet.
- **Unmapped or rare BIOS SWIs:** Standard retail SWIs (`0x00`..`0x19`, `0x1F`, `0x2A`) are
  implemented; MusicPlayer2000 low-level sound driver SWIs beyond `SoundDriverGetJumpList` rely on
  mGBA's HLE stubs, and undocumented/homebrew-only BIOS internals outside mGBA's HLE ROM are not
  emulated.
- **Gyro and tilt host input wiring:** Cartridge gyro/tilt GPIO registers exist in `gpio.rs`, but
  host motion-sensor/stick input mapping to gyro/tilt is not yet exposed as a player control
  binding in `apps/gbaemu`.
- **Save-type manual override:** Save chip detection relies on Nintendo SDK strings and runtime
  access heuristics; there is no manual save-type override menu option for non-standard homebrew
  ROMs yet.

# Releases

Versioned release notes for gbaemu. Live per-game compatibility results are tracked in the
[compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/), never here.

## 0.1.2

Shared `forge` runtime upgrade bringing the standalone mini-frontend pause menu, cross-platform
savestate handling, Android performance hints, and `wasmemu` WebAssembly runtime integration.

- **Shared mini-frontend pause menu:** standalone builds on desktop and mobile now use `forge-app`'s
  in-game pause overlay with 16-language localization (matching OS locale automatically), DPI-aware
  landscape and portrait layouts, savestate slot cards with thumbnails, and mouse, keyboard,
  gamepad, and touch navigation.
- **Cross-platform savestates:** `forge-state` and `forge-app` now support section peek/skip and
  `EMUFORG` auto-unpack for seamless savestate sharing across standalone, `emuforge` frontend,
  `emuserver`, and `wasmemu`.
- **Android performance hints:** enables `forge-app`'s Android ADPF `APerformanceHint` frame-pacing
  hints.
- **WebAssembly and `wasmemu`:** integrates `forge`'s shared `emuforge-worker.mjs` runtime, 180 ms
  audio ring-buffer latency cap, `soundRate` reporting on every audio packet, `wasmemu-ui.wasm`
  overlay support, and automatic publishing to `wasmemu.emuforge.org`'s `stable` channel.
- **Developer CLI and docs:** `gbaemu-dev --help` now exits cleanly with status 0, `tools/check.sh`
  runs the `bins` verification step, and documentation covers the full emuforge ecosystem
  (`emuforge` frontend, `emuserver`, and `wasmemu`).

## 0.1.1

The same emulation as 0.1.0, with the newer shared app and core interface from `forge`.

- **Smaller downloads:** the Linux programs, libraries and AppImages have no debug information. CI keeps
  it apart, for reading crash reports.
- **Every button has a default key,** also one that a gamepad does not have.
- **For front ends:** core interface 0.3. A page is told the exact shape of the picture, so a game in a
  browser looks as it does in the app.
- **The app** looks at gamepads less often while there is none, which uses less of the processor.

## 0.1.0 - Alpha baseline

First alpha baseline release of gbaemu, a pure, safe-Rust (`#![forbid(unsafe_code)]`) Game Boy
Advance emulator core and standalone app licensed under MPL-2.0. **No BIOS dump is needed:**
games boot straight from `.gba` ROMs (or `.zip` archives) using a built-in MPL-2.0 HLE BIOS.

This is an alpha baseline release establishing a clean versioned starting point across desktop,
mobile, libretro, `forge-c`, and WebAssembly targets.

### Supported formats and hardware

- **Game formats:** Game Boy Advance cartridge ROMs (`.gba`, up to 32 MiB) loaded directly or
  from `.zip` archives.
- **CPU (`forge-arm7tdmi`):** Safe-Rust ARM7TDMI (ARMv4T + Thumb) core shared across emuforge
  emulators, with banked privilege modes, 3-stage pipeline, waitstates (`WAITCNT` and internal
  `0x0400_0800`), 8-halfword cartridge prefetch buffer, and open-bus behavior.
- **Built-in HLE BIOS:** MPL-2.0 HLE BIOS stub ROM and deterministic SWI implementations (using
  `libm` for transcendental math) covering reset, halt/interrupt wait, math, affine transforms,
  decompression (LZ77, Huffman, RL, Diff UnFilter, BitUnPack), and sound bias.
- **PPU:** 240x160 15-bit BGR555 software scanline renderer supporting BG modes 0..5, 128 normal
  and affine sprites, windows (`WIN0`, `WIN1`, `OBJWIN`, `WINOUT`), alpha/brighten/darken
  blending, mosaic, and tile-at-a-time optimizations.
- **APU:** 4 DMG-compatible PSG channels (512 Hz frame sequencer) plus Direct Sound FIFOs A & B,
  `SOUNDBIAS` mixing, and deterministic 48 kHz stereo resampling.
- **DMA, timers, saves, and GPIO:** 4 DMA channels (immediate, VBlank, HBlank, sound FIFO, video
  capture), 4 timers with prescalers and cascade mode, auto-detected SRAM/FRAM (16/32 KiB), Flash
  (64/128 KiB), and EEPROM (512 B / 8 KiB) saves, plus cartridge GPIO for S-3511A RTC, rumble
  motor, solar sensor, gyro, and tilt.

### App, extras, and core features

- Shared `forge-app` standalone interface with gamepad/keyboard overlay menu, customizable button
  mappings, rewind, fast forward, screenshots, gamepad rumble, and ten deterministic `forge-state`
  savestate slots with thumbnails.
- Default-built optional extras (all removable via `--no-default-features`):
  - `lcd` (`forge-extra-lcd`): GBA LCD color correction profiles and frame blending.
  - `audio_filter`: optional first-order stereo IIR audio low-pass filter.
  - `speed` (`forge-extra-speed`): true ARM7TDMI CPU clock overclock (`100%` to `400%`) while
    keeping master timing, PPU, DMA, timers, and audio locked at stock 16.78 MHz.
  - `autofire` (`forge-extra-autofire`): deterministic frame-counted A/B rapid-fire.
  - `debug_layers`: remove per-scanline sprite limit toggle, BG/OBJ layer isolation, and
    PSG/FIFO audio channel muting.
- Dual-interface native core library (`gbaemu-libretro`) exporting both libretro (`retro_*`) and
  `forge-c` v0.2 (`emuforge_*`) APIs with AGB-001 controller SVG/layout assets and ROM header
  identification, plus zero-import WebAssembly core (`gbaemu-wasm`) and developer/lab tools
  (`gbaemu-dev`, `gbaemu-lab`).

### Published platforms and artifacts

All artifacts carry GitHub build provenance attestations (`gh attestation verify --signer-repo emuforge/forge`) and SHA-256
checksums (`SHA256SUMS`):

- **Linux x86-64 and arm64 (glibc 2.28+ and musl):** AppImage, `.tar.gz` standalone bundle,
  `gbaemu-lab` tarball, and libretro / `forge-c` core zip.
- **macOS universal (`arm64` and `x86_64`, macOS 12+):** `gbaemu.app` bundle zip and libretro /
  `forge-c` core zip.
- **iOS arm64:** Unsigned/ad-hoc `.ipa` for sideloading and `gbaemu_core.framework` zip.
- **Windows x86-64:** Portable `.zip` with static MSVC CRT and libretro / `forge-c` core zip.
- **Android arm64:** Signed `.apk` and libretro / `forge-c` core zip.
- **WebAssembly (`wasm32`):** Zero-import `.wasm` core bundle with JavaScript/TypeScript loader.

### Known limitations

- Multi-console link cable / SIO multiplayer, Game Boy Player SIO/logo handshake protocol,
  e-Reader, and unlicensed custom cartridge mappers (such as VFame) are not implemented yet.
- Cartridge gyro and tilt GPIO registers exist in the core, but host motion/stick bindings are
  not yet wired in `apps/gbaemu`.
- Save-chip type is auto-detected; manual save-type overrides for non-standard homebrew ROMs are
  not exposed in the menu yet.

### Documentation and attribution

- [Using gbaemu](using.md) | [Status](status.md) | [Features](features.md) |
  [Architecture](architecture.md) | [Savestates](savestates.md) | [Releasing](releasing.md)
- Credits and MPL-2.0 lineage: [Attribution](../ATTRIBUTION.md)
- Live per-game test results: [compatibility database](https://emuforge.org/emulators/gbaemu/compatibility/)

## 0.0.2

Pre-alpha packaging tag redrawing the embedded GBA controller SVG asset to match the AGB-001
silhouette.

## 0.0.1

Early pre-alpha infrastructure tag exporting the `forge-c` v0.2 ABI and initial GBA controller
assets alongside standalone, libretro, and WebAssembly packages.

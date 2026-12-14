# Features

gbaemu implements the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base) shared by
emuforge emulators alongside Game Boy Advance hardware emulation. **State** is *done*, *started*,
*planned*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| Standalone app, `--core`, libretro core, `forge-c` v0.2 library, and WebAssembly core | started: standalone, libretro + `forge-c` (`apps/gbaemu-libretro`), and zero-import Wasm (`apps/gbaemu-wasm`) are done; unified single-binary wrapping is planned |
| Game loading from command line and file picker (`.gba`, `.zip`) without BIOS dump | done |
| Shared `forge-app` menu overlay: pause, savestates, controls, settings, reset, quit | done |
| Window, fullscreen, aspect ratio, integer scaling, VSync, FPS display, screenshots | done |
| Audio output and volume control (48 kHz stereo) | done |
| Hot-plugged gamepad and keyboard controls with customizable button mapping | done |
| Console saves (SRAM/FRAM, Flash 64/128 KiB, EEPROM 512 B / 8 KiB) | done |
| Ten savestate slots per game with thumbnails and `--state` boot | done |
| Settings persisted between runs and applied live | done ([Using gbaemu](using.md#settings)) |
| Rewind and fast forward (via `forge-app`) | done |
| Gamepad rumble (for rumble cartridges and GPIO rumble override) | done |
| 3D picture options, widescreen, disc speed, CPU backend choice | not for this console: 2D fixed-resolution 240x160 handheld cartridge system |

## The console's hardware

| Hardware | State |
|---|---|
| `.gba` cartridge ROMs up to 32 MiB (direct or inside `.zip`) | done |
| ARM7TDMI CPU (`forge-arm7tdmi`, ARMv4T + Thumb, safe Rust) | done |
| Memory bus, `WAITCNT` / `0x0400_0800` waitstates, cartridge prefetch buffer, open bus | done |
| Built-in MPL-2.0 HLE BIOS (no BIOS dump required) | done |
| PPU: BG modes 0..5, 128 normal/affine sprites, windows, alpha/brightness blending, mosaic | done |
| APU: 4 DMG PSG channels + Direct Sound FIFOs A and B | done |
| DMA channels 0..3 (immediate, VBlank, HBlank, sound FIFO, video capture) | done |
| Timers 0..3 (1/64/256/1024 prescalers, cascade mode, IRQs, audio FIFO clocking) | done |
| Save memory: SRAM/FRAM (16/32 KiB), Flash (64/128 KiB), EEPROM (512 B / 8 KiB) | done |
| Cartridge GPIO: S-3511A RTC, rumble motor, solar sensor, gyro, tilt | started: RTC, rumble, and solar sensor wired to settings/gamepad; gyro/tilt host input bindings planned |
| Serial I/O: single-console local completion | started: multiplayer link cable, JOY Bus, and Game Boy Player SIO handshake planned |
| e-Reader and unlicensed custom mapper cartridges (e.g. VFame) | planned |

## Extras

[Extras](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras) are optional
crates and app-layer hooks enabled by default in published builds and removable via
`--no-default-features`:

| Extra | Cargo feature | What it does |
|---|---|---|
| LCD color correction and frame blending (`forge-extra-lcd`) | `lcd` | GBA LCD color profiles and inter-frame ghosting/blending presets |
| Audio low-pass filter (app layer) | `audio_filter` | Optional first-order stereo IIR low-pass filter |
| CPU speed overclock (`forge-extra-speed`) | `speed` | True ARM7TDMI CPU clock multiplier (`100%` to `400%`) keeping master timing, PPU, DMA, timers, and audio locked at 16.78 MHz |
| Deterministic A/B autofire (`forge-extra-autofire`) | `autofire` | Frame-counted rapid-fire rates for A and B |
| Video and audio debug layers (app layer) | `debug_layers` | Remove per-scanline sprite limit toggle, BG/OBJ layer isolation, and PSG/FIFO channel muting |

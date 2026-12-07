# Status

gbaemu is a Rust port of mGBA (MPL-2.0) running commercial Game Boy Advance games with
built-in HLE BIOS, deterministic savestates, standalone desktop/Android builds, and a
libretro core.

## What works

- **ARM7TDMI CPU (`forge-arm7tdmi`)**: full ARMv4T and Thumb instruction sets, banked
  privilege modes, waitstates, cartridge prefetch buffer, and open-bus reads.
- **Video (PPU)**: BG modes 0–5, normal and affine sprites (1D/2D, 4bpp/8bpp), windows
  (`WIN0`, `WIN1`, `OBJWIN`, `WINOUT`), alpha/brighten/darken blending, mosaic, and
  HBlank/VBlank/VCount IRQs.
- **Audio (APU)**: all four PSG channels, Direct Sound FIFOs A & B, and deterministic
  48 kHz stereo resampling.
- **DMA & Timers**: all 4 DMA channels (immediate, VBlank, HBlank, FIFO, video capture) and
  4 timers including cascade mode.
- **HLE BIOS**: mGBA's MPL-2.0 HLE BIOS and SWI handlers (LZ77, Huffman, RL, Diff UnFilter,
  BitUnPack, Div, Sqrt, ArcTan/ArcTan2, BgAffineSet, ObjAffineSet, MidiKey2Freq, Halt,
  VBlankIntrWait).
- **Cartridge hardware**: SRAM, Flash 512K/1M, EEPROM 512B/8KB, S-3511A RTC, rumble, solar,
  and tilt.
- **Apps & tools**: standalone app (`gbaemu`), libretro core (`gbaemu-libretro`), developer
  CLI (`gbaemu-dev`), and compatibility lab (`gbaemu-lab`).
- **Deterministic savestates** via `forge-state` (verified bit-exact on reload across
  commercial games).
- **Safe Rust**: `#![forbid(unsafe_code)]` across `forge-arm7tdmi` and `gbaemu-core`.

## Not yet implemented

- Link cable / multiplayer SIO (single-console transfers complete locally).
- e-Reader, Game Boy Player rumble protocol, and unlicensed mapper carts (e.g. VFame).
- Full compatibility sweep results on emuforge.org (pending first sweep after launch).

# Status

gbaemu is an initial port of mGBA (MPL-2.0) to Rust, in local spinup.

## What works

- ARM7TDMI CPU (`forge-arm7tdmi`): full ARMv4T and Thumb instruction sets, banked privilege modes,
  waitstates, cartridge prefetch buffer, and open-bus reads.
- Video (PPU): BG modes 0–5, normal and affine sprites (1D/2D, 4bpp/8bpp), windows (`WIN0`, `WIN1`,
  `OBJWIN`, `WINOUT`), alpha/brighten/darken blending, mosaic, and HBlank/VBlank/VCount IRQs.
- Audio (APU): all four PSG channels, Direct Sound FIFOs A & B, and deterministic stereo resampling.
- DMA & Timers: all 4 DMA channels (immediate, VBlank, HBlank, FIFO, video capture) and 4 timers
  including cascade mode.
- HLE BIOS: mGBA's MPL-2.0 HLE BIOS and SWI handlers (including LZ77, Huffman, RL, Diff UnFilter,
  BitUnPack, Div, Sqrt, ArcTan/ArcTan2, BgAffineSet, ObjAffineSet, MidiKey2Freq).
- Cartridge hardware: SRAM, Flash 512K/1M, EEPROM 512B/8KB, S-3511A RTC, rumble, solar, tilt.
- Standalone app (`gbaemu`), libretro core (`gbaemu-libretro`), developer CLI (`gbaemu-dev`),
  and compatibility lab (`gbaemu-lab`).
- Deterministic savestates via `forge-state`.

## Not yet implemented

- Link cable / multiplayer SIO (single-console transfers complete locally).
- e-Reader, Game Boy Player rumble protocol, and unlicensed mapper carts (e.g. VFame).
- Full library compatibility sweep (scheduled after local spinup and optimization).

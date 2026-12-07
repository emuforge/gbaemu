# Game Boy Advance hardware

Summary of the Game Boy Advance hardware modeled by `gbaemu-core`:

- **CPU**: 32-bit ARM7TDMI (ARMv4T) at 16.78 MHz (`16,777,216` Hz), executing 32-bit ARM and
  16-bit Thumb instructions, implemented in `forge-arm7tdmi`.
- **Memory**:
  - 16 KiB System BIOS (`0x0000_0000`, read-protected outside BIOS execution)
  - 256 KiB External WRAM (`0x0200_0000`, 16-bit bus, configurable waitstates)
  - 32 KiB Internal WRAM (`0x0300_0000`, 32-bit zero-waitstate bus)
  - 1 KiB I/O registers (`0x0400_0000`)
  - 1 KiB Palette RAM (`0x0500_0000`, 256 BG + 256 OBJ BGR555 colors)
  - 96 KiB VRAM (`0x0600_0000`, BG/OBJ tiles, maps, and bitmap framebuffers)
  - 1 KiB OAM (`0x0700_0000`, 128 sprites and 32 affine matrices)
  - Up to 32 MiB Game Pak ROM across three waitstate mirrors (`0x0800_0000..0x0DFF_FFFF`)
  - Cartridge SRAM / Flash / EEPROM (`0x0E00_0000` / `0x0D00_0000`)
- **Video**: 240x160 15-bit BGR LCD at ~59.7275 Hz (228 scanlines x 1,232 cycles = 280,896 cycles),
  6 display modes (tiled modes 0–2 and bitmap modes 3–5), 128 hardware sprites, two rectangular
  windows + object window, alpha/brightness color blending, and mosaic.
- **Audio**: 4 DMG-compatible PSG channels mixed with two 8-bit signed Direct Sound DMA FIFOs
  clocked by hardware timers 0 and 1.
- **DMA & Timers**: 4 prioritized DMA channels and 4 16-bit timers with prescalers and cascade mode.

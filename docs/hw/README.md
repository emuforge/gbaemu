# The hardware

Reference pages describing each Game Boy Advance subsystem as implemented in `forge-arm7tdmi`
and `crates/gbaemu-core`.

- **[The processor](cpu.md):** ARM7TDMI (ARMv4T + Thumb) execution states, banked registers,
  3-stage pipeline, exception vectors, and `WAITCNT`/prefetch timing.
- **[Memory and DMA](memory.md):** 32-bit address map, waitstate tables, cartridge prefetch
  buffer, open-bus rules, VRAM contention, and DMA0..DMA3 channels.
- **[The picture](ppu.md):** 240x160 BGR555 LCD timing, BG modes 0..5, 128 sprites, windows,
  color blending, mosaic, and scanline rendering order.
- **[Sound](apu.md):** 4 DMG PSG channels, 512 Hz frame sequencer, Direct Sound FIFOs A & B,
  `SOUNDBIAS` mixing, and deterministic 48 kHz stereo resampling.
- **[The BIOS](bios.md):** built-in MPL-2.0 HLE BIOS stub ROM, full SWI table, cycle stalls,
  BIOS prefetch latch, and post-BIOS boot state.
- **[Cartridges and saves](cartridges.md):** ROM mirroring, save-chip autodetection (SRAM, Flash
  64/128 KiB, EEPROM 512 B / 8 KiB), and cartridge GPIO (S-3511A RTC, rumble, solar, gyro, tilt).
- **[Timers, input, and serial](timers-and-sio.md):** Timers 0..3 (prescalers, cascade, FIFO
  clocking), active-low keypad and `KEYCNT` IRQs, and Serial I/O modes.

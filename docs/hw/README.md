# The hardware

The Game Boy Advance (AGB-001, 2001) combines a 32-bit ARM7TDMI processor at 16.777216 MHz
with a tile-and-bitmap PPU, four DMA channels, four hardware timers, and a mixed
PSG/Direct Sound audio unit.

## Parts of the console

- [The processor](cpu.md) — ARM7TDMI (ARMv4T + Thumb), privilege modes, waitstates, and prefetch buffer
- [Memory and DMA](memory.md) — 32-bit address map, bus widths, open bus, and the four DMA channels
- [The picture](ppu.md) — 240×160 LCD, scanline timing, modes 0–5, sprites, windows, blending, and mosaic
- [Sound](apu.md) — four Game Boy PSG channels plus Direct Sound FIFOs A and B
- [Timers, input, and serial](timers-and-sio.md) — four 16-bit timers, keypad interrupts, and SIO
- [Cartridges and saves](cartridges.md) — ROM mirroring, SRAM, Flash, EEPROM, and GPIO peripherals
- [The BIOS](bios.md) — high-level BIOS replacement, SWI calls, and interrupt dispatch

## Clock and frame timing

- Master clock: `16,777,216 Hz` (`2²⁴ Hz`).
- Scanline: `1,232` cycles (`960` HDraw + `272` HBlank).
- Frame: `228` scanlines (`160` visible + `68` VBlank) = `280,896` cycles (`~59.7275 Hz`).

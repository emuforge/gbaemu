# Roadmap

Where gbaemu is going. `docs/status.md` says where it is.

1. **The base**: mGBA at `c0cc8c24` (MPL-2.0), audited and built as a libretro reference core.
2. **The ARM7TDMI CPU** (`forge-arm7tdmi` in `forge`): full ARM and Thumb instruction sets, banking, pipeline, and cycle timing, verified against SingleStepTests and mGBA.
3. **GBA core**: memory map, waitstates, prefetch buffer, event scheduler, DMA, timers, interrupts, software PPU (modes 0–5, sprites, windows, blending, mosaic), APU (4 PSG channels + 2 DMA FIFOs), HLE BIOS, cartridge saves (SRAM, EEPROM, Flash 64K/128K), and GPIO (RTC, rumble, tilt, solar, gyro).
4. **Standalone app, dev tool, libretro core and compatibility lab**: wired through `forge-app`, `forge-libretro`, and `forge-sweep`.
5. **Verification and optimization**: frame-by-frame comparison with mGBA via `forge-bench`, hardware test suites, TAS movies, and zero-diff core optimization.
6. **Launch and full compatibility sweep**: public repositories, CI releases, and full library sweep with screenshots.

It is complete when it keeps all of
[the commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md).
`docs/status.md` lists those it does not keep yet.

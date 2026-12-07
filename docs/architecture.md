# Architecture

How gbaemu is put together, and how its parts run and talk to each other.

## The parts

- **`forge-arm7tdmi`** (in `emuforge/forge`): the ARM7TDMI (ARMv4T) processor core, generic over
  an `ArmBus` trait so the hot fetch/decode/execute loop runs without dynamic dispatch.
- **`crates/gbaemu-core`**: the complete Game Boy Advance console (`Gba`), containing:
  - `memory.rs`: 32-bit address bus, EWRAM (256 KiB), IWRAM (32 KiB), I/O register dispatch,
    waitstate tables (`WAITCNT` and EWRAM wait control), cartridge prefetch buffer simulation,
    VRAM contention stalls, open-bus behavior, and the hardware event loop (`ArmBus`).
  - `timing.rs`: zero-allocation bitmask event scheduler with fixed tie-breaking priority
    matching mGBA (`Irq`, `Video`, `AudioPsg`, `AudioSample`, `Timer0..3`, `Dma`, `SaveDust`, `Sio`).
  - `video.rs`: scanline timing (240x160 visible, 228 lines/frame, 1,232 cycles/line) and software
    scanline renderer supporting BG modes 0–5, normal and affine sprites, windows, color blending,
    mosaic, and per-scanline dirty caching.
  - `audio.rs`: four DMG-compatible PSG channels (two pulse with sweep, two-bank wave, LFSR noise)
    plus two Direct Sound DMA FIFOs (A and B) and a deterministic fixed-point linear resampler.
  - `dma.rs` & `timer.rs`: 4-channel DMA controller (immediate, VBlank, HBlank, FIFO/video-capture)
    and 4 hardware timers (prescalers 1/64/256/1024, cascade mode, FIFO clocking).
  - `bios.rs` & `hle_bios.rs`: high-level BIOS SWI handlers (using `libm` for deterministic
    transcendental math) paired with mGBA's MPL-2.0 HLE BIOS stub ROM.
  - `savedata.rs`, `gpio.rs`, `sio.rs`: SRAM, Flash 512K/1M, EEPROM 512B/8KB, S-3511A RTC,
    rumble/solar/gyro/tilt GPIO, and single-console serial I/O.
  - `state.rs`: deterministic versioned savestates via `forge-state`.
- **`apps/gbaemu`**: standalone desktop/Android application built on `forge-app`.
- **`apps/gbaemu-libretro`**: libretro core built on `forge-libretro`.
- **`apps/gbaemu-dev`**: headless developer CLI for timing, frame hashing, screenshots, and
  savestate reload checks (`builds.py`).
- **`apps/gbaemu-lab`**: automated compatibility lab built on `forge-sweep`.

## Time

The GBA master clock runs at 16,777,216 Hz (280,896 cycles per frame, ~59.7275 Hz). The ARM7TDMI
leads execution in `run_loop` until `cpu.cycles >= cpu.next_event`, at which point `process_events`
advances the event scheduler and dispatches due hardware events in priority order. When the CPU is
halted (`HALT`), time jumps directly to the next scheduled event. When DMA is active, the CPU is
blocked while DMA transfers execute word-by-word with accurate waitstates.

## How they talk

- **CPU and Bus**: every instruction fetch, data read/write, and `LDM`/`STM` passes through
  `GbaState` (`ArmBus`), applying region waitstates, prefetch buffer overlap, and VRAM stalls.
- **Video and DMA/IRQ**: scanline HDraw (1,008 cycles) and HBlank (224 cycles) transitions update
  `DISPSTAT`/`VCOUNT`, render visible scanlines at HBlank, trigger HBlank/VBlank/video-capture DMAs,
  and schedule delayed IRQs (7-cycle IRQ pipeline delay).
- **Timers and Audio**: timers run lazily and update on overflow or `TMxCNT_LO` read; Timer 0/1
  overflows clock Direct Sound FIFOs A/B and schedule 4-word FIFO refill DMAs on channels 1/2.

## Pictures, sound and savestates

`Gba::run_frame` advances one full frame (exiting at VBlank line 160), leaving a 240x160 RGBA8888
framebuffer (`frame()`) and interleaved stereo `i16` audio samples (`samples()`). `save_state` and
`load_state` serialize the entire console deterministically via `forge-state` and rebuild all
derived caches on load.

# Architecture

How gbaemu is structured, how its subsystems keep time, how they interact on the GBA bus, and
how front ends drive a frame.

## Crates and layers

Every crate in gbaemu enforces `#![forbid(unsafe_code)]` (or `#![deny(unsafe_code)]` in
`apps/gbaemu`). Dependencies flow strictly downward: `crates/gbaemu-core` knows nothing about
windows, audio backends, libretro, WebAssembly, or optional extras.

| Layer | Crate | Role |
|---|---|---|
| Shared CPU / state | `forge-arm7tdmi`, `forge-state` (in `forge`) | Generic ARMv4T/Thumb CPU interpreter (`ArmBus` trait) and versioned deterministic serialization |
| Core | `crates/gbaemu-core` | Complete GBA console (`Gba` + `GbaState`): memory bus, waitstates, prefetch buffer, 11-slot event scheduler, DMA0..3, Timers 0..3, PPU, APU, HLE BIOS, save memory, GPIO, SIO, savestates |
| Standalone app | `apps/gbaemu` | `forge-app` front end (`EMULATOR` / `CORE`) with menu, controls, 10 savestate slots, rewind, rumble, and default-built extras (`lcd`, `speed`, `audio_filter`, `debug_layers`, `autofire`) |
| Native core library | `apps/gbaemu-libretro` | `cdylib` exporting both libretro (`retro_*`) and `forge-c` v0.2 (`emuforge_*`) APIs plus embedded AGB-001 controller assets and ROM identification |
| WebAssembly core | `apps/gbaemu-wasm` | Zero-import `wasm32-unknown-unknown` core built on `forge-wasm` |
| Developer & lab tools | `apps/gbaemu-dev`, `apps/gbaemu-lab` | Headless timing/hash/screenshot/reload CLI (`builds.py`) and `forge-sweep` compatibility lab |

## Clocks and timing

Every subsystem is timed against the single **16,777,216 Hz** (`2^24` Hz) master clock tracked as
a wrapping 32-bit `master_cycles` counter in `crates/gbaemu-core/src/timing.rs`:

| Domain | Rate / Period | Relation to master clock |
|---|---|---|
| Master clock / ARM7TDMI (stock) | `16,777,216 Hz` | `1` master cycle (with optional CPU speed overclock scaling only CPU instruction progress while keeping hardware events locked at stock 16.78 MHz) |
| Scanline (HDraw + HBlank) | `1,232` cycles (`~13,617.9 Hz`) | `1,008` cycles HDraw (960 dot draws + 48-cycle HBlank flag delay) + `224` cycles HBlank |
| Full frame (228 scanlines) | `280,896` cycles (`~59.7275 Hz`) | `160` visible lines (`0..159`) + `68` VBlank lines (`160..227`) |
| Hardware timers (TM0..TM3) | `16.78 MHz`, `262,144 Hz`, `65,536 Hz`, `16,384 Hz` | Prescalers `1`, `64`, `256`, `1,024` master cycles (or cascade from previous timer) |
| PSG frame sequencer | `512 Hz` | Every `32,768` master cycles (`4 * (0x40_0000 >> 9)`) |
| Audio sample batch output | `16,384 Hz` batches | Every `1,024` master cycles (resampled to host `48,000 Hz` stereo) |
| Delayed hardware IRQ | `7` cycles | `GBA_IRQ_DELAY = 7` master cycles between IRQ condition and CPU assertion |

## Order of execution in a frame

`Gba::run_frame(buttons)` executes one complete frame ending at VBlank entry (`VCOUNT = 160`):

1. **Input update:** Writes active-low `buttons` into `KEYINPUT` (`0x0400_0130`) and checks
   `KEYCNT` (`0x0400_0132`) for keypad IRQ conditions.
2. **CPU / scheduler loop:** `Arm7Tdmi::run_loop` fetches, decodes, and executes ARM or Thumb
   instructions through `GbaState` (`ArmBus`) until `cpu.cycles >= cpu.next_event`.
   - If the CPU is in `HALT` (`cpu.halted`), execution jumps directly to `cpu.next_event` without
     executing instructions.
   - If a DMA channel is active (`cpu_blocked`), the CPU is held while `process_events` steps
     DMA transfers word-by-word or halfword-by-halfword with accurate waitstates.
3. **Priority event dispatch (`process_events`):** Advances `timing.master_cycles`, pops every
   scheduled event at or before the current cycle in fixed tie-breaking priority order:
   1. `Irq` (0x00): raises CPU IRQ line if `IME != 0` and `(IE & IF) != 0`.
   2. `Video` (0x08): toggles HDraw/HBlank, renders visible scanlines at HBlank start, latches
      affine registers at VBlank, fires HBlank/VBlank/VCount IRQs and DMAs, and sets
      `timing.interrupted` when line 160 begins.
   3. `AudioPsg` (0x10): ticks the 512 Hz PSG envelope, length, and sweep frame sequencer.
   4. `AudioSample` (0x18): mixes PSG + Direct Sound FIFOs A/B, applies `SOUNDBIAS`, and pushes
      resampled stereo `i16` samples into the frame audio buffer.
   5. `Timer0`..`Timer3` (0x20..0x23): reloads overflowing timers, fires timer IRQs, clocks
      cascaded timers, and clocks Direct Sound FIFOs A/B (which in turn may schedule DMA1/DMA2).
   6. `Dma` (0x40): transfers active DMA bursts and updates `active_dma` / `cpu_blocked`.
   7. `SaveDust` (0x70): clears Flash sector-erase settling status.
   8. `Sio` (0x80): finishes single-console serial transfers and raises `IRQ_SIO` if enabled.
4. **Frame completion:** When `Video` enters VBlank (line 160), `timing.interrupted` yields back
   to `Gba::run_frame`, leaving the finished 240x160 RGBA8888 framebuffer (`frame()`), stereo
   audio buffer (`samples()`), and integrated frame rumble strength (`rumble()`).

## Subsystem interactions

| Pair | Where they meet | Who holds up whom / visibility |
|---|---|---|
| CPU and Memory Bus | `ArmBus` (`memory.rs`) | Every fetch and load/store adds `WAITCNT` / `0x0400_0800` waitstates, cartridge prefetch overlap, and VRAM contention stalls (`VRAM_STALL_LUT`) |
| CPU and DMA | `dma.rs` + `memory.rs` | Active DMA sets `cpu_blocked` and halts the CPU until transfer completion; DMA3 can read/write EEPROM bitstreams at `0x0Dxx_xxxx` |
| CPU and HLE BIOS | `SWI` + `0x0000_0000..0x3FFF` | `SWI` traps into `bios.rs` (with realistic cycle stalls via `bios_stall`); reads of BIOS space outside BIOS execution return `bios_prefetch` |
| Video and DMA / IRQ | `video.rs` + `dma.rs` | HBlank and VBlank transitions trigger scheduled HBlank/VBlank/video-capture DMAs and schedule `EventKind::Irq` with 7-cycle delay |
| Timers and APU / DMA | `timer.rs` + `audio.rs` + `dma.rs` | Timer 0/1 overflows pop Direct Sound FIFOs A/B; when a FIFO drops to `<= 16` bytes it triggers a 4-word DMA1/DMA2 refill |
| Cartridge and Bus | `savedata.rs`, `gpio.rs` | `0x0800_00C4..=0xC8` intercepts GPIO (RTC/rumble/solar/gyro/tilt); `0x0Dxx_xxxx` intercepts EEPROM via DMA3; `0x0Exx_xxxx` routes to SRAM or Flash state machine |

## What runs lazily and why nothing can observe it

- **Timers:** `TMxCNT_LO` is not incremented every master cycle; instead, `timer.rs` schedules an
  overflow event at the exact cycle the counter reaches `0x10000` and computes the exact counter
  on demand whenever the CPU reads `TMxCNT_LO` or writes `TMxCNT_HI`.
- **Scanline rendering:** PPU register writes are buffered as scanline state (`next_io`), and
  each visible scanline is rendered at HBlank start (`cycle 1,008`). Scanlines whose inputs have
  not changed can reuse cached state while preserving exact mid-frame register writes.
- **Generic wait loops:** When the CPU executes a side-effect-free polling loop before
  `cpu.next_event`, whole iterations are skipped by adding cycles directly; the final 1 to 2
  passes always run instruction-by-instruction so `cpu.next_event` is crossed on the exact same
  instruction and cycle ([Performance](performance.md)).

## Savestates

`crates/gbaemu-core/src/state.rs` serializes 8 ordered versioned `forge-state` sections
(`ARM7`, `TIME`, `MEM `, `DMA `, `VID `, `APU `, `CART`, `PICT`), checks stream integrity
atomically before committing, and deterministically reconstructs waitstate tables, active code
region pointers, converted palette LUTs, and PPU dirty flags. See [Savestates](savestates.md).

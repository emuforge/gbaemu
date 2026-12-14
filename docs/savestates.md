# Savestates

gbaemu serializes the entire Game Boy Advance console deterministically through `forge-state`
(`crates/gbaemu-core/src/state.rs`). Read-only cartridge ROM bytes and host presentation settings
are excluded.

## Format and sections

Every section is written in fixed order as little-endian fields prefixed by a 4-byte ASCII tag, a
section version number, and a byte length. `Gba::state` implements `forge_state::Stateful`, using
the same function for saving and loading so layouts cannot drift apart.

| Order | Section tag | Version | Owning crate / module | Contents |
|---|---|---|---|---|
| 1 | `ARM7` | `1` | `forge-arm7tdmi` (`state.rs`) | General registers `r0`..`r15`, `CPSR`/`SPSR`, banked mode registers, execution state, prefetch pipeline, halted/IRQ state, cycle and `next_event` counters |
| 2 | `TIME` | `1` | `gbaemu-core` (`state.rs`, `timing.rs`, `memory.rs`) | Event scheduler (`master_cycles`, active bitmask, 11 `when` timestamps, `interrupted`), `active_region`, BIOS prefetch latch, cartridge prefetch buffer state, open-bus latch, keypad latches, CPU block/DMA/stall flags, `total_frames` |
| 3 | `MEM ` | `1` | `gbaemu-core` (`memory.rs`) | 256 KiB EWRAM, 32 KiB IWRAM, and 1 KiB I/O register array (`io`) |
| 4 | `DMA ` | `1` | `gbaemu-core` (`dma.rs`, `timer.rs`) | All 4 DMA channels (registers, latched source/dest/count, offsets, schedule, transfer latch), `active_dma` (`-1..=3`), and all 4 hardware timers (`reload`, `last_event`, `flags`) |
| 5 | `VID ` | `1` | `gbaemu-core` (`video.rs`) | `vcount` (`0..228`), `next_is_hblank`, `stall_mask`, `frame_counter`, 1 KiB Palette RAM, 96 KiB VRAM, 1 KiB OAM, `dispcnt`, blend/mosaic/stereo state, `WIN0`/`WIN1`/`WINOUT`/`OBJWIN`, all 4 BG states (including affine `sx`/`sy` accumulators), `next_io`, and `next_y` |
| 6 | `APU ` | `1` | `gbaemu-core` (`audio.rs`) | PSG channels 1..4 (sweep, envelope, duty/wave/LFSR state), channel routing/volumes, `psg_frame`, Direct Sound FIFOs A & B (8-word rings, indices, DMA source, sample batch), `soundbias`, resampler phase and previous sample |
| 7 | `CART` | `1` | `gbaemu-core` (`savedata.rs`, `gpio.rs`, `sio.rs`) | `SaveType`, backing save blob, Flash/EEPROM command & settling state, dirty flag; cartridge GPIO pins/direction, S-3511A RTC state and time base, solar/gyro/tilt/rumble state; SIO `rcnt`, `siocnt`, and `SioMode` |
| 8 | `PICT` | `1` | `gbaemu-core` (`video.rs`) | 240x160 RGBA8888 framebuffer (`38,400` `u32` pixels) so a loaded state displays the saved frame immediately |

In the standalone app, `forge-app` adds an emulator/game header, slot metadata, thumbnail, and
integrity checksum around the raw core bytes.

## Save and load protocol

- **Saving (`Gba::save_state`):** creates a `StateIo::save()` buffer, calls `Gba::state`, and
  returns raw bytes.
- **Atomic loading (`Gba::load_state`):**
  1. Validates container framing with `forge_state::check(bytes)`.
  2. Snapshots the current live machine via `self.save_state()` as a rollback backup.
  3. Deserializes into `self`, checking bounds on FIFO indices, `active_dma`, `vcount`, `next_y`,
     `sample_index`, `SaveType`, and `SioMode`.
  4. If any check fails, restores the rollback backup and returns an error so the running game is
     never corrupted.
  5. On success, deterministically rebuilds all derived caches without clobbering serialized
     prefetch or blend state: waitstate tables (`WAITCNT`, internal `0x0400_0800`), active code
     region pointers, converted 32-bit palette lookup table, PPU dirty flags, OAM sprite cache,
     valid `timing.active` mask, and wait-loop tracker reset.

## Versioning and verification

When changing serialized fields, bump the affected section's version number, continue reading
older versions cleanly, and verify determinism with `gbaemu-dev reload`:

```sh
cargo run --release -p gbaemu-dev -- reload path/to/game.gba --random 1200
```

`gbaemu-dev reload` saves states mid-run, loads each into both freshly booted and actively
running consoles, checks that re-saving produces byte-identical output, and verifies that video,
audio, memory, and state hashes match the continuous run for every subsequent frame.

## Known limitations

- Savestates include battery save data inside `CART`; loading an older state reverts in-memory
  save RAM to that point (the standalone app backs up existing `.sav` files when they differ).
- Because `PICT` stores the uncompressed 240x160 RGBA framebuffer alongside RAM/VRAM, raw core
  states are roughly 550 KiB before any front-end compression.

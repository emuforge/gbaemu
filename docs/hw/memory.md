# Memory and DMA

The GBA connects the ARM7TDMI, four DMA channels, PPU, APU, and cartridge slot over a single
32-bit address space (`crates/gbaemu-core/src/memory.rs`, `io.rs`, `dma.rs`).

## Address map

| Region | Address range | Size | Bus width | Base 16-bit / 32-bit waitstates (N / S) | Notes |
|---|---|---:|---:|---|---|
| BIOS (`0x0`) | `0x0000_0000`..`0x0000_3FFF` | 16 KiB | 32-bit | 0 / 0 | Readable only when `PC < 0x4000`; otherwise returns `bios_prefetch` |
| EWRAM (`0x2`) | `0x0200_0000`..`0x0203_FFFF` | 256 KiB | 16-bit | 2 / 2 (16-bit), 5 / 5 (32-bit) | Mirrored across `0x02xx_xxxx`; configurable via `0x0400_0800` |
| IWRAM (`0x3`) | `0x0300_0000`..`0x0300_7FFF` | 32 KiB | 32-bit | 0 / 0 | Mirrored across `0x03xx_xxxx`; fast stack, IRQ vector `0x0300_7FFC`, and ARM code |
| I/O (`0x4`) | `0x0400_0000`..`0x0400_03FE` | 1 KiB | 16/32-bit | 0 / 0 | Hardware registers; undocumented `0x0400_0800` mirrored every 64 KiB |
| Palette RAM (`0x5`) | `0x0500_0000`..`0x0500_03FF` | 1 KiB | 16-bit | 0 / 0 (16-bit), 1 / 1 (32-bit) | 256 BG + 256 OBJ BGR555 entries; 8-bit writes duplicate the byte into both halves |
| VRAM (`0x6`) | `0x0600_0000`..`0x0601_7FFF` | 96 KiB | 16-bit | 0 / 0 (16-bit), 1 / 1 (32-bit) | 64 KiB + 32 KiB (upper 32 KiB mirrors at `+0x18000`); 8-bit BG writes duplicate, OBJ 8-bit writes ignored |
| OAM (`0x7`) | `0x0700_0000`..`0x0700_03FF` | 1 KiB | 32-bit | 0 / 0 | 128 sprite entries + 32 affine matrices; 8-bit writes are ignored |
| ROM WS0 (`0x8`..`0x9`) | `0x0800_0000`..`0x09FF_FFFF` | up to 32 MiB | 16-bit | `WAITCNT` WS0 (`N=4,3,2,8`; `S=2,1`) | GPIO registers intercept `0x0800_00C4..=0xC8` when present |
| ROM WS1 (`0xA`..`0xB`) | `0x0A00_0000`..`0x0BFF_FFFF` | up to 32 MiB | 16-bit | `WAITCNT` WS1 (`N=4,3,2,8`; `S=4,1`) | Wait State 1 mirror of cartridge ROM |
| ROM WS2 (`0xC`..`0xD`) | `0x0C00_0000`..`0x0DFF_FFFF` | up to 32 MiB | 16-bit | `WAITCNT` WS2 (`N=4,3,2,8`; `S=8,1`) | EEPROM serial interface intercepts top of WS2 (`0x0Dxx_xxxx`) |
| SRAM / Flash (`0xE`..`0xF`) | `0x0E00_0000`..`0x0E00_FFFF` | up to 64 KiB | 8-bit | `WAITCNT` SRAM (`4,3,2,8`) | Mirrored across `0x0Fxx_xxxx`; 16/32-bit reads duplicate the byte |

## Waitstates, prefetch buffer, VRAM stalls, and open bus

- **`WAITCNT` (`0x0400_0204`):** Configures non-sequential (`[4, 3, 2, 8]`) and sequential
  (`WS0: [2, 1]`, `WS1: [4, 1]`, `WS2: [8, 1]`) waitstates for ROM regions, SRAM waitstates, and
  bit 14 (Game Pak Prefetch Buffer enable).
- **Internal memory control (`0x0400_0800`):** Bits 27..24 adjust EWRAM waitstates (default 2
  wait cycles per 16-bit halfword).
- **8-halfword cartridge prefetch buffer:** When `WAITCNT` bit 14 is set and the CPU executes
  from ROM, internal cycles or non-ROM accesses allow the bus interface to speculatively prefetch
  upcoming sequential ROM halfwords, reducing subsequent instruction fetch waitstates (and
  incurring the GBA's hardware 1-cycle stall penalty when a non-ROM access collides with an
  active prefetch cycle).
- **VRAM contention:** Accessing Palette RAM, VRAM, or OAM during active scanline rendering can
  incur extra stall cycles modeled via `VRAM_STALL_LUT` in `memory.rs`.
- **Open bus:** Reading unmapped space (such as `0x01xx_xxxx` or write-only I/O registers) returns
  the last prefetched instruction word (with Thumb BIOS/IWRAM/EWRAM/OAM halfword duplication
  rules), or the last DMA bus latch if DMA ran more recently than the CPU read.

## DMA controller (DMA0..DMA3)

Four channels at `0x0400_00B0`..`0x0400_00DF`, prioritized strictly from `DMA0` (highest) to
`DMA3` (lowest):

| Channel | Register base | Max count | Source allowed | Special start mode |
|---|---|---:|---|---|
| DMA0 | `0x0400_00B0` | `0x4000` (14-bit) | Internal memory only (cannot read ROM) | Prohibited |
| DMA1 | `0x0400_00BC` | `0x4000` (14-bit) | Internal memory and ROM | Direct Sound FIFO A/B refill (fixed 4 words, 32-bit, fixed dest) |
| DMA2 | `0x0400_00C8` | `0x4000` (14-bit) | Internal memory and ROM | Direct Sound FIFO A/B refill (fixed 4 words, 32-bit, fixed dest) |
| DMA3 | `0x0400_00D4` | `0x10000` (16-bit) | Internal memory, ROM, SRAM, EEPROM | Video capture (scanlines `2..=161`) |

Start timings (`DMxCNT_H` bits 13..12): `0` immediate, `1` VBlank, `2` HBlank, `3` special.
Address control supports increment, decrement, fixed, and increment-and-reload (destination only).

### Step-by-step: Direct Sound FIFO refill via DMA1

1. Timer 0 overflows and clocks `FIFO_A` (`0x0400_00A0`), popping 1 signed 8-bit sample.
2. When `FIFO_A`'s buffered count drops to `<= 16` bytes (4 words), `audio.rs` requests a sound
   DMA refill on any channel configured in special mode targeting `0x0400_00A0` (normally DMA1).
3. `dma.rs` schedules `EventKind::Dma` after the 2-cycle DMA startup latency and sets
   `cpu_blocked = true`.
4. `process_events` executes 4 consecutive 32-bit transfers from `dma[1].next_source` to
   `0x0400_00A0`, advancing `next_source` by 16 bytes, charging ROM/WRAM waitstates, and leaving
   `next_dest` fixed at `FIFO_A`.
5. Once the 4 words complete, `dma.rs` raises `IRQ_DMA1` if enabled, clears `cpu_blocked`, and
   returns bus ownership to the ARM7TDMI.

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/memory.c`, `io.c`, `dma.c`) and GBATEK.
- **Known gaps:** Undocumented `0x0400_0800` bit 5 (disabling EWRAM to mirror IWRAM) is rarely
  used and only the EWRAM waitstate field is actively applied.

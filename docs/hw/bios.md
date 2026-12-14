# The BIOS

Every Game Boy Advance includes a 16 KiB internal BIOS ROM at `0x0000_0000`..`0x0000_3FFF`
containing reset code, the IRQ dispatcher, and software interrupt (`SWI`) routines. **gbaemu
never requires a Nintendo BIOS dump:** it ships mGBA's MPL-2.0 HLE BIOS stub ROM (`hle_bios.rs`)
paired with deterministic Rust SWI implementations (`bios.rs`).

## Boot state and protection

- **Direct boot:** `Gba::reset()` initializes the console straight to the post-BIOS state at
  `PC = 0x0800_0000` (cartridge entry point):
  - Stack pointers: `SP_sys = 0x0300_7F00`, `SP_irq = 0x0300_7FA0`, `SP_svc = 0x0300_7FE0`.
  - Registers: `CPSR = System` (ARM), `POSTFLG = 1`, `VCOUNT = 0x7E`, `SOUNDBIAS = 0x0200`,
    `RCNT = 0x8000`.
- **Read protection (`bios_prefetch`):** Real GBA hardware only allows reads from
  `0x0000_0000`..`0x0000_3FFF` while `PC` is inside the BIOS region. Reads executed from outside
  BIOS space return the last word fetched by the BIOS (`bios_prefetch`), which `memory.rs` tracks
  across boot, IRQ entry/exit, and SWI return (games check this latch as a timing/anti-copy test).

## Implemented SWI table

| SWI | Name | Implementation in `bios.rs` / `hle_bios.rs` |
|---|---|---|
| `0x00` | `SoftReset` | Executes stub ROM reset path (clears top of IWRAM, resets regs, branches to ROM or EWRAM per `0x0300_7FFA`) |
| `0x01` | `RegisterRamReset` | Selectively clears EWRAM, IWRAM, Palette, VRAM, OAM, SIO, Sound, and other I/O registers per `r0` bitmask |
| `0x02` | `Halt` | Halts CPU via stub ROM until an enabled IRQ arrives |
| `0x03` | `Stop` | Enters low-power stop mode (`gba.stop(cpu)`) |
| `0x04` | `IntrWait` | Stub ROM + HLE loop waiting for requested IRQ flags at `0x0300_7FF8` |
| `0x05` | `VBlankIntrWait` | Shorthand for `IntrWait(1, IRQ_VBLANK)` |
| `0x06`, `0x07` | `Div`, `DivArm` | Signed 32-bit division returning quotient, remainder, and `abs(quotient)` with hardware-matched cycle stall |
| `0x08` | `Sqrt` | Integer square root of unsigned 32-bit input |
| `0x09`, `0x0A` | `ArcTan`, `ArcTan2` | Fixed-point arctangent (`1.14` input -> `0x0000..0xFFFF` angle) matching BIOS polynomial approximation |
| `0x0B`, `0x0C` | `CpuSet`, `CpuFastSet` | 16/32-bit copy/fill and 8-word burst copy/fill |
| `0x0D` | `GetBiosChecksum` | Returns official GBA BIOS checksum `0xBAAE_187F` |
| `0x0E`, `0x0F` | `BgAffineSet`, `ObjAffineSet` | Computes 2x2 affine matrices (`PA..PD`) and displacement offsets using `libm` `sinf`/`cosf` for cross-platform determinism |
| `0x10` | `BitUnPack` | Unpacks 1/2/4/8-bit data to 1/2/4/8/16/32-bit with optional bias |
| `0x11`, `0x12` | `LZ77UnCompWram`, `LZ77UnCompVram` | LZ77 decompression (8-bit WRAM writes or 16-bit VRAM-safe writes) |
| `0x13` | `HuffUnComp` | 4-bit and 8-bit Huffman tree decompression |
| `0x14`, `0x15` | `RLUnCompWram`, `RLUnCompVram` | Run-length decompression (8-bit WRAM or 16-bit VRAM-safe) |
| `0x16`..`0x18` | `Diff8bitUnFilter*`, `Diff16bitUnFilter` | Delta-encoded 8-bit and 16-bit unfiltering |
| `0x19` | `SoundBias` | Ramps `SOUNDBIAS` level toward `0x000` or `0x200` |
| `0x1F` | `MidiKey2Freq` | Computes sample playback frequency from MIDI key and pitch bend via `libm::exp2f` |
| `0x2A` | `SoundDriverGetJumpList` | Returns HLE stub jump table address |
| `0xF0`, `0xFA` | Internal HLE hooks | `0xF0` exposes `bios_stall` to `hle_bios.rs` delay loop; `0xFA` AGBPrint no-op |

### Step-by-step: executing an HLE SWI with accurate cycle timing

1. Game code executes `SWI #n` (Thumb 8-bit immediate or ARM bits 23..16).
2. `memory.rs` dispatches into `bios::swi16`.
3. For compute SWIs (such as `Div` or `LZ77UnCompVram`), `bios.rs` performs the operation,
   computes the equivalent hardware cycle count into `gba.bios_stall`, and invokes the stub ROM
   stall wrapper (`hle_bios.rs`), which reads `bios_stall` via `SWI 0xF0` and loops down to zero
   so timers, audio, and PPU advance by the expected cycles.
4. On return, `bios_prefetch` is updated to the BIOS return instruction word so subsequent
   out-of-BIOS reads see the expected protected value.

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/bios.c`, `hle-bios.s`, `hle-bios.c`, MPL-2.0) and
  GBATEK. Transcendental functions use `libm` so results are bit-identical across operating
  systems and C libraries.
- **Known gaps:** MusicPlayer2000 low-level sound driver SWIs (`0x1A`..`0x29` outside
  `SoundDriverGetJumpList`) and undocumented BIOS internals outside mGBA's HLE BIOS stub are not
  implemented.

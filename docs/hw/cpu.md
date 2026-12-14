# The processor

The Game Boy Advance uses a 32-bit **ARM7TDMI** (ARMv4T architecture) clocked at
`16,777,216 Hz`. In gbaemu this CPU lives in the shared safe-Rust `forge-arm7tdmi` crate in
`emuforge/forge`, generic over an `ArmBus` trait implemented by `GbaState` so fetch, decode, and
execute run without dynamic dispatch.

## Execution states and instruction sets

- **ARM state (`CPSR.T = 0`):** 32-bit instructions, 4-byte aligned. Every instruction executes
  conditionally against `CPSR` flags (`N`, `Z`, `C`, `V`). Supports barrel-shifted ALU operands,
  32x32 and 64-bit multiply / multiply-accumulate (`MUL`, `MLA`, `UMULL`, `UMLAL`, `SMULL`,
  `SMLAL`) with data-dependent Booth multiplier wait cycles, single/halfword/signed loads and
  stores (`LDR`/`STR`/`LDRH`/`LDRSB`/`LDRSH`), block transfers (`LDM`/`STM`), atomic swap
  (`SWP`/`SWPB`), status transfers (`MRS`/`MSR`), branch-and-exchange (`BX`), and software
  interrupts (`SWI`).
- **Thumb state (`CPSR.T = 1`):** 16-bit instructions, 2-byte aligned. Compact instruction encoding
  suited to the GBA's 16-bit cartridge and EWRAM buses. Entered and exited via `BX` (bit 0 of the
  target address selects Thumb) or exception entry/return.

## Registers, banking, and pipeline

- **General registers:** `r0`..`r15` (`r13 = SP`, `r14 = LR`, `r15 = PC`), `CPSR`, and per-mode
  `SPSR`.
- **Six privilege modes:** `User`/`System` (shared bank), `FIQ` (banks `r8`..`r14` and `SPSR`),
  `IRQ`, `Supervisor` (`SVC`), `Abort`, and `Undefined` (each banks `r13`, `r14`, and `SPSR`).
- **3-stage pipeline:** fetch, decode, execute. Reading `r15` during execution returns `PC + 8`
  in ARM state and `PC + 4` in Thumb state. Branches, exceptions, and writes to `r15` flush and
  refill the 2-slot prefetch queue (`prefetch[0..2]`).

## Exception vectors and IRQ walkthrough

Hardware vectors reside in the 16 KiB BIOS region (`0x0000_0000`..`0x0000_001C`):

| Vector | Exception | Mode entered |
|---|---|---|
| `0x0000_0000` | Reset | Supervisor |
| `0x0000_0004` | Undefined instruction | Undefined |
| `0x0000_0008` | Software Interrupt (`SWI`) | Supervisor |
| `0x0000_000C` | Prefetch Abort | Abort |
| `0x0000_0010` | Data Abort | Abort |
| `0x0000_0018` | IRQ | IRQ |
| `0x0000_001C` | FIQ | FIQ |

### Step-by-step: hardware IRQ delivery

1. A peripheral (such as PPU VBlank, Timer overflow, DMA completion, or keypad match) sets its
   bit in `IF` (`0x0400_0202`).
2. `memory.rs` checks `IME` (`0x0400_0208`) and `(IE & IF) != 0`. If enabled, it schedules
   `EventKind::Irq` `GBA_IRQ_DELAY` (`7`) master cycles later.
3. When `EventKind::Irq` fires, if `CPSR.I == 0` (IRQs unmasked), the CPU leaves `HALT` if
   halted, saves `CPSR` to `SPSR_irq`, sets `LR_irq = PC + 4`, switches to IRQ mode in ARM state
   with `CPSR.I = 1`, and branches to `0x0000_0018`.
4. The built-in HLE BIOS stub at `0x0000_0018` saves `{r0-r3, r12, lr}`, loads the game's
   handler pointer from `0x0300_7FFC` (mirrored IWRAM), calls it, and on return restores
   registers and executes `SUBS pc, lr, #4`.

## Waitstates, overclock, and wait-loop fast-forwarding

- Every instruction fetch and data access charges region waitstates from `WAITCNT`
  (`0x0400_0204`) and internal memory control (`0x0400_0800`), interacting with the 8-halfword
  cartridge prefetch buffer ([Memory and DMA](memory.md)).
- The optional `speed` extra scales only the rate at which CPU instruction cycles count toward
  master timing (`100%` to `400%` via `set_cpu_overclock_percent`), keeping PPU scanlines, DMA,
  timers, and audio locked at exact stock `16,777,216 Hz`.
- At stock speed (`100%`), `memory.rs` detects side-effect-free polling loops and skips whole
  iterations strictly before `cpu.next_event` with zero observable difference
  ([Performance](../performance.md)).

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/arm/arm.c`, `isa-arm.c`, `isa-thumb.c`) and verified against
  SingleStepTests' ARM7TDMI instruction suite and GBATEK.
- **Known gaps:** Coprocessor instructions (CP0..CP15) are not used on the GBA and raise
  undefined/no-op behavior matching ARM7TDMI without external coprocessors.

# The processor

The Game Boy Advance uses a 32-bit **ARM7TDMI** (ARMv4T architecture) clocked at
`16,777,216 Hz`. In gbaemu this CPU lives in the shared `forge-arm7tdmi` crate so other
emuforge emulators can reuse it.

## Execution states

- **ARM state** (32-bit instructions, 4-byte aligned): conditional execution on every
  instruction, barrel shifter on ALU operands, multiply / multiply-accumulate, single and
  multiple load/store (`LDR`/`STR`/`LDM`/`STM`), `SWP`, `MRS`/`MSR`, `BX`, and `SWI`.
- **Thumb state** (16-bit instructions, 2-byte aligned): compact subset suited to the GBA's
  16-bit cartridge and EWRAM buses; entered and left via `BX` (bit 0 of the target address)
  or exceptions.

## Registers and privilege modes

Sixteen 32-bit general registers (`r0`–`r15`, where `r13` is `SP`, `r14` is `LR`, and `r15`
is `PC`), `CPSR`, and per-mode banked registers across six privilege modes (`User`/`System`,
`FIQ`, `IRQ`, `Supervisor`, `Abort`, `Undefined`). Each exception mode has its own `SP`,
`LR`, and `SPSR` (`FIQ` also banks `r8`–`r12`).

Because of the 3-stage pipeline (fetch, decode, execute), reading `r15` during an
instruction sees `PC + 8` in ARM mode and `PC + 4` in Thumb mode.

## Waitstates and cartridge prefetch

Memory access timing is governed by `WAITCNT` (`0x0400_0204`) and the undocumented internal
memory control register (`0x0400_0800`):

- **IWRAM (32-bit bus)**: 1 cycle for 8/16/32-bit accesses.
- **EWRAM (16-bit bus)**: 3 cycles for 8/16-bit, 6 cycles for 32-bit (configurable via
  `0x0400_0800`).
- **ROM wait states 0–2 (16-bit bus)**: independent non-sequential (`N`) and sequential
  (`S`) timings per region, plus an 8-halfword **prefetch buffer** (`WAITCNT` bit 14) that
  fetches upcoming cartridge halfwords while the CPU performs internal or non-ROM bus
  cycles.

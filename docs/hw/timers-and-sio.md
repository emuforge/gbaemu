# Timers, input, and serial

Hardware timers, keypad input, and Serial I/O (`crates/gbaemu-core/src/timer.rs`, `memory.rs`,
`sio.rs`).

## Hardware timers (TM0..TM3)

Four 16-bit up-counting timers live at `0x0400_0100`..`0x0400_010E`:

| Timer | Counter / Reload (`LO`) | Control (`HI`) | Special roles |
|---|---|---|---|
| Timer 0 | `0x0400_0100` | `0x0400_0102` | Cannot cascade; clocks Direct Sound FIFO A and/or B on overflow |
| Timer 1 | `0x0400_0104` | `0x0400_0106` | Can cascade from TM0; clocks Direct Sound FIFO A and/or B on overflow |
| Timer 2 | `0x0400_0108` | `0x0400_010A` | Can cascade from TM1 |
| Timer 3 | `0x0400_010C` | `0x0400_010E` | Can cascade from TM2 |

- **Prescaler (`TMxCNT_H` bits 1..0):** `0` = 1 cycle (`16.78 MHz`), `1` = 64 cycles
  (`262,144 Hz`), `2` = 256 cycles (`65,536 Hz`), `3` = 1,024 cycles (`16,384 Hz`).
- **Cascade / Count-up (`TMxCNT_H` bit 2):** Increments by 1 each time timer `x - 1` overflows
  instead of ticking from the prescaler.
- **Lazy scheduling:** Non-cascaded enabled timers schedule `EventKind::Timer0`..`Timer3` at the
  exact aligned cycle of their next `0xFFFF -> reload` overflow. Reads of `TMxCNT_LO` compute the
  up-to-date counter from `current_time - last_event` without ticking every cycle.

### Step-by-step: cascaded 32-bit timer overflow

1. Timer 0 runs at prescaler `1` and reaches `0x10000`, firing `EventKind::Timer0`.
2. `timer.rs` reloads `TM0CNT_LO` from `timers[0].reload`, raises `IRQ_TIMER0` if bit 6 is set,
   and notifies `audio.rs` if FIFO A or B selects Timer 0.
3. Because Timer 1 has `count_up` (bit 2) and `enable` (bit 7) set, `timer.rs` increments
   `TM1CNT_LO` by 1 directly.
4. If `TM1CNT_LO` wraps to `0x10000`, Timer 1 reloads from `timers[1].reload`, raises
   `IRQ_TIMER1` if enabled, notifies `audio.rs` if selected, and propagates to Timer 2 if cascaded.

## Keypad input

| Offset | Register | Purpose |
|---|---|---|
| `0x0400_0130` | `KEYINPUT` | Active-low 10-bit button state (`0` = pressed, `1` = released): bits 0..9 = A, B, Select, Start, Right, Left, Up, Down, R, L |
| `0x0400_0132` | `KEYCNT` | Bits 0..9 select watched keys; bit 14 enables `IRQ_KEYPAD`; bit 15 selects OR (`0`, any watched key) vs AND (`1`, all watched keys) |

Keypad IRQs can also wake the CPU from `STOP` or `HALT`.

## Serial I/O (SIO)

| Offset | Register | Purpose |
|---|---|---|
| `0x0400_0120`..`0x0400_0126` | `SIODATA32` / `SIOMULTI0..3` | 32-bit normal data or 4-player multiplayer receive buffers |
| `0x0400_0128` | `SIOCNT` | Mode bits 13..12, clock/baud select, start/busy flag, IRQ enable |
| `0x0400_012A` | `SIODATA8` / `SIOMLT_SEND` | 8-bit normal / UART data or multiplayer transmit buffer |
| `0x0400_0134` | `RCNT` | Mode bits 15..14 (GPIO / JOY Bus selection) and raw pin states (initialized to `0x8000`) |
| `0x0400_0140`..`0x0400_0158` | `JOYCNT`, `JOY_RECV`, `JOY_TRANS`, `JOYSTAT` | JOY Bus registers |

`Sio::switch_mode` decodes `((rcnt & 0xC000) | (siocnt & 0x3000)) >> 12` into `Normal8`,
`Normal32`, `Multi`, `Uart`, `Gpio`, or `Joybus`. For single-console transfers, `sio.rs`
schedules `EventKind::Sio` (using baud timings `[31_976, 8_378, 5_750, 3_140]` cycles for
multiplayer), clears the start bit on completion, fills receive registers with disconnected values
(`0xFFFF`), and raises `IRQ_SIO` if enabled.

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/timer.c`, `src/gba/sio.c`, `src/gba/io.c`) and GBATEK.
- **Known gaps:** Multi-console link cable lockstep (Normal/Multi/UART), GameCube JOY Bus link,
  Game Boy Player SIO handshake, and e-Reader serial transfers are not implemented yet.

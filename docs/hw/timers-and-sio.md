# Timers, input, and serial

## Hardware timers (TM0–TM3)

Four 16-bit up-counting timers (`0x0400_0100`–`0x0400_010E`), each with a reload latch
(`TMxCNT_L`) and control register (`TMxCNT_H`):

- Prescaler dividers: `1`, `64`, `256`, or `1,024` master cycles per tick.
- **Cascade (count-up) mode** (TM1–TM3): increments whenever the previous timer overflows
  instead of from the prescaler.
- On overflow (`0xFFFF → reload`): optionally raises `IRQ_TIMER0`–`IRQ_TIMER3`, ticks the
  next cascaded timer, and (for TM0/TM1) clocks Direct Sound FIFO A and/or B.

## Keypad input

Ten active-low buttons (`A`, `B`, `Select`, `Start`, `Right`, `Left`, `Up`, `Down`, `R`,
`L`) are read through `KEYINPUT` (`0x0400_0130`). `KEYCNT` (`0x0400_0132`) configures
optional keypad interrupts in either OR mode (any selected key pressed) or AND mode (all
selected keys pressed).

## Serial I/O (SIO)

The GBA supports Normal (8/32-bit), Multiplayer, UART, General-Purpose, and JOY Bus modes
via `SIOCNT` (`0x0400_0128`) and `RCNT` (`0x0400_0134`). In gbaemu, single-console
transfers complete locally and raise `IRQ_SIO` when enabled; multi-console link cable and
e-Reader transfers are not yet implemented.

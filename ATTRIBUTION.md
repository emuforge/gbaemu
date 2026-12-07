# Attribution

gbaemu is a port, and so a derived work, of the project below. Its authors did the
research that this emulator rests on. They have no part in gbaemu: please report
its problems here, and not to them.

## The base

- **Project:** [mGBA](https://github.com/mgba-emu/mgba)
- **Authors:** Jeffrey Pfau, with the contributors its history names (including taizou for `src/gba/cart/vfame.c`)
- **License:** Mozilla Public License Version 2.0 (`LICENSE` and every ported file's header, read at the commit below; none carries Exhibit B, "Incompatible With Secondary Licenses"). That is the same license as gbaemu (`COPYING`).
- **Commit:** `c0cc8c24d12c43e1a5b36ff1aee52de10ba0dcc0` (2026-12-06)
- **What is ported:**
  - In `forge-arm7tdmi` (in `emuforge/forge`): from `src/arm/`, the ARM7TDMI CPU (`arm.c`, `isa-arm.c`, `isa-thumb.c`, and `include/mgba/internal/arm/*`).
  - In `gbaemu-core`: from `src/gba/` and `src/gb/audio.c`, the event scheduler (`src/core/timing.c`), memory bus and waitstates (`memory.c`, `io.c`), machine and interrupts (`gba.c`), DMA (`dma.c`), timers (`timer.c`), PPU and software renderer (`video.c`, `renderers/video-software.c`, `renderers/software-bg.c`, `renderers/software-mode0.c`, `renderers/software-obj.c`, `renderers/common.c`), sound (`audio.c` and the four PSG channels from `src/gb/audio.c`), high-level BIOS and stub ROM (`bios.c`, `hle-bios.s`, `hle-bios.c`), save memory (`savedata.c`), cartridge GPIO (`cart/gpio.c`: RTC, rumble, solar sensor, gyro/tilt), and serial stub (`sio.c`).
  Each ported file says which of mGBA's files it is derived from and keeps its MPL-2.0 notice.
- **What is not ported:** mGBA's Game Boy / Game Boy Color core (except the four DMG PSG channels shared by the GBA's APU), its OpenGL renderer, debugger, GDB stub, cheats, scripting, rewind (forge has rewind), front ends, e-Reader, and multiplayer link lockstep.

mGBA's license notice, kept on derived files:

```
This Source Code Form is subject to the terms of the Mozilla Public
License, v. 2.0. If a copy of the MPL was not distributed with this
file, You can obtain one at http://mozilla.org/MPL/2.0/.
```

## Others

| What | By | License | Used for |
|---|---|---|---|
| [SingleStepTests' ARM7TDMI set](https://github.com/SingleStepTests/ARM7TDMI) | the SingleStepTests project | MIT | CPU instruction tests, read from outside this repository |
| [gba-tests](https://github.com/jsmolka/gba-tests) | Jakub Smolka | MIT | GBA hardware test programs, run from outside this repository |
| [mGBA Suite](https://github.com/mgba-emu/suite) | Jeffrey Pfau | MPL-2.0 | GBA hardware test programs, run from outside this repository |
| [GBATEK](https://problemkaputt.de/gbatek.htm) | Martin Korth | facts only | hardware reference for documentation |

This software is based in part on the work of the Independent JPEG Group (through the
`jpeg-encoder` crate, which writes screenshots).

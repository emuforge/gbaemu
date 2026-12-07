# Features

gbaemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the Game Boy Advance's hardware. **State** is
*done*, *planned*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, and libretro (`apps/gbaemu-libretro`) | done |
| A game from its file on the command line, and the base's options | done |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | done |
| Window and fullscreen, aspect ratio, integer scaling, VSync, frame rate on screen, screenshots | done |
| Sound and volume | done |
| Gamepads on every port, plugged in at any time, and the keyboard | done |
| Standard button mapping, with every control able to be mapped again | done |
| The console's own saves (SRAM, EEPROM, Flash 64K/128K) | done |
| Ten savestate slots for each game, with pictures, and starting from a state | done |
| Settings kept between runs, and changed while a game runs | done |
| Rewind and fast forward, from forge | done |
| Rumble (for cartridges with a rumble motor on GPIO) | done |
| 3D picture options, widescreen, disc speed, CPU choice, host performance | not for this console |

## The console's hardware

| Hardware | State |
|---|---|
| ROM files (`.gba`, inside `.zip`) | done |
| ARM7TDMI CPU (`forge-arm7tdmi`) | done |
| Built-in HLE BIOS (no BIOS dump required) | done |
| PPU: modes 0–5, sprites (normal and affine), windows, blending, mosaic | done |
| APU: 4 DMG PSG channels + 2 DMA sound FIFOs | done |
| DMA channels 0–3 (immediate, VBlank, HBlank, sound FIFO, video capture) | done |
| Timers 0–3 (prescalers, cascade, interrupts, audio FIFO clocking) | done |
| Save types: SRAM/FRAM, EEPROM (512 B / 8 KB), Flash (64 KB / 128 KB) | done |
| Cartridge GPIO: RTC, rumble, solar sensor, tilt, gyro | done |
| Serial I/O (multiplayer link, JOY Bus, Game Boy Player) | planned |
| e-Reader | planned |

## Extras

Everything else is an
[extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
an optional crate that plugs in. There are none yet. Playing back movies to test
the core is the lab's work.

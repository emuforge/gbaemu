# Game Boy Advance games

gbaemu plays Game Boy Advance games from `.gba` files (including inside `.zip` archives)
without needing a BIOS dump. [Status](status.md) says what works and
[Performance](performance.md) covers how the core is optimized in safe Rust without trading
accuracy.

## Where it comes from

gbaemu is a Rust port of [mGBA](https://github.com/mgba-emu/mgba) (MPL-2.0) by Jeffrey Pfau
and its contributors, with gratitude for their hardware research and high-level BIOS.
[The credits](../ATTRIBUTION.md) name the exact commit and every ported part.

## What we added

- A reusable safe-Rust ARM7TDMI core in `forge-arm7tdmi`, shared across emuforge emulators.
- Bit-exact safe-Rust optimizations (generic wait-loop fast-forwarding, L1i-sized ARM/Thumb
  loops, and tile-at-a-time PPU rendering).
- Integration with forge's standalone app, menu, savestates, libretro adapter, and
  compatibility lab.

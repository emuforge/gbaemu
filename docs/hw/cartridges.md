# Cartridges and saves

## ROM layout

GBA cartridges map up to `32 MiB` of 16-bit ROM into Wait State 0 (`0x0800_0000`), Wait
State 1 (`0x0A00_0000`), and Wait State 2 (`0x0C00_0000`). Power-of-two ROMs wrap within
their size; `1 MiB` cartridges (such as Classic NES Series titles) mirror four times to
`4 MiB`. Reads past the end of ROM return the open-bus halfword `(address >> 1) & 0xFFFF`.

## Save memory

Save type is auto-detected from standard Nintendo SDK ID strings in the ROM (or on first
access when no string is present):

- **SRAM / FRAM**: 32 KiB (or 64 KiB) byte-addressed at `0x0E00_0000` (`SRAM_V` /
  `SRAM_F_V`).
- **Flash**: 64 KiB (`FLASH_V` / `FLASH512_V`, Macronix/Panasonic IDs) or 128 KiB
  (`FLASH1M_V`, Sanyo 2-bank switching via command `0xB0`) at `0x0E00_0000`, with sector
  erase, chip erase, and byte program commands.
- **EEPROM**: 512 B (6-bit address) or 8 KiB (14-bit address) serial bitstream accessed via
  DMA3 at `0x0D00_0000`–`0x0DFF_FFFF` (`EEPROM_V`).

## Cartridge GPIO and sensors

Cartridges with GPIO expose data, direction, and control registers at ROM offsets
`0x0000C4`, `0x0000C6`, and `0x0000C8`:

- **S-3511A RTC**: real-time clock (detected via `SIIRTC_V`, e.g. Pokémon Ruby/Sapphire/Emerald).
- **Rumble motor**: GPIO bit 3 (e.g. *Drill Dozer*, *WarioWare: Twisted!*), integrated per
  frame into forge-app's gamepad rumble output.
- **Solar sensor, gyro, and tilt**: GPIO/SRAM-mapped sensor registers for carts that use them.

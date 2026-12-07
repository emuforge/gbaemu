# Memory and DMA

## Address map

| Region | Address range | Size | Bus | Notes |
|---|---|---:|---:|---|
| BIOS | `0x0000_0000`–`0x0000_3FFF` | 16 KiB | 32-bit | Readable only while executing from BIOS; otherwise returns last BIOS prefetch |
| EWRAM | `0x0200_0000`–`0x0203_FFFF` | 256 KiB | 16-bit | Mirrored across `0x02xx_xxxx` |
| IWRAM | `0x0300_0000`–`0x0300_7FFF` | 32 KiB | 32-bit | Mirrored across `0x03xx_xxxx`; fast stack and ARM routines |
| I/O | `0x0400_0000`–`0x0400_03FE` | 1 KiB | 16/32-bit | Hardware registers; `0x0400_0800` mirrored every 64 KiB |
| Palette RAM | `0x0500_0000`–`0x0500_03FF` | 1 KiB | 16-bit | 256 BG + 256 OBJ BGR555 colors; 8-bit writes duplicate the byte |
| VRAM | `0x0600_0000`–`0x0601_7FFF` | 96 KiB | 16-bit | 64 KiB + 32 KiB (upper 32 KiB mirrored at `+0x18000`); 8-bit BG writes duplicate |
| OAM | `0x0700_0000`–`0x0700_03FF` | 1 KiB | 32-bit | 128 sprite attribute entries + 32 affine matrices; 8-bit writes ignored |
| ROM WS0–WS2 | `0x0800_0000`–`0x0DFF_FFFF` | up to 32 MiB | 16-bit | Three waitstate mirrors; EEPROM mapped at top of WS2 (`0x0Dxx_xxxx`) |
| SRAM / Flash | `0x0E00_0000`–`0x0E00_FFFF` | up to 64 KiB | 8-bit | Mirrored at `0x0Fxx_xxxx`; 16/32-bit reads duplicate the byte |

Unmapped addresses return **open bus** (the last prefetched instruction word, or the last
DMA transfer value if a DMA ran more recently than the CPU read).

## DMA channels (DMA0–DMA3)

Four channels with fixed priority (`DMA0` highest, `DMA3` lowest) halt the CPU while active:

- **DMA0**: internal memory only (cannot read ROM).
- **DMA1 / DMA2**: general transfers plus **Direct Sound FIFO** refill (`special` start
  mode, 4-word bursts triggered by Timer 0 or Timer 1).
- **DMA3**: general transfers, ROM/EEPROM access, and **video capture** (`special` mode on
  scanlines 2–161).

Start timings supported: immediate, VBlank, HBlank, and special (FIFO / video capture).
Address control supports increment, decrement, fixed, and increment-and-reload (destination
only).

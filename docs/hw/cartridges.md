# Cartridges and saves

GBA cartridges contain up to 32 MiB of 16-bit ROM, an optional save chip (SRAM/FRAM, Flash, or
EEPROM), and optional GPIO peripherals (`crates/gbaemu-core/src/savedata.rs`, `gpio.rs`,
`memory.rs`).

## ROM layout and header

- ROM is mapped simultaneously into three waitstate regions: WS0 (`0x0800_0000`), WS1
  (`0x0A00_0000`), and WS2 (`0x0C00_0000`).
- Power-of-two ROMs wrap within their size; 1 MiB ROMs (such as Classic NES Series cartridges)
  mirror four times to 4 MiB.
- Reads past the mapped ROM return the open-bus halfword `(address >> 1) & 0xFFFF`.
- Standard cartridge header fields used by `gbaemu-libretro` / `forge-c` identification: title
  (`0xA0..0xAC`), 4-byte game code (`0xAC..0xB0`, with byte `0xAF` indicating region `J`/`E`/
  `P`/`D`/`F`/`I`/`S`), and revision (`0xBC`).

## Save memory types and autodetection

`Savedata::detect_from_rom` scans 4-byte-aligned Nintendo SDK strings at ROM load time, with
runtime fallback (`SaveType::Autodetect`) on first save-region access:

| Save type | SDK string(s) | Capacity | Bus location | Protocol |
|---|---|---|---|---|
| SRAM / FRAM | `SRAM_V`, `SRAM_F_V` | 32 KiB (or 16 KiB `Sram512`) | `0x0E00_0000`..`0x0E00_FFFF` | Direct 8-bit byte reads/writes |
| Flash 512K | `FLASH_V`, `FLASH512_V` | 64 KiB | `0x0E00_0000`..`0x0E00_FFFF` | 3-step command sequence (`0x5555=0xAA`, `0x2AAA=0x55`, cmd): chip ID, 4 KiB sector erase, chip erase, byte program |
| Flash 1M | `FLASH1M_V` | 128 KiB (2 x 64 KiB banks) | `0x0E00_0000`..`0x0E00_FFFF` | Same as Flash 512K plus command `0xB0` bank switch (`flash_bank` 0 or 1); Sanyo ID |
| EEPROM | `EEPROM_V` | 512 B (6-bit addr) or 8 KiB (14-bit addr) | `0x0D00_0000`..`0x0DFF_FFFF` | Serial bitstream over DMA3; starts as 512 B and upgrades to 8 KiB if a 14-bit address command arrives |

Flash sector erases schedule `EventKind::SaveDust` to simulate settling latency before returning
to raw read mode.

### Step-by-step: EEPROM 64-bit read via DMA3

1. The game configures DMA3 to write a bitstream (2-bit opcode `11`, 6-bit or 14-bit block
   address, trailing `0` bit) to `0x0D00_0000`, 16 bits per serial bit (LSB used).
2. `savedata.rs` shifts in the address bits, auto-detects 512 B vs 8 KiB EEPROM width from the
   transfer length (`9` vs `17` halfwords), and arms `read_bits_remaining = 68` (4 dummy bits +
   64 data bits).
3. The game then triggers a 68-halfword DMA3 read from `0x0D00_0000` into WRAM; each halfword
   returns the next serial bit in bit 0 (MSB-first across the 8-byte block).

## Cartridge GPIO and sensors

Cartridges with GPIO expose three 16-bit registers inside ROM0 space:

| ROM offset | Register | Purpose |
|---|---|---|
| `0x0000C4` | `GPIO_REG_DATA` | 4-bit I/O pin state (`bits 0..3`) |
| `0x0000C6` | `GPIO_REG_DIRECTION` | Pin direction mask (`0` = input, `1` = output) |
| `0x0000C8` | `GPIO_REG_CONTROL` | `0` = write-only (reads return ROM), `1` = read/write GPIO registers |

Supported cartridge hardware devices (`gpio.rs`):

- **S-3511A Real-Time Clock (`HW_RTC`):** Auto-detected via `SIIRTC_V` (or overridden via the
  **Real-Time Clock** setting: `Auto`, `Force On`, `Off`). Serial 3-wire protocol over GPIO pins
  0..2 (SCK, SIO, CS) providing BCD year/month/day/weekday/hour/minute/second.
- **Rumble motor (`HW_RUMBLE`):** Controlled via GPIO bit 3 (or overridden via **Game Boy Player
  Rumble**: `Auto`, `On`, `Off`). Duty cycle is integrated per frame into `Gba::rumble()`
  (`0.0..=1.0`) for gamepad haptics.
- **Solar sensor (`HW_LIGHT_SENSOR`):** 3-pin counter protocol controlled by the **Solar Sensor**
  setting (`0` dark to `10` full sunlight, e.g. *Boktai*).
- **Gyroscope and Tilt (`HW_GYRO`, `HW_TILT`):** Register models present in `gpio.rs` (SRAM-mapped
  `0x0E00_8200..0x8500` for tilt; GPIO serial ADC for gyro).

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/savedata.c`, `src/gba/cart/gpio.c`) and GBATEK.
- **Known gaps:** Unlicensed custom bank-switching mappers (such as VFame) are not implemented;
  gyro and tilt sensors are modeled in `gpio.rs` but not yet bound to host motion/stick controls
  in `apps/gbaemu`; no manual save-type override menu option exists yet.

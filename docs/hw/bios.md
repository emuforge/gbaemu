# The BIOS

Every Game Boy Advance contains a 16 KiB internal BIOS ROM at `0x0000_0000`–`0x0000_3FFF`
that handles reset, hardware IRQ dispatch, and software interrupts (`SWI`).

## High-level BIOS replacement

gbaemu runs games without any dump of Nintendo's BIOS by porting mGBA's MPL-2.0 HLE BIOS
stub ROM (`hle_bios.rs`) and SWI implementations (`bios.rs`):

- **Exception & IRQ vectors**: the minimal stub ROM jumps to the game's IRQ handler at
  `0x0300_7FFC` and restores registers cleanly on return, maintaining the BIOS open-bus
  prefetch value (`bios_prefetch`) for games that read `0x0000_0000`–`0x0000_3FFF` from
  outside BIOS space.
- **Power management**: `SoftReset` (`0x00`), `RegisterRamReset` (`0x01`), `Halt` (`0x02`),
  `Stop` (`0x03`), `IntrWait` (`0x04`), and `VBlankIntrWait` (`0x05`).
- **Math**: `Div` (`0x06`), `DivArm` (`0x07`), `Sqrt` (`0x08`), `ArcTan` (`0x09`),
  `ArcTan2` (`0x0A`), `BgAffineSet` (`0x0E`), `ObjAffineSet` (`0x0F`), and
  `MidiKey2Freq` (`0x1F`).
- **Memory & decompression**: `CpuSet` (`0x0B`), `CpuFastSet` (`0x0C`), `GetBiosChecksum`
  (`0x0D`), `BitUnPack` (`0x10`), `LZ77UnCompWram` / `Vram` (`0x11` / `0x12`),
  `HuffUnComp` (`0x13`), `RLUnCompWram` / `Vram` (`0x14` / `0x15`), and
  `Diff8bitUnFilter` / `Diff16bitUnFilter` (`0x16`–`0x18`).
- **Sound**: `SoundBias` (`0x19`) and MusicPlayer2000 driver stubs (`0x1A`–`0x2A`).

Games boot straight to `0x0800_0000` with the post-BIOS register and I/O state (`POSTFLG = 1`,
`VCOUNT = 0x7E`, `SOUNDBIAS = 0x0200`, stack pointers initialized for IRQ, Supervisor, and
System modes).

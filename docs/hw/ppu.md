# The picture

The GBA PPU drives a `240 × 160` 15-bit BGR555 LCD (`32,768` colors) rendered scanline by
scanline.

## Scanline and frame timing

- Each scanline lasts `1,232` master cycles: `960` cycles of **HDraw** followed by `272`
  cycles of **HBlank** (`DISPSTAT` bit 1).
- Lines `0`–`159` are visible; lines `160`–`227` are **VBlank** (`DISPSTAT` bit 0).
- `VCOUNT` (`0x0400_0006`) reports the current line (`0`–`227`) and can raise VBlank,
  HBlank, and VCount-match IRQs according to `DISPSTAT`.
- When forced blank (`DISPCNT` bit 7) is set, the scanline outputs solid white (`#FFFFFF`).

## Background modes

| Mode | BG0 | BG1 | BG2 | BG3 |
|---|---|---|---|---|
| 0 | Text (4/8bpp) | Text (4/8bpp) | Text (4/8bpp) | Text (4/8bpp) |
| 1 | Text (4/8bpp) | Text (4/8bpp) | Affine (8bpp) | — |
| 2 | — | — | Affine (8bpp) | Affine (8bpp) |
| 3 | — | — | 240×160 15-bit bitmap | — |
| 4 | — | — | 240×160 8-bit paletted (2 pages) | — |
| 5 | — | — | 160×128 15-bit bitmap (2 pages) | — |

Text backgrounds support 256×256, 512×256, 256×512, and 512×512 tilemaps with per-tile
horizontal/vertical flips and 16-color palette banks (4bpp) or a single 256-color palette
(8bpp). Affine backgrounds step `(sx, sy)` by `(dmx, dmy)` each scanline and reload from
`(refx, refy)` at VBlank or register write.

## Sprites (OAM)

Up to 128 sprites (`8×8` through `64×64`), 1D or 2D tile mapping, 4bpp or 8bpp, regular
(flip) or affine (32 shared `PA`–`PD` matrices, optional double-size bounds), with a
per-scanline cycle budget (`1,210` cycles normally, `954` with HBlank-free OAM). In bitmap
modes 3–5, only OBJ tile indices `512`–`1023` are available.

## Windows, blending, and mosaic

- **Windows**: `WIN0`, `WIN1`, `OBJWIN` (from OBJ-window mode sprites), and `WINOUT` mask
  each BG/OBJ layer and color effects independently per pixel.
- **Color effects** (`BLDCNT`, `BLDALPHA`, `BLDY`): alpha blending between first and second
  targets (plus semi-transparent sprites), brightness increase, and brightness decrease.
- **Mosaic** (`MOSAIC`): independent horizontal and vertical pixel block sizes for enabled
  BGs and sprites.

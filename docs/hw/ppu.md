# The picture

The GBA PPU (`crates/gbaemu-core/src/video.rs`) drives a `240 x 160` 15-bit BGR555 LCD
(`32,768` colors) rendered scanline by scanline into a 32-bit RGBA8888 framebuffer.

## Scanline and frame timing

- **Horizontal timing (`1,232` master cycles per line):**
  - **HDraw (`VIDEO_HDRAW_LENGTH = 1,008` cycles):** 240 visible pixels take 960 cycles (4 cycles
    per dot), followed by 48 cycles before hardware asserts the HBlank flag (`DISPSTAT` bit 1).
  - **HBlank (`VIDEO_HBLANK_LENGTH = 224` cycles):** begins at cycle `1,008`. Visible scanlines
    (`0..159`) render at HBlank start, HBlank IRQs and HBlank DMAs trigger, and affine internal
    reference registers `(sx, sy)` step by `(dmx, dmy)`.
- **Vertical timing (`228` lines = `280,896` master cycles per frame, ~59.7275 Hz):**
  - Lines `0..=159`: active display.
  - Lines `160..=227`: **VBlank** (`DISPSTAT` bit 0 set on lines `160..=226`, cleared on line
    `227`). At line `160`, VBlank IRQ and VBlank DMAs fire, affine `(sx, sy)` reload from
    `(refx, refy)`, and `Gba::run_frame` yields the completed frame.
- **Forced blank (`DISPCNT` bit 7):** outputs solid white (`0xFFFF_FFFF`) for affected scanlines.

## Key PPU registers (`0x0400_0000`..`0x0400_0054`)

| Offset | Register | Purpose |
|---|---|---|
| `0x000` | `DISPCNT` | BG mode (0..5), frame select, HBlank-free OAM, 1D/2D OBJ mapping, forced blank, BG0..3/OBJ/WIN0/WIN1/OBJWIN enables |
| `0x004` | `DISPSTAT` | VBlank/HBlank/VCount flags, IRQ enable bits, 8-bit `LYC` VCount target |
| `0x006` | `VCOUNT` | Current scanline (`0..=227`, read-only) |
| `0x008`..`0x00E` | `BG0CNT`..`BG3CNT` | Priority (0..3), character base block, mosaic enable, 4bpp/8bpp, screen base block, wrap/overflow, screen size |
| `0x010`..`0x01E` | `BG0HOFS`..`BG3VOFS` | Text background scroll offsets (9-bit, write-only) |
| `0x020`..`0x03E` | `BG2PA`..`BG3Y` | Affine 2x2 matrices (`PA..PD`, 8.8 signed) and 28-bit reference points (`X`, `Y`) |
| `0x040`..`0x04A` | `WIN0H`..`WINOUT` | Window horizontal/vertical bounds and per-region layer/effect masks |
| `0x04C` | `MOSAIC` | BG horizontal/vertical and OBJ horizontal/vertical mosaic block sizes (1..16 px) |
| `0x050`..`0x054` | `BLDCNT`, `BLDALPHA`, `BLDY` | Color effect mode (none, alpha, brighten, darken), target 1/2 masks, EVA/EVB/EVY coefficients |

## Background modes

| Mode | BG0 | BG1 | BG2 | BG3 |
|---|---|---|---|---|
| 0 | Text (4/8bpp) | Text (4/8bpp) | Text (4/8bpp) | Text (4/8bpp) |
| 1 | Text (4/8bpp) | Text (4/8bpp) | Affine (8bpp) | None |
| 2 | None | None | Affine (8bpp) | Affine (8bpp) |
| 3 | None | None | 240x160 15-bit direct bitmap (1 page) | None |
| 4 | None | None | 240x160 8-bit paletted bitmap (2 pages) | None |
| 5 | None | None | 160x128 15-bit direct bitmap (2 pages) | None |

Text backgrounds support `256x256`, `512x256`, `256x512`, and `512x512` tilemaps with per-tile
H/V flip and 16-color palette banks (4bpp) or a single 256-color palette (8bpp).

## Sprites (OAM), windows, blending, and mosaic

- **Sprites:** 128 OAM entries (`8x8` through `64x64`), 1D or 2D tile mapping, 4bpp or 8bpp,
  normal (H/V flip) or affine (32 shared `PA..PD` matrices, optional double-size rendering box).
  Per-scanline sprite cycle budget is `1,210` cycles normally or `954` cycles when HBlank-free OAM
  is enabled (`DISPCNT` bit 5); the optional `debug_layers` extra can lift this limit. In bitmap
  modes 3..5, only OBJ tiles `512..1023` (upper 16 KiB of OBJ VRAM) are available.
- **Windows:** Priority order from highest to lowest is `WIN0` > `WIN1` > `OBJWIN` > `WINOUT`.
  Each window independently gates BG0..BG3, OBJ, and color special effects per pixel.
- **Color effects:** Alpha blend (`min(31, (A*EVA + B*EVB)/16)`), brightness increase, and
  brightness decrease, including semi-transparent sprites (which force alpha blending against any
  second-target pixel even if `BLDCNT` mode is not alpha).
- **Mosaic:** Horizontal and vertical pixel repetition controlled independently for BGs and OBJs.

### Step-by-step: compositing a visible scanline

1. At cycle `1,008` of line `y` (`0 <= y < 160`), `video.rs` flushes any buffered I/O register
   writes (`next_io`) up to line `y`.
2. If forced blank is active, the scanline fills with white (`0xFFFF_FFFF`) and returns.
3. Active window spans (`WIN0`, `WIN1`, `WINOUT`) partition the 240 pixels into contiguous
   intervals with identical enable masks.
4. Enabled sprites intersecting line `y` draw into `sprite_layer` (respecting the `1,210`/`954`
   cycle budget, priority bits, semi-transparent flags, and `OBJWIN` mask bits).
5. Enabled backgrounds for the current `DISPCNT` mode draw in priority order (using tile-at-a-time
   fast paths for non-mosaic Mode 0 and hoisted bounds for Mode 2), tagging each pixel with
   priority, target-1, target-2, and reblend metadata.
6. Final compositing resolves sprite-over-BG priority, applies `OBJWIN` masks if any OBJWIN pixel
   was drawn on the line, evaluates `BLDCNT` alpha/brightness math, converts 15-bit BGR555 to
   RGBA8888, and writes row `y` of `framebuffer`.

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/video.c` and `src/gba/renderers/*`) and GBATEK.
- **Known gaps:** Mid-scanline register writes take effect at scanline granularity (standard for
  scanline renderers) rather than mid-line dot granularity. Optional LCD color correction and
  frame blending live outside the core in `forge-extra-lcd`.

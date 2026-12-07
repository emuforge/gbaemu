# Performance

gbaemu optimizes its hot paths while keeping **every bit of output identical** to the
straight line-by-line port. No optimization trades accuracy for speed, recognizes specific
games, or depends on CPU-specific extensions or build flags. A change that alters a single
byte of memory, a pixel, an audio sample, or a field in a savestate is rejected.

The entire core (`forge-arm7tdmi` and `gbaemu-core`) is safe Rust
(`#![forbid(unsafe_code)]`).

## What is done

| What | Why the result is the same |
|---|---|
| **Separated ARM and Thumb execution loops.** `Arm7Tdmi::run_loop` splits into `#[inline(never)]` `run_loop_thumb` and `run_loop_arm`, while the six `ArmBus` load/store methods stay out-of-line | Keeps the hot Thumb interpreter loop small (~7 KiB) so it stays resident in the L1 instruction cache instead of sharing a 62 KiB combined function with ARM decoding and dozens of inlined memory helpers. Executes the exact same instructions and cycle counts |
| **Fast-path instruction fetches and memory loads/stores.** `fetch16` and `fetch32` check ROM and IWRAM inline before calling a `#[cold]` slow path; `load*`/`store*` fast-path IWRAM, EWRAM, and ROM with slice-based little-endian helpers on boxed fixed-size arrays (`Box<[u8; N]>`); `memory_stall` short-circuits when prefetch is off | Identical region masks, waitstates, alignment rotation, and prefetch-stall accounting; fixed-size arrays eliminate bounds checks without `unsafe` |
| **Hoisted region dispatch and contiguous slices in `load_multiple` / `store_multiple`.** The memory region is matched once per instruction, total waitstates are accumulated from `mask.count_ones()`, and non-wrapping IWRAM/EWRAM bursts read or write a single contiguous slice | `LDM`/`STM` bursts within IWRAM or EWRAM always step by 4 bytes with uniform sequential waitstates; wrapping addresses fall back to per-word masking |
| **Tile-at-a-time Mode 0 background rendering and map-cache mirroring.** When mosaic, OBJWIN, and sprite-reblend overrides are off, Mode 0 reads each 4bpp tile row as a `u32` (8bpp as a `u64`), skips transparent `0` rows immediately, and unrolls full 8-pixel interior tiles. On 256-pixel-wide backgrounds, the second half of `map_cache` is copied from the first 32 entries | Each tile row's 8 pixels share one VRAM fetch and one palette bank, and 256-pixel maps repeat identically every 32 tiles. Mosaic, OBJWIN, and blending fall back to the exact per-pixel path |
| **Tile-at-a-time regular sprites and lazy `sprite_layer` clearing.** Non-affine, non-mosaic, non-OBJWIN sprites hoist vertical addressing and palette selection outside the horizontal loop and decode 4bpp (`u32`) and 8bpp (`u64`) rows a tile at a time while preserving GBA's transparent-pixel priority quirk. `sprite_layer` is only cleared on scanlines where the prior scanline actually drew a sprite | Exact same priority/reblend flags and VRAM wrapping masks; clipped sprites that overlap zero pixels return early without scheduling an empty composite pass |
| **Hoisted Mode 2 affine bounds and sliced sprite post-processing.** Affine backgrounds hoist the fixed-point wrap mask and palette slice before the scanline loop; `postprocess_sprite` zips bounded slices over `[start..end]` | Identical fixed-point coordinates and compositing math with no per-pixel bounds checks |

## How it is known to be the same

- `gbaemu-dev verify` hashes every frame's memory, picture, audio, and savestate, and
  forge's `tools/builds.py compare` diffs two builds frame by frame. Every optimization pass
  was checked against the unoptimized baseline port across 8 diverse games for 1,200 frames
  each of scripted/random input (9,600 frames total): **0 differences**.
- `tools/builds.py reload` verified savestate round-trip determinism (save mid-run, reload,
  continue for 180 frames, compare frame/audio/memory/state) across all 8 games: **8 of 8
  passed**.
- Hardware test suites (`jsmolka/gba-tests` and mGBA's cinema tests) continue to pass after
  every pass.

## The result

Core time per frame (CPU time, 1,200 frames per game, pinned to one CPU on an AMD Ryzen 9
5950X), comparing the straight port before optimization against the optimized build
(`builds.py times`):

| Game | Baseline | Optimized | Ratio |
|---|---:|---:|---:|
| Advance Wars | 830 µs | 573 µs | 0.691 |
| Castlevania: Aria of Sorrow | 597 µs | 427 µs | 0.715 |
| F-Zero: Maximum Velocity | 660 µs | 480 µs | 0.727 |
| The Legend of Zelda: The Minish Cap | 453 µs | 297 µs | 0.654 |
| Mario Kart: Super Circuit | 673 µs | 490 µs | 0.728 |
| Metroid Fusion | 433 µs | 280 µs | 0.646 |
| Pokémon Emerald | 610 µs | 467 µs | 0.765 |
| Super Mario Advance 2: Super Mario World | 730 µs | 577 µs | 0.790 |

Across the eight games, the optimized core takes **0.713** of the baseline build's time
(geometric mean; range 0.646–0.790, a 28.7% reduction in frame time / 1.40× speedup), running
at **1,730–3,570 frames per second** on a single core (29–59× real time).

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
| **Generic wait-loop fast-forwarding.** When the CPU returns to a branch target after a full pass with no writes, no side-effecting reads, and identical registers, flags, and code region, whole iterations that stay strictly before `cpu.next_event` are skipped in one addition (`cpu.cycles += skips * pass_cycles`). Loops that only poll RAM/ROM remain verified across non-IRQ, non-DMA video and audio events | Because every input read by the loop is unchanged until `cpu.next_event`, each skipped pass executes the same instructions and leaves every register and memory byte identical; the final 1–2 passes run normally so `cpu.next_event` is crossed on the exact same instruction and cycle. Any store, DMA, IRQ, SWI, timer/wave-RAM/open-bus read, or register change resets or taints the tracker |
| **Separated ARM and Thumb execution loops.** `Arm7Tdmi::run_loop` splits into `#[inline(never)]` `run_loop_thumb` and `run_loop_arm`, while the six `ArmBus` load/store methods stay out-of-line | Keeps the hot Thumb interpreter loop small (~7 KiB) so it stays resident in the L1 instruction cache instead of sharing a 62 KiB combined function with ARM decoding and dozens of inlined memory helpers. Executes the exact same instructions and cycle counts |
| **Fast-path instruction fetches and memory loads/stores.** `fetch16` checks ROM and IWRAM inline before calling a `#[cold]` slow path, while `fetch32` dispatches all 9 `FetchRegion` variants inline inside `run_loop_arm` without cold fetch calls; `load*`/`store*` fast-path IWRAM, EWRAM, and ROM with slice-based little-endian helpers on boxed fixed-size arrays (`Box<[u8; N]>`) and inline an O(1) `wait <= s + 1` fast path for `memory_stall_active` | Identical region masks, waitstates, alignment rotation, and prefetch-stall accounting (`wait <= s + 1` runs 0 loop iterations and returns `s - active_nonseq_cycles16`); fixed-size arrays eliminate bounds checks without `unsafe` |
| **Hoisted region dispatch and contiguous slices in `load_multiple` / `store_multiple`.** The memory region is matched once per instruction, total waitstates are accumulated from `mask.count_ones()`, and non-wrapping IWRAM/EWRAM bursts read or write a single contiguous slice | `LDM`/`STM` bursts within IWRAM or EWRAM always step by 4 bytes with uniform sequential waitstates; wrapping addresses fall back to per-word masking |
| **Tile-at-a-time Mode 0 background rendering, lazy OBJWIN, and effective-mosaic gating.** Mode 0 reads each 4bpp tile row as a `u32` (8bpp as a `u64`), skips transparent `0` rows immediately, unrolls full 8-pixel interior tiles, and mirrors the first 32 entries of `map_cache` on 256-pixel-wide backgrounds. Horizontal mosaic only drops to per-pixel rendering when `(self.mosaic & 0xF) != 0`, and OBJWIN falls back only on scanlines where an OBJWIN sprite actually drew a non-transparent pixel | Each tile row's 8 pixels share one VRAM fetch and one palette bank; `REG_MOSAIC & 0xF == 0` has mosaic width 1 (no horizontal mosaic); scanlines with no OBJWIN pixels have `FLAG_OBJWIN == 0` everywhere. Active horizontal mosaic and OBJWIN scanlines still preserve exact compositing |
| **Tile-at-a-time regular sprites and lazy `sprite_layer` clearing.** Non-affine, non-mosaic, non-OBJWIN sprites hoist vertical addressing and palette selection outside the horizontal loop and decode 4bpp (`u32`) and 8bpp (`u64`) rows a tile at a time while preserving GBA's transparent-pixel priority quirk. `sprite_layer` is only cleared on scanlines where the prior scanline actually drew a sprite | Exact same priority/reblend flags and VRAM wrapping masks; clipped sprites that overlap zero pixels return early without scheduling an empty composite pass |
| **Hoisted Mode 2 affine bounds and sliced sprite post-processing.** Affine backgrounds hoist the fixed-point wrap mask and palette slice before the scanline loop; `postprocess_sprite` zips bounded slices over `[start..end]` | Identical fixed-point coordinates and compositing math with no per-pixel bounds checks |
| **Batched sequential DMA bursts.** After word 0 runs with non-sequential waitstates, `dma::batch_remaining` (`#[inline(never)]`) transfers consecutive pure-memory words up to the earliest non-DMA scheduled event, higher-priority DMA channel, or region boundary, using contiguous slice copies for non-aliasing ascending bursts and notifying VRAM/OAM once per burst | Identical per-word `master_cycles`, `dma.when`, `dma.latch`, `bus`, and clamping of lower-priority pending channels; side-effecting regions (I/O, SRAM, EEPROM, GPIO) fall back to single-word service |
| **Cached audio resampling step, idle PSG skipping, and single-wrap `run_psg`.** `Audio` caches its 16.16 fixed-point `resample_step` (updated on sample-rate changes, `SOUNDBIAS` resolution writes, reset, and savestate load), hoists `sample_psg()` outside the loop when all four PSG channels are idle and clear of the 32-bit timestamp wraparound guard, and avoids division on single-period wraps in `run_psg` | Exact same fixed-point step, PSG register/sample updates, wraparound maintenance, and FIFO buffer serialization |
| **Precomputed per-scanline OAM mask, specialized bitmap modes, and unrolled 8bpp Mode 0.** `clean_oam()` populates `oam_line_mask: [u128; 160]` so `preprocess_sprite_layer` visits only visible sprites on each line; Modes 3, 4, and 5 specialize clean non-mosaic, non-OBJWIN, and 1:1 unrotated rows; 8bpp Mode 0 unrolls full 8-pixel interior tiles | `sprite_cycles_remaining` telescopes identically across skipped sprite indices (`2 * (sprite.index - last_index)`); bitmap fast paths match the full affine/mosaic/OBJWIN/blend math pixel-for-pixel |
| **Zero-copy app audio when the low-pass filter is off.** `apps/gbaemu` returns `self.gba.samples()` directly unless the optional `audio_lowpass` filter extra is enabled | Identical stereo PCM samples with zero per-frame copy while the optional filter extra is disabled |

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
| Advance Wars | 813 µs | 583 µs | 0.717 |
| Castlevania: Aria of Sorrow | 587 µs | 413 µs | 0.705 |
| F-Zero: Maximum Velocity | 640 µs | 237 µs | 0.370 |
| The Legend of Zelda: The Minish Cap | 447 µs | 297 µs | 0.664 |
| Mario Kart: Super Circuit | 667 µs | 483 µs | 0.725 |
| Metroid Fusion | 430 µs | 280 µs | 0.651 |
| Pokémon Emerald | 607 µs | 267 µs | 0.440 |
| Super Mario Advance 2: Super Mario World | 723 µs | 363 µs | 0.502 |

Across the eight games, the optimized core takes **0.581** of the baseline build's time
(geometric mean; range 0.370–0.725, a 41.9% reduction in frame time / 1.72× speedup), running
at **1,715–4,225 frames per second** on a single core (28–70× real time).

### Second pass: DMA batching, inline `fetch32` / `memory_stall`, audio, and OAM/bitmap video

Core time per frame (CPU time, 2,000 frames of `--random` input per game, pinned to one CPU on an
AMD Ryzen 9 5950X, 3 alternating rounds with `--quiet`, self-check noise floor 1.001x), comparing
commit `4499dfd` against `b3b1b7e` (`builds.py times`). All 14 titles passed 1,800-frame
`builds.py compare` (`verify`: memory, picture, sound, and state) with 0 differences:

| Game | Before | After | Speedup |
|---|---:|---:|---:|
| Mario Kart: Super Circuit | 603.9 µs | 525.9 µs | 1.148x |
| F-Zero: Maximum Velocity | 669.9 µs | 534.0 µs | 1.255x |
| Super Mario Advance | 600.0 µs | 532.0 µs | 1.128x |
| Metroid Fusion | 789.9 µs | 608.0 µs | 1.299x |
| Castlevania: Aria of Sorrow | 598.0 µs | 530.0 µs | 1.128x |
| Golden Sun | 596.0 µs | 525.9 µs | 1.133x |
| Pokémon Emerald | 929.9 µs | 779.9 µs | 1.192x |
| Advance Wars | 645.9 µs | 556.0 µs | 1.162x |
| Sonic Advance | 410.0 µs | 314.0 µs | 1.306x |
| Doom | 607.4 µs | 526.0 µs | 1.155x |
| V-Rally 3 | 622.0 µs | 530.0 µs | 1.174x |
| Wario Land 4 | 670.0 µs | 526.0 µs | 1.274x |
| The Legend of Zelda: The Minish Cap | 663.9 µs | 526.0 µs | 1.262x |
| Kirby: Nightmare in Dream Land | 791.9 µs | 607.9 µs | 1.303x |

Across all 14 titles, this pass cut frame time by a further **17.12%** geometric mean
(**1.207x** speedup, range **1.128x** to **1.306x**, median **1.183x**; `-16.38%` user
instructions via `perf stat`), with zero regressions.

# Sound

The GBA APU (`crates/gbaemu-core/src/audio.rs`) combines four legacy Game Boy (DMG) Programmable
Sound Generator (PSG) channels with two 8-bit signed PCM **Direct Sound** channels driven by
32-byte DMA FIFOs.

## Registers (`0x0400_0060`..`0x0400_00A7`)

| Offset | Register | Purpose |
|---|---|---|
| `0x060`..`0x064` | `SOUND1CNT_L/H/X` | PSG Channel 1 (square + sweep, duty, length, envelope, frequency) |
| `0x068`..`0x06C` | `SOUND2CNT_L/H` | PSG Channel 2 (square, duty, length, envelope, frequency) |
| `0x070`..`0x074` | `SOUND3CNT_L/H/X` | PSG Channel 3 (wave enable, 32/64-sample mode, bank select, volume, frequency) |
| `0x078`..`0x07C` | `SOUND4CNT_L/H` | PSG Channel 4 (7- or 15-bit LFSR noise, length, envelope, polynomial divider) |
| `0x080` | `SOUNDCNT_L` | PSG left/right master volume (0..7) and per-channel L/R routing |
| `0x082` | `SOUNDCNT_H` | PSG ratio (25%/50%/100%), Direct Sound A/B volume (50%/100%), L/R enable, Timer 0/1 select, FIFO reset |
| `0x084` | `SOUNDCNT_X` | Master sound enable (bit 7) and PSG channels 1..4 active status flags |
| `0x088` | `SOUNDBIAS` | DC bias level (default `0x0200`) and PWM resolution/sample-rate bits (`6`..`9`-bit) |
| `0x090`..`0x09F` | `WAVE_RAM` | 16-byte window into the inactive 32-sample bank of Channel 3 wave RAM |
| `0x0A0`, `0x0A4` | `FIFO_A`, `FIFO_B` | Write-only 32-bit ports feeding the 8-word (32-byte) Direct Sound A and B FIFOs |

## PSG channels and 512 Hz frame sequencer

- **Channel 1 & 2 (Square):** 4 duty cycles (`12.5%`, `25%`, `50%`, `75%`), 64-step length
  counter, 4-bit volume envelope; Channel 1 adds frequency sweep.
- **Channel 3 (Wave):** Two 32-sample (16-byte) 4-bit banks. Supports 32-sample single-bank or
  64-sample dual-bank playback, plus GBA's extra `75%` volume mode (`SOUNDCNT_3H` force-75% bit).
- **Channel 4 (Noise):** 7-bit or 15-bit LFSR noise generator with length and envelope.
- **Frame sequencer:** `EventKind::AudioPsg` fires every `32,768` master cycles (`512 Hz`),
  clocking length counters (256 Hz), Channel 1 sweep (128 Hz), and volume envelopes (64 Hz).

## Direct Sound FIFOs A & B

- Each FIFO holds `8` 32-bit words (`32` signed 8-bit PCM samples).
- Writing to `FIFO_A` (`0x0400_00A0`) or `FIFO_B` (`0x0400_00A4`) enqueues 4 bytes; setting the
  reset bit in `SOUNDCNT_H` clears the FIFO pointers.
- Whenever the timer assigned in `SOUNDCNT_H` (Timer 0 or Timer 1) overflows, `audio.rs` pops one
  byte from the FIFO as the channel's latched sample. If `16` bytes or fewer remain, it triggers a
  4-word special-mode DMA refill on DMA1 or DMA2.

## Mixing and deterministic resampling

### Step-by-step: generating host stereo samples

1. `EventKind::AudioSample` fires every `1,024` master cycles (`AUDIO_SAMPLE_INTERVAL`, 16,384 Hz
   batch cadence, producing up to `16` internal samples per batch depending on `SOUNDBIAS`
   resolution).
2. Each PSG channel is updated to the current timestamp, masked by `SOUNDCNT_L` L/R enables and
   the optional debug channel mask, and scaled by the `SOUNDCNT_H` PSG volume ratio
   (`25%` / `50%` / `100%`).
3. Direct Sound A and B latched samples are scaled (`50%` or `100%`), routed left/right, and
   summed with PSG.
4. `SOUNDBIAS` DC offset is added, clamped to the 10-bit DAC range (`0..=0x3FF`), and centered
   back to signed 16-bit PCM.
5. A deterministic fixed-point linear resampler converts native GBA batches into interleaved
   stereo `i16` samples at `48,000 Hz` (`Gba::samples()`).

## Sources and known gaps

- **Sources:** Ported from mGBA (`src/gba/audio.c` and `src/gb/audio.c`) and GBATEK.
- **Known gaps:** Optional low-pass audio smoothing lives in `apps/gbaemu` (`audio_filter`
  extra) rather than modeling analog speaker/headphone filtering inside the core.

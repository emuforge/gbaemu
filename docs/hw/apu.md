# Sound

The GBA audio unit combines the four legacy Game Boy PSG channels with two 8-bit PCM
**Direct Sound** channels fed by DMA FIFOs.

## Channels

- **PSG channels 1–4**:
  - Channel 1: square wave with frequency sweep, duty cycle, length counter, and volume
    envelope.
  - Channel 2: square wave with duty cycle, length counter, and volume envelope.
  - Channel 3: programmable 4-bit wave RAM (two 32-sample banks, selectable 32- or
    64-sample playback).
  - Channel 4: LFSR noise generator (7- or 15-bit) with length counter and volume envelope.
  - Clocked by a 512 Hz frame sequencer (`SOUNDCNT_L` / `SOUNDCNT_X`).
- **Direct Sound A & B**:
  - Each channel has a 32-byte FIFO (`FIFO_A` at `0x0400_00A0`, `FIFO_B` at `0x0400_00A4`)
    holding signed 8-bit PCM samples.
  - Timer 0 or Timer 1 overflows pop one sample; when a FIFO drops to 16 bytes or fewer, it
    triggers DMA1 or DMA2 to refill 4 words (16 samples).
  - Independent left/right routing and 50% / 100% volume scaling (`SOUNDCNT_H`).

## Mixing and output

PSG channels are summed according to `SOUNDCNT_H` volume ratio (25% / 50% / 100%), combined
with Direct Sound A and B, biased and clamped using `SOUNDBIAS` (`0x0400_0088`), and
resampled deterministically to the host stereo sample rate (`48,000 Hz` in standalone and
libretro modes).

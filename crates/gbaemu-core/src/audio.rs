//! GBA APU: four DMG-compatible PSG channels plus two Direct Sound DMA FIFOs, ported from mGBA's
//! `src/gba/audio.c` and `src/gb/audio.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2016 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::io::{REG_SOUNDCNT_X, reg};
use crate::timing::{EventKind, Timing};

/// GBA master clock frequency (16,777,216 Hz).
pub const GBA_CLOCK_HZ: i32 = 16_777_216;
/// Audio sample batch event period (1024 cycles = 16,384 Hz batches).
pub const AUDIO_SAMPLE_INTERVAL: i32 = GBA_CLOCK_HZ / 0x4000;
/// PSG frame sequencer period on GBA (512 Hz = 32,768 cycles).
pub const PSG_FRAME_CYCLES: i32 = 4 * (0x40_0000 >> 9);
/// Direct Sound FIFO capacity in 32-bit words (8 words = 32 bytes).
pub const FIFO_WORDS: usize = 8;
/// Maximum native samples produced in one batch (`2 << 3 = 16`).
pub const MAX_BATCH_SAMPLES: usize = 16;

const SQUARE_DUTY: [[i8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];

const NOISE_MASK_TABLE: [u16; 64] = [
    0x3F, 0x3E, 0x3C, 0x3D, 0x39, 0x38, 0x3A, 0x3B, 0x33, 0x32, 0x30, 0x31, 0x35, 0x34, 0x36, 0x37,
    0x27, 0x26, 0x24, 0x25, 0x21, 0x20, 0x22, 0x23, 0x2B, 0x2A, 0x28, 0x29, 0x2D, 0x2C, 0x2E, 0x2F,
    0x0F, 0x0E, 0x0C, 0x0D, 0x09, 0x08, 0x0A, 0x0B, 0x03, 0x02, 0x00, 0x01, 0x05, 0x04, 0x06, 0x07,
    0x17, 0x16, 0x14, 0x15, 0x11, 0x10, 0x12, 0x13, 0x1B, 0x1A, 0x18, 0x19, 0x1D, 0x1C, 0x1E, 0x1F,
];

const NOISE_POP_TABLE: [i32; 64] = [
    6, 5, 4, 5, 4, 3, 4, 5, 4, 3, 2, 3, 4, 3, 4, 5, 4, 3, 2, 3, 2, 1, 2, 3, 4, 3, 2, 3, 4, 3, 4, 5,
    4, 3, 2, 3, 2, 1, 2, 3, 2, 1, 0, 1, 2, 1, 2, 3, 4, 3, 2, 3, 2, 1, 2, 3, 4, 3, 2, 3, 4, 3, 4, 5,
];

#[derive(Debug, Clone, Default)]
pub struct PsgEnvelope {
    pub length: u8,
    pub duty: u8,
    pub step_time: u8,
    pub initial_volume: u8,
    pub current_volume: i8,
    pub direction: bool,
    pub dead: u8,
    pub next_step: u8,
}

#[derive(Debug, Clone, Default)]
pub struct PsgSweep {
    pub shift: u8,
    pub time: u8,
    pub step: u8,
    pub direction: bool,
    pub enable: bool,
    pub occurred: bool,
    pub real_frequency: i32,
}

#[derive(Debug, Clone, Default)]
pub struct PsgSquare {
    pub sweep: PsgSweep,
    pub envelope: PsgEnvelope,
    pub frequency: i32,
    pub length: i32,
    pub stop: bool,
    pub last_update: i32,
    pub index: u8,
    pub sample: i8,
}

#[derive(Debug, Clone, Default)]
pub struct PsgWave {
    pub size: bool,
    pub bank: bool,
    pub enable: bool,
    pub volume: u8,
    pub rate: i32,
    pub length: i32,
    pub stop: bool,
    pub wavedata: [u32; 8],
    pub next_update: i32,
    pub readable: bool,
    pub sample: i8,
}

#[derive(Debug, Clone, Default)]
pub struct PsgNoise {
    pub envelope: PsgEnvelope,
    pub ratio: u8,
    pub frequency: u8,
    pub power: bool,
    pub length: i32,
    pub stop: bool,
    pub lfsr: u32,
    pub last_event: i32,
    pub n_samples: i32,
    pub samples: i32,
    pub sample: i8,
}

/// Direct Sound FIFO channel (A or B).
#[derive(Debug, Clone)]
pub struct AudioFifo {
    pub fifo: [u32; FIFO_WORDS],
    pub fifo_write: usize,
    pub fifo_read: usize,
    pub internal_sample: u32,
    pub internal_remaining: u8,
    pub dma_source: usize,
    pub samples: [i8; MAX_BATCH_SAMPLES],
}

impl Default for AudioFifo {
    fn default() -> Self {
        Self {
            fifo: [0; FIFO_WORDS],
            fifo_write: 0,
            fifo_read: 0,
            internal_sample: 0,
            internal_remaining: 0,
            dma_source: 1,
            samples: [0; MAX_BATCH_SAMPLES],
        }
    }
}

impl AudioFifo {
    #[inline(always)]
    pub fn len(&self) -> usize {
        if self.fifo_write >= self.fifo_read {
            self.fifo_write - self.fifo_read
        } else {
            FIFO_WORDS - self.fifo_read + self.fifo_write
        }
    }

    #[inline(always)]
    pub fn push(&mut self, value: u32) -> u32 {
        self.fifo[self.fifo_write] = value;
        self.fifo_write = (self.fifo_write + 1) % FIFO_WORDS;
        self.fifo[self.fifo_write]
    }

    #[inline(always)]
    pub fn reset_fifo(&mut self) {
        self.fifo_write = 0;
        self.fifo_read = 0;
    }
}

/// GBA Audio Processing Unit (4 PSG channels + 2 Direct Sound FIFOs + resampler).
#[derive(Debug, Clone)]
pub struct Audio {
    pub ch1: PsgSquare,
    pub ch2: PsgSquare,
    pub ch3: PsgWave,
    pub ch4: PsgNoise,

    pub playing_ch1: bool,
    pub playing_ch2: bool,
    pub playing_ch3: bool,
    pub playing_ch4: bool,

    pub ch1_left: bool,
    pub ch1_right: bool,
    pub ch2_left: bool,
    pub ch2_right: bool,
    pub ch3_left: bool,
    pub ch3_right: bool,
    pub ch4_left: bool,
    pub ch4_right: bool,
    pub volume_left: u8,
    pub volume_right: u8,
    pub psg_frame: u8,

    pub ch_a: AudioFifo,
    pub ch_b: AudioFifo,

    pub enable: bool,
    pub soundbias: u16,
    pub volume: u8,
    pub volume_ch_a: bool,
    pub volume_ch_b: bool,
    pub ch_a_right: bool,
    pub ch_a_left: bool,
    pub ch_a_timer: u8,
    pub ch_b_right: bool,
    pub ch_b_left: bool,
    pub ch_b_timer: u8,

    pub sample_interval: i32,
    pub last_sample: i32,
    pub sample_index: usize,
    pub current_samples: [(i16, i16); MAX_BATCH_SAMPLES],

    /// Target host output rate (Hz, e.g. 48,000).
    pub output_rate: u32,
    /// Cached 16.16 fixed-point resampling step (`(native_rate << 16) / output_rate`).
    pub resample_step: u64,
    /// Fixed-point 16.16 resampling phase within native samples.
    pub resample_phase: u64,
    /// Previous native sample for linear interpolation.
    pub prev_sample: (i16, i16),
    /// Output stereo samples for the current frame (`[L, R, L, R, ...]`).
    pub out_buffer: Vec<i16>,
    /// Skip generating output samples when running headless.
    pub headless: bool,
    /// Debug channel enable mask (bits 0..=3 = PSG Ch1..=Ch4, bit 4 = FIFO A, bit 5 = FIFO B).
    pub channel_mask: u8,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    #[must_use]
    pub fn new() -> Self {
        let mut a = Self {
            ch1: PsgSquare::default(),
            ch2: PsgSquare::default(),
            ch3: PsgWave::default(),
            ch4: PsgNoise::default(),
            playing_ch1: false,
            playing_ch2: false,
            playing_ch3: false,
            playing_ch4: false,
            ch1_left: false,
            ch1_right: false,
            ch2_left: false,
            ch2_right: false,
            ch3_left: false,
            ch3_right: false,
            ch4_left: false,
            ch4_right: false,
            volume_left: 0,
            volume_right: 0,
            psg_frame: 0,
            ch_a: AudioFifo { dma_source: 1, ..AudioFifo::default() },
            ch_b: AudioFifo { dma_source: 2, ..AudioFifo::default() },
            enable: false,
            soundbias: 0x200,
            volume: 0,
            volume_ch_a: false,
            volume_ch_b: false,
            ch_a_right: false,
            ch_a_left: false,
            ch_a_timer: 0,
            ch_b_right: false,
            ch_b_left: false,
            ch_b_timer: 0,
            sample_interval: GBA_CLOCK_HZ / 0x8000,
            last_sample: 0,
            sample_index: 0,
            current_samples: [(0, 0); MAX_BATCH_SAMPLES],
            output_rate: 48_000,
            resample_step: 0,
            resample_phase: 0,
            prev_sample: (0, 0),
            out_buffer: Vec::with_capacity(2048),
            headless: false,
            channel_mask: 0x3F,
        };
        a.recompute_resample_step();
        a.ch1.sweep.time = 8;
        a.ch1.envelope.dead = 2;
        a.ch2.envelope.dead = 2;
        a.ch4.envelope.dead = 2;
        a
    }

    /// Recompute the cached 16.16 fixed-point resampling step after `output_rate` or
    /// `sample_interval` changes.
    #[inline]
    pub fn recompute_resample_step(&mut self) {
        self.resample_step = if self.output_rate > 0 && self.sample_interval > 0 {
            let native_rate = (GBA_CLOCK_HZ / self.sample_interval) as u64;
            (native_rate << 16) / u64::from(self.output_rate)
        } else {
            0
        };
    }

    pub fn reset(&mut self, timing: &mut Timing, cpu_cycles: i32, next_event: &mut i32) {
        let output_rate = self.output_rate;
        let headless = self.headless;
        let channel_mask = self.channel_mask;
        *self = Self::new();
        self.output_rate = output_rate;
        self.recompute_resample_step();
        self.headless = headless;
        self.channel_mask = channel_mask;

        timing.deschedule(EventKind::AudioPsg);
        timing.schedule(EventKind::AudioPsg, 0, cpu_cycles, next_event);
        timing.deschedule(EventKind::AudioSample);
        timing.schedule(EventKind::AudioSample, 0, cpu_cycles, next_event);
    }

    #[inline(always)]
    pub fn resolution(&self) -> u32 {
        u32::from((self.soundbias >> 14) & 3)
    }

    #[inline(always)]
    fn nr52_bits(&self) -> u16 {
        u16::from(self.playing_ch1)
            | (u16::from(self.playing_ch2) << 1)
            | (u16::from(self.playing_ch3) << 2)
            | (u16::from(self.playing_ch4) << 3)
    }

    #[inline(always)]
    fn sync_nr52(&self, io: &mut [u16]) {
        io[reg(REG_SOUNDCNT_X)] = (io[reg(REG_SOUNDCNT_X)] & !0xF) | self.nr52_bits();
    }

    pub fn write_nr10(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x1);
        if !write_sweep(&mut self.ch1.sweep, value) {
            self.playing_ch1 = false;
            self.sync_nr52(io);
        }
    }

    pub fn write_nr11(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x1);
        write_duty(&mut self.ch1.envelope, value);
        self.ch1.length = 64 - i32::from(self.ch1.envelope.length);
    }

    pub fn write_nr12(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x1);
        if !write_envelope(&mut self.ch1.envelope, value) {
            self.playing_ch1 = false;
            self.sync_nr52(io);
        }
    }

    pub fn write_nr13(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x1);
        self.ch1.frequency = (self.ch1.frequency & 0x700) | i32::from(value);
    }

    pub fn write_nr14(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x1);
        self.ch1.frequency = (self.ch1.frequency & 0xFF) | (i32::from(value & 7) << 8);
        let was_stop = self.ch1.stop;
        self.ch1.stop = (value & 0x40) != 0;
        if !was_stop && self.ch1.stop && self.ch1.length != 0 && (self.psg_frame & 1) == 0 {
            self.ch1.length -= 1;
            if self.ch1.length == 0 {
                self.playing_ch1 = false;
            }
        }
        if (value & 0x80) != 0 {
            self.playing_ch1 = reset_envelope(&mut self.ch1.envelope);
            self.ch1.sweep.real_frequency = self.ch1.frequency;
            reset_sweep(&mut self.ch1.sweep);
            if self.playing_ch1 && self.ch1.sweep.shift != 0 {
                self.playing_ch1 = update_sweep(&mut self.ch1, true);
            }
            if self.ch1.length == 0 {
                self.ch1.length = 64;
                if self.ch1.stop && (self.psg_frame & 1) == 0 {
                    self.ch1.length -= 1;
                }
            }
            update_square_sample(&mut self.ch1);
        }
        self.sync_nr52(io);
    }

    pub fn write_nr21(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x2);
        write_duty(&mut self.ch2.envelope, value);
        self.ch2.length = 64 - i32::from(self.ch2.envelope.length);
    }

    pub fn write_nr22(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x2);
        if !write_envelope(&mut self.ch2.envelope, value) {
            self.playing_ch2 = false;
            self.sync_nr52(io);
        }
    }

    pub fn write_nr23(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x2);
        self.ch2.frequency = (self.ch2.frequency & 0x700) | i32::from(value);
    }

    pub fn write_nr24(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x2);
        self.ch2.frequency = (self.ch2.frequency & 0xFF) | (i32::from(value & 7) << 8);
        let was_stop = self.ch2.stop;
        self.ch2.stop = (value & 0x40) != 0;
        if !was_stop && self.ch2.stop && self.ch2.length != 0 && (self.psg_frame & 1) == 0 {
            self.ch2.length -= 1;
            if self.ch2.length == 0 {
                self.playing_ch2 = false;
            }
        }
        if (value & 0x80) != 0 {
            self.playing_ch2 = reset_envelope(&mut self.ch2.envelope);
            if self.ch2.length == 0 {
                self.ch2.length = 64;
                if self.ch2.stop && (self.psg_frame & 1) == 0 {
                    self.ch2.length -= 1;
                }
            }
            update_square_sample(&mut self.ch2);
        }
        self.sync_nr52(io);
    }

    pub fn write_sound3cnt_lo(&mut self, value: u16, now: i32, io: &mut [u16]) {
        self.sample_up_to(now);
        self.ch3.size = (value & 0x20) != 0;
        self.ch3.bank = (value & 0x40) != 0;
        self.run_psg(now, 0x4);
        self.ch3.enable = (value & 0x80) != 0;
        if !self.ch3.enable {
            self.playing_ch3 = false;
            self.sync_nr52(io);
        }
    }

    pub fn write_nr31(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x4);
        self.ch3.length = 256 - i32::from(value);
    }

    pub fn write_nr32_gba(&mut self, value: u8, now: i32) {
        self.sample_up_to(now);
        self.ch3.volume = (value >> 5) & 7;
    }

    pub fn write_nr33(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x4);
        self.ch3.rate = (self.ch3.rate & 0x700) | i32::from(value);
    }

    pub fn write_nr34(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x4);
        self.ch3.rate = (self.ch3.rate & 0xFF) | (i32::from(value & 7) << 8);
        let was_stop = self.ch3.stop;
        self.ch3.stop = (value & 0x40) != 0;
        if !was_stop && self.ch3.stop && self.ch3.length != 0 && (self.psg_frame & 1) == 0 {
            self.ch3.length -= 1;
            if self.ch3.length == 0 {
                self.playing_ch3 = false;
            }
        }
        if (value & 0x80) != 0 {
            self.playing_ch3 = self.ch3.enable;
            if self.ch3.length == 0 {
                self.ch3.length = 256;
                if self.ch3.stop && (self.psg_frame & 1) == 0 {
                    self.ch3.length -= 1;
                }
            }
        }
        if self.playing_ch3 {
            self.ch3.readable = true;
            self.ch3.next_update = now.wrapping_add((6 + 2 * (2048 - self.ch3.rate)) * 4);
        }
        self.sync_nr52(io);
    }

    pub fn write_nr41(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x8);
        write_duty(&mut self.ch4.envelope, value);
        self.ch4.length = 64 - i32::from(self.ch4.envelope.length);
    }

    pub fn write_nr42(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x8);
        if !write_envelope(&mut self.ch4.envelope, value) {
            self.playing_ch4 = false;
            self.sync_nr52(io);
        }
    }

    pub fn write_nr43(&mut self, value: u8, now: i32) {
        self.run_psg(now, 0x8);
        self.ch4.ratio = value & 7;
        self.ch4.power = (value & 8) != 0;
        self.ch4.frequency = (value >> 4) & 0xF;
    }

    pub fn write_nr44(&mut self, value: u8, now: i32, io: &mut [u16]) {
        self.run_psg(now, 0x8);
        let was_stop = self.ch4.stop;
        self.ch4.stop = (value & 0x40) != 0;
        if !was_stop && self.ch4.stop && self.ch4.length != 0 && (self.psg_frame & 1) == 0 {
            self.ch4.length -= 1;
            if self.ch4.length == 0 {
                self.playing_ch4 = false;
            }
        }
        if (value & 0x80) != 0 {
            self.playing_ch4 = reset_envelope(&mut self.ch4.envelope);
            self.ch4.lfsr = 0;
            if self.ch4.length == 0 {
                self.ch4.length = 64;
                if self.ch4.stop && (self.psg_frame & 1) == 0 {
                    self.ch4.length -= 1;
                }
            }
            if self.playing_ch4 {
                self.ch4.last_event = now;
            }
        }
        self.sync_nr52(io);
    }

    pub fn write_soundcnt_lo(&mut self, value: u16, now: i32) {
        self.sample_up_to(now);
        self.run_psg(now, 0xF);
        self.volume_right = (value & 7) as u8;
        self.volume_left = ((value >> 4) & 7) as u8;
        let nr51 = (value >> 8) as u8;
        self.ch1_right = (nr51 & 0x01) != 0;
        self.ch2_right = (nr51 & 0x02) != 0;
        self.ch3_right = (nr51 & 0x04) != 0;
        self.ch4_right = (nr51 & 0x08) != 0;
        self.ch1_left = (nr51 & 0x10) != 0;
        self.ch2_left = (nr51 & 0x20) != 0;
        self.ch3_left = (nr51 & 0x40) != 0;
        self.ch4_left = (nr51 & 0x80) != 0;
    }

    pub fn write_soundcnt_hi(&mut self, value: u16) {
        self.volume = (value & 3) as u8;
        self.volume_ch_a = (value & 4) != 0;
        self.volume_ch_b = (value & 8) != 0;
        self.ch_a_right = (value & 0x0100) != 0;
        self.ch_a_left = (value & 0x0200) != 0;
        self.ch_a_timer = ((value >> 10) & 1) as u8;
        self.ch_b_right = (value & 0x1000) != 0;
        self.ch_b_left = (value & 0x2000) != 0;
        self.ch_b_timer = ((value >> 14) & 1) as u8;
        if (value & 0x0800) != 0 {
            self.ch_a.reset_fifo();
        }
        if (value & 0x8000) != 0 {
            self.ch_b.reset_fifo();
        }
    }

    pub fn write_soundcnt_x(&mut self, value: u16, now: i32, io: &mut [u16]) {
        self.sample_up_to(now);
        let was_enable = self.enable;
        self.enable = (value & 0x80) != 0;
        if !self.enable {
            self.playing_ch1 = false;
            self.playing_ch2 = false;
            self.playing_ch3 = false;
            self.playing_ch4 = false;
            self.write_nr10(0, now, io);
            self.write_nr11(0, now);
            self.write_nr12(0, now, io);
            self.write_nr13(0, now);
            self.write_nr14(0, now, io);
            self.write_nr21(0, now);
            self.write_nr22(0, now, io);
            self.write_nr23(0, now);
            self.write_nr24(0, now, io);
            self.ch3.enable = false;
            self.ch3.size = false;
            self.ch3.bank = false;
            self.ch3.volume = 0;
            self.write_nr31(0, now);
            self.write_nr33(0, now);
            self.write_nr34(0, now, io);
            self.write_nr41(0, now);
            self.write_nr42(0, now, io);
            self.write_nr43(0, now);
            self.write_nr44(0, now, io);
            self.write_soundcnt_lo(0, now);
            for off in (0x060..0x082).step_by(2) {
                io[off >> 1] = 0;
            }
            self.volume = 0;
            self.volume_ch_a = false;
            self.volume_ch_b = false;
            io[0x082 >> 1] &= 0xFF00;
            self.sync_nr52(io);
        } else if !was_enable {
            self.psg_frame = 7;
        }
    }

    pub fn write_soundbias(&mut self, value: u16, now: i32) {
        self.sample_up_to(now);
        self.soundbias = value;
        let old_interval = self.sample_interval;
        let res = self.resolution();
        self.sample_interval = 0x200 >> res;
        if old_interval != self.sample_interval {
            self.recompute_resample_step();
            let dt = now.wrapping_sub(self.last_sample);
            let idx = (dt >> (9 - res)) as usize;
            self.sample_index = if idx >= MAX_BATCH_SAMPLES { 0 } else { idx };
        }
    }

    pub fn write_wave_ram(&mut self, word_index: usize, value: u32, now: i32) {
        let bank = if !self.enable { 1 } else { usize::from(!self.ch3.bank) };
        self.run_psg(now, 0x4);
        self.ch3.wavedata[word_index | (bank * 4)] = value;
    }

    pub fn read_wave_ram(&mut self, word_index: usize, now: i32) -> u32 {
        let bank = if !self.enable { 1 } else { usize::from(!self.ch3.bank) };
        self.run_psg(now, 0x4);
        self.ch3.wavedata[word_index | (bank * 4)]
    }

    /// Update the 512 Hz PSG frame sequencer.
    pub fn update_psg_frame(
        &mut self,
        now: i32,
        cycles_late: i32,
        io: &mut [u16],
        timing: &mut Timing,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        self.sample_up_to(now);
        timing.schedule(
            EventKind::AudioPsg,
            PSG_FRAME_CYCLES - cycles_late,
            cpu_cycles,
            next_event,
        );
        if !self.enable {
            return;
        }
        self.run_psg(now, 0x7);

        let frame = (self.psg_frame + 1) & 7;
        self.psg_frame = frame;

        if (frame == 2 || frame == 6) && self.ch1.sweep.enable {
            self.ch1.sweep.step = self.ch1.sweep.step.wrapping_sub(1);
            if self.ch1.sweep.step == 0 {
                if !update_sweep(&mut self.ch1, false) {
                    self.playing_ch1 = false;
                }
                self.sync_nr52(io);
            }
        }
        if (frame & 1) == 0 {
            if self.ch1.length != 0 && self.ch1.stop {
                self.ch1.length -= 1;
                if self.ch1.length == 0 {
                    self.playing_ch1 = false;
                    self.sync_nr52(io);
                }
            }
            if self.ch2.length != 0 && self.ch2.stop {
                self.ch2.length -= 1;
                if self.ch2.length == 0 {
                    self.playing_ch2 = false;
                    self.sync_nr52(io);
                }
            }
            if self.ch3.length != 0 && self.ch3.stop {
                self.ch3.length -= 1;
                if self.ch3.length == 0 {
                    self.playing_ch3 = false;
                    self.sync_nr52(io);
                }
            }
            if self.ch4.length != 0 && self.ch4.stop {
                self.ch4.length -= 1;
                if self.ch4.length == 0 {
                    self.playing_ch4 = false;
                    self.sync_nr52(io);
                }
            }
        } else if frame == 7 {
            if self.playing_ch1 && self.ch1.envelope.dead == 0 {
                self.ch1.envelope.next_step = self.ch1.envelope.next_step.wrapping_sub(1);
                if self.ch1.envelope.next_step == 0 {
                    update_envelope(&mut self.ch1.envelope);
                    update_square_sample(&mut self.ch1);
                }
            }
            if self.playing_ch2 && self.ch2.envelope.dead == 0 {
                self.ch2.envelope.next_step = self.ch2.envelope.next_step.wrapping_sub(1);
                if self.ch2.envelope.next_step == 0 {
                    update_envelope(&mut self.ch2.envelope);
                    update_square_sample(&mut self.ch2);
                }
            }
            if self.playing_ch4 && self.ch4.envelope.dead == 0 {
                self.ch4.envelope.next_step = self.ch4.envelope.next_step.wrapping_sub(1);
                if self.ch4.envelope.next_step == 0 {
                    let old = self.ch4.sample;
                    update_envelope(&mut self.ch4.envelope);
                    self.ch4.sample = if old > 0 { self.ch4.envelope.current_volume } else { 0 };
                    if self.ch4.n_samples != 0 {
                        self.ch4.samples -= i32::from(old);
                        self.ch4.samples += i32::from(self.ch4.sample);
                    }
                }
            }
        }
    }

    /// Advance PSG channels up to `timestamp`.
    pub fn run_psg(&mut self, timestamp: i32, channels: u8) {
        if !self.enable {
            return;
        }
        if (channels & 0x1) != 0
            && ((self.playing_ch1 && self.ch1.envelope.dead != 2)
                || timestamp.wrapping_sub(self.ch1.last_update) > 0x4000_0000
                || channels == 0x1)
        {
            let period = 4 * (2048 - self.ch1.frequency) * 4;
            let diff = timestamp.wrapping_sub(self.ch1.last_update);
            if diff >= period && period > 0 {
                if diff < period * 2 {
                    self.ch1.index = (self.ch1.index.wrapping_add(1)) & 7;
                    self.ch1.last_update = self.ch1.last_update.wrapping_add(period);
                } else {
                    let steps = diff / period;
                    self.ch1.index = (self.ch1.index.wrapping_add(steps as u8)) & 7;
                    self.ch1.last_update = self.ch1.last_update.wrapping_add(steps * period);
                }
                update_square_sample(&mut self.ch1);
            }
        }
        if (channels & 0x2) != 0
            && ((self.playing_ch2 && self.ch2.envelope.dead != 2)
                || timestamp.wrapping_sub(self.ch2.last_update) > 0x4000_0000
                || channels == 0x2)
        {
            let period = 4 * (2048 - self.ch2.frequency) * 4;
            let diff = timestamp.wrapping_sub(self.ch2.last_update);
            if diff >= period && period > 0 {
                if diff < period * 2 {
                    self.ch2.index = (self.ch2.index.wrapping_add(1)) & 7;
                    self.ch2.last_update = self.ch2.last_update.wrapping_add(period);
                } else {
                    let steps = diff / period;
                    self.ch2.index = (self.ch2.index.wrapping_add(steps as u8)) & 7;
                    self.ch2.last_update = self.ch2.last_update.wrapping_add(steps * period);
                }
                update_square_sample(&mut self.ch2);
            }
        }
        if self.playing_ch3 && (channels & 0x4) != 0 {
            let period = 2 * (2048 - self.ch3.rate) * 4;
            let diff = timestamp.wrapping_sub(self.ch3.next_update);
            if diff >= 0 && period > 0 {
                let steps = if diff < period { 1 } else { (diff / period) + 1 };
                let volume_shift = match self.ch3.volume {
                    0 => 4,
                    1 => 0,
                    2 => 1,
                    _ => 2,
                };
                let (start, end, mask) = if self.ch3.size {
                    (7usize, 0usize, 0x3Fi32)
                } else if self.ch3.bank {
                    (7, 4, 0x1F)
                } else {
                    (3, 0, 0x1F)
                };
                for _ in 0..(steps & mask) {
                    let mut carry = self.ch3.wavedata[end] & 0x0000_00F0;
                    for i in (end..=start).rev() {
                        let bits = self.ch3.wavedata[i] & 0x0000_00F0;
                        let w = self.ch3.wavedata[i];
                        self.ch3.wavedata[i] =
                            ((w & 0x0F0F_0F0F) << 4) | ((w & 0xF0F0_F000) >> 12) | (carry << 20);
                        carry = bits;
                    }
                    self.ch3.sample = (carry >> 4) as i8;
                }
                if self.ch3.volume > 3 {
                    self.ch3.sample = self.ch3.sample.wrapping_add(self.ch3.sample << 1);
                }
                self.ch3.sample >>= volume_shift;
                self.ch3.next_update = self.ch3.next_update.wrapping_add(steps * period);
                self.ch3.readable = true;
            }
        }
        if self.playing_ch4 && (channels & 0x8) != 0 {
            let mut period = if self.ch4.ratio != 0 { 2 * i32::from(self.ch4.ratio) } else { 1 };
            period <<= self.ch4.frequency;
            period *= 32;
            let diff = timestamp.wrapping_sub(self.ch4.last_event);
            if diff >= period && period > 0 {
                let mut last = 0i32;
                let mut samples = 0i32;
                let mut pos_samples = 0i32;
                let mut lsb = 0u32;
                let coeff = if self.ch4.power {
                    0x4040u32
                } else {
                    let mut bits = 0usize;
                    let step5 = period.saturating_mul(5);
                    if step5 > 0 {
                        while last + step5 <= diff {
                            bits = (self.ch4.lfsr & 0x3F) as usize;
                            self.ch4.lfsr >>= 5;
                            self.ch4.lfsr |= (0x4000 * u32::from(NOISE_MASK_TABLE[bits])) >> 4;
                            self.ch4.lfsr &= 0x7FFF;
                            samples += 5;
                            pos_samples += NOISE_POP_TABLE[bits];
                            last += step5;
                        }
                    }
                    lsb = u32::from(NOISE_MASK_TABLE[bits] & 1);
                    0x4000u32
                };
                while last + period <= diff {
                    lsb = (self.ch4.lfsr ^ (self.ch4.lfsr >> 1) ^ 1) & 1;
                    self.ch4.lfsr >>= 1;
                    if lsb != 0 {
                        self.ch4.lfsr |= coeff;
                    } else {
                        self.ch4.lfsr &= !coeff;
                    }
                    samples += 1;
                    pos_samples += lsb as i32;
                    last += period;
                }
                self.ch4.sample = (lsb as i8) * self.ch4.envelope.current_volume;
                self.ch4.n_samples += samples;
                self.ch4.samples += pos_samples * i32::from(self.ch4.envelope.current_volume);
                self.ch4.last_event = self.ch4.last_event.wrapping_add(last);
            }
        }
    }

    #[inline(always)]
    fn sample_psg(&self) -> (i32, i32) {
        let mut left = 0i32;
        let mut right = 0i32;
        let mask = self.channel_mask;
        if (mask & 0x01) != 0 {
            if self.ch1_left {
                left += i32::from(self.ch1.sample);
            }
            if self.ch1_right {
                right += i32::from(self.ch1.sample);
            }
        }
        if (mask & 0x02) != 0 {
            if self.ch2_left {
                left += i32::from(self.ch2.sample);
            }
            if self.ch2_right {
                right += i32::from(self.ch2.sample);
            }
        }
        if (mask & 0x04) != 0 {
            if self.ch3_left {
                left += i32::from(self.ch3.sample);
            }
            if self.ch3_right {
                right += i32::from(self.ch3.sample);
            }
        }
        left <<= 3;
        right <<= 3;
        if (mask & 0x08) != 0 {
            let ch4 = i32::from(self.ch4.sample) << 3;
            if self.ch4_left {
                left += ch4;
            }
            if self.ch4_right {
                right += ch4;
            }
        }
        (left * (1 + i32::from(self.volume_left)), right * (1 + i32::from(self.volume_right)))
    }

    #[inline(always)]
    fn apply_bias(&self, sample: i32) -> i16 {
        let bias = i32::from(self.soundbias & 0x3FF);
        let clamped = (sample + bias).clamp(0, 0x3FF);
        (((clamped - bias) * 0x100 * 3) >> 4) as i16
    }

    /// Generate mixed native samples up to `timestamp`.
    pub fn sample_up_to(&mut self, timestamp: i32) {
        if self.headless {
            // Advance timestamp tracking without mixing audio in headless mode.
            let max_sample = 2usize << self.resolution();
            let mut dt = timestamp
                .wrapping_sub(self.last_sample)
                .wrapping_sub((self.sample_index as i32) * self.sample_interval);
            let mut s = self.sample_index;
            while dt >= self.sample_interval && s < max_sample {
                s += 1;
                dt -= self.sample_interval;
            }
            self.sample_index = s;
            if s == max_sample {
                self.last_sample = self.last_sample.wrapping_add(AUDIO_SAMPLE_INTERVAL);
                self.sample_index = 0;
            }
            return;
        }

        let max_sample = 2usize << self.resolution();
        let mut dt = timestamp
            .wrapping_sub(self.last_sample)
            .wrapping_sub((self.sample_index as i32) * self.sample_interval);
        let mut s = self.sample_index;
        let psg_shift = 4u32.saturating_sub(u32::from(self.volume));
        let shift_a = u32::from(!self.volume_ch_a);
        let shift_b = u32::from(!self.volume_ch_b);

        if dt >= self.sample_interval && s < max_sample {
            let t_first = self.last_sample.wrapping_add((s as i32) * self.sample_interval);
            let t_last =
                self.last_sample.wrapping_add(((max_sample - 1) as i32) * self.sample_interval);
            let psg_active = self.enable
                && (self.playing_ch1
                    || self.playing_ch2
                    || self.playing_ch3
                    || self.playing_ch4
                    || t_first.wrapping_sub(self.ch1.last_update) > 0x4000_0000
                    || t_last.wrapping_sub(self.ch1.last_update) > 0x4000_0000
                    || t_first.wrapping_sub(self.ch2.last_update) > 0x4000_0000
                    || t_last.wrapping_sub(self.ch2.last_update) > 0x4000_0000);

            if !psg_active {
                let (mut base_l, mut base_r) = self.sample_psg();
                base_l >>= psg_shift;
                base_r >>= psg_shift;
                let en_a = (self.channel_mask & 0x10) != 0;
                let en_b = (self.channel_mask & 0x20) != 0;
                while dt >= self.sample_interval && s < max_sample {
                    let mut l = base_l;
                    let mut r = base_r;
                    if en_a {
                        let sa = (i32::from(self.ch_a.samples[s]) << 2) >> shift_a;
                        if self.ch_a_left {
                            l += sa;
                        }
                        if self.ch_a_right {
                            r += sa;
                        }
                    }
                    if en_b {
                        let sb = (i32::from(self.ch_b.samples[s]) << 2) >> shift_b;
                        if self.ch_b_left {
                            l += sb;
                        }
                        if self.ch_b_right {
                            r += sb;
                        }
                    }
                    self.current_samples[s] = (self.apply_bias(l), self.apply_bias(r));
                    s += 1;
                    dt -= self.sample_interval;
                }
            } else {
                while dt >= self.sample_interval && s < max_sample {
                    let t = self.last_sample.wrapping_add((s as i32) * self.sample_interval);
                    self.run_psg(t, 0xF);
                    let (mut l, mut r) = self.sample_psg();
                    l >>= psg_shift;
                    r >>= psg_shift;

                    if (self.channel_mask & 0x10) != 0 {
                        let sa = (i32::from(self.ch_a.samples[s]) << 2) >> shift_a;
                        if self.ch_a_left {
                            l += sa;
                        }
                        if self.ch_a_right {
                            r += sa;
                        }
                    }
                    if (self.channel_mask & 0x20) != 0 {
                        let sb = (i32::from(self.ch_b.samples[s]) << 2) >> shift_b;
                        if self.ch_b_left {
                            l += sb;
                        }
                        if self.ch_b_right {
                            r += sb;
                        }
                    }

                    self.current_samples[s] = (self.apply_bias(l), self.apply_bias(r));
                    s += 1;
                    dt -= self.sample_interval;
                }
            }
        }

        self.sample_index = s;
        if s == max_sample {
            self.last_sample = self.last_sample.wrapping_add(AUDIO_SAMPLE_INTERVAL);
            self.sample_index = 0;
        }
    }

    /// Flush the current sample batch into `out_buffer` (resampled to `output_rate`) and reschedule.
    pub fn on_sample_event(
        &mut self,
        now: i32,
        cycles_late: i32,
        timing: &mut Timing,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        self.sample_up_to(now.wrapping_sub(cycles_late));
        let count = 2usize << self.resolution();
        let last_a = self.ch_a.samples[count - 1];
        let last_b = self.ch_b.samples[count - 1];
        self.ch_a.samples.fill(last_a);
        self.ch_b.samples.fill(last_b);

        if !self.headless && self.output_rate > 0 {
            let step = self.resample_step;
            for i in 0..count {
                let cur = self.current_samples[i];
                let prev = self.prev_sample;
                while self.resample_phase < 0x1_0000 {
                    let frac = self.resample_phase as i64;
                    let l =
                        i64::from(prev.0) + (((i64::from(cur.0) - i64::from(prev.0)) * frac) >> 16);
                    let r =
                        i64::from(prev.1) + (((i64::from(cur.1) - i64::from(prev.1)) * frac) >> 16);
                    self.out_buffer.push(l as i16);
                    self.out_buffer.push(r as i16);
                    self.resample_phase += step;
                }
                self.resample_phase -= 0x1_0000;
                self.prev_sample = cur;
            }
        }

        timing.schedule(
            EventKind::AudioSample,
            AUDIO_SAMPLE_INTERVAL - cycles_late,
            cpu_cycles,
            next_event,
        );
    }

    /// Clock Direct Sound FIFO `fifo_id` (`0` = A, `1` = B) from a timer overflow.
    /// Returns `Some(dma_channel)` if the FIFO dropped below half full and requests a DMA refill.
    pub fn sample_fifo(
        &mut self,
        fifo_id: usize,
        timing: &Timing,
        cpu_cycles: i32,
    ) -> Option<usize> {
        let res = self.resolution();
        let until_raw = timing.until(EventKind::AudioSample, cpu_cycles) - 1;
        let bits = 2i32 << res;
        let mut until = (until_raw + (1 << (9 - res))) >> (9 - res);
        if bits < until {
            until = bits;
        }
        let start = (bits - until).clamp(0, bits) as usize;
        let end = bits as usize;

        let channel = if fifo_id == 0 { &mut self.ch_a } else { &mut self.ch_b };
        let fifo_size = channel.len();
        let need_dma = if FIFO_WORDS - fifo_size > 4 && channel.dma_source > 0 {
            Some(channel.dma_source)
        } else {
            None
        };

        if channel.internal_remaining == 0 && fifo_size != 0 {
            channel.internal_sample = channel.fifo[channel.fifo_read];
            channel.internal_remaining = 4;
            channel.fifo_read = (channel.fifo_read + 1) % FIFO_WORDS;
        }
        let sample_byte = channel.internal_sample as i8;
        for slot in &mut channel.samples[start..end] {
            *slot = sample_byte;
        }
        if channel.internal_remaining != 0 {
            channel.internal_sample >>= 8;
            channel.internal_remaining -= 1;
        }
        need_dma
    }
}

fn write_duty(env: &mut PsgEnvelope, value: u8) {
    env.length = value & 0x3F;
    env.duty = (value >> 6) & 3;
}

fn update_envelope_dead(env: &mut PsgEnvelope) {
    if env.step_time == 0 {
        env.dead = if env.current_volume != 0 { 1 } else { 2 };
    } else if !env.direction && env.current_volume == 0 {
        env.dead = 2;
    } else if env.direction && env.current_volume == 15 {
        env.dead = 1;
    } else if env.dead != 0 {
        env.next_step = env.step_time;
        env.dead = 0;
    }
}

fn write_envelope(env: &mut PsgEnvelope, value: u8) -> bool {
    env.step_time = value & 7;
    env.direction = (value & 8) != 0;
    env.initial_volume = (value >> 4) & 0xF;
    update_envelope_dead(env);
    env.initial_volume != 0 || env.direction
}

fn reset_envelope(env: &mut PsgEnvelope) -> bool {
    env.current_volume = env.initial_volume as i8;
    env.next_step = env.step_time;
    update_envelope_dead(env);
    env.initial_volume != 0 || env.direction
}

fn update_envelope(env: &mut PsgEnvelope) {
    if env.direction {
        env.current_volume += 1;
    } else {
        env.current_volume -= 1;
    }
    if env.current_volume >= 15 {
        env.current_volume = 15;
        env.dead = 1;
    } else if env.current_volume <= 0 {
        env.current_volume = 0;
        env.dead = 2;
    } else {
        env.next_step = env.step_time;
    }
}

fn write_sweep(sweep: &mut PsgSweep, value: u8) -> bool {
    sweep.shift = value & 7;
    let old_dir = sweep.direction;
    sweep.direction = (value & 8) != 0;
    let on = !(sweep.occurred && old_dir && !sweep.direction);
    sweep.occurred = false;
    sweep.time = (value >> 4) & 7;
    if sweep.time == 0 {
        sweep.time = 8;
    }
    on
}

fn reset_sweep(sweep: &mut PsgSweep) {
    sweep.step = sweep.time;
    sweep.enable = sweep.step != 8 || sweep.shift != 0;
    sweep.occurred = false;
}

fn update_sweep(ch: &mut PsgSquare, initial: bool) -> bool {
    if initial || ch.sweep.time != 8 {
        let mut freq = ch.sweep.real_frequency;
        if ch.sweep.direction {
            freq -= freq >> ch.sweep.shift;
            if !initial && freq >= 0 {
                ch.frequency = freq;
                ch.sweep.real_frequency = freq;
            }
        } else {
            freq += freq >> ch.sweep.shift;
            if freq < 2048 {
                if !initial && ch.sweep.shift != 0 {
                    ch.frequency = freq;
                    ch.sweep.real_frequency = freq;
                    if !update_sweep(ch, true) {
                        return false;
                    }
                }
            } else {
                return false;
            }
        }
        ch.sweep.occurred = true;
    }
    ch.sweep.step = ch.sweep.time;
    true
}

#[inline(always)]
fn update_square_sample(ch: &mut PsgSquare) {
    ch.sample = SQUARE_DUTY[usize::from(ch.envelope.duty)][usize::from(ch.index)]
        * ch.envelope.current_volume;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_resample_step_stays_in_sync_with_rate_and_soundbias() {
        let mut a = Audio::new();
        let expected = |a: &Audio| {
            let native_rate = (GBA_CLOCK_HZ / a.sample_interval) as u64;
            (native_rate << 16) / u64::from(a.output_rate)
        };
        assert_eq!(a.resample_step, expected(&a));

        for res in 0u16..4 {
            a.write_soundbias((res << 14) | 0x200, 0);
            assert_eq!(a.resample_step, expected(&a));
        }
        a.output_rate = 44_100;
        a.recompute_resample_step();
        assert_eq!(a.resample_step, expected(&a));

        let mut timing = Timing::new();
        let mut next_event = i32::MAX;
        a.reset(&mut timing, 0, &mut next_event);
        assert_eq!(a.output_rate, 44_100);
        assert_eq!(a.resample_step, expected(&a));
    }

    #[test]
    fn idle_psg_fast_path_preserves_fifo_mixing_and_wraparound_guard() {
        let mut a = Audio::new();
        a.enable = true;
        a.ch_a_left = true;
        a.ch_a_right = true;
        a.volume_ch_a = true;
        a.ch_a.samples.fill(64);
        a.sample_up_to(AUDIO_SAMPLE_INTERVAL);
        assert_ne!(a.current_samples[0], (0, 0));
        assert_eq!(a.current_samples[0], a.current_samples[1]);

        // Timestamp wraparound guard (> 0x4000_0000) must still advance ch1.last_update when idle.
        let mut b = Audio::new();
        b.enable = true;
        b.ch1.frequency = 1024;
        b.ch1.last_update = 0;
        b.last_sample = 0x4000_0200;
        b.sample_up_to(0x4000_0600);
        assert_ne!(b.ch1.last_update, 0);
    }

    #[test]
    fn run_psg_single_wrap_matches_multi_wrap() {
        let mut single = Audio::new();
        let mut multi = Audio::new();
        for a in [&mut single, &mut multi] {
            a.enable = true;
            a.playing_ch1 = true;
            a.ch1.frequency = 1024;
            a.ch1.envelope.current_volume = 12;
            a.ch1.envelope.dead = 0;
            a.ch1.envelope.duty = 2;
            a.playing_ch3 = true;
            a.ch3.rate = 1024;
            a.ch3.volume = 1;
            a.ch3.wavedata = [0x1234_5678; 8];
        }
        let period1 = 4 * (2048 - 1024) * 4;
        let period3 = 2 * (2048 - 1024) * 4;
        // Advance single 3x one period at a time, and multi 1x by 3 periods.
        for k in 1..=3 {
            single.run_psg(k * period1, 0x1);
            single.run_psg((k - 1) * period3, 0x4);
        }
        multi.run_psg(3 * period1, 0x1);
        multi.run_psg(2 * period3, 0x4);

        assert_eq!(single.ch1.index, multi.ch1.index);
        assert_eq!(single.ch1.last_update, multi.ch1.last_update);
        assert_eq!(single.ch1.sample, multi.ch1.sample);
        assert_eq!(single.ch3.wavedata, multi.ch3.wavedata);
        assert_eq!(single.ch3.next_update, multi.ch3.next_update);
        assert_eq!(single.ch3.sample, multi.ch3.sample);
    }
}

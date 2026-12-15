//! Game Boy Advance emulator core, ported from mGBA (MPL-2.0).
//!
//! Derived from mGBA (`src/gba/*`, `src/gb/audio.c`, `src/core/timing.c`, and
//! `src/gba/hle-bios.s`) at commit `c0cc8c24d12c43e1a5b36ff1aee52de10ba0dcc0`.
//!
//! Copyright (c) 2013-2024 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.
#![forbid(unsafe_code)]

mod audio;
mod bios;
mod dma;
mod gpio;
mod hle_bios;
mod io;
mod memory;
mod savedata;
mod sio;
mod state;
mod timer;
mod timing;
mod video;

use forge_arm7tdmi::{Arm7Tdmi, ArmBus};

use crate::audio::GBA_CLOCK_HZ;
use crate::gpio::{HW_RTC, HW_RUMBLE};
use crate::memory::GbaState;
pub use crate::savedata::SaveType;
pub use crate::video::{SCREEN_HEIGHT, SCREEN_WIDTH, VIDEO_HORIZONTAL_LENGTH, VIDEO_TOTAL_LENGTH};

/// GBA keypad button bitmask constants (active-high; matching hardware `KEYINPUT` bit order).
pub mod button {
    /// A button (bit 0).
    pub const A: u16 = 1 << 0;
    /// B button (bit 1).
    pub const B: u16 = 1 << 1;
    /// Select button (bit 2).
    pub const SELECT: u16 = 1 << 2;
    /// Start button (bit 3).
    pub const START: u16 = 1 << 3;
    /// D-pad Right (bit 4).
    pub const RIGHT: u16 = 1 << 4;
    /// D-pad Left (bit 5).
    pub const LEFT: u16 = 1 << 5;
    /// D-pad Up (bit 6).
    pub const UP: u16 = 1 << 6;
    /// D-pad Down (bit 7).
    pub const DOWN: u16 = 1 << 7;
    /// R shoulder button (bit 8).
    pub const R: u16 = 1 << 8;
    /// L shoulder button (bit 9).
    pub const L: u16 = 1 << 9;
}

/// Exact GBA frame rate (`16,777,216 / 280,896` ≈ `59.7275 Hz`).
pub const FRAME_RATE: f64 = (GBA_CLOCK_HZ as f64) / (VIDEO_TOTAL_LENGTH as f64);

/// Complete Game Boy Advance console.
#[derive(Debug, Clone)]
pub struct Gba {
    pub(crate) cpu: Arm7Tdmi,
    pub(crate) state: GbaState,
    /// Cached SHA-1 digest of the originally loaded ROM bytes.
    rom_sha1: [u8; 20],
}

impl Default for Gba {
    fn default() -> Self {
        Self::new()
    }
}

impl Gba {
    /// Create a new GBA console ready for [`Gba::load_rom`].
    #[must_use]
    pub fn new() -> Self {
        let mut gba = Self { cpu: Arm7Tdmi::new(), state: GbaState::new(), rom_sha1: [0; 20] };
        gba.reset();
        gba
    }

    /// Load a GBA cartridge ROM image and reset the console.
    pub fn load_rom(&mut self, rom: &[u8]) {
        self.rom_sha1 = sha1_digest(rom);
        self.state.load_rom(rom);
        self.reset();
    }

    /// Hard-reset the console while preserving the loaded cartridge ROM and save memory.
    pub fn reset(&mut self) {
        self.cpu.reset(&mut self.state);
        self.state.timing.interrupt();
    }

    /// Advance the console by one full video frame (`280,896` master cycles ≈ `59.7275 Hz`).
    ///
    /// `buttons` is an active-high bitmask using the constants in [`button`].
    pub fn run_frame(&mut self, buttons: u16) {
        self.state.keys_active = buttons & 0x03FF;
        self.state.audio.out_buffer.clear();

        let frame_counter = self.state.video.frame_counter;
        let start_cycle = self.state.timing.current_time(self.cpu.cycles) as u32;
        let limit = (VIDEO_TOTAL_LENGTH + VIDEO_HORIZONTAL_LENGTH) as u32;

        if self.state.cpu_overclock_percent <= 100 {
            while self.state.video.frame_counter == frame_counter
                && (self.state.timing.current_time(self.cpu.cycles) as u32)
                    .wrapping_sub(start_cycle)
                    < limit
            {
                self.cpu.run_loop(&mut self.state);
            }
        } else {
            let percent = i64::from(self.state.cpu_overclock_percent);
            while self.state.video.frame_counter == frame_counter
                && (self.state.timing.current_time(self.cpu.cycles) as u32)
                    .wrapping_sub(start_cycle)
                    < limit
            {
                if self.cpu.halted
                    || self.state.cpu_blocked
                    || self.cpu.cycles >= self.cpu.next_event
                {
                    self.state.process_events(&mut self.cpu);
                    continue;
                }
                let before_master = self.state.timing.master_cycles;
                let before_cycles = self.cpu.cycles;
                let before_wait = self.state.wait_loop.stage;
                self.cpu.step(&mut self.state);
                if self.state.timing.master_cycles == before_master
                    && !self.cpu.halted
                    && !self.state.cpu_blocked
                    && self.cpu.cycles > before_cycles
                {
                    let raw = i64::from(self.cpu.cycles - before_cycles);
                    let is_wait_skip =
                        raw > 64 && (before_wait >= 2 || self.state.wait_loop.stage >= 2);
                    if !is_wait_skip {
                        let num = raw * 100 + i64::from(self.state.cpu_overclock_rem);
                        let scaled = (num / percent) as i32;
                        self.state.cpu_overclock_rem = (num % percent) as u32;
                        self.cpu.cycles = before_cycles + scaled;
                    }
                }
            }
        }
    }

    /// Latest rendered video frame (`240 * 160` RGBA8888 pixels packed as `0xFFBBGGRR`).
    #[must_use]
    #[inline]
    pub fn frame(&self) -> &[u32] {
        &self.state.video.framebuffer
    }

    /// Latest rendered video frame as raw RGBA8888 bytes (`240 * 160 * 4`).
    #[must_use]
    pub fn frame_rgba_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.state.video.framebuffer.len() * 4);
        for &px in &self.state.video.framebuffer {
            out.extend_from_slice(&px.to_le_bytes());
        }
        out
    }

    /// Interleaved stereo `i16` audio samples generated during the most recent [`Gba::run_frame`].
    #[must_use]
    #[inline]
    pub fn samples(&self) -> &[i16] {
        &self.state.audio.out_buffer
    }

    /// Configure the host audio sample rate in Hz (default `48,000`).
    pub fn set_sample_rate(&mut self, rate: u32) {
        self.state.audio.output_rate = rate.max(8_000);
        self.state.audio.recompute_resample_step();
    }

    /// Toggle headless mode (skips pixel rasterization and audio resampling for fast sweeps).
    pub fn set_headless(&mut self, headless: bool) {
        self.state.video.headless = headless;
        self.state.audio.headless = headless;
        if !headless {
            self.state.video.mark_all_dirty();
        }
    }

    /// Exact hardware frame rate in Hz.
    #[must_use]
    pub const fn frame_rate() -> f64 {
        FRAME_RATE
    }

    /// Current save chip type.
    #[must_use]
    pub const fn save_type(&self) -> SaveType {
        self.state.savedata.kind
    }

    /// Size of battery-backed save data in bytes (`0` if none initialized yet).
    #[must_use]
    pub fn battery_size(&self) -> usize {
        self.state.savedata.data.len()
    }

    /// Export battery-backed save data bytes.
    #[must_use]
    pub fn save_battery(&self) -> Vec<u8> {
        self.state.savedata.export()
    }

    /// Import previously saved battery data bytes.
    pub fn load_battery(&mut self, bytes: &[u8]) {
        self.state.savedata.import(bytes);
    }

    /// Whether battery-backed save data has been modified since the last [`Gba::clear_battery_dirty`].
    #[must_use]
    pub const fn battery_dirty(&self) -> bool {
        self.state.savedata.dirty
    }

    /// Clear the battery-dirty flag after flushing save data to disk.
    pub fn clear_battery_dirty(&mut self) {
        self.state.savedata.dirty = false;
    }

    /// Whether the loaded cartridge includes a rumble motor.
    #[must_use]
    pub const fn has_rumble(&self) -> bool {
        (self.state.hw.devices & HW_RUMBLE) != 0
    }

    /// Enable or disable rumble feedback output.
    pub fn set_rumble(&mut self, enabled: bool) {
        self.state.rumble_enabled = enabled;
        if !enabled {
            self.state.rumble_strength = 0.0;
        }
    }

    /// Rumble intensity (`0.0..=1.0`) integrated over the last frame.
    #[must_use]
    pub const fn rumble(&self) -> f32 {
        self.state.rumble_strength
    }

    /// Set the Boktai solar sensor brightness level (`0` = dark, `10` = full sunlight).
    pub fn set_solar_level(&mut self, level: u8) {
        let clamped = level.min(10);
        self.state.hw.light_level = clamped;
        self.state.hw.light_sample =
            crate::gpio::CartridgeHardware::solar_sample_for_level(clamped);
    }

    /// Current Boktai solar sensor brightness level (`0..=10`).
    #[must_use]
    pub const fn solar_level(&self) -> u8 {
        self.state.hw.light_level
    }

    /// Override S-3511A RTC presence (`0` = Auto, `1` = Force On, `2` = Off).
    pub fn set_rtc_mode(&mut self, mode: u8) {
        match mode {
            1 => {
                if (self.state.hw.devices & HW_RTC) == 0 {
                    self.state.hw.init_rtc();
                }
            }
            2 => {
                self.state.hw.devices &= !HW_RTC;
            }
            _ => {
                if (self.state.hw.detected_devices & HW_RTC) != 0 {
                    if (self.state.hw.devices & HW_RTC) == 0 {
                        self.state.hw.init_rtc();
                    }
                } else {
                    self.state.hw.devices &= !HW_RTC;
                }
            }
        }
    }

    /// Override Game Boy Player / cartridge rumble hardware presence (`0` = Auto, `1` = On, `2` = Off).
    pub fn set_gbp_rumble_mode(&mut self, mode: u8) {
        match mode {
            1 => self.state.hw.devices |= HW_RUMBLE,
            2 => {
                self.state.hw.devices &= !HW_RUMBLE;
                self.state.rumble_strength = 0.0;
            }
            _ => {
                if (self.state.hw.detected_devices & HW_RUMBLE) != 0 {
                    self.state.hw.devices |= HW_RUMBLE;
                } else {
                    self.state.hw.devices &= !HW_RUMBLE;
                    self.state.rumble_strength = 0.0;
                }
            }
        }
    }

    /// Set CPU clock speed multiplier percentage (`100` = exact stock 16.78 MHz, up to `400`).
    ///
    /// Scales only ARM7TDMI instruction execution rate while keeping master timing, PPU scanlines,
    /// timers, DMA, Direct Sound FIFOs, and PSG audio locked to exact stock 16,777,216 Hz.
    pub fn set_cpu_overclock_percent(&mut self, percent: u32) {
        let clamped = percent.clamp(100, 400);
        self.state.cpu_overclock_percent = clamped;
        if clamped == 100 {
            self.state.cpu_overclock_rem = 0;
        }
    }

    /// Set PPU debug layer enable mask (bits 0..=3 = BG0..=BG3, bit 4 = OBJ; default `0x1F`).
    pub fn set_layer_mask(&mut self, mask: u8) {
        let masked = mask & 0x1F;
        if self.state.video.layer_mask != masked {
            self.state.video.layer_mask = masked;
            self.state.video.mark_all_dirty();
        }
    }

    /// Lift the per-scanline hardware OBJ cycle limit when `enabled` is true.
    pub fn set_no_sprite_limit(&mut self, enabled: bool) {
        if self.state.video.no_sprite_limit != enabled {
            self.state.video.no_sprite_limit = enabled;
            self.state.video.mark_all_dirty();
        }
    }

    /// Set APU debug channel enable mask (bits 0..=3 = PSG Ch1..=Ch4, bit 4 = FIFO A, bit 5 = FIFO B).
    pub fn set_audio_channel_mask(&mut self, mask: u8) {
        self.state.audio.channel_mask = mask & 0x3F;
    }

    /// SHA-1 digest of the loaded ROM.
    #[must_use]
    pub const fn rom_sha1(&self) -> [u8; 20] {
        self.rom_sha1
    }

    /// Total frames completed since power-on or last reset.
    #[must_use]
    pub const fn frame_count(&self) -> u64 {
        self.state.total_frames
    }

    /// Read-only view of 256 KiB External WRAM (`0x0200_0000`).
    #[must_use]
    pub fn ewram(&self) -> &[u8] {
        &*self.state.ewram
    }

    /// Mutable view of 256 KiB External WRAM (`0x0200_0000`).
    pub fn ewram_mut(&mut self) -> &mut [u8] {
        &mut *self.state.ewram
    }

    /// Read-only view of 32 KiB Internal WRAM (`0x0300_0000`).
    #[must_use]
    pub fn iwram(&self) -> &[u8] {
        &*self.state.iwram
    }

    /// Mutable view of 32 KiB Internal WRAM (`0x0300_0000`).
    pub fn iwram_mut(&mut self) -> &mut [u8] {
        &mut *self.state.iwram
    }

    /// Read-only view of 96 KiB VRAM (`0x0600_0000`).
    #[must_use]
    pub fn vram(&self) -> &[u8] {
        &*self.state.video.vram
    }

    /// Read-only view of 1 KiB Palette RAM (`0x0500_0000`, 512 BGR555 halfwords).
    #[must_use]
    pub fn palette(&self) -> &[u16] {
        &self.state.video.palette
    }

    /// Read-only view of 1 KiB OAM (`0x0700_0000`, 512 halfwords).
    #[must_use]
    pub fn oam(&self) -> &[u16] {
        &self.state.video.oam
    }

    /// Read-only view of the 16-bit I/O registers (`0x0400_0000..0x0400_0400`).
    #[must_use]
    pub fn io_regs(&self) -> &[u16] {
        &self.state.io
    }

    /// Read-only view of the ARM7TDMI CPU state (for diagnostics / tests).
    #[must_use]
    pub const fn cpu(&self) -> &Arm7Tdmi {
        &self.cpu
    }
}

/// Minimal FIPS 180-4 SHA-1 for ROM identification (zero external dependency).
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let (chunks, rem) = data.as_chunks::<64>();
    let mut process_block = |block: &[u8; 64]| {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp =
                a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    };

    for block in chunks {
        process_block(block);
    }

    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    let total_tail = if rem.len() < 56 { 64 } else { 128 };
    tail[total_tail - 8..total_tail].copy_from_slice(&bit_len.to_be_bytes());
    let first: &[u8; 64] = tail[..64].try_into().expect("first tail block");
    process_block(first);
    if total_tail == 128 {
        let second: &[u8; 64] = tail[64..128].try_into().expect("second tail block");
        process_block(second);
    }

    let mut out = [0u8; 20];
    for (i, &word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid GBA ROM that configures Mode 3, paints a red pixel at (0, 0),
    /// and spins cleanly in an infinite loop.
    fn minimal_mode3_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        let program: &[u32] = &[
            // 0x08000000: mov r0, #0x04000000
            0xE3A0_0301,
            // mov r1, #0x0400 ; orr r1, r1, #0x03  (DISPCNT = Mode 3 + BG2)
            0xE3A0_1B01,
            0xE381_1003,
            // strh r1, [r0]
            0xE1C0_10B0,
            // mov r2, #0x06000000
            0xE3A0_2406,
            // mov r3, #0x001F (pure red in BGR555)
            0xE3A0_301F,
            // strh r3, [r2]
            0xE1C2_30B0,
            // b . (infinite loop)
            0xEAFF_FFFE,
        ];
        for (i, &insn) in program.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&insn.to_le_bytes());
        }
        rom
    }

    #[test]
    fn boots_mode3_and_renders_pixel() {
        let mut gba = Gba::new();
        gba.load_rom(&minimal_mode3_rom());
        for _ in 0..3 {
            gba.run_frame(0);
        }
        // Pixel (0, 0) should be pure red (0xFF0000FF in little-endian RGBA8888 0xFFBBGGRR).
        assert_eq!(gba.frame()[0], 0xFF00_00FF);
        // Pixel (1, 0) should be black (0xFF000000).
        assert_eq!(gba.frame()[1], 0xFF00_0000);
        assert!(!gba.samples().is_empty());
    }

    #[test]
    fn savestate_roundtrip_is_deterministic() {
        let mut gba = Gba::new();
        gba.load_rom(&minimal_mode3_rom());
        for _ in 0..2 {
            gba.run_frame(0);
        }
        let saved = gba.save_state();
        gba.run_frame(button::A);
        let after_a_frame = gba.frame().to_vec();
        let after_a_ewram = gba.ewram().to_vec();
        let after_a_iwram = gba.iwram().to_vec();

        gba.load_state(&saved).expect("savestate load");
        gba.run_frame(button::A);
        assert_eq!(gba.frame(), &after_a_frame[..]);
        assert_eq!(gba.ewram(), &after_a_ewram[..]);
        assert_eq!(gba.iwram(), &after_a_iwram[..]);
    }

    #[test]
    fn cpu_overclock_speeds_up_cpu_without_altering_audio_rate() {
        // Counter loop in ROM: increments r0 every iteration and stores it at IWRAM[0].
        let mut rom = vec![0u8; 0x400];
        let program: &[u32] = &[
            0xE3A0_1403, // mov r1, #0x03000000 (IWRAM)
            0xE3A0_0000, // mov r0, #0
            0xE280_0001, // add r0, r0, #1
            0xE581_0000, // str r0, [r1]
            0xEAFF_FFFC, // b -8 (back to add)
        ];
        for (i, &insn) in program.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&insn.to_le_bytes());
        }

        let run = |pct: u32| -> (u32, usize) {
            let mut gba = Gba::new();
            gba.load_rom(&rom);
            gba.set_cpu_overclock_percent(pct);
            for _ in 0..3 {
                gba.run_frame(0);
            }
            let count = u32::from_le_bytes(gba.iwram()[..4].try_into().unwrap());
            (count, gba.samples().len())
        };

        let (count_100, samples_100) = run(100);
        let (count_200, samples_200) = run(200);
        let (count_400, samples_400) = run(400);

        // Audio sample count per frame must remain identical to stock (no pitch/tempo shift).
        assert_eq!(samples_200, samples_100);
        assert_eq!(samples_400, samples_100);
        // CPU executes roughly 2x / 4x more loop iterations per frame.
        assert!(
            count_200 > (count_100 * 18) / 10 && count_200 < (count_100 * 22) / 10,
            "expected ~2x iterations at 200%: stock={count_100}, oc200={count_200}"
        );
        assert!(
            count_400 > (count_100 * 35) / 10 && count_400 < (count_100 * 44) / 10,
            "expected ~4x iterations at 400%: stock={count_100}, oc400={count_400}"
        );
    }
}

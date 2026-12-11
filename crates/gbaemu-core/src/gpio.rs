//! Cartridge GPIO devices (S-3511A RTC, rumble motor, solar sensor, gyro, tilt), ported from
//! mGBA's `src/gba/cart/gpio.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2021 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

/// GPIO register offsets inside ROM0 (`0x0800_00C4..=0x0800_00C8`).
pub const GPIO_REG_DATA: u32 = 0xC4;
pub const GPIO_REG_DIRECTION: u32 = 0xC6;
pub const GPIO_REG_CONTROL: u32 = 0xC8;

/// Hardware device flags.
pub const HW_RTC: u32 = 1 << 0;
pub const HW_RUMBLE: u32 = 1 << 1;
pub const HW_LIGHT_SENSOR: u32 = 1 << 2;
pub const HW_GYRO: u32 = 1 << 3;
pub const HW_TILT: u32 = 1 << 4;
pub const HW_GPIO: u32 = HW_RTC | HW_RUMBLE | HW_LIGHT_SENSOR | HW_GYRO;

const RTC_BYTES: [i32; 8] = [0, 0, 7, 0, 1, 0, 3, 0];
const RTC_RESET: u8 = 0;
const RTC_DATETIME: u8 = 2;
const RTC_CONTROL: u8 = 4;
const RTC_TIME: u8 = 6;

/// S-3511A Real-Time Clock state (driven deterministically from elapsed emulated seconds).
#[derive(Debug, Clone)]
pub struct RtcState {
    pub bytes_remaining: i32,
    pub bits_read: i32,
    pub bits: u8,
    pub command_active: bool,
    pub sck_edge: bool,
    pub sio_output: bool,
    pub command: u8,
    pub control: u8,
    /// Latched BCD date/time: `[year, month, day, wday, hour, min, sec]`.
    pub time: [u8; 7],
    /// Base Unix timestamp (seconds) for deterministic RTC progression.
    pub base_unix_secs: i64,
}

impl Default for RtcState {
    fn default() -> Self {
        Self {
            bytes_remaining: 0,
            bits_read: 0,
            bits: 0,
            command_active: false,
            sck_edge: true,
            sio_output: true,
            command: 0,
            control: 0x40,
            time: [0; 7],
            // Fixed deterministic default epoch: 2026-01-01 12:00:00 UTC.
            base_unix_secs: 1_767_268_800,
        }
    }
}

/// Boktai solar sensor threshold table mapping level `0..=10` to counter thresholds.
/// Level 0 (`0xFF`) is complete darkness; level 10 (`0x50`) is full sunlight.
const SOLAR_LEVEL_SAMPLES: [u8; 11] =
    [0xFF, 0xE9, 0xD7, 0xC6, 0xB5, 0xA4, 0x93, 0x82, 0x71, 0x60, 0x50];

/// Cartridge GPIO hardware controller.
#[derive(Debug, Clone)]
pub struct CartridgeHardware {
    pub devices: u32,
    /// Devices detected from cartridge header/SDK strings before user overrides.
    pub detected_devices: u32,
    /// Solar sensor brightness level (`0` = dark, `10` = full sun).
    pub light_level: u8,
    pub read_write: bool,
    pub write_latch: u8,
    pub pin_state: u8,
    pub direction: u8,
    pub rtc: RtcState,
    pub light_counter: u16,
    pub light_edge: bool,
    pub light_sample: u8,
    pub gyro_sample: u16,
    pub gyro_edge: bool,
    pub tilt_x: u16,
    pub tilt_y: u16,
    pub tilt_state: u8,
    /// Whether the rumble pin is currently driven high.
    pub rumble_active: bool,
    /// Accumulated rumble-on cycles in the current frame.
    pub rumble_on_cycles: u32,
    /// Master cycle timestamp of the last rumble state change.
    pub rumble_last_cycle: i32,
}

impl Default for CartridgeHardware {
    fn default() -> Self {
        Self::new()
    }
}

impl CartridgeHardware {
    /// Create a cleared GPIO controller.
    #[must_use]
    pub fn new() -> Self {
        Self {
            devices: 0,
            detected_devices: 0,
            light_level: 0,
            read_write: false,
            write_latch: 0,
            pin_state: 0,
            direction: 0,
            rtc: RtcState::default(),
            light_counter: 0,
            light_edge: false,
            light_sample: 0xFF,
            gyro_sample: 0,
            gyro_edge: false,
            tilt_x: 0xFFF,
            tilt_y: 0xFFF,
            tilt_state: 0,
            rumble_active: false,
            rumble_on_cycles: 0,
            rumble_last_cycle: 0,
        }
    }

    /// Reset transient GPIO register state.
    pub fn reset(&mut self) {
        self.read_write = false;
        self.write_latch = 0;
        self.pin_state = 0;
        self.direction = 0;
        self.light_counter = 0;
        self.light_edge = false;
        self.light_sample = Self::solar_sample_for_level(self.light_level);
        self.gyro_sample = 0;
        self.gyro_edge = false;
        self.tilt_x = 0xFFF;
        self.tilt_y = 0xFFF;
        self.tilt_state = 0;
        self.rumble_active = false;
        self.rumble_on_cycles = 0;
        self.rumble_last_cycle = 0;
    }

    /// Enable S-3511A RTC on GPIO.
    pub fn init_rtc(&mut self) {
        self.devices |= HW_RTC;
        let base = self.rtc.base_unix_secs;
        self.rtc = RtcState { base_unix_secs: base, ..RtcState::default() };
    }

    /// Read a GPIO register (`0xC4`, `0xC6`, `0xC8`).
    pub fn read_gpio(&self, reg: u32) -> u16 {
        if !self.read_write {
            return 0;
        }
        match reg {
            GPIO_REG_DATA => u16::from(self.pin_state),
            GPIO_REG_DIRECTION => u16::from(self.direction),
            GPIO_REG_CONTROL => u16::from(self.read_write),
            _ => 0,
        }
    }

    /// Write a GPIO register (`0xC4`, `0xC6`, `0xC8`).
    pub fn write_gpio(&mut self, reg: u32, value: u16, elapsed_secs: i64, now_cycles: i32) {
        match reg {
            GPIO_REG_DATA => {
                self.write_latch = (value & 0xF) as u8;
                self.pin_state &= !self.direction;
                self.pin_state |= self.write_latch & self.direction;
                self.read_pins(elapsed_secs, now_cycles);
            }
            GPIO_REG_DIRECTION => {
                self.direction = (value & 0xF) as u8;
                self.pin_state &= !self.direction;
                self.pin_state |= self.write_latch & self.direction;
                self.read_pins(elapsed_secs, now_cycles);
            }
            GPIO_REG_CONTROL => {
                self.read_write = (value & 1) != 0;
            }
            _ => {}
        }
    }

    fn output_pins(&mut self, pins: u8) {
        self.pin_state &= self.direction;
        self.pin_state |= pins & !self.direction & 0xF;
    }

    fn read_pins(&mut self, elapsed_secs: i64, now_cycles: i32) {
        if (self.devices & HW_RTC) != 0 {
            self.rtc_read_pins(elapsed_secs);
        }
        if (self.devices & HW_RUMBLE) != 0 {
            let on = (self.pin_state & 8) != 0;
            if self.rumble_active {
                let dt = now_cycles.wrapping_sub(self.rumble_last_cycle).max(0) as u32;
                self.rumble_on_cycles = self.rumble_on_cycles.saturating_add(dt);
            }
            self.rumble_active = on;
            self.rumble_last_cycle = now_cycles;
        }
        if (self.devices & HW_LIGHT_SENSOR) != 0 {
            self.light_read_pins();
        }
    }

    fn rtc_read_pins(&mut self, elapsed_secs: i64) {
        self.output_pins(self.pin_state & 2);
        if (self.pin_state & 4) == 0 {
            self.rtc.bits_read = 0;
            self.rtc.bytes_remaining = 0;
            self.rtc.command_active = false;
            self.rtc.command = 0;
            self.rtc.sck_edge = true;
            self.rtc.sio_output = true;
            self.output_pins(2);
            return;
        }

        if !self.rtc.command_active {
            self.output_pins(2);
            if (self.pin_state & 1) == 0 {
                let bit = (self.pin_state & 2) >> 1;
                self.rtc.bits &= !(1 << self.rtc.bits_read);
                self.rtc.bits |= bit << self.rtc.bits_read;
            }
            if !self.rtc.sck_edge && (self.pin_state & 1) != 0 {
                self.rtc.bits_read += 1;
                if self.rtc.bits_read == 8 {
                    self.rtc_begin_command(elapsed_secs);
                }
            }
        } else if (self.rtc.command & 0x80) == 0 {
            // Writing to RTC
            self.output_pins(2);
            if (self.pin_state & 1) == 0 {
                let bit = (self.pin_state & 2) >> 1;
                self.rtc.bits &= !(1 << self.rtc.bits_read);
                self.rtc.bits |= bit << self.rtc.bits_read;
            }
            if !self.rtc.sck_edge && (self.pin_state & 1) != 0 {
                let cur = (self.rtc.bits >> self.rtc.bits_read) & 1;
                let sio = (self.pin_state & 2) >> 1;
                if (cur ^ sio) != 0 {
                    self.rtc.bits &= !(1 << self.rtc.bits_read);
                }
                self.rtc.bits_read += 1;
                if self.rtc.bits_read == 8 {
                    self.rtc_process_byte();
                }
            }
        } else {
            // Reading from RTC
            if self.rtc.sck_edge && (self.pin_state & 1) == 0 {
                self.rtc.sio_output = self.rtc_output();
                self.rtc.bits_read += 1;
                if self.rtc.bits_read == 8 {
                    self.rtc.bytes_remaining -= 1;
                    if self.rtc.bytes_remaining <= 0 {
                        let cmd = ((self.rtc.command >> 4) & 7) as usize;
                        self.rtc.bytes_remaining = RTC_BYTES[cmd];
                    }
                    self.rtc.bits_read = 0;
                }
            }
            self.output_pins(u8::from(self.rtc.sio_output) << 1);
        }

        self.rtc.sck_edge = (self.pin_state & 1) != 0;
    }

    fn rtc_begin_command(&mut self, elapsed_secs: i64) {
        let cmd_byte = self.rtc.bits;
        if (cmd_byte & 0x0F) == 0x06 {
            let cmd = (cmd_byte >> 4) & 7;
            self.rtc.command = cmd_byte;
            self.rtc.bytes_remaining = RTC_BYTES[cmd as usize];
            self.rtc.command_active = true;
            match cmd {
                RTC_RESET => self.rtc.control = 0,
                RTC_DATETIME | RTC_TIME => self.rtc_update_clock(elapsed_secs),
                _ => {}
            }
        }
        self.rtc.bits = 0;
        self.rtc.bits_read = 0;
    }

    fn rtc_process_byte(&mut self) {
        let cmd = (self.rtc.command >> 4) & 7;
        if cmd == RTC_CONTROL {
            self.rtc.control = self.rtc.bits;
        }
        self.rtc.bits = 0;
        self.rtc.bits_read = 0;
        self.rtc.bytes_remaining -= 1;
        if self.rtc.bytes_remaining <= 0 {
            self.rtc.bytes_remaining = RTC_BYTES[cmd as usize];
        }
    }

    fn rtc_output(&self) -> bool {
        let cmd = (self.rtc.command >> 4) & 7;
        let out_byte = match cmd {
            RTC_CONTROL => self.rtc.control,
            RTC_DATETIME | RTC_TIME => {
                let idx = (7 - self.rtc.bytes_remaining).clamp(0, 6) as usize;
                self.rtc.time[idx]
            }
            _ => 0xFF,
        };
        ((out_byte >> self.rtc.bits_read) & 1) != 0
    }

    fn rtc_update_clock(&mut self, elapsed_secs: i64) {
        let secs = self.rtc.base_unix_secs.wrapping_add(elapsed_secs).max(0);
        let (year, month, day, wday, hour, min, sec) = unix_to_calendar(secs);
        self.rtc.time[0] = to_bcd((year - 2000).clamp(0, 99) as u32);
        self.rtc.time[1] = to_bcd(month);
        self.rtc.time[2] = to_bcd(day);
        self.rtc.time[3] = to_bcd(wday);
        if (self.rtc.control & 0x40) != 0 {
            self.rtc.time[4] = to_bcd(hour);
        } else {
            self.rtc.time[4] = to_bcd(hour % 12);
        }
        self.rtc.time[5] = to_bcd(min);
        self.rtc.time[6] = to_bcd(sec);
    }

    /// Maps solar sensor level (`0..=10`) to the GPIO counter threshold sample.
    #[inline]
    #[must_use]
    pub const fn solar_sample_for_level(level: u8) -> u8 {
        let idx = if level > 10 { 10 } else { level as usize };
        SOLAR_LEVEL_SAMPLES[idx]
    }

    fn light_read_pins(&mut self) {
        if (self.pin_state & 4) != 0 {
            return;
        }
        if (self.pin_state & 2) != 0 {
            self.light_counter = 0;
            self.light_edge = true;
            self.light_sample = Self::solar_sample_for_level(self.light_level);
        }
        if (self.pin_state & 1) != 0 && self.light_edge {
            self.light_counter = self.light_counter.wrapping_add(1);
        }
        self.light_edge = (self.pin_state & 1) == 0;
        let send_bit = u8::from(self.light_counter >= u16::from(self.light_sample));
        self.output_pins((send_bit << 3) | (self.pin_state & 7));
    }

    /// Write tilt sensor register (at SRAM offset `0x8000..=0x8500`).
    pub fn write_tilt(&mut self, offset: u32, value: u8) {
        match offset {
            0x8000 if value == 0x55 => self.tilt_state = 1,
            0x8100 if value == 0xAA && self.tilt_state == 1 => {
                self.tilt_state = 0;
                self.tilt_x = 0x3A0;
                self.tilt_y = 0x3A0;
            }
            _ => {}
        }
    }

    /// Read tilt sensor register (at SRAM offset `0x8200..=0x8500`).
    pub fn read_tilt(&self, offset: u32) -> u8 {
        match offset {
            0x8200 => (self.tilt_x & 0xFF) as u8,
            0x8300 => (((self.tilt_x >> 8) & 0xF) | 0x80) as u8,
            0x8400 => (self.tilt_y & 0xFF) as u8,
            0x8500 => ((self.tilt_y >> 8) & 0xF) as u8,
            _ => 0xFF,
        }
    }
}

#[inline]
fn to_bcd(value: u32) -> u8 {
    let ones = value % 10;
    let tens = (value / 10) % 10;
    ((tens << 4) | ones) as u8
}

/// Howard Hinnant's civil-from-days algorithm: pure deterministic UTC calendar breakdown.
fn unix_to_calendar(secs: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let wday = (days + 4).rem_euclid(7) as u32;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = y + i64::from(m <= 2);
    (year, m, d, wday, hour, min, sec)
}

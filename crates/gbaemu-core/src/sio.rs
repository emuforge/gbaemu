//! Serial I/O (SIO) register state and single-console transfer completion, ported from mGBA's
//! `src/gba/sio.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::io::{RCNT_INITIAL, REG_SIOMULTI0, REG_SIOMULTI1, REG_SIOMULTI2, REG_SIOMULTI3, reg};
use crate::timing::{EventKind, Timing};

const SIO_CYCLES_MULTI_1: [i32; 4] = [31_976, 8_378, 5_750, 3_140];

/// Serial I/O mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SioMode {
    Normal8 = 0,
    Normal32 = 1,
    Multi = 2,
    Uart = 3,
    Gpio = 8,
    Joybus = 12,
}

/// Serial I/O controller state.
#[derive(Debug, Clone)]
pub struct Sio {
    pub rcnt: u16,
    pub siocnt: u16,
    pub mode: SioMode,
}

impl Default for Sio {
    fn default() -> Self {
        Self::new()
    }
}

impl Sio {
    #[must_use]
    pub const fn new() -> Self {
        Self { rcnt: RCNT_INITIAL, siocnt: 0, mode: SioMode::Gpio }
    }

    pub fn reset(&mut self) {
        self.rcnt = RCNT_INITIAL;
        self.siocnt = 0;
        self.switch_mode();
    }

    fn switch_mode(&mut self) {
        let mode = ((self.rcnt & 0xC000) | (self.siocnt & 0x3000)) >> 12;
        self.mode = if mode < 8 {
            match mode & 3 {
                0 => SioMode::Normal8,
                1 => SioMode::Normal32,
                2 => SioMode::Multi,
                _ => SioMode::Uart,
            }
        } else if (mode & 0xC) == 0xC {
            SioMode::Joybus
        } else {
            SioMode::Gpio
        };
        if self.mode == SioMode::Multi {
            // Single console: ID == 0 -> SI pin cleared.
            self.rcnt &= !0x0004;
        }
    }

    pub fn write_rcnt(&mut self, value: u16) {
        self.rcnt &= 0x01FF;
        self.rcnt |= value & 0xC000;
        self.switch_mode();
        if self.mode == SioMode::Gpio {
            self.rcnt = (self.rcnt & 0xC000) | (value & 0x01FF);
        } else {
            self.rcnt = (self.rcnt & 0xC00F) | (value & 0x01F0);
        }
    }

    pub fn write_siocnt(
        &mut self,
        mut value: u16,
        io: &mut [u16],
        timing: &mut Timing,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        if ((value ^ self.siocnt) & 0x3000) != 0 {
            self.siocnt = value & 0x3000;
            self.switch_mode();
        }
        match self.mode {
            SioMode::Multi => {
                value &= 0xFF83;
                value |= 0x0004; // slave = !connected (true)
                value |= self.siocnt & 0x00FC;
                self.rcnt |= 0x0001; // SC high
                if (value & 0x0080) != 0 && (self.siocnt & 0x0080) == 0 {
                    io[reg(REG_SIOMULTI0)] = 0xFFFF;
                    io[reg(REG_SIOMULTI1)] = 0xFFFF;
                    io[reg(REG_SIOMULTI2)] = 0xFFFF;
                    io[reg(REG_SIOMULTI3)] = 0xFFFF;
                    self.rcnt &= !0x0001; // SC low during transfer
                    let cycles = self.transfer_cycles(value);
                    timing.deschedule(EventKind::Sio);
                    timing.schedule(EventKind::Sio, cycles, cpu_cycles, next_event);
                }
                value |= 0x0008; // ready
            }
            SioMode::Normal8 | SioMode::Normal32 => {
                if (value & 1) != 0 {
                    self.rcnt |= 0x0001;
                }
                if (value & 0x0080) != 0 && (self.siocnt & 0x0080) == 0 {
                    let cycles = self.transfer_cycles(value);
                    timing.deschedule(EventKind::Sio);
                    timing.schedule(EventKind::Sio, cycles, cpu_cycles, next_event);
                }
                value |= 0x0004; // SI high
            }
            _ => {}
        }
        self.siocnt = value;
    }

    fn transfer_cycles(&self, siocnt: u16) -> i32 {
        match self.mode {
            SioMode::Multi => SIO_CYCLES_MULTI_1[(siocnt & 3) as usize],
            SioMode::Normal8 => {
                if (siocnt & 2) != 0 {
                    64
                } else {
                    512
                }
            }
            SioMode::Normal32 => {
                if (siocnt & 2) != 0 {
                    256
                } else {
                    2048
                }
            }
            _ => 512,
        }
    }

    /// Complete a scheduled SIO transfer; returns `true` if an SIO IRQ should fire.
    pub fn finish_transfer(&mut self) -> bool {
        self.siocnt &= !0x0080;
        if self.mode == SioMode::Multi {
            self.rcnt |= 0x0001;
        }
        (self.siocnt & 0x4000) != 0
    }
}

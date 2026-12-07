//! Cartridge save memory (SRAM, Flash 64K/128K, EEPROM 512B/8KB), ported from mGBA's
//! `src/gba/savedata.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::timing::{EventKind, Timing};

/// Save memory size constants (bytes).
pub const SIZE_SRAM: usize = 0x8000;
pub const SIZE_SRAM512: usize = 0x4000;
pub const SIZE_FLASH512: usize = 0x10000;
pub const SIZE_FLASH1M: usize = 0x20000;
pub const SIZE_EEPROM512: usize = 0x200;
pub const SIZE_EEPROM: usize = 0x2000;

const FLASH_ERASE_CYCLES: i32 = 30_000;
const FLASH_PROGRAM_CYCLES: i32 = 650;
const EEPROM_SETTLE_CYCLES: i32 = 115_000;

const FLASH_BASE_HI: u16 = 0x5555;
const FLASH_BASE_LO: u16 = 0x2AAA;

const FLASH_PANASONIC_MN63F805MNP: u16 = 0x1B32;
const FLASH_SANYO_LE26FV10N1TS: u16 = 0x1362;

const FLASH_STATE_RAW: u8 = 0;
const FLASH_STATE_START: u8 = 1;
const FLASH_STATE_CONTINUE: u8 = 2;

const FLASH_CMD_NONE: u8 = 0x00;
const FLASH_CMD_START: u8 = 0xAA;
const FLASH_CMD_CONTINUE: u8 = 0x55;
const FLASH_CMD_ERASE_CHIP: u8 = 0x10;
const FLASH_CMD_ERASE_SECTOR: u8 = 0x30;
const FLASH_CMD_ERASE: u8 = 0x80;
const FLASH_CMD_ID: u8 = 0x90;
const FLASH_CMD_PROGRAM: u8 = 0xA0;
const FLASH_CMD_SWITCH_BANK: u8 = 0xB0;
const FLASH_CMD_TERMINATE: u8 = 0xF0;

const EEPROM_CMD_NULL: u8 = 0;
const EEPROM_CMD_PENDING: u8 = 1;
const EEPROM_CMD_WRITE: u8 = 2;
const EEPROM_CMD_READ_PENDING: u8 = 3;
const EEPROM_CMD_READ: u8 = 4;

/// Cartridge save chip type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SaveType {
    /// Detect dynamically on first save-region access.
    Autodetect = 0,
    /// Explicitly no save chip.
    None = 1,
    /// 32 KiB SRAM / FRAM.
    Sram = 2,
    /// 64 KiB Flash (512 Kbit).
    Flash512 = 3,
    /// 128 KiB Flash (1 Mbit, 2 banks).
    Flash1M = 4,
    /// 512 B or 8 KiB EEPROM (starts as 512 B, upgrades to 8 KiB on 14-bit address).
    Eeprom = 5,
    /// 512 B EEPROM.
    Eeprom512 = 6,
    /// 16 KiB SRAM (half-size).
    Sram512 = 7,
}

impl SaveType {
    /// Decode from serialized tag.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Autodetect),
            1 => Some(Self::None),
            2 => Some(Self::Sram),
            3 => Some(Self::Flash512),
            4 => Some(Self::Flash1M),
            5 => Some(Self::Eeprom),
            6 => Some(Self::Eeprom512),
            7 => Some(Self::Sram512),
            _ => None,
        }
    }

    /// Backing storage size in bytes for this save type.
    pub const fn byte_size(self) -> usize {
        match self {
            Self::Sram => SIZE_SRAM,
            Self::Sram512 => SIZE_SRAM512,
            Self::Flash512 => SIZE_FLASH512,
            Self::Flash1M => SIZE_FLASH1M,
            Self::Eeprom => SIZE_EEPROM,
            Self::Eeprom512 => SIZE_EEPROM512,
            Self::None | Self::Autodetect => 0,
        }
    }

    /// Whether this save type is an EEPROM chip.
    #[inline(always)]
    pub const fn is_eeprom(self) -> bool {
        matches!(self, Self::Eeprom | Self::Eeprom512)
    }

    /// Whether this save type is a Flash chip.
    #[inline(always)]
    pub const fn is_flash(self) -> bool {
        matches!(self, Self::Flash512 | Self::Flash1M)
    }
}

/// Cartridge save memory controller.
#[derive(Debug, Clone)]
pub struct Savedata {
    /// Active save chip type.
    pub kind: SaveType,
    /// Backing storage (always sized to at least the chip's capacity when initialized).
    pub data: Vec<u8>,
    /// Current command state (EEPROM or Flash).
    pub command: u8,
    /// Flash 3-step command parser state.
    pub flash_state: u8,
    /// Active Flash 64 KiB bank (`0` or `1`).
    pub flash_bank: u8,
    /// Flash sector currently settling after an erase.
    pub settling: u16,
    /// EEPROM read bit countdown (68 -> 0).
    pub read_bits_remaining: u8,
    /// EEPROM read bit address.
    pub read_address: u32,
    /// EEPROM write bit address.
    pub write_address: u32,
    /// Set whenever save contents change (so the host app persists battery data).
    pub dirty: bool,
}

impl Default for Savedata {
    fn default() -> Self {
        Self::new()
    }
}

impl Savedata {
    /// Create uninitialized autodetect save state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kind: SaveType::Autodetect,
            data: Vec::new(),
            command: EEPROM_CMD_NULL,
            flash_state: FLASH_STATE_RAW,
            flash_bank: 0,
            settling: u16::MAX,
            read_bits_remaining: 0,
            read_address: 0,
            write_address: 0,
            dirty: false,
        }
    }

    /// Reset transient protocol state without erasing save contents.
    pub fn reset(&mut self) {
        self.command = EEPROM_CMD_NULL;
        self.flash_state = FLASH_STATE_RAW;
        self.flash_bank = 0;
        self.read_bits_remaining = 0;
    }

    /// Scan standard Nintendo SDK save-chip identification strings embedded in the cartridge ROM.
    /// Returns `(detected_save_type, has_rtc_string)`.
    pub fn detect_from_rom(rom: &[u8]) -> (SaveType, bool) {
        let mut save = SaveType::Autodetect;
        let mut has_rtc = false;
        // SDK strings are always 4-byte aligned in GBA ROMs.
        let mut i = 0;
        while i + 8 <= rom.len() {
            match &rom[i..i + 4] {
                b"EEPR" if rom[i..].starts_with(b"EEPROM_V") => {
                    if save == SaveType::Autodetect {
                        save = SaveType::Eeprom512;
                    }
                }
                b"SRAM" if rom[i..].starts_with(b"SRAM_V") || rom[i..].starts_with(b"SRAM_F_V") => {
                    if save == SaveType::Autodetect {
                        save = SaveType::Sram;
                    }
                }
                b"FLAS" => {
                    if rom[i..].starts_with(b"FLASH1M_V") {
                        save = SaveType::Flash1M;
                    } else if (rom[i..].starts_with(b"FLASH512_V")
                        || rom[i..].starts_with(b"FLASH_V"))
                        && save == SaveType::Autodetect
                    {
                        save = SaveType::Flash512;
                    }
                }
                b"SIIR" if rom[i..].starts_with(b"SIIRTC_V") => {
                    has_rtc = true;
                }
                _ => {}
            }
            i += 4;
        }
        (save, has_rtc)
    }

    /// Force a specific save chip type, allocating erased (`0xFF`) backing memory.
    pub fn force_type(&mut self, kind: SaveType) {
        self.kind = kind;
        self.reset();
        let alloc = match kind {
            SaveType::Flash512 | SaveType::Flash1M => SIZE_FLASH1M,
            SaveType::Eeprom512 | SaveType::Eeprom => SIZE_EEPROM,
            SaveType::Sram => SIZE_SRAM,
            SaveType::Sram512 => SIZE_SRAM512,
            SaveType::None | SaveType::Autodetect => 0,
        };
        if self.data.len() < alloc {
            self.data.resize(alloc, 0xFF);
        }
    }

    /// Ensure SRAM is initialized (on runtime autodetect).
    pub fn init_sram(&mut self) {
        if self.kind == SaveType::Autodetect {
            self.force_type(SaveType::Sram);
        }
    }

    /// Ensure Flash (default 512K) is initialized (on runtime autodetect).
    pub fn init_flash(&mut self) {
        if self.kind == SaveType::Autodetect {
            self.force_type(SaveType::Flash512);
        }
    }

    /// Ensure EEPROM (default 512B, auto-growing to 8KB) is initialized (on runtime autodetect).
    pub fn init_eeprom(&mut self) {
        if self.kind == SaveType::Autodetect {
            self.force_type(SaveType::Eeprom512);
        }
    }

    /// Current logical save size in bytes.
    pub const fn byte_size(&self) -> usize {
        self.kind.byte_size()
    }

    /// Return a copy of the logical save data for persistence.
    pub fn export(&self) -> Vec<u8> {
        let len = self.byte_size();
        if len == 0 || self.data.len() < len {
            return Vec::new();
        }
        self.data[..len].to_vec()
    }

    /// Load previously persisted save data into the cartridge.
    pub fn import(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self.kind == SaveType::Autodetect {
            let inferred = match bytes.len() {
                SIZE_EEPROM512 => SaveType::Eeprom512,
                SIZE_EEPROM => SaveType::Eeprom,
                SIZE_SRAM512 => SaveType::Sram512,
                SIZE_SRAM => SaveType::Sram,
                SIZE_FLASH512 => SaveType::Flash512,
                SIZE_FLASH1M => SaveType::Flash1M,
                _ => SaveType::Autodetect,
            };
            if inferred != SaveType::Autodetect {
                self.force_type(inferred);
            }
        } else if self.kind == SaveType::Eeprom512 && bytes.len() >= SIZE_EEPROM {
            self.force_type(SaveType::Eeprom);
        } else if self.kind == SaveType::Flash512 && bytes.len() >= SIZE_FLASH1M {
            self.force_type(SaveType::Flash1M);
        }
        let len = self.byte_size().min(bytes.len());
        if len > 0 && self.data.len() >= len {
            self.data[..len].copy_from_slice(&bytes[..len]);
        }
    }

    /// Read a byte from Flash memory.
    pub fn read_flash(&self, address: u16, timing: &Timing) -> u8 {
        if self.command == FLASH_CMD_ID {
            if self.kind == SaveType::Flash512 && address < 2 {
                return (FLASH_PANASONIC_MN63F805MNP >> (address * 8)) as u8;
            }
            if self.kind == SaveType::Flash1M && address < 2 {
                return (FLASH_SANYO_LE26FV10N1TS >> (address * 8)) as u8;
            }
        }
        let bank_off = usize::from(self.flash_bank) << 16;
        let idx = bank_off + usize::from(address);
        let byte = self.data.get(idx).copied().unwrap_or(0xFF);
        if timing.is_scheduled(EventKind::SaveDust) && (address >> 12) == self.settling {
            return (byte ^ 0x80) & 0x80;
        }
        byte
    }

    /// Write a command or data byte to Flash memory.
    pub fn write_flash(
        &mut self,
        address: u16,
        value: u8,
        timing: &mut Timing,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        match self.flash_state {
            FLASH_STATE_RAW => match self.command {
                FLASH_CMD_PROGRAM => {
                    let idx = (usize::from(self.flash_bank) << 16) + usize::from(address);
                    if idx < self.data.len() {
                        self.data[idx] = value;
                    }
                    self.dirty = true;
                    self.command = FLASH_CMD_NONE;
                    timing.deschedule(EventKind::SaveDust);
                    timing.schedule(
                        EventKind::SaveDust,
                        FLASH_PROGRAM_CYCLES,
                        cpu_cycles,
                        next_event,
                    );
                }
                FLASH_CMD_SWITCH_BANK => {
                    if address == 0 && value < 2 {
                        if value > 0 && self.kind == SaveType::Flash512 {
                            self.kind = SaveType::Flash1M;
                            if self.data.len() < SIZE_FLASH1M {
                                self.data.resize(SIZE_FLASH1M, 0xFF);
                            }
                        }
                        self.flash_bank = value;
                    }
                    self.command = FLASH_CMD_NONE;
                }
                _ => {
                    if address == FLASH_BASE_HI && value == FLASH_CMD_START {
                        self.flash_state = FLASH_STATE_START;
                    }
                }
            },
            FLASH_STATE_START => {
                if address == FLASH_BASE_LO && value == FLASH_CMD_CONTINUE {
                    self.flash_state = FLASH_STATE_CONTINUE;
                } else {
                    self.flash_state = FLASH_STATE_RAW;
                }
            }
            _ => {
                // FLASH_STATE_CONTINUE
                self.flash_state = FLASH_STATE_RAW;
                if address == FLASH_BASE_HI {
                    match self.command {
                        FLASH_CMD_NONE => match value {
                            FLASH_CMD_ERASE
                            | FLASH_CMD_ID
                            | FLASH_CMD_PROGRAM
                            | FLASH_CMD_SWITCH_BANK => {
                                self.command = value;
                            }
                            _ => {}
                        },
                        FLASH_CMD_ERASE => {
                            if value == FLASH_CMD_ERASE_CHIP {
                                let size = self.byte_size();
                                if size <= self.data.len() {
                                    self.data[..size].fill(0xFF);
                                }
                                self.dirty = true;
                            }
                            self.command = FLASH_CMD_NONE;
                        }
                        FLASH_CMD_ID => {
                            if value == FLASH_CMD_TERMINATE {
                                self.command = FLASH_CMD_NONE;
                            }
                        }
                        _ => {
                            self.command = FLASH_CMD_NONE;
                        }
                    }
                } else if self.command == FLASH_CMD_ERASE && value == FLASH_CMD_ERASE_SECTOR {
                    let sector_off =
                        (usize::from(self.flash_bank) << 16) + usize::from(address & !0x0FFF);
                    if sector_off + 0x1000 <= self.data.len() {
                        self.data[sector_off..sector_off + 0x1000].fill(0xFF);
                    }
                    self.dirty = true;
                    self.settling = address >> 12;
                    timing.deschedule(EventKind::SaveDust);
                    timing.schedule(
                        EventKind::SaveDust,
                        FLASH_ERASE_CYCLES,
                        cpu_cycles,
                        next_event,
                    );
                    self.command = FLASH_CMD_NONE;
                }
            }
        }
    }

    fn ensure_eeprom_size(&mut self, byte_index: usize) {
        if byte_index >= SIZE_EEPROM512 && self.kind != SaveType::Eeprom {
            self.kind = SaveType::Eeprom;
            if self.data.len() < SIZE_EEPROM {
                self.data.resize(SIZE_EEPROM, 0xFF);
            }
        }
    }

    /// Write a serial bit to EEPROM (typically via DMA3).
    pub fn write_eeprom(
        &mut self,
        value: u16,
        write_size: u32,
        timing: &mut Timing,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        match self.command {
            EEPROM_CMD_PENDING => {
                self.command = (self.command << 1) | ((value & 1) as u8);
                if self.command == EEPROM_CMD_WRITE {
                    self.write_address = 0;
                } else {
                    self.read_address = 0;
                }
            }
            EEPROM_CMD_WRITE => {
                if write_size > 65 {
                    self.write_address = (self.write_address << 1) | (u32::from(value & 1) << 6);
                } else if write_size == 1 {
                    self.command = EEPROM_CMD_NULL;
                } else {
                    let byte_idx = (self.write_address >> 3) as usize;
                    if byte_idx < SIZE_EEPROM {
                        self.ensure_eeprom_size(byte_idx);
                        let bit_pos = 7 - (self.write_address & 7);
                        let cur = self.data[byte_idx] & !(1 << bit_pos);
                        self.data[byte_idx] = cur | (((value & 1) as u8) << bit_pos);
                        self.dirty = true;
                        timing.deschedule(EventKind::SaveDust);
                        timing.schedule(
                            EventKind::SaveDust,
                            EEPROM_SETTLE_CYCLES,
                            cpu_cycles,
                            next_event,
                        );
                        self.write_address = self.write_address.wrapping_add(1);
                    }
                }
            }
            EEPROM_CMD_READ_PENDING => {
                if write_size > 1 {
                    self.read_address <<= 1;
                    if (value & 1) != 0 {
                        self.read_address |= 0x40;
                    }
                } else {
                    self.read_bits_remaining = 68;
                    self.command = EEPROM_CMD_READ;
                }
            }
            _ => {
                self.command = (value & 1) as u8;
            }
        }
    }

    /// Read a serial bit from EEPROM.
    pub fn read_eeprom(&mut self, timing: &Timing) -> u16 {
        if self.command != EEPROM_CMD_READ {
            return u16::from(!timing.is_scheduled(EventKind::SaveDust));
        }
        self.read_bits_remaining = self.read_bits_remaining.saturating_sub(1);
        if self.read_bits_remaining < 64 {
            let step = 63 - u32::from(self.read_bits_remaining);
            let byte_idx = (self.read_address.wrapping_add(step) >> 3) as usize;
            self.ensure_eeprom_size(byte_idx);
            if byte_idx >= SIZE_EEPROM {
                return 0xFF;
            }
            let data = self.data[byte_idx] >> (7 - (step & 7));
            if self.read_bits_remaining == 0 {
                self.command = EEPROM_CMD_NULL;
            }
            return u16::from(data & 1);
        }
        0
    }
}

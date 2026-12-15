//! GBA memory map, bus waitstates, prefetch buffer, I/O register dispatch, and hardware event loop,
//! ported from mGBA's `src/gba/memory.c`, `src/gba/io.c`, `src/gba/video.c`, and `src/gba/gba.c`
//! (MPL-2.0).
//!
//! Copyright (c) 2013-2016 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::audio::Audio;
use crate::bios;
use crate::dma::{self, DmaChannel};
use crate::gpio::{CartridgeHardware, GPIO_REG_CONTROL, GPIO_REG_DATA, HW_GPIO, HW_TILT};
use crate::hle_bios::HLE_BIOS;
use crate::io::{
    IO_LEN, IRQ_HBLANK, IRQ_KEYPAD, IRQ_SIO, IRQ_VBLANK, IRQ_VCOUNTER, JOYSTAT_RECV, JOYSTAT_TRANS,
    RCNT_INITIAL, REG_BG0CNT, REG_BG0HOFS, REG_BG0VOFS, REG_BG1CNT, REG_BG1HOFS, REG_BG1VOFS,
    REG_BG2CNT, REG_BG2HOFS, REG_BG2PA, REG_BG2PB, REG_BG2PC, REG_BG2PD, REG_BG2VOFS, REG_BG2X_HI,
    REG_BG2X_LO, REG_BG2Y_HI, REG_BG2Y_LO, REG_BG3CNT, REG_BG3HOFS, REG_BG3PA, REG_BG3PB,
    REG_BG3PC, REG_BG3PD, REG_BG3VOFS, REG_BG3X_HI, REG_BG3X_LO, REG_BG3Y_HI, REG_BG3Y_LO,
    REG_BLDALPHA, REG_BLDCNT, REG_BLDY, REG_DISPCNT, REG_DISPSTAT, REG_DMA0CNT_HI, REG_DMA0CNT_LO,
    REG_DMA0DAD_HI, REG_DMA0DAD_LO, REG_DMA0SAD_HI, REG_DMA0SAD_LO, REG_DMA1CNT_HI, REG_DMA1CNT_LO,
    REG_DMA1DAD_HI, REG_DMA1DAD_LO, REG_DMA1SAD_HI, REG_DMA1SAD_LO, REG_DMA2CNT_HI, REG_DMA2CNT_LO,
    REG_DMA2DAD_HI, REG_DMA2DAD_LO, REG_DMA2SAD_HI, REG_DMA2SAD_LO, REG_DMA3CNT_HI, REG_DMA3CNT_LO,
    REG_DMA3DAD_HI, REG_DMA3DAD_LO, REG_DMA3SAD_HI, REG_DMA3SAD_LO, REG_EXWAITCNT_HI,
    REG_EXWAITCNT_LO, REG_FIFO_A_HI, REG_FIFO_A_LO, REG_FIFO_B_HI, REG_FIFO_B_LO, REG_IE, REG_IF,
    REG_IME, REG_INTERNAL_EXWAITCNT_HI, REG_INTERNAL_EXWAITCNT_LO, REG_JOY_RECV_HI,
    REG_JOY_RECV_LO, REG_JOY_TRANS_HI, REG_JOY_TRANS_LO, REG_JOYCNT, REG_JOYSTAT, REG_KEYCNT,
    REG_KEYINPUT, REG_MAX, REG_MOSAIC, REG_POSTFLG, REG_RCNT, REG_SIOCNT, REG_SIODATA32_HI,
    REG_SIODATA32_LO, REG_SIOMLT_SEND, REG_SIOMULTI0, REG_SIOMULTI1, REG_SIOMULTI2, REG_SIOMULTI3,
    REG_SOUND1CNT_HI, REG_SOUND1CNT_LO, REG_SOUND1CNT_X, REG_SOUND2CNT_HI, REG_SOUND2CNT_LO,
    REG_SOUND3CNT_HI, REG_SOUND3CNT_LO, REG_SOUND3CNT_X, REG_SOUND4CNT_HI, REG_SOUND4CNT_LO,
    REG_SOUNDBIAS, REG_SOUNDCNT_HI, REG_SOUNDCNT_LO, REG_SOUNDCNT_X, REG_STEREOCNT, REG_TM0CNT_HI,
    REG_TM0CNT_LO, REG_TM1CNT_HI, REG_TM1CNT_LO, REG_TM2CNT_HI, REG_TM2CNT_LO, REG_TM3CNT_HI,
    REG_TM3CNT_LO, REG_VCOUNT, REG_WAITCNT, REG_WAVE_RAM0_HI, REG_WAVE_RAM0_LO, REG_WAVE_RAM1_HI,
    REG_WAVE_RAM1_LO, REG_WAVE_RAM2_HI, REG_WAVE_RAM2_LO, REG_WAVE_RAM3_HI, REG_WAVE_RAM3_LO,
    REG_WIN0H, REG_WIN0V, REG_WIN1H, REG_WIN1V, REG_WININ, REG_WINOUT, reg,
};
use crate::savedata::{SIZE_SRAM, SIZE_SRAM512, SaveType, Savedata};
use crate::sio::Sio;
use crate::timer::{self, Timer};
use crate::timing::{EventKind, Timing};
use crate::video::{
    SCREEN_HEIGHT, SIZE_OAM, SIZE_PALETTE_RAM, SIZE_VRAM, VIDEO_HBLANK_LENGTH, VIDEO_HDRAW_LENGTH,
    VIDEO_TOTAL_LENGTH, VIDEO_VERTICAL_TOTAL_PIXELS, Video,
};
use forge_arm7tdmi::{
    ARM_PC, ARM_SP, Arm7Tdmi, ArmBus, ExecutionMode, LsmDirection, PrivilegeMode, WORD_SIZE_ARM,
    WORD_SIZE_THUMB,
};

pub const BASE_OFFSET: u32 = 24;
pub const OFFSET_MASK: u32 = 0x00FF_FFFF;

pub const REGION_BIOS: usize = 0x0;
pub const REGION_EWRAM: usize = 0x2;
pub const REGION_IWRAM: usize = 0x3;
pub const REGION_IO: usize = 0x4;
pub const REGION_PALETTE_RAM: usize = 0x5;
pub const REGION_VRAM: usize = 0x6;
pub const REGION_OAM: usize = 0x7;
pub const REGION_ROM0: usize = 0x8;
pub const REGION_ROM0_EX: usize = 0x9;
pub const REGION_ROM1: usize = 0xA;
pub const REGION_ROM1_EX: usize = 0xB;
pub const REGION_ROM2: usize = 0xC;
pub const REGION_ROM2_EX: usize = 0xD;
pub const REGION_SRAM: usize = 0xE;
pub const REGION_SRAM_MIRROR: usize = 0xF;

pub const BASE_EWRAM: u32 = 0x0200_0000;
pub const BASE_IO: u32 = 0x0400_0000;
pub const BASE_ROM0: u32 = 0x0800_0000;
pub const BASE_SRAM: u32 = 0x0E00_0000;

pub const SIZE_BIOS: usize = 0x0000_4000;
pub const SIZE_EWRAM: usize = 0x0004_0000;
pub const SIZE_IWRAM: usize = 0x0000_8000;
pub const SIZE_IO: usize = 0x0000_0400;
pub const SIZE_ROM0: usize = 0x0200_0000;

const SP_BASE_IRQ: u32 = 0x0300_7FA0;
const SP_BASE_SUPERVISOR: u32 = 0x0300_7FE0;
const SP_BASE_SYSTEM: u32 = 0x0300_7F00;

const GBA_IRQ_DELAY: i32 = 7;

const BASE_WAITSTATES: [i8; 16] = [0, 0, 2, 0, 0, 0, 0, 0, 4, 4, 4, 4, 4, 4, 4, 0];
const BASE_WAITSTATES_32: [i8; 16] = [0, 0, 5, 0, 0, 1, 1, 0, 7, 7, 9, 9, 13, 13, 9, 0];
const BASE_WAITSTATES_SEQ: [i8; 16] = [0, 0, 2, 0, 0, 0, 0, 0, 2, 2, 4, 4, 8, 8, 4, 0];
const BASE_WAITSTATES_SEQ_32: [i8; 16] = [0, 0, 5, 0, 0, 1, 1, 0, 5, 5, 9, 9, 17, 17, 9, 0];
const ROM_WAITSTATES: [i8; 4] = [4, 3, 2, 8];
const ROM_WAITSTATES_SEQ: [i8; 6] = [2, 1, 4, 1, 8, 1];

/// Illegal opcode word on both ARM and Thumb (matches mGBA `_deadbeef`).
const DEADBEEF_WORD: u32 = u32::from_le_bytes([0x10, 0xB7, 0x10, 0xE7]);

/// VRAM access stall lookup table (matches mGBA `GBAMemoryStallVRAM`).
const VRAM_STALL_LUT: [u16; 32] = [
    0x011 | 0x200,
    (0x011 << 1) | 0x200,
    (0x011 << 2) | 0x100,
    (0x011 << 3) | 0x100 | 0x400,
    0x011 | 0x200,
    (0x011 << 1) | 0x200,
    (0x011 << 2) | 0x100,
    (0x011 << 3) | 0x100 | 0x400,
    0x200,
    0x200,
    0x100,
    0x100 | 0x400,
    0x010 | 0x200,
    (0x010 << 1) | 0x200,
    (0x010 << 2) | 0x100,
    (0x010 << 3) | 0x100 | 0x400,
    0x200,
    0x200,
    0x100,
    0x100 | 0x400,
    0x011 | 0x200,
    (0x011 << 1) | 0x200,
    (0x011 << 2) | 0x100,
    (0x011 << 3) | 0x100 | 0x400,
    0x200,
    0x200,
    0x100,
    0x100 | 0x400,
    0x010 | 0x200,
    (0x010 << 1) | 0x200,
    (0x010 << 2) | 0x100,
    (0x010 << 3) | 0x100 | 0x400,
];

/// Compact dispatch tag for instruction fetches in the hot CPU loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FetchRegion {
    Dead = 0,
    Bios = 1,
    Ewram = 2,
    Iwram = 3,
    Palette = 4,
    VramLo = 5,
    VramHi = 6,
    Oam = 7,
    Rom = 8,
}

/// Transient detector for pure spin-wait loops (no writes, no side-effecting reads,
/// identical CPU state across a full iteration). Fast-forwards whole iterations strictly
/// before `cpu.next_event` with bit-exact state. Not serialized into savestates.
#[derive(Debug, Clone)]
pub(crate) struct WaitLoopTracker {
    target_pc: u32,
    pub(crate) stage: u8,
    branches_in_pass: u8,
    pub(crate) tainted: bool,
    read_io: bool,
    start_cycles: i32,
    pass_cycles: i32,
    start_gprs: [u32; 15],
    start_cpsr: u32,
    start_bios_prefetch: u32,
    start_bus: u32,
    start_region: i8,
}

impl Default for WaitLoopTracker {
    fn default() -> Self {
        Self {
            target_pc: 0,
            stage: 0,
            branches_in_pass: 0,
            tainted: true,
            read_io: false,
            start_cycles: 0,
            pass_cycles: 0,
            start_gprs: [0; 15],
            start_cpsr: 0,
            start_bios_prefetch: 0,
            start_bus: 0,
            start_region: -1,
        }
    }
}

impl WaitLoopTracker {
    #[inline(always)]
    pub(crate) fn reset(&mut self) {
        self.stage = 0;
        self.tainted = true;
        self.read_io = false;
    }
}

/// Complete GBA board state (everything except the [`Arm7Tdmi`] register file).
#[derive(Debug, Clone)]
pub struct GbaState {
    pub ewram: Box<[u8; SIZE_EWRAM]>,
    pub iwram: Box<[u8; SIZE_IWRAM]>,
    pub io: [u16; IO_LEN],
    pub rom: Vec<u8>,
    pub rom_size: u32,
    pub rom_mask: u32,

    pub active_region: i8,
    pub fetch_region: FetchRegion,
    pub bios_prefetch: u32,
    pub prefetch: bool,
    pub last_prefetched_pc: u32,

    pub waitstates_nonseq16: [i8; 256],
    pub waitstates_seq16: [i8; 256],
    pub waitstates_nonseq32: [i8; 256],
    pub waitstates_seq32: [i8; 256],

    pub dma: [DmaChannel; 4],
    pub active_dma: i8,
    pub timers: [Timer; 4],
    pub video: Video,
    pub audio: Audio,
    pub savedata: Savedata,
    pub hw: CartridgeHardware,
    pub sio: Sio,
    pub timing: Timing,

    pub bus: u32,
    pub keys_active: u16,
    pub keys_last: u16,
    pub cpu_blocked: bool,
    pub early_exit: bool,
    pub performing_dma: u8,
    pub dma_pc: u32,
    pub bios_stall: u32,
    pub total_frames: u64,
    /// Last frame's integrated rumble intensity (`0.0..=1.0`).
    pub rumble_strength: f32,
    pub rumble_enabled: bool,
    /// CPU clock speed multiplier percentage (`100` = stock 16.78 MHz, up to `400`).
    pub cpu_overclock_percent: u32,
    /// Fractional cycle remainder carried across scaled CPU steps when overclocked.
    pub cpu_overclock_rem: u32,
    pub(crate) wait_loop: WaitLoopTracker,
}

impl Default for GbaState {
    fn default() -> Self {
        Self::new()
    }
}

#[inline(always)]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline(always)]
fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(buf[off..off + 2].try_into().unwrap())
}

#[inline(always)]
fn write_u32_le(buf: &mut [u8], off: usize, val: u32) {
    buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
}

#[inline(always)]
fn write_u16_le(buf: &mut [u8], off: usize, val: u16) {
    buf[off..off + 2].copy_from_slice(&val.to_le_bytes());
}

impl GbaState {
    /// Allocate a fresh GBA board with empty ROM.
    #[must_use]
    pub fn new() -> Self {
        let mut s = Self {
            ewram: vec![0u8; SIZE_EWRAM].into_boxed_slice().try_into().unwrap(),
            iwram: vec![0u8; SIZE_IWRAM].into_boxed_slice().try_into().unwrap(),
            io: [0; IO_LEN],
            rom: Vec::new(),
            rom_size: 0,
            rom_mask: 0,
            active_region: -1,
            fetch_region: FetchRegion::Dead,
            bios_prefetch: 0,
            prefetch: false,
            last_prefetched_pc: 0,
            waitstates_nonseq16: [0; 256],
            waitstates_seq16: [0; 256],
            waitstates_nonseq32: [0; 256],
            waitstates_seq32: [0; 256],
            dma: [
                DmaChannel::default(),
                DmaChannel::default(),
                DmaChannel::default(),
                DmaChannel::default(),
            ],
            active_dma: -1,
            timers: [Timer::default(), Timer::default(), Timer::default(), Timer::default()],
            video: Video::new(),
            audio: Audio::new(),
            savedata: Savedata::new(),
            hw: CartridgeHardware::new(),
            sio: Sio::new(),
            timing: Timing::new(),
            bus: 0,
            keys_active: 0,
            keys_last: 0x400,
            cpu_blocked: false,
            early_exit: false,
            performing_dma: 0,
            dma_pc: 0,
            bios_stall: 0,
            total_frames: 0,
            rumble_strength: 0.0,
            rumble_enabled: true,
            cpu_overclock_percent: 100,
            cpu_overclock_rem: 0,
            wait_loop: WaitLoopTracker::default(),
        };
        s.init_base_waitstates();
        s
    }

    fn init_base_waitstates(&mut self) {
        self.waitstates_nonseq16.fill(0);
        self.waitstates_seq16.fill(0);
        self.waitstates_nonseq32.fill(0);
        self.waitstates_seq32.fill(0);
        self.waitstates_nonseq16[..16].copy_from_slice(&BASE_WAITSTATES);
        self.waitstates_seq16[..16].copy_from_slice(&BASE_WAITSTATES_SEQ);
        self.waitstates_nonseq32[..16].copy_from_slice(&BASE_WAITSTATES_32);
        self.waitstates_seq32[..16].copy_from_slice(&BASE_WAITSTATES_SEQ_32);
    }

    /// Load a GBA cartridge ROM image, applying mGBA's mirroring/padding and save/RTC detection.
    pub fn load_rom(&mut self, data: &[u8]) {
        let len = data.len().min(SIZE_ROM0);
        if len == 0x0010_0000 {
            // 1 MiB ROMs (e.g. Classic NES Series) mirror 4x to 4 MiB.
            let mut rom = vec![0u8; 0x0040_0000];
            for i in 0..4 {
                rom[i * 0x0010_0000..(i + 1) * 0x0010_0000].copy_from_slice(&data[..len]);
            }
            self.rom_size = 0x0040_0000;
            self.rom_mask = 0x003F_FFFF;
            self.rom = rom;
        } else if len > 0 && len.is_power_of_two() {
            let mut rom = vec![0u8; len.max(4)];
            rom[..len].copy_from_slice(&data[..len]);
            self.rom_size = len as u32;
            self.rom_mask = (len as u32) - 1;
            self.rom = rom;
        } else {
            // Bad dump or non-power-of-two homebrew: pad to 32 MiB like flash cart (matching mGBA).
            let mut rom = vec![0u8; SIZE_ROM0];
            rom[..len].copy_from_slice(&data[..len]);
            self.rom_size = SIZE_ROM0 as u32;
            self.rom_mask = (SIZE_ROM0 as u32) - 1;
            self.rom = rom;
        }

        // Detect save type and RTC from standard SDK strings.
        let (save_type, has_rtc) = Savedata::detect_from_rom(&self.rom[..len]);
        self.savedata = Savedata::new();
        if save_type != SaveType::Autodetect {
            self.savedata.force_type(save_type);
        }
        self.hw = CartridgeHardware::new();
        if has_rtc {
            self.hw.init_rtc();
        }
        // Detect rumble / gyro / tilt / solar by Nintendo 4-char game code at 0xAC.
        if len >= 0xB0 {
            let code = &self.rom[0xAC..0xB0];
            match code {
                // Drill Dozer (V49E/V49J/V49P)
                b"V49E" | b"V49J" | b"V49P" => {
                    self.hw.devices |= crate::gpio::HW_RUMBLE;
                }
                // WarioWare: Twisted! (RZW*)
                [b'R', b'Z', b'W', _] => {
                    self.hw.devices |= crate::gpio::HW_GYRO | crate::gpio::HW_RUMBLE;
                }
                // Yoshi's Universal Gravitation / Topsy-Turvy (KYG*) & Koro Koro Puzzle (KHPJ)
                [b'K', b'Y', b'G', _] | b"KHPJ" => {
                    self.hw.devices |= HW_TILT;
                }
                // Boktai 1/2/3 (U3I*, U32*, U33*)
                [b'U', b'3', b'I' | b'2' | b'3', _] => {
                    self.hw.init_rtc();
                    self.hw.devices |= crate::gpio::HW_LIGHT_SENSOR;
                }
                _ => {}
            }
        }
        self.hw.detected_devices = self.hw.devices;
    }

    /// Recompute ROM/SRAM waitstate tables from `WAITCNT`.
    pub fn adjust_waitstates(&mut self, cpu: &mut Arm7Tdmi, parameters: u16) {
        let sram = (parameters & 0x0003) as usize;
        let ws0 = ((parameters & 0x000C) >> 2) as usize;
        let ws0seq = ((parameters & 0x0010) >> 4) as usize;
        let ws1 = ((parameters & 0x0060) >> 5) as usize;
        let ws1seq = ((parameters & 0x0080) >> 7) as usize;
        let ws2 = ((parameters & 0x0300) >> 8) as usize;
        let ws2seq = ((parameters & 0x0400) >> 10) as usize;
        let prefetch = (parameters & 0x4000) != 0;

        let sram_ws = ROM_WAITSTATES[sram];
        self.waitstates_nonseq16[REGION_SRAM] = sram_ws;
        self.waitstates_nonseq16[REGION_SRAM_MIRROR] = sram_ws;
        self.waitstates_seq16[REGION_SRAM] = sram_ws;
        self.waitstates_seq16[REGION_SRAM_MIRROR] = sram_ws;
        self.waitstates_nonseq32[REGION_SRAM] = 2 * sram_ws + 1;
        self.waitstates_nonseq32[REGION_SRAM_MIRROR] = 2 * sram_ws + 1;
        self.waitstates_seq32[REGION_SRAM] = 2 * sram_ws + 1;
        self.waitstates_seq32[REGION_SRAM_MIRROR] = 2 * sram_ws + 1;

        self.waitstates_nonseq16[REGION_ROM0] = ROM_WAITSTATES[ws0];
        self.waitstates_nonseq16[REGION_ROM0_EX] = ROM_WAITSTATES[ws0];
        self.waitstates_nonseq16[REGION_ROM1] = ROM_WAITSTATES[ws1];
        self.waitstates_nonseq16[REGION_ROM1_EX] = ROM_WAITSTATES[ws1];
        self.waitstates_nonseq16[REGION_ROM2] = ROM_WAITSTATES[ws2];
        self.waitstates_nonseq16[REGION_ROM2_EX] = ROM_WAITSTATES[ws2];

        self.waitstates_seq16[REGION_ROM0] = ROM_WAITSTATES_SEQ[ws0seq];
        self.waitstates_seq16[REGION_ROM0_EX] = ROM_WAITSTATES_SEQ[ws0seq];
        self.waitstates_seq16[REGION_ROM1] = ROM_WAITSTATES_SEQ[ws1seq + 2];
        self.waitstates_seq16[REGION_ROM1_EX] = ROM_WAITSTATES_SEQ[ws1seq + 2];
        self.waitstates_seq16[REGION_ROM2] = ROM_WAITSTATES_SEQ[ws2seq + 4];
        self.waitstates_seq16[REGION_ROM2_EX] = ROM_WAITSTATES_SEQ[ws2seq + 4];

        for (r0, r1) in [
            (REGION_ROM0, REGION_ROM0_EX),
            (REGION_ROM1, REGION_ROM1_EX),
            (REGION_ROM2, REGION_ROM2_EX),
        ] {
            let n32 = self.waitstates_nonseq16[r0] + 1 + self.waitstates_seq16[r0];
            let s32 = 2 * self.waitstates_seq16[r0] + 1;
            self.waitstates_nonseq32[r0] = n32;
            self.waitstates_nonseq32[r1] = n32;
            self.waitstates_seq32[r0] = s32;
            self.waitstates_seq32[r1] = s32;
        }

        self.prefetch = prefetch;
        self.sync_active_waitstates(cpu);

        if self.performing_dma != 0 {
            dma::recalculate_cycles(self);
        }
    }

    /// Recompute EWRAM waitstate entries from undocumented `0x0400_0802`.
    pub fn adjust_ewram_waitstates(&mut self, cpu: &mut Arm7Tdmi, parameters: u16) {
        let wait = 15 - (((parameters >> 8) & 0xF) as i8);
        if wait != 0 {
            self.waitstates_nonseq16[REGION_EWRAM] = wait;
            self.waitstates_seq16[REGION_EWRAM] = wait;
            self.waitstates_nonseq32[REGION_EWRAM] = 2 * wait + 1;
            self.waitstates_seq32[REGION_EWRAM] = 2 * wait + 1;
            self.sync_active_waitstates(cpu);
        }
    }

    #[inline(always)]
    fn sync_active_waitstates(&self, cpu: &mut Arm7Tdmi) {
        if self.active_region >= 0 {
            let r = self.active_region as usize;
            cpu.active_seq_cycles32 = i32::from(self.waitstates_seq32[r]);
            cpu.active_seq_cycles16 = i32::from(self.waitstates_seq16[r]);
            cpu.active_nonseq_cycles32 = i32::from(self.waitstates_nonseq32[r]);
            cpu.active_nonseq_cycles16 = i32::from(self.waitstates_nonseq16[r]);
        }
    }

    /// Raise a hardware interrupt bit in `IF` and schedule delayed IRQ check.
    #[inline(always)]
    pub fn raise_irq(&mut self, cpu: &mut Arm7Tdmi, irq: u16, cycles_late: i32) {
        self.io[reg(REG_IF)] |= 1u16 << irq;
        self.test_irq(cpu, cycles_late);
    }

    /// Schedule delayed IRQ delivery if any enabled interrupt is pending.
    #[inline(always)]
    pub fn test_irq(&mut self, cpu: &mut Arm7Tdmi, cycles_late: i32) {
        if (self.io[reg(REG_IE)] & self.io[reg(REG_IF)]) != 0
            && !self.timing.is_scheduled(EventKind::Irq)
        {
            self.timing.schedule(
                EventKind::Irq,
                GBA_IRQ_DELAY - cycles_late,
                cpu.cycles,
                &mut cpu.next_event,
            );
        }
    }

    /// Test keypad IRQ condition (`KEYCNT`).
    pub fn test_keypad_irq(&mut self, cpu: &mut Arm7Tdmi) {
        let keys_last = self.keys_last;
        let keys_active = self.keys_active;
        let keycnt = self.io[reg(REG_KEYCNT)];
        if (keycnt & 0x4000) == 0 {
            return;
        }
        self.keys_last = keys_active;
        let is_and = (keycnt & 0x8000) != 0;
        let mask = keycnt & 0x03FF;
        if is_and && mask == (keys_active & mask) {
            if keys_last == keys_active {
                return;
            }
            self.raise_irq(cpu, IRQ_KEYPAD, 0);
        } else if !is_and && (keys_active & mask) != 0 {
            self.raise_irq(cpu, IRQ_KEYPAD, 0);
        } else {
            self.keys_last = 0x400;
        }
    }

    /// Put CPU into HALT state until an enabled interrupt becomes pending.
    #[inline(always)]
    pub fn halt(&mut self, cpu: &mut Arm7Tdmi) {
        cpu.next_event = cpu.cycles;
        cpu.halted = true;
    }

    /// Put CPU into STOP state.
    pub fn stop(&mut self, cpu: &mut Arm7Tdmi) {
        cpu.next_event = cpu.cycles;
    }

    /// Signal an early exit from the event loop at VBlank (matching `GBAInterrupt`).
    #[inline(always)]
    pub fn interrupt(&mut self) {
        self.early_exit = true;
        self.timing.interrupt();
    }

    #[inline(always)]
    fn load_bad(&self, cpu: &Arm7Tdmi) -> u32 {
        let step = if cpu.execution_mode == ExecutionMode::Thumb {
            WORD_SIZE_THUMB
        } else {
            WORD_SIZE_ARM
        };
        if self.performing_dma != 0 || cpu.gprs[ARM_PC].wrapping_sub(self.dma_pc) == step {
            return self.bus;
        }
        let mut value = cpu.prefetch[1];
        if cpu.execution_mode == ExecutionMode::Thumb {
            match (cpu.gprs[ARM_PC] >> BASE_OFFSET) as usize {
                REGION_BIOS | REGION_OAM => {
                    value = (value << 16) | cpu.prefetch[0];
                }
                REGION_IWRAM => {
                    if (cpu.gprs[ARM_PC] & 2) != 0 {
                        value = (value << 16) | cpu.prefetch[0];
                    } else {
                        value |= cpu.prefetch[0] << 16;
                    }
                }
                _ => {
                    value |= value << 16;
                }
            }
        }
        value
    }

    #[inline(always)]
    fn stall_vram(&self, cpu: &Arm7Tdmi, wait: i32, mut extra: i32) -> i32 {
        let until = self.timing.until(EventKind::Video, cpu.cycles);
        let period = ((-until) & 0x1F) as usize;
        let mut stall = until;
        let mask = self.video.stall_mask;
        for i in 0..16i32 {
            if (VRAM_STALL_LUT[(period + i as usize) & 0x1F] & mask) == 0 {
                if extra == 0 {
                    stall = i;
                    break;
                }
                extra -= 1;
            }
        }
        (stall - wait).max(0)
    }

    #[inline(never)]
    fn memory_stall_active(&mut self, cpu: &Arm7Tdmi, mut wait: i32) -> i32 {
        let mut previous_loads = 0i32;
        let dist = self.last_prefetched_pc.wrapping_sub(cpu.gprs[ARM_PC]);
        let mut max_loads = 8i32;
        if dist < 16 {
            previous_loads = (dist >> 1) as i32;
            max_loads -= previous_loads;
        }
        let s = cpu.active_seq_cycles16;
        let mut stall = s + 1;
        let mut loads = 1i32;
        while stall < wait && loads < max_loads {
            stall += s;
            loads += 1;
        }
        self.last_prefetched_pc = cpu.gprs[ARM_PC]
            .wrapping_add(WORD_SIZE_THUMB.wrapping_mul((loads + previous_loads - 1) as u32));
        if stall > wait {
            wait = stall;
        }
        wait -= cpu.active_nonseq_cycles16 - s;
        wait -= stall;
        wait
    }

    /// O(1) inline fast path for `memory_stall_active` when `wait <= s + 1` (true for all IWRAM
    /// loads/stores and single-cycle EWRAM stores), falling back to `memory_stall_active` for
    /// multi-load stalls.
    #[inline(always)]
    fn memory_stall_active_fast(&mut self, cpu: &Arm7Tdmi, wait: i32) -> i32 {
        let s = cpu.active_seq_cycles16;
        if wait <= s + 1 {
            let pc = cpu.gprs[ARM_PC];
            let dist = self.last_prefetched_pc.wrapping_sub(pc);
            self.last_prefetched_pc = if dist < 16 { pc.wrapping_add(dist & !1) } else { pc };
            return s - cpu.active_nonseq_cycles16;
        }
        self.memory_stall_active(cpu, wait)
    }

    #[inline(always)]
    fn memory_stall(&mut self, cpu: &Arm7Tdmi, wait: i32) -> i32 {
        if self.active_region < (REGION_ROM0 as i8) || !self.prefetch {
            return wait;
        }
        self.memory_stall_active(cpu, wait)
    }

    #[inline(always)]
    fn read_rom32(&self, offset: usize) -> u32 {
        if (self.hw.devices & HW_GPIO) != 0 && offset.wrapping_sub(0xC4) < 8 {
            let lo = self.read_rom16(offset) as u32;
            let hi = self.read_rom16(offset + 2) as u32;
            return lo | (hi << 16);
        }
        read_u32_le(&self.rom, offset)
    }

    #[inline(always)]
    fn read_rom16(&self, offset: usize) -> u16 {
        if (self.hw.devices & HW_GPIO) != 0 {
            let off32 = offset as u32;
            if (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&off32) {
                return self.hw.read_gpio(off32);
            }
        }
        read_u16_le(&self.rom, offset)
    }

    #[inline(always)]
    fn read_rom8(&self, offset: usize) -> u8 {
        if (self.hw.devices & HW_GPIO) != 0 {
            let off32 = (offset & !1) as u32;
            if (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&off32) {
                let half = self.hw.read_gpio(off32);
                return (half >> ((offset & 1) * 8)) as u8;
            }
        }
        self.rom[offset]
    }

    #[inline(always)]
    fn vram_bg_limit(&self) -> u32 {
        if (self.io[reg(REG_DISPCNT)] & 7) >= 3 { 0x0001_4000 } else { 0x0001_0000 }
    }

    /// Internal 32-bit load with optional cycle counter (for DMA / BIOS / CPU).
    pub fn load32_raw(
        &mut self,
        cpu: &mut Arm7Tdmi,
        address: u32,
        cycles: Option<&mut i32>,
    ) -> u32 {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        let value = match region {
            REGION_BIOS => {
                self.wait_loop.tainted = true;
                if (address as usize) < SIZE_BIOS {
                    if self.active_region == (REGION_BIOS as i8) {
                        read_u32_le(&HLE_BIOS, (address as usize) & !3)
                    } else {
                        self.bios_prefetch
                    }
                } else {
                    self.load_bad(cpu)
                }
            }
            REGION_EWRAM => {
                wait += i32::from(self.waitstates_nonseq32[REGION_EWRAM]);
                read_u32_le(&*self.ewram, (address as usize) & (SIZE_EWRAM - 4))
            }
            REGION_IWRAM => read_u32_le(&*self.iwram, (address as usize) & (SIZE_IWRAM - 4)),
            REGION_IO => {
                let lo = u32::from(self.io_read(cpu, (address & OFFSET_MASK & !3) as usize));
                let hi = u32::from(self.io_read(cpu, ((address & OFFSET_MASK & !1) | 2) as usize));
                lo | (hi << 16)
            }
            REGION_PALETTE_RAM => {
                wait += i32::from(self.waitstates_nonseq32[REGION_PALETTE_RAM]);
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                u32::from(self.video.palette[idx]) | (u32::from(self.video.palette[idx + 1]) << 16)
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                let v = if (off as usize) >= SIZE_VRAM {
                    if (address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3
                    {
                        0
                    } else {
                        read_u32_le(&*self.video.vram, (address as usize) & 0x0001_7FFC)
                    }
                } else {
                    read_u32_le(&*self.video.vram, (address as usize) & 0x0001_FFFC)
                };
                wait += 1;
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    self.wait_loop.tainted = true;
                    wait += self.stall_vram(cpu, wait, 1);
                }
                v
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 4)) >> 1;
                u32::from(self.video.oam[idx]) | (u32::from(self.video.oam[idx + 1]) << 16)
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                wait += i32::from(self.waitstates_nonseq32[region]);
                let off = address & ((SIZE_ROM0 as u32) - 4);
                if (self.hw.devices & HW_GPIO) != 0 && off.wrapping_sub(0xC4) < 8 {
                    self.wait_loop.tainted = true;
                }
                if off < self.rom_size {
                    self.read_rom32(off as usize)
                } else {
                    let lo = ((address & !3) >> 1) & 0xFFFF;
                    let hi = ((address & !3).wrapping_add(2) >> 1) & 0xFFFF;
                    lo | (hi << 16)
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                self.wait_loop.tainted = true;
                wait = i32::from(self.waitstates_nonseq16[region]);
                let b = self.load8_raw(cpu, address, None) & 0xFF;
                let h = b | (b << 8);
                h | (h << 16)
            }
            _ => {
                self.wait_loop.tainted = true;
                self.load_bad(cpu)
            }
        };

        if let Some(c) = cycles {
            wait += 2;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
        let rotate = (address & 3) << 3;
        value.rotate_right(rotate)
    }

    /// Internal 16-bit load with optional cycle counter.
    pub fn load16_raw(
        &mut self,
        cpu: &mut Arm7Tdmi,
        address: u32,
        cycles: Option<&mut i32>,
    ) -> u32 {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        let value: u32 = match region {
            REGION_BIOS => {
                self.wait_loop.tainted = true;
                if (address as usize) < SIZE_BIOS {
                    if self.active_region == (REGION_BIOS as i8) {
                        u32::from(read_u16_le(&HLE_BIOS, (address as usize) & !1))
                    } else {
                        (self.bios_prefetch >> ((address & 2) * 8)) & 0xFFFF
                    }
                } else {
                    (self.load_bad(cpu) >> ((address & 2) * 8)) & 0xFFFF
                }
            }
            REGION_EWRAM => {
                wait = i32::from(self.waitstates_nonseq16[REGION_EWRAM]);
                u32::from(read_u16_le(&*self.ewram, (address as usize) & (SIZE_EWRAM - 2)))
            }
            REGION_IWRAM => {
                u32::from(read_u16_le(&*self.iwram, (address as usize) & (SIZE_IWRAM - 2)))
            }
            REGION_IO => u32::from(self.io_read(cpu, (address & (OFFSET_MASK - 1)) as usize)),
            REGION_PALETTE_RAM => {
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 2)) >> 1;
                u32::from(self.video.palette[idx])
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                let v = if (off as usize) >= SIZE_VRAM {
                    if (address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3
                    {
                        0
                    } else {
                        u32::from(read_u16_le(&*self.video.vram, (address as usize) & 0x0001_7FFE))
                    }
                } else {
                    u32::from(read_u16_le(&*self.video.vram, (address as usize) & 0x0001_FFFE))
                };
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    self.wait_loop.tainted = true;
                    wait += self.stall_vram(cpu, wait, 0);
                }
                v
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 2)) >> 1;
                u32::from(self.video.oam[idx])
            }
            REGION_ROM0..=REGION_ROM2 => {
                wait = i32::from(self.waitstates_nonseq16[region]);
                let off = address & ((SIZE_ROM0 as u32) - 2);
                if (self.hw.devices & HW_GPIO) != 0
                    && (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&off)
                {
                    self.wait_loop.tainted = true;
                }
                if off < self.rom_size {
                    u32::from(self.read_rom16(off as usize))
                } else {
                    (address >> 1) & 0xFFFF
                }
            }
            REGION_ROM2_EX => {
                wait = i32::from(self.waitstates_nonseq16[region]);
                if self.savedata.kind.is_eeprom() {
                    self.wait_loop.tainted = true;
                    u32::from(self.savedata.read_eeprom(&self.timing))
                } else {
                    let off = address & ((SIZE_ROM0 as u32) - 2);
                    if (self.hw.devices & HW_GPIO) != 0
                        && (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&off)
                    {
                        self.wait_loop.tainted = true;
                    }
                    if off < self.rom_size {
                        u32::from(self.read_rom16(off as usize))
                    } else {
                        (address >> 1) & 0xFFFF
                    }
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                self.wait_loop.tainted = true;
                wait = i32::from(self.waitstates_nonseq16[region]);
                let b = self.load8_raw(cpu, address, None) & 0xFF;
                b | (b << 8)
            }
            _ => {
                self.wait_loop.tainted = true;
                (self.load_bad(cpu) >> ((address & 2) * 8)) & 0xFFFF
            }
        };

        if let Some(c) = cycles {
            wait += 2;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
        let rotate = (address & 1) << 3;
        value.rotate_right(rotate)
    }

    /// Internal 8-bit load with optional cycle counter.
    pub fn load8_raw(&mut self, cpu: &mut Arm7Tdmi, address: u32, cycles: Option<&mut i32>) -> u32 {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        let value: u32 = match region {
            REGION_BIOS => {
                self.wait_loop.tainted = true;
                if (address as usize) < SIZE_BIOS {
                    if self.active_region == (REGION_BIOS as i8) {
                        u32::from(HLE_BIOS[address as usize])
                    } else {
                        (self.bios_prefetch >> ((address & 3) * 8)) & 0xFF
                    }
                } else {
                    (self.load_bad(cpu) >> ((address & 3) * 8)) & 0xFF
                }
            }
            REGION_EWRAM => {
                wait = i32::from(self.waitstates_nonseq16[REGION_EWRAM]);
                u32::from(self.ewram[(address as usize) & (SIZE_EWRAM - 1)])
            }
            REGION_IWRAM => u32::from(self.iwram[(address as usize) & (SIZE_IWRAM - 1)]),
            REGION_IO => {
                let half = self.io_read(cpu, (address & 0xFFFE) as usize);
                u32::from((half >> ((address & 1) << 3)) & 0xFF)
            }
            REGION_PALETTE_RAM => {
                let half = self.video.palette[((address as usize) & (SIZE_PALETTE_RAM - 1)) >> 1];
                u32::from((half >> ((address & 1) * 8)) & 0xFF)
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                let v = if (off as usize) >= SIZE_VRAM {
                    if (address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3
                    {
                        0
                    } else {
                        u32::from(self.video.vram[(address as usize) & 0x0001_7FFF])
                    }
                } else {
                    u32::from(self.video.vram[(address as usize) & 0x0001_FFFF])
                };
                if self.video.stall_mask != 0 {
                    self.wait_loop.tainted = true;
                    wait += self.stall_vram(cpu, wait, 0);
                }
                v
            }
            REGION_OAM => {
                let half = self.video.oam[((address as usize) & (SIZE_OAM - 1)) >> 1];
                u32::from((half >> ((address & 1) * 8)) & 0xFF)
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                wait = i32::from(self.waitstates_nonseq16[region]);
                let off = address & ((SIZE_ROM0 as u32) - 1);
                if (self.hw.devices & HW_GPIO) != 0
                    && (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&(off & !1))
                {
                    self.wait_loop.tainted = true;
                }
                if off < self.rom_size {
                    u32::from(self.read_rom8(off as usize))
                } else {
                    ((address >> 1) >> ((address & 1) * 8)) & 0xFF
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                self.wait_loop.tainted = true;
                wait = i32::from(self.waitstates_nonseq16[region]);
                if self.savedata.kind == SaveType::Autodetect {
                    self.savedata.init_sram();
                }
                if self.performing_dma == 1 {
                    0
                } else if self.savedata.kind == SaveType::Sram {
                    u32::from(self.savedata.data[(address as usize) & (SIZE_SRAM - 1)])
                } else if self.savedata.kind.is_flash() {
                    u32::from(self.savedata.read_flash(address as u16, &self.timing))
                } else if (self.hw.devices & HW_TILT) != 0 {
                    u32::from(self.hw.read_tilt(address & OFFSET_MASK))
                } else if self.savedata.kind == SaveType::Sram512 {
                    u32::from(self.savedata.data[(address as usize) & (SIZE_SRAM512 - 1)])
                } else {
                    0xFF
                }
            }
            _ => {
                self.wait_loop.tainted = true;
                (self.load_bad(cpu) >> ((address & 3) * 8)) & 0xFF
            }
        };

        if let Some(c) = cycles {
            wait += 2;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
        value
    }

    /// Internal 32-bit store with optional cycle counter.
    pub fn store32_raw(
        &mut self,
        cpu: &mut Arm7Tdmi,
        address: u32,
        value: u32,
        cycles: Option<&mut i32>,
    ) {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        match region {
            REGION_EWRAM => {
                write_u32_le(&mut *self.ewram, (address as usize) & (SIZE_EWRAM - 4), value);
                wait += i32::from(self.waitstates_nonseq32[REGION_EWRAM]);
            }
            REGION_IWRAM => {
                write_u32_le(&mut *self.iwram, (address as usize) & (SIZE_IWRAM - 4), value);
            }
            REGION_IO => {
                self.io_write32(cpu, (address & (OFFSET_MASK - 3)) as usize, value);
            }
            REGION_PALETTE_RAM => {
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                let lo = value as u16;
                let hi = (value >> 16) as u16;
                if self.video.palette[idx] != lo || self.video.palette[idx + 1] != hi {
                    self.video.write_palette_entry(idx + 1, hi);
                    self.video.write_palette_entry(idx, lo);
                }
                wait += i32::from(self.waitstates_nonseq32[REGION_PALETTE_RAM]);
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                if (off as usize) >= SIZE_VRAM {
                    if !((address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3)
                    {
                        let idx = (address as usize) & 0x0001_7FFC;
                        if read_u32_le(&*self.video.vram, idx) != value {
                            write_u32_le(&mut *self.video.vram, idx, value);
                            self.video.write_vram_notify();
                        }
                    }
                } else {
                    let idx = (address as usize) & 0x0001_FFFC;
                    if read_u32_le(&*self.video.vram, idx) != value {
                        write_u32_le(&mut *self.video.vram, idx, value);
                        self.video.write_vram_notify();
                    }
                }
                wait += 1;
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    self.wait_loop.tainted = true;
                    wait += self.stall_vram(cpu, wait, 1);
                }
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 4)) >> 1;
                let lo = value as u16;
                let hi = (value >> 16) as u16;
                if self.video.oam[idx] != lo || self.video.oam[idx + 1] != hi {
                    self.video.oam[idx] = lo;
                    self.video.oam[idx + 1] = hi;
                    self.video.write_oam_notify();
                }
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                wait += i32::from(self.waitstates_nonseq32[region]);
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                let byte = (value >> (8 * (address & 3))) as u8;
                self.store8_raw(cpu, address, byte, cycles);
                return;
            }
            _ => {}
        }

        if let Some(c) = cycles {
            wait += 1;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
    }

    /// Internal 16-bit store with optional cycle counter.
    pub fn store16_raw(
        &mut self,
        cpu: &mut Arm7Tdmi,
        address: u32,
        mut value: u16,
        cycles: Option<&mut i32>,
    ) {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        match region {
            REGION_EWRAM => {
                write_u16_le(&mut *self.ewram, (address as usize) & (SIZE_EWRAM - 2), value);
                wait = i32::from(self.waitstates_nonseq16[REGION_EWRAM]);
            }
            REGION_IWRAM => {
                write_u16_le(&mut *self.iwram, (address as usize) & (SIZE_IWRAM - 2), value);
            }
            REGION_IO => {
                self.io_write16(cpu, (address & (OFFSET_MASK - 1)) as usize, value);
            }
            REGION_PALETTE_RAM => {
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 2)) >> 1;
                if self.video.palette[idx] != value {
                    self.video.write_palette_entry(idx, value);
                }
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                if (off as usize) >= SIZE_VRAM {
                    if !((address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3)
                    {
                        let idx = (address as usize) & 0x0001_7FFE;
                        if read_u16_le(&*self.video.vram, idx) != value {
                            write_u16_le(&mut *self.video.vram, idx, value);
                            self.video.write_vram_notify();
                        }
                    }
                } else {
                    let idx = (address as usize) & 0x0001_FFFE;
                    if read_u16_le(&*self.video.vram, idx) != value {
                        write_u16_le(&mut *self.video.vram, idx, value);
                        self.video.write_vram_notify();
                    }
                }
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    self.wait_loop.tainted = true;
                    wait += self.stall_vram(cpu, wait, 0);
                }
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 2)) >> 1;
                if self.video.oam[idx] != value {
                    self.video.oam[idx] = value;
                    self.video.write_oam_notify();
                }
            }
            REGION_ROM0 => {
                let reg_off = address & 0x00FF_FFFE;
                if (GPIO_REG_DATA..=GPIO_REG_CONTROL).contains(&reg_off)
                    && (self.hw.devices & HW_GPIO) != 0
                {
                    let elapsed_secs =
                        (self.total_frames * (VIDEO_TOTAL_LENGTH as u64) / 16_777_216) as i64;
                    let now = self.timing.current_time(cpu.cycles);
                    self.hw.write_gpio(reg_off, value, elapsed_secs, now);
                }
            }
            REGION_ROM2_EX => {
                if self.savedata.kind == SaveType::Autodetect {
                    self.savedata.init_eeprom();
                }
                if self.savedata.kind.is_eeprom() {
                    self.savedata.write_eeprom(
                        value,
                        1,
                        &mut self.timing,
                        cpu.cycles,
                        &mut cpu.next_event,
                    );
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                if (address & 1) != 0 {
                    value >>= 8;
                }
                self.store8_raw(cpu, address, value as u8, cycles);
                return;
            }
            _ => {}
        }

        if let Some(c) = cycles {
            wait += 1;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
    }

    /// Internal 8-bit store with optional cycle counter.
    pub fn store8_raw(
        &mut self,
        cpu: &mut Arm7Tdmi,
        address: u32,
        value: u8,
        cycles: Option<&mut i32>,
    ) {
        let mut wait = 0i32;
        let region = (address >> BASE_OFFSET) as usize;
        match region {
            REGION_EWRAM => {
                self.ewram[(address as usize) & (SIZE_EWRAM - 1)] = value;
                wait = i32::from(self.waitstates_nonseq16[REGION_EWRAM]);
            }
            REGION_IWRAM => {
                self.iwram[(address as usize) & (SIZE_IWRAM - 1)] = value;
            }
            REGION_IO => {
                self.io_write8(cpu, (address & OFFSET_MASK) as usize, value);
            }
            REGION_PALETTE_RAM => {
                let dup = u16::from(value) | (u16::from(value) << 8);
                self.store16_raw(cpu, address & !1, dup, cycles);
                return;
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                if off < self.vram_bg_limit() {
                    let idx = (address as usize) & 0x0001_FFFE;
                    let dup = u16::from(value) | (u16::from(value) << 8);
                    if read_u16_le(&*self.video.vram, idx) != dup {
                        write_u16_le(&mut *self.video.vram, idx, dup);
                        self.video.write_vram_notify();
                    }
                    if self.video.stall_mask != 0 {
                        wait += self.stall_vram(cpu, wait, 0);
                    }
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                if self.savedata.kind == SaveType::Autodetect {
                    if address == 0x0E00_5555 {
                        self.savedata.init_flash();
                    } else {
                        self.savedata.init_sram();
                    }
                }
                if self.savedata.kind.is_flash() {
                    self.savedata.write_flash(
                        address as u16,
                        value,
                        &mut self.timing,
                        cpu.cycles,
                        &mut cpu.next_event,
                    );
                } else if self.savedata.kind == SaveType::Sram {
                    self.savedata.data[(address as usize) & (SIZE_SRAM - 1)] = value;
                    self.savedata.dirty = true;
                } else if (self.hw.devices & HW_TILT) != 0 {
                    self.hw.write_tilt(address & OFFSET_MASK, value);
                } else if self.savedata.kind == SaveType::Sram512 {
                    self.savedata.data[(address as usize) & (SIZE_SRAM512 - 1)] = value;
                    self.savedata.dirty = true;
                }
                wait = i32::from(self.waitstates_nonseq16[REGION_SRAM]);
            }
            _ => {}
        }

        if let Some(c) = cycles {
            wait += 1;
            if address < BASE_ROM0 {
                wait = self.memory_stall(cpu, wait);
            }
            *c += wait;
        }
    }

    /// Read a 16-bit I/O register at `address` (byte offset from `0x0400_0000`).
    pub fn io_read(&mut self, cpu: &mut Arm7Tdmi, mut address: usize) -> u16 {
        self.wait_loop.read_io = true;
        match address {
            REG_TM0CNT_LO => {
                self.wait_loop.tainted = true;
                timer::update_register(self, cpu, 0, 2);
            }
            REG_TM1CNT_LO => {
                self.wait_loop.tainted = true;
                timer::update_register(self, cpu, 1, 2);
            }
            REG_TM2CNT_LO => {
                self.wait_loop.tainted = true;
                timer::update_register(self, cpu, 2, 2);
            }
            REG_TM3CNT_LO => {
                self.wait_loop.tainted = true;
                timer::update_register(self, cpu, 3, 2);
            }
            REG_KEYINPUT => {
                self.io[reg(REG_KEYINPUT)] = 0x03FF ^ (self.keys_active & 0x03FF);
            }
            REG_SIOCNT => return self.sio.siocnt,
            REG_RCNT => return self.sio.rcnt,
            REG_BG0HOFS | REG_BG0VOFS | REG_BG1HOFS | REG_BG1VOFS | REG_BG2HOFS | REG_BG2VOFS
            | REG_BG3HOFS | REG_BG3VOFS | REG_BG2PA | REG_BG2PB | REG_BG2PC | REG_BG2PD
            | REG_BG2X_LO | REG_BG2X_HI | REG_BG2Y_LO | REG_BG2Y_HI | REG_BG3PA | REG_BG3PB
            | REG_BG3PC | REG_BG3PD | REG_BG3X_LO | REG_BG3X_HI | REG_BG3Y_LO | REG_BG3Y_HI
            | REG_WIN0H | REG_WIN1H | REG_WIN0V | REG_WIN1V | REG_MOSAIC | REG_BLDY
            | REG_FIFO_A_LO | REG_FIFO_A_HI | REG_FIFO_B_LO | REG_FIFO_B_HI | REG_DMA0SAD_LO
            | REG_DMA0SAD_HI | REG_DMA0DAD_LO | REG_DMA0DAD_HI | REG_DMA1SAD_LO
            | REG_DMA1SAD_HI | REG_DMA1DAD_LO | REG_DMA1DAD_HI | REG_DMA2SAD_LO
            | REG_DMA2SAD_HI | REG_DMA2DAD_LO | REG_DMA2DAD_HI | REG_DMA3SAD_LO
            | REG_DMA3SAD_HI | REG_DMA3DAD_LO | REG_DMA3DAD_HI => {
                self.wait_loop.tainted = true;
                return self.load_bad(cpu) as u16;
            }
            REG_DMA0CNT_LO | REG_DMA1CNT_LO | REG_DMA2CNT_LO | REG_DMA3CNT_LO | REG_MAX => {
                return 0;
            }
            REG_JOY_RECV_LO | REG_JOY_RECV_HI => {
                self.wait_loop.tainted = true;
                self.io[reg(REG_JOYSTAT)] &= !JOYSTAT_RECV;
            }
            REG_WAVE_RAM0_LO => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return self.audio.read_wave_ram(0, now) as u16;
            }
            REG_WAVE_RAM0_HI => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return (self.audio.read_wave_ram(0, now) >> 16) as u16;
            }
            REG_WAVE_RAM1_LO => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return self.audio.read_wave_ram(1, now) as u16;
            }
            REG_WAVE_RAM1_HI => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return (self.audio.read_wave_ram(1, now) >> 16) as u16;
            }
            REG_WAVE_RAM2_LO => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return self.audio.read_wave_ram(2, now) as u16;
            }
            REG_WAVE_RAM2_HI => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return (self.audio.read_wave_ram(2, now) >> 16) as u16;
            }
            REG_WAVE_RAM3_LO => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return self.audio.read_wave_ram(3, now) as u16;
            }
            REG_WAVE_RAM3_HI => {
                self.wait_loop.tainted = true;
                let now = self.timing.current_time(cpu.cycles);
                return (self.audio.read_wave_ram(3, now) >> 16) as u16;
            }
            REG_SOUND1CNT_LO | REG_SOUND1CNT_HI | REG_SOUND1CNT_X | REG_SOUND2CNT_LO
            | REG_SOUND2CNT_HI | REG_SOUND3CNT_LO | REG_SOUND3CNT_HI | REG_SOUND3CNT_X
            | REG_SOUND4CNT_LO | REG_SOUND4CNT_HI | REG_SOUNDCNT_LO => {
                if (self.io[reg(REG_SOUNDCNT_X)] & 0x80) == 0 {
                    return 0;
                }
            }
            REG_DISPCNT | REG_STEREOCNT | REG_DISPSTAT | REG_VCOUNT | REG_BG0CNT | REG_BG1CNT
            | REG_BG2CNT | REG_BG3CNT | REG_WININ | REG_WINOUT | REG_BLDCNT | REG_BLDALPHA
            | REG_SOUNDCNT_HI | REG_SOUNDCNT_X | REG_SOUNDBIAS | REG_DMA0CNT_HI
            | REG_DMA1CNT_HI | REG_DMA2CNT_HI | REG_DMA3CNT_HI | REG_TM0CNT_HI | REG_TM1CNT_HI
            | REG_TM2CNT_HI | REG_TM3CNT_HI | REG_KEYCNT | REG_SIOMULTI0 | REG_SIOMULTI1
            | REG_SIOMULTI2 | REG_SIOMULTI3 | REG_SIOMLT_SEND | REG_JOYCNT | REG_JOY_TRANS_LO
            | REG_JOY_TRANS_HI | REG_JOYSTAT | REG_IE | REG_IF | REG_WAITCNT | REG_IME
            | REG_POSTFLG => {}
            0x066 | 0x06A | 0x06E | 0x076 | 0x07A | 0x07E | 0x086 | 0x08A | 0x136 | 0x142
            | 0x15A | 0x206 | 0x302 => return 0,
            REG_EXWAITCNT_LO | REG_EXWAITCNT_HI => {
                address = address - REG_EXWAITCNT_LO + REG_INTERNAL_EXWAITCNT_LO;
            }
            _ => {
                self.wait_loop.tainted = true;
                return self.load_bad(cpu) as u16;
            }
        }
        self.io[reg(address)]
    }

    /// Write a 16-bit I/O register at `address`.
    pub fn io_write16(&mut self, cpu: &mut Arm7Tdmi, mut address: usize, mut value: u16) {
        if address < REG_SOUND1CNT_LO && !(REG_DISPSTAT..=REG_VCOUNT).contains(&address) {
            self.io[reg(address)] = self.video.write_video_register(address, value);
            return;
        }
        if (REG_SOUND1CNT_LO..=REG_SOUNDCNT_LO).contains(&address) && !self.audio.enable {
            return;
        }

        let now = self.timing.current_time(cpu.cycles);
        match address {
            REG_DISPSTAT => {
                let mut dispstat = self.io[reg(REG_DISPSTAT)] & 0x7;
                dispstat |= value & 0xFFF8;
                let vcount_setting = i32::from(dispstat >> 8);
                if self.video.vcount == vcount_setting {
                    if (dispstat & 0x0020) != 0 && (dispstat & 0x0004) == 0 {
                        self.raise_irq(cpu, IRQ_VCOUNTER, 0);
                    }
                    dispstat |= 0x0004;
                } else {
                    dispstat &= !0x0004;
                }
                value = dispstat;
            }
            REG_VCOUNT => return,

            // Audio
            REG_SOUND1CNT_LO => {
                self.audio.sample_up_to(now);
                self.audio.write_nr10(value as u8, now, &mut self.io);
                value &= 0x007F;
            }
            REG_SOUND1CNT_HI => {
                self.audio.sample_up_to(now);
                self.audio.write_nr11(value as u8, now);
                self.audio.write_nr12((value >> 8) as u8, now, &mut self.io);
                value &= 0xFFC0;
            }
            REG_SOUND1CNT_X => {
                self.audio.sample_up_to(now);
                self.audio.write_nr13(value as u8, now);
                self.audio.write_nr14((value >> 8) as u8, now, &mut self.io);
                value &= 0x4000;
            }
            REG_SOUND2CNT_LO => {
                self.audio.sample_up_to(now);
                self.audio.write_nr21(value as u8, now);
                self.audio.write_nr22((value >> 8) as u8, now, &mut self.io);
                value &= 0xFFC0;
            }
            REG_SOUND2CNT_HI => {
                self.audio.sample_up_to(now);
                self.audio.write_nr23(value as u8, now);
                self.audio.write_nr24((value >> 8) as u8, now, &mut self.io);
                value &= 0x4000;
            }
            REG_SOUND3CNT_LO => {
                self.audio.sample_up_to(now);
                self.audio.write_sound3cnt_lo(value, now, &mut self.io);
                value &= 0x00E0;
            }
            REG_SOUND3CNT_HI => {
                self.audio.sample_up_to(now);
                self.audio.write_nr31(value as u8, now);
                self.audio.write_nr32_gba((value >> 8) as u8, now);
                value &= 0xE000;
            }
            REG_SOUND3CNT_X => {
                self.audio.sample_up_to(now);
                self.audio.write_nr33(value as u8, now);
                self.audio.write_nr34((value >> 8) as u8, now, &mut self.io);
                value &= 0x4000;
            }
            REG_SOUND4CNT_LO => {
                self.audio.sample_up_to(now);
                self.audio.write_nr41(value as u8, now);
                self.audio.write_nr42((value >> 8) as u8, now, &mut self.io);
                value &= 0xFF00;
            }
            REG_SOUND4CNT_HI => {
                self.audio.sample_up_to(now);
                self.audio.write_nr43(value as u8, now);
                self.audio.write_nr44((value >> 8) as u8, now, &mut self.io);
                value &= 0x40FF;
            }
            REG_SOUNDCNT_LO => {
                self.audio.sample_up_to(now);
                self.audio.write_soundcnt_lo(value, now);
                value &= 0xFF77;
            }
            REG_SOUNDCNT_HI => {
                self.audio.write_soundcnt_hi(value);
                value &= 0x770F;
            }
            REG_SOUNDCNT_X => {
                self.audio.write_soundcnt_x(value, now, &mut self.io);
                value &= 0x0080;
                value |= self.io[reg(REG_SOUNDCNT_X)] & 0xF;
            }
            REG_SOUNDBIAS => {
                value &= 0xC3FE;
                self.audio.write_soundbias(value, now);
            }
            REG_WAVE_RAM0_LO | REG_WAVE_RAM1_LO | REG_WAVE_RAM2_LO | REG_WAVE_RAM3_LO => {
                let word = (u32::from(self.io[reg(address) + 1]) << 16) | u32::from(value);
                self.io_write32(cpu, address, word);
            }
            REG_WAVE_RAM0_HI | REG_WAVE_RAM1_HI | REG_WAVE_RAM2_HI | REG_WAVE_RAM3_HI => {
                let word = u32::from(self.io[reg(address) - 1]) | (u32::from(value) << 16);
                self.io_write32(cpu, address - 2, word);
            }
            REG_FIFO_A_LO | REG_FIFO_B_LO => {
                let word = (u32::from(self.io[reg(address) + 1]) << 16) | u32::from(value);
                self.io_write32(cpu, address, word);
                return;
            }
            REG_FIFO_A_HI | REG_FIFO_B_HI => {
                let word = u32::from(self.io[reg(address) - 1]) | (u32::from(value) << 16);
                self.io_write32(cpu, address - 2, word);
                return;
            }

            // DMA
            REG_DMA0SAD_LO | REG_DMA0DAD_LO | REG_DMA1SAD_LO | REG_DMA1DAD_LO | REG_DMA2SAD_LO
            | REG_DMA2DAD_LO | REG_DMA3SAD_LO | REG_DMA3DAD_LO => {
                let word = (u32::from(self.io[reg(address) + 1]) << 16) | u32::from(value);
                self.io_write32(cpu, address, word);
            }
            REG_DMA0SAD_HI | REG_DMA0DAD_HI | REG_DMA1SAD_HI | REG_DMA1DAD_HI | REG_DMA2SAD_HI
            | REG_DMA2DAD_HI | REG_DMA3SAD_HI | REG_DMA3DAD_HI => {
                let word = u32::from(self.io[reg(address) - 1]) | (u32::from(value) << 16);
                self.io_write32(cpu, address - 2, word);
            }
            REG_DMA0CNT_LO | REG_DMA1CNT_LO | REG_DMA2CNT_LO | REG_DMA3CNT_LO => {}
            REG_DMA0CNT_HI => value = dma::write_cnt_hi(self, cpu, 0, value),
            REG_DMA1CNT_HI => value = dma::write_cnt_hi(self, cpu, 1, value),
            REG_DMA2CNT_HI => value = dma::write_cnt_hi(self, cpu, 2, value),
            REG_DMA3CNT_HI => value = dma::write_cnt_hi(self, cpu, 3, value),

            // Timers
            REG_TM0CNT_LO => {
                timer::write_lo(self, 0, value);
                return;
            }
            REG_TM1CNT_LO => {
                timer::write_lo(self, 1, value);
                return;
            }
            REG_TM2CNT_LO => {
                timer::write_lo(self, 2, value);
                return;
            }
            REG_TM3CNT_LO => {
                timer::write_lo(self, 3, value);
                return;
            }
            REG_TM0CNT_HI => {
                value &= 0x00C7;
                timer::write_hi(self, cpu, 0, value);
            }
            REG_TM1CNT_HI => {
                value &= 0x00C7;
                timer::write_hi(self, cpu, 1, value);
            }
            REG_TM2CNT_HI => {
                value &= 0x00C7;
                timer::write_hi(self, cpu, 2, value);
            }
            REG_TM3CNT_HI => {
                value &= 0x00C7;
                timer::write_hi(self, cpu, 3, value);
            }

            // SIO
            REG_SIOCNT => {
                value &= 0x7FFF;
                self.sio.write_siocnt(
                    value,
                    &mut self.io,
                    &mut self.timing,
                    cpu.cycles,
                    &mut cpu.next_event,
                );
            }
            REG_RCNT => {
                value &= 0xC1FF;
                self.sio.write_rcnt(value);
            }
            REG_JOY_TRANS_LO | REG_JOY_TRANS_HI => {
                self.io[reg(REG_JOYSTAT)] |= JOYSTAT_TRANS;
            }
            REG_SIODATA32_LO | REG_SIODATA32_HI | REG_SIOMLT_SEND | REG_JOYCNT | REG_JOYSTAT
            | REG_JOY_RECV_LO | REG_JOY_RECV_HI => {}

            // Interrupts & misc
            REG_KEYCNT => {
                value &= 0xC3FF;
                if self.keys_last < 0x400 {
                    self.keys_last &= self.io[reg(address)] | !value;
                }
                self.io[reg(address)] = value;
                self.test_keypad_irq(cpu);
                return;
            }
            REG_WAITCNT => {
                value &= 0x5FFF;
                self.adjust_waitstates(cpu, value);
            }
            REG_IE => {
                self.io[reg(REG_IE)] = value;
                self.test_irq(cpu, 1);
                return;
            }
            REG_IF => {
                self.io[reg(REG_IF)] &= !value;
                self.test_irq(cpu, 1);
                return;
            }
            REG_IME => {
                self.io[reg(REG_IME)] = value & 1;
                self.test_irq(cpu, 1);
                return;
            }
            REG_MAX => {}
            REG_POSTFLG => {
                if self.active_region == (REGION_BIOS as i8) {
                    if self.io[reg(REG_POSTFLG)] != 0 {
                        if (value & 0x8000) != 0 {
                            self.stop(cpu);
                        } else {
                            self.halt(cpu);
                        }
                    }
                    value &= !0x8000;
                } else {
                    return;
                }
            }
            REG_EXWAITCNT_HI => {
                address = REG_INTERNAL_EXWAITCNT_HI;
                value &= 0xFF00;
                self.adjust_ewram_waitstates(cpu, value);
            }
            _ => {
                if address >= REG_MAX {
                    return;
                }
            }
        }
        self.io[reg(address)] = value;
    }

    /// Write an 8-bit I/O register at `address`.
    pub fn io_write8(&mut self, cpu: &mut Arm7Tdmi, address: usize, value: u8) {
        if address > SIZE_IO {
            return;
        }
        let now = self.timing.current_time(cpu.cycles);
        match address {
            REG_SOUND1CNT_HI => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr11(value, now);
                self.io[reg(REG_SOUND1CNT_HI)] =
                    (self.io[reg(REG_SOUND1CNT_HI)] & 0xFF00) | u16::from(value & 0xC0);
            }
            x if x == REG_SOUND1CNT_HI + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr12(value, now, &mut self.io);
                self.io[reg(REG_SOUND1CNT_HI)] =
                    (self.io[reg(REG_SOUND1CNT_HI)] & 0x00C0) | (u16::from(value) << 8);
            }
            REG_SOUND1CNT_X => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr13(value, now);
            }
            x if x == REG_SOUND1CNT_X + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr14(value, now, &mut self.io);
                self.io[reg(REG_SOUND1CNT_X)] = u16::from(value & 0x40) << 8;
            }
            REG_SOUND2CNT_LO => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr21(value, now);
                self.io[reg(REG_SOUND2CNT_LO)] =
                    (self.io[reg(REG_SOUND2CNT_LO)] & 0xFF00) | u16::from(value & 0xC0);
            }
            x if x == REG_SOUND2CNT_LO + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr22(value, now, &mut self.io);
                self.io[reg(REG_SOUND2CNT_LO)] =
                    (self.io[reg(REG_SOUND2CNT_LO)] & 0x00C0) | (u16::from(value) << 8);
            }
            REG_SOUND2CNT_HI => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr23(value, now);
            }
            x if x == REG_SOUND2CNT_HI + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr24(value, now, &mut self.io);
                self.io[reg(REG_SOUND2CNT_HI)] = u16::from(value & 0x40) << 8;
            }
            REG_SOUND3CNT_HI => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr31(value, now);
            }
            x if x == REG_SOUND3CNT_HI + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr32_gba(value, now);
                self.io[reg(REG_SOUND3CNT_HI)] = u16::from(value & 0xE0) << 8;
            }
            REG_SOUND3CNT_X => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr33(value, now);
            }
            x if x == REG_SOUND3CNT_X + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr34(value, now, &mut self.io);
                self.io[reg(REG_SOUND3CNT_X)] = u16::from(value & 0x40) << 8;
            }
            REG_SOUND4CNT_LO => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr41(value, now);
            }
            x if x == REG_SOUND4CNT_LO + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr42(value, now, &mut self.io);
                self.io[reg(REG_SOUND4CNT_LO)] = u16::from(value) << 8;
            }
            REG_SOUND4CNT_HI => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr43(value, now);
                self.io[reg(REG_SOUND4CNT_HI)] =
                    (self.io[reg(REG_SOUND4CNT_HI)] & 0x4000) | u16::from(value);
            }
            x if x == REG_SOUND4CNT_HI + 1 => {
                if !self.audio.enable {
                    return;
                }
                self.audio.sample_up_to(now);
                self.audio.write_nr44(value, now, &mut self.io);
                self.io[reg(REG_SOUND4CNT_HI)] =
                    (self.io[reg(REG_SOUND4CNT_HI)] & 0x00FF) | (u16::from(value & 0x40) << 8);
            }
            _ => {
                let shift = (address & 1) * 8;
                let cur = self.io[(address & (SIZE_IO - 1)) >> 1];
                let val16 = (cur & !(0x00FFu16 << shift)) | (u16::from(value) << shift);
                self.io_write16(cpu, address & !1, val16);
            }
        }
    }

    /// Write a 32-bit I/O register at `address`.
    pub fn io_write32(&mut self, cpu: &mut Arm7Tdmi, address: usize, mut value: u32) {
        let now = self.timing.current_time(cpu.cycles);
        match address {
            REG_WAVE_RAM0_LO => self.audio.write_wave_ram(0, value, now),
            REG_WAVE_RAM1_LO => self.audio.write_wave_ram(1, value, now),
            REG_WAVE_RAM2_LO => self.audio.write_wave_ram(2, value, now),
            REG_WAVE_RAM3_LO => self.audio.write_wave_ram(3, value, now),
            REG_FIFO_A_LO => value = self.audio.ch_a.push(value),
            REG_FIFO_B_LO => value = self.audio.ch_b.push(value),
            REG_DMA0SAD_LO => value = dma::write_sad(self, 0, value),
            REG_DMA0DAD_LO => value = dma::write_dad(self, 0, value),
            REG_DMA1SAD_LO => value = dma::write_sad(self, 1, value),
            REG_DMA1DAD_LO => value = dma::write_dad(self, 1, value),
            REG_DMA2SAD_LO => value = dma::write_sad(self, 2, value),
            REG_DMA2DAD_LO => value = dma::write_dad(self, 2, value),
            REG_DMA3SAD_LO => value = dma::write_sad(self, 3, value),
            REG_DMA3DAD_LO => value = dma::write_dad(self, 3, value),
            _ => {
                self.io_write16(cpu, address, value as u16);
                self.io_write16(cpu, address | 2, (value >> 16) as u16);
                return;
            }
        }
        self.io[reg(address)] = value as u16;
        self.io[reg(address) + 1] = (value >> 16) as u16;
    }

    fn timing_tick(&mut self, cpu: &mut Arm7Tdmi, cycles: i32) -> i32 {
        self.timing.master_cycles = self.timing.master_cycles.wrapping_add(cycles as u32);
        loop {
            match self.timing.pop_due() {
                Ok((kind, cycles_late)) => self.dispatch_event(cpu, kind, cycles_late),
                Err(next_when) => {
                    cpu.next_event = next_when;
                    return next_when;
                }
            }
        }
    }

    fn dispatch_event(&mut self, cpu: &mut Arm7Tdmi, kind: EventKind, cycles_late: i32) {
        match kind {
            EventKind::Irq => {
                self.wait_loop.reset();
                cpu.halted = false;
                if (self.io[reg(REG_IE)] & self.io[reg(REG_IF)]) != 0
                    && self.io[reg(REG_IME)] != 0
                    && !cpu.cpsr.irq_disable()
                {
                    cpu.raise_irq(self);
                }
            }
            EventKind::Video => self.on_video_event(cpu, cycles_late),
            EventKind::AudioPsg => {
                let now = self.timing.current_time(cpu.cycles);
                self.audio.update_psg_frame(
                    now,
                    cycles_late,
                    &mut self.io,
                    &mut self.timing,
                    cpu.cycles,
                    &mut cpu.next_event,
                );
            }
            EventKind::AudioSample => {
                let now = self.timing.current_time(cpu.cycles);
                self.audio.on_sample_event(
                    now,
                    cycles_late,
                    &mut self.timing,
                    cpu.cycles,
                    &mut cpu.next_event,
                );
            }
            EventKind::Timer0 => timer::on_event(self, cpu, 0, cycles_late),
            EventKind::Timer1 => timer::on_event(self, cpu, 1, cycles_late),
            EventKind::Timer2 => timer::on_event(self, cpu, 2, cycles_late),
            EventKind::Timer3 => timer::on_event(self, cpu, 3, cycles_late),
            EventKind::Dma => {
                self.wait_loop.reset();
                dma::on_event(self, cpu, cycles_late);
            }
            EventKind::SaveDust => {
                self.wait_loop.reset();
                self.savedata.settling = u16::MAX;
            }
            EventKind::Sio => {
                self.wait_loop.reset();
                if self.sio.finish_transfer() {
                    self.raise_irq(cpu, IRQ_SIO, cycles_late);
                }
            }
        }
    }

    fn on_video_event(&mut self, cpu: &mut Arm7Tdmi, cycles_late: i32) {
        if self.video.next_is_hblank {
            // _startHblank
            self.video.next_is_hblank = false;
            self.timing.schedule(
                EventKind::Video,
                VIDEO_HBLANK_LENGTH - cycles_late,
                cpu.cycles,
                &mut cpu.next_event,
            );

            let dispstat = self.io[reg(REG_DISPSTAT)] | 0x0002; // inHblank
            let vcount = self.video.vcount;
            if vcount < (SCREEN_HEIGHT as i32) {
                self.video.draw_scanline(vcount as usize);
                dma::run_hblank(self, cpu, -cycles_late);
            }
            if (2..(SCREEN_HEIGHT as i32) + 2).contains(&vcount) {
                dma::run_display_start(self, cpu, -cycles_late);
            }
            if (dispstat & 0x0010) != 0 {
                // HBlank IRQ uses mGBA's exact `cyclesLate - 6` fudge factor.
                self.raise_irq(cpu, IRQ_HBLANK, cycles_late - 6);
            }
            self.video.stall_mask = 0;
            self.io[reg(REG_DISPSTAT)] = dispstat;
        } else {
            // _startHdraw
            self.video.next_is_hblank = true;
            self.timing.schedule(
                EventKind::Video,
                VIDEO_HDRAW_LENGTH - cycles_late,
                cpu.cycles,
                &mut cpu.next_event,
            );

            self.video.vcount += 1;
            if self.video.vcount == VIDEO_VERTICAL_TOTAL_PIXELS {
                self.video.vcount = 0;
            }
            let vcount = self.video.vcount;
            self.io[reg(REG_VCOUNT)] = vcount as u16;

            if vcount < (SCREEN_HEIGHT as i32) {
                let dispcnt = self.io[reg(REG_DISPCNT)];
                self.video.stall_mask = Video::calculate_stall_mask(&self.io, dispcnt);
            }

            let mut dispstat = self.io[reg(REG_DISPSTAT)] & !0x0002; // clear inHblank
            let vcount_setting = i32::from(dispstat >> 8);
            if vcount == vcount_setting {
                dispstat |= 0x0004;
                if (dispstat & 0x0020) != 0 {
                    self.raise_irq(cpu, IRQ_VCOUNTER, cycles_late);
                }
            } else {
                dispstat &= !0x0004;
            }
            self.io[reg(REG_DISPSTAT)] = dispstat;

            if vcount == 0 {
                self.test_keypad_irq(cpu);
            } else if vcount == (SCREEN_HEIGHT as i32) {
                self.io[reg(REG_DISPSTAT)] = dispstat | 0x0001; // inVblank
                self.video.finish_frame();
                dma::run_vblank(self, cpu, -cycles_late);
                if (dispstat & 0x0008) != 0 {
                    self.raise_irq(cpu, IRQ_VBLANK, cycles_late);
                }
                // Integrate rumble over the completed frame.
                let now = self.timing.current_time(cpu.cycles);
                if self.hw.rumble_active {
                    let dt = now.wrapping_sub(self.hw.rumble_last_cycle).max(0) as u32;
                    self.hw.rumble_on_cycles = self.hw.rumble_on_cycles.saturating_add(dt);
                }
                self.hw.rumble_last_cycle = now;
                self.rumble_strength = if self.rumble_enabled {
                    (self.hw.rumble_on_cycles as f32 / (VIDEO_TOTAL_LENGTH as f32)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.hw.rumble_on_cycles = 0;

                self.video.frame_counter = self.video.frame_counter.wrapping_add(1);
                self.total_frames += 1;
                self.interrupt();
            } else if vcount == VIDEO_VERTICAL_TOTAL_PIXELS - 1 {
                self.io[reg(REG_DISPSTAT)] = dispstat & !0x0001; // clear inVblank
            }
        }
    }

    #[inline(always)]
    fn load32_lsm(
        &mut self,
        cpu: &mut Arm7Tdmi,
        region: usize,
        address: u32,
        wait: &mut i32,
    ) -> u32 {
        match region {
            REGION_BIOS => {
                self.wait_loop.tainted = true;
                if (address as usize) < SIZE_BIOS {
                    if self.active_region == (REGION_BIOS as i8) {
                        read_u32_le(&HLE_BIOS, (address as usize) & !3)
                    } else {
                        self.bios_prefetch
                    }
                } else {
                    self.load_bad(cpu)
                }
            }
            REGION_EWRAM => {
                *wait += i32::from(self.waitstates_seq32[REGION_EWRAM]);
                read_u32_le(&*self.ewram, (address as usize) & (SIZE_EWRAM - 4))
            }
            REGION_IWRAM => read_u32_le(&*self.iwram, (address as usize) & (SIZE_IWRAM - 4)),
            REGION_IO => {
                let lo = u32::from(self.io_read(cpu, (address & OFFSET_MASK & !3) as usize));
                let hi = u32::from(self.io_read(cpu, ((address & OFFSET_MASK & !1) | 2) as usize));
                lo | (hi << 16)
            }
            REGION_PALETTE_RAM => {
                *wait += i32::from(self.waitstates_seq32[REGION_PALETTE_RAM]);
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                u32::from(self.video.palette[idx]) | (u32::from(self.video.palette[idx + 1]) << 16)
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                let v = if (off as usize) >= SIZE_VRAM {
                    if (address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3
                    {
                        0
                    } else {
                        read_u32_le(&*self.video.vram, (address as usize) & 0x0001_7FFC)
                    }
                } else {
                    read_u32_le(&*self.video.vram, (address as usize) & 0x0001_FFFC)
                };
                *wait += 1;
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    *wait += self.stall_vram(cpu, *wait, 1);
                }
                v
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 4)) >> 1;
                u32::from(self.video.oam[idx]) | (u32::from(self.video.oam[idx + 1]) << 16)
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                *wait += i32::from(self.waitstates_seq32[region]);
                let off = address & ((SIZE_ROM0 as u32) - 4);
                if off < self.rom_size {
                    self.read_rom32(off as usize)
                } else {
                    let lo = ((address & !3) >> 1) & 0xFFFF;
                    let hi = ((address & !3).wrapping_add(2) >> 1) & 0xFFFF;
                    lo | (hi << 16)
                }
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                *wait = i32::from(self.waitstates_nonseq16[region]);
                let b = self.load8_raw(cpu, address, None) & 0xFF;
                let h = b | (b << 8);
                h | (h << 16)
            }
            _ => {
                self.wait_loop.tainted = true;
                self.load_bad(cpu)
            }
        }
    }

    #[inline(always)]
    fn store32_lsm(
        &mut self,
        cpu: &mut Arm7Tdmi,
        region: usize,
        address: u32,
        value: u32,
        wait: &mut i32,
        cycles: &mut i32,
    ) {
        match region {
            REGION_EWRAM => {
                write_u32_le(&mut *self.ewram, (address as usize) & (SIZE_EWRAM - 4), value);
                *wait += i32::from(self.waitstates_seq32[REGION_EWRAM]);
            }
            REGION_IWRAM => {
                write_u32_le(&mut *self.iwram, (address as usize) & (SIZE_IWRAM - 4), value);
            }
            REGION_IO => {
                self.io_write32(cpu, (address & (OFFSET_MASK - 3)) as usize, value);
            }
            REGION_PALETTE_RAM => {
                let idx = ((address as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                let lo = value as u16;
                let hi = (value >> 16) as u16;
                if self.video.palette[idx] != lo || self.video.palette[idx + 1] != hi {
                    self.video.write_palette_entry(idx + 1, hi);
                    self.video.write_palette_entry(idx, lo);
                }
                *wait += i32::from(self.waitstates_seq32[REGION_PALETTE_RAM]);
            }
            REGION_VRAM => {
                self.wait_loop.read_io = true;
                let off = address & 0x0001_FFFF;
                if (off as usize) >= SIZE_VRAM {
                    if !((address & ((SIZE_VRAM as u32) | 0x0001_4000)) == (SIZE_VRAM as u32)
                        && (self.io[reg(REG_DISPCNT)] & 7) >= 3)
                    {
                        let idx = (address as usize) & 0x0001_7FFC;
                        if read_u32_le(&*self.video.vram, idx) != value {
                            write_u32_le(&mut *self.video.vram, idx, value);
                            self.video.write_vram_notify();
                        }
                    }
                } else {
                    let idx = (address as usize) & 0x0001_FFFC;
                    if read_u32_le(&*self.video.vram, idx) != value {
                        write_u32_le(&mut *self.video.vram, idx, value);
                        self.video.write_vram_notify();
                    }
                }
                *wait += 1;
                if self.video.stall_mask != 0 && off < self.vram_bg_limit() {
                    *wait += self.stall_vram(cpu, *wait, 1);
                }
            }
            REGION_OAM => {
                let idx = ((address as usize) & (SIZE_OAM - 4)) >> 1;
                let lo = value as u16;
                let hi = (value >> 16) as u16;
                if self.video.oam[idx] != lo || self.video.oam[idx + 1] != hi {
                    self.video.oam[idx] = lo;
                    self.video.oam[idx + 1] = hi;
                    self.video.write_oam_notify();
                }
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                *wait += i32::from(self.waitstates_seq32[region]);
            }
            REGION_SRAM | REGION_SRAM_MIRROR => {
                let byte = (value >> (8 * (address & 3))) as u8;
                self.store8_raw(cpu, address, byte, Some(cycles));
            }
            _ => {}
        }
    }
    #[cold]
    #[inline(never)]
    fn fetch16_slow(&self, off: usize) -> u16 {
        match self.fetch_region {
            FetchRegion::Ewram => read_u16_le(&*self.ewram, off),
            FetchRegion::Bios => read_u16_le(&HLE_BIOS, off),
            FetchRegion::Palette => self.video.palette[off >> 1],
            FetchRegion::VramLo => read_u16_le(&*self.video.vram, off),
            FetchRegion::VramHi => read_u16_le(&*self.video.vram, 0x10000 + off),
            FetchRegion::Oam => self.video.oam[off >> 1],
            _ => DEADBEEF_WORD as u16,
        }
    }

    #[inline(always)]
    fn check_wait_loop(&mut self, cpu: &mut Arm7Tdmi, address: u32) {
        if self.wait_loop.tainted {
            self.wait_loop.target_pc = address;
            self.wait_loop.stage = 1;
            self.wait_loop.branches_in_pass = 0;
            self.wait_loop.tainted = false;
            return;
        }
        if address == self.wait_loop.target_pc {
            if self.wait_loop.stage != 0 {
                self.check_wait_loop_hit(cpu);
            }
            return;
        }
        if self.wait_loop.branches_in_pass < 6 {
            self.wait_loop.branches_in_pass += 1;
        } else {
            self.wait_loop.target_pc = address;
            self.wait_loop.stage = 1;
            self.wait_loop.branches_in_pass = 0;
        }
    }

    #[inline(never)]
    fn check_wait_loop_hit(&mut self, cpu: &mut Arm7Tdmi) {
        if self.wait_loop.stage == 3 {
            let pass_cycles = self.wait_loop.pass_cycles;
            if self.active_region == self.wait_loop.start_region
                && self.bios_prefetch == self.wait_loop.start_bios_prefetch
                && cpu.cpsr.0 == self.wait_loop.start_cpsr
                && cpu.gprs[..15] == self.wait_loop.start_gprs
            {
                let safe_budget = cpu.next_event - cpu.cycles - pass_cycles - 1;
                if safe_budget >= pass_cycles {
                    let skips = safe_budget / pass_cycles;
                    cpu.cycles += skips * pass_cycles;
                }
                self.wait_loop.branches_in_pass = 0;
            } else {
                self.wait_loop.reset();
            }
            return;
        }
        if self.wait_loop.stage == 1 {
            self.wait_loop.stage = 2;
            self.wait_loop.branches_in_pass = 0;
            self.wait_loop.read_io = false;
            self.wait_loop.start_cycles = cpu.cycles;
            self.wait_loop.start_gprs.copy_from_slice(&cpu.gprs[..15]);
            self.wait_loop.start_cpsr = cpu.cpsr.0;
            self.wait_loop.start_bios_prefetch = self.bios_prefetch;
            self.wait_loop.start_bus = self.bus;
            self.wait_loop.start_region = self.active_region;
            return;
        }
        if self.wait_loop.stage == 2 {
            let pass_cycles = cpu.cycles.wrapping_sub(self.wait_loop.start_cycles);
            if pass_cycles > 0
                && self.active_region == self.wait_loop.start_region
                && self.bios_prefetch == self.wait_loop.start_bios_prefetch
                && self.bus == self.wait_loop.start_bus
                && cpu.cpsr.0 == self.wait_loop.start_cpsr
                && cpu.gprs[..15] == self.wait_loop.start_gprs
            {
                let safe_budget = cpu.next_event - cpu.cycles - pass_cycles - 1;
                if safe_budget >= pass_cycles {
                    let skips = safe_budget / pass_cycles;
                    cpu.cycles += skips * pass_cycles;
                }
                if !self.wait_loop.read_io {
                    self.wait_loop.stage = 3;
                    self.wait_loop.pass_cycles = pass_cycles;
                    self.wait_loop.branches_in_pass = 0;
                } else {
                    self.wait_loop.reset();
                }
            } else {
                // Registers or flags changed across the pass (e.g. a countdown loop).
                self.wait_loop.stage = 0;
            }
        }
    }

    #[inline(never)]
    fn set_active_region_slow(&mut self, cpu: &mut Arm7Tdmi, address: u32, new_region: i8) {
        if self.active_region == (REGION_BIOS as i8) {
            self.bios_prefetch = cpu.prefetch[1];
        }

        self.active_region = new_region;
        let mut mask: u32;
        match new_region as usize {
            REGION_BIOS => {
                self.fetch_region = FetchRegion::Bios;
                mask = (SIZE_BIOS as u32) - 1;
            }
            REGION_EWRAM => {
                self.fetch_region = FetchRegion::Ewram;
                mask = (SIZE_EWRAM as u32) - 1;
            }
            REGION_IWRAM => {
                self.fetch_region = FetchRegion::Iwram;
                mask = (SIZE_IWRAM as u32) - 1;
            }
            REGION_PALETTE_RAM => {
                self.fetch_region = FetchRegion::Palette;
                mask = (SIZE_PALETTE_RAM as u32) - 1;
            }
            REGION_VRAM => {
                if (address & 0x10000) != 0 {
                    self.fetch_region = FetchRegion::VramHi;
                    mask = 0x0000_7FFF;
                } else {
                    self.fetch_region = FetchRegion::VramLo;
                    mask = 0x0000_FFFF;
                }
            }
            REGION_OAM => {
                self.fetch_region = FetchRegion::Oam;
                mask = (SIZE_OAM as u32) - 1;
            }
            REGION_ROM0..=REGION_ROM2_EX
                if (address & ((SIZE_ROM0 as u32) - 1)) < self.rom_size =>
            {
                self.fetch_region = FetchRegion::Rom;
                mask = self.rom_mask;
            }
            _ => {
                self.active_region = -1;
                self.fetch_region = FetchRegion::Dead;
                cpu.active_mask = 0;
                return;
            }
        }

        let r = new_region as usize;
        cpu.active_seq_cycles32 = i32::from(self.waitstates_seq32[r]);
        cpu.active_seq_cycles16 = i32::from(self.waitstates_seq16[r]);
        cpu.active_nonseq_cycles32 = i32::from(self.waitstates_nonseq32[r]);
        cpu.active_nonseq_cycles16 = i32::from(self.waitstates_nonseq16[r]);
        mask &= if cpu.cpsr.thumb() { !1 } else { !3 };
        cpu.active_mask = mask;
    }
}

impl ArmBus for GbaState {
    #[inline(never)]
    fn load32(&mut self, cpu: &mut Arm7Tdmi, address: u32, cycles: &mut i32) -> u32 {
        let region = (address >> BASE_OFFSET) as usize;
        let (value, mut wait) = match region {
            REGION_IWRAM => {
                (read_u32_le(&*self.iwram, (address as usize) & (SIZE_IWRAM - 4)), 2i32)
            }
            REGION_EWRAM => (
                read_u32_le(&*self.ewram, (address as usize) & (SIZE_EWRAM - 4)),
                2 + i32::from(self.waitstates_nonseq32[REGION_EWRAM]),
            ),
            REGION_ROM0..=REGION_ROM2_EX => {
                let off = address & ((SIZE_ROM0 as u32) - 4);
                if off < self.rom_size
                    && ((self.hw.devices & HW_GPIO) == 0 || !(0xC4..0xCC).contains(&off))
                {
                    *cycles += 2 + i32::from(self.waitstates_nonseq32[region]);
                    let v = read_u32_le(&self.rom, off as usize);
                    return v.rotate_right((address & 3) << 3);
                }
                return self.load32_raw(cpu, address, Some(cycles));
            }
            _ => return self.load32_raw(cpu, address, Some(cycles)),
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
        value.rotate_right((address & 3) << 3)
    }

    #[inline(never)]
    fn load16(&mut self, cpu: &mut Arm7Tdmi, address: u32, cycles: &mut i32) -> u32 {
        let region = (address >> BASE_OFFSET) as usize;
        let (value, mut wait) = match region {
            REGION_IWRAM => {
                (u32::from(read_u16_le(&*self.iwram, (address as usize) & (SIZE_IWRAM - 2))), 2i32)
            }
            REGION_EWRAM => (
                u32::from(read_u16_le(&*self.ewram, (address as usize) & (SIZE_EWRAM - 2))),
                2 + i32::from(self.waitstates_nonseq16[REGION_EWRAM]),
            ),
            REGION_ROM0..=REGION_ROM2 => {
                let off = address & ((SIZE_ROM0 as u32) - 2);
                if off < self.rom_size
                    && ((self.hw.devices & HW_GPIO) == 0 || !(0xC4..0xCA).contains(&off))
                {
                    *cycles += 2 + i32::from(self.waitstates_nonseq16[region]);
                    let v = u32::from(read_u16_le(&self.rom, off as usize));
                    return v.rotate_right((address & 1) << 3);
                }
                return self.load16_raw(cpu, address, Some(cycles));
            }
            _ => return self.load16_raw(cpu, address, Some(cycles)),
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
        value.rotate_right((address & 1) << 3)
    }

    #[inline(never)]
    fn load8(&mut self, cpu: &mut Arm7Tdmi, address: u32, cycles: &mut i32) -> u32 {
        let region = (address >> BASE_OFFSET) as usize;
        let (value, mut wait) = match region {
            REGION_IWRAM => (u32::from(self.iwram[(address as usize) & (SIZE_IWRAM - 1)]), 2i32),
            REGION_EWRAM => (
                u32::from(self.ewram[(address as usize) & (SIZE_EWRAM - 1)]),
                2 + i32::from(self.waitstates_nonseq16[REGION_EWRAM]),
            ),
            REGION_ROM0..=REGION_ROM2_EX => {
                let off = address & ((SIZE_ROM0 as u32) - 1);
                if off < self.rom_size
                    && ((self.hw.devices & HW_GPIO) == 0 || !(0xC4..0xCA).contains(&off))
                {
                    *cycles += 2 + i32::from(self.waitstates_nonseq16[region]);
                    return u32::from(self.rom[off as usize]);
                }
                return self.load8_raw(cpu, address, Some(cycles));
            }
            _ => return self.load8_raw(cpu, address, Some(cycles)),
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
        value
    }

    #[inline(never)]
    fn store32(&mut self, cpu: &mut Arm7Tdmi, address: u32, value: u32, cycles: &mut i32) {
        self.wait_loop.tainted = true;
        let region = (address >> BASE_OFFSET) as usize;
        let mut wait = match region {
            REGION_IWRAM => {
                write_u32_le(&mut *self.iwram, (address as usize) & (SIZE_IWRAM - 4), value);
                1i32
            }
            REGION_EWRAM => {
                write_u32_le(&mut *self.ewram, (address as usize) & (SIZE_EWRAM - 4), value);
                1 + i32::from(self.waitstates_nonseq32[REGION_EWRAM])
            }
            _ => {
                self.store32_raw(cpu, address, value, Some(cycles));
                return;
            }
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
    }

    #[inline(never)]
    fn store16(&mut self, cpu: &mut Arm7Tdmi, address: u32, value: u16, cycles: &mut i32) {
        self.wait_loop.tainted = true;
        let region = (address >> BASE_OFFSET) as usize;
        let mut wait = match region {
            REGION_IWRAM => {
                write_u16_le(&mut *self.iwram, (address as usize) & (SIZE_IWRAM - 2), value);
                1i32
            }
            REGION_EWRAM => {
                write_u16_le(&mut *self.ewram, (address as usize) & (SIZE_EWRAM - 2), value);
                1 + i32::from(self.waitstates_nonseq16[REGION_EWRAM])
            }
            _ => {
                self.store16_raw(cpu, address, value, Some(cycles));
                return;
            }
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
    }

    #[inline(never)]
    fn store8(&mut self, cpu: &mut Arm7Tdmi, address: u32, value: u8, cycles: &mut i32) {
        self.wait_loop.tainted = true;
        let region = (address >> BASE_OFFSET) as usize;
        let mut wait = match region {
            REGION_IWRAM => {
                self.iwram[(address as usize) & (SIZE_IWRAM - 1)] = value;
                1i32
            }
            REGION_EWRAM => {
                self.ewram[(address as usize) & (SIZE_EWRAM - 1)] = value;
                1 + i32::from(self.waitstates_nonseq16[REGION_EWRAM])
            }
            _ => {
                self.store8_raw(cpu, address, value, Some(cycles));
                return;
            }
        };
        if self.active_region >= (REGION_ROM0 as i8) && self.prefetch {
            wait = self.memory_stall_active_fast(cpu, wait);
        }
        *cycles += wait;
    }

    #[inline(always)]
    fn fetch32(&self, masked_offset: u32) -> u32 {
        let off = masked_offset as usize;
        match self.fetch_region {
            FetchRegion::Iwram => read_u32_le(&*self.iwram, off),
            FetchRegion::Rom => read_u32_le(&self.rom, off),
            FetchRegion::Ewram => read_u32_le(&*self.ewram, off),
            FetchRegion::Bios => read_u32_le(&HLE_BIOS, off),
            FetchRegion::VramLo => read_u32_le(&*self.video.vram, off),
            FetchRegion::VramHi => read_u32_le(&*self.video.vram, 0x10000 + off),
            FetchRegion::Palette => {
                let idx = off >> 1;
                u32::from(self.video.palette[idx]) | (u32::from(self.video.palette[idx + 1]) << 16)
            }
            FetchRegion::Oam => {
                let idx = off >> 1;
                u32::from(self.video.oam[idx]) | (u32::from(self.video.oam[idx + 1]) << 16)
            }
            FetchRegion::Dead => DEADBEEF_WORD,
        }
    }

    #[inline(always)]
    fn fetch16(&self, masked_offset: u32) -> u16 {
        let off = masked_offset as usize;
        match self.fetch_region {
            FetchRegion::Rom => read_u16_le(&self.rom, off),
            FetchRegion::Iwram => read_u16_le(&*self.iwram, off),
            _ => self.fetch16_slow(off),
        }
    }

    #[inline(always)]
    fn set_active_region(&mut self, cpu: &mut Arm7Tdmi, address: u32) {
        let new_region = (address >> BASE_OFFSET) as i8;
        self.last_prefetched_pc = 0;

        if new_region == self.active_region && new_region != (REGION_VRAM as i8) {
            if cpu.cpsr.thumb() {
                cpu.active_mask |= WORD_SIZE_THUMB;
            } else {
                cpu.active_mask &= !3;
            }
            if new_region < (REGION_ROM0 as i8)
                || (address & ((SIZE_ROM0 as u32) - 1)) < self.rom_size
            {
                if new_region != (REGION_BIOS as i8) {
                    self.check_wait_loop(cpu, address);
                } else {
                    self.wait_loop.reset();
                }
                return;
            }
        }
        self.wait_loop.reset();
        self.set_active_region_slow(cpu, address, new_region);
    }

    fn load_multiple(
        &mut self,
        cpu: &mut Arm7Tdmi,
        mut address: u32,
        mask: u16,
        direction: LsmDirection,
        cycles: &mut i32,
    ) -> u32 {
        let mut offset = 4u32;
        let mut popcount = 0u32;
        if direction.is_decrement() {
            offset = (-4i32) as u32;
            popcount = mask.count_ones();
            address = address.wrapping_sub((popcount << 2).wrapping_sub(4));
        }
        if direction.is_before() {
            address = address.wrapping_add(offset);
        }

        let misalign = address & 3;
        let region = (address >> BASE_OFFSET) as usize;
        if region < REGION_SRAM {
            address &= !3;
        }
        let mut wait =
            i32::from(self.waitstates_seq32[region]) - i32::from(self.waitstates_nonseq32[region]);

        if mask == 0 {
            let val = self.load32_lsm(cpu, region, address, &mut wait);
            cpu.gprs[ARM_PC] = val;
            wait += 16;
            address = address.wrapping_add(64);
        } else {
            let count = if direction.is_decrement() { popcount } else { mask.count_ones() };
            let mut m = mask;
            match region {
                REGION_IWRAM => {
                    let mem = &*self.iwram;
                    wait += count as i32;
                    let start = (address as usize) & (SIZE_IWRAM - 4);
                    let bytes = (count as usize) << 2;
                    if start + bytes <= SIZE_IWRAM {
                        let slice = &mem[start..start + bytes];
                        let mut off = 0usize;
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            cpu.gprs[r] = read_u32_le(slice, off);
                            off += 4;
                        }
                        address = address.wrapping_add(count << 2);
                    } else {
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            cpu.gprs[r] = read_u32_le(mem, (address as usize) & (SIZE_IWRAM - 4));
                            address = address.wrapping_add(4);
                        }
                    }
                }
                REGION_EWRAM => {
                    let mem = &*self.ewram;
                    let step_wait = 1 + i32::from(self.waitstates_seq32[REGION_EWRAM]);
                    wait += (count as i32) * step_wait;
                    let start = (address as usize) & (SIZE_EWRAM - 4);
                    let bytes = (count as usize) << 2;
                    if start + bytes <= SIZE_EWRAM {
                        let slice = &mem[start..start + bytes];
                        let mut off = 0usize;
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            cpu.gprs[r] = read_u32_le(slice, off);
                            off += 4;
                        }
                        address = address.wrapping_add(count << 2);
                    } else {
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            cpu.gprs[r] = read_u32_le(mem, (address as usize) & (SIZE_EWRAM - 4));
                            address = address.wrapping_add(4);
                        }
                    }
                }
                REGION_ROM0..=REGION_ROM2_EX if (self.hw.devices & HW_GPIO) == 0 => {
                    let rom = &self.rom;
                    let rom_size = self.rom_size;
                    let step_wait = 1 + i32::from(self.waitstates_seq32[region]);
                    wait += (count as i32) * step_wait;
                    while m != 0 {
                        let r = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let off = address & ((SIZE_ROM0 as u32) - 4);
                        cpu.gprs[r] = if off < rom_size {
                            read_u32_le(rom, off as usize)
                        } else {
                            let lo = ((address & !3) >> 1) & 0xFFFF;
                            let hi = ((address & !3).wrapping_add(2) >> 1) & 0xFFFF;
                            lo | (hi << 16)
                        };
                        address = address.wrapping_add(4);
                    }
                }
                _ => {
                    self.wait_loop.tainted = true;
                    while m != 0 {
                        let r = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let val = self.load32_lsm(cpu, region, address, &mut wait);
                        cpu.gprs[r] = val;
                        wait += 1;
                        address = address.wrapping_add(4);
                    }
                }
            }
        }

        wait += 1;
        if address < BASE_ROM0 {
            wait = self.memory_stall(cpu, wait);
        }
        *cycles += wait;

        if direction.is_before() {
            address = address.wrapping_sub(offset);
        }
        if direction.is_decrement() {
            address = address.wrapping_sub((popcount << 2).wrapping_add(4));
        }
        address | misalign
    }

    fn store_multiple(
        &mut self,
        cpu: &mut Arm7Tdmi,
        mut address: u32,
        mask: u16,
        direction: LsmDirection,
        cycles: &mut i32,
    ) -> u32 {
        self.wait_loop.tainted = true;
        let mut offset = 4u32;
        let mut popcount = 0u32;
        if direction.is_decrement() {
            offset = (-4i32) as u32;
            popcount = mask.count_ones();
            address = address.wrapping_sub((popcount << 2).wrapping_sub(4));
        }
        if direction.is_before() {
            address = address.wrapping_add(offset);
        }

        let misalign = address & 3;
        let region = (address >> BASE_OFFSET) as usize;
        if region < REGION_SRAM {
            address &= !3;
        }
        let mut wait =
            i32::from(self.waitstates_seq32[region]) - i32::from(self.waitstates_nonseq32[region]);

        if mask == 0 {
            let step = if cpu.execution_mode == ExecutionMode::Arm {
                WORD_SIZE_ARM
            } else {
                WORD_SIZE_THUMB
            };
            let val = cpu.gprs[ARM_PC].wrapping_add(step);
            self.store32_lsm(cpu, region, address, val, &mut wait, cycles);
            wait += 16;
            address = address.wrapping_add(64);
        } else {
            let count = if direction.is_decrement() { popcount } else { mask.count_ones() };
            let mut m = mask;
            match region {
                REGION_IWRAM => {
                    let mem = &mut *self.iwram;
                    wait += count as i32;
                    let start = (address as usize) & (SIZE_IWRAM - 4);
                    let bytes = (count as usize) << 2;
                    if start + bytes <= SIZE_IWRAM {
                        let slice = &mut mem[start..start + bytes];
                        let mut off = 0usize;
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let val = if r == ARM_PC {
                                cpu.gprs[ARM_PC].wrapping_add(WORD_SIZE_ARM)
                            } else {
                                cpu.gprs[r]
                            };
                            write_u32_le(slice, off, val);
                            off += 4;
                        }
                        address = address.wrapping_add(count << 2);
                    } else {
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let val = if r == ARM_PC {
                                cpu.gprs[ARM_PC].wrapping_add(WORD_SIZE_ARM)
                            } else {
                                cpu.gprs[r]
                            };
                            write_u32_le(mem, (address as usize) & (SIZE_IWRAM - 4), val);
                            address = address.wrapping_add(4);
                        }
                    }
                }
                REGION_EWRAM => {
                    let mem = &mut *self.ewram;
                    let step_wait = 1 + i32::from(self.waitstates_seq32[REGION_EWRAM]);
                    wait += (count as i32) * step_wait;
                    let start = (address as usize) & (SIZE_EWRAM - 4);
                    let bytes = (count as usize) << 2;
                    if start + bytes <= SIZE_EWRAM {
                        let slice = &mut mem[start..start + bytes];
                        let mut off = 0usize;
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let val = if r == ARM_PC {
                                cpu.gprs[ARM_PC].wrapping_add(WORD_SIZE_ARM)
                            } else {
                                cpu.gprs[r]
                            };
                            write_u32_le(slice, off, val);
                            off += 4;
                        }
                        address = address.wrapping_add(count << 2);
                    } else {
                        while m != 0 {
                            let r = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let val = if r == ARM_PC {
                                cpu.gprs[ARM_PC].wrapping_add(WORD_SIZE_ARM)
                            } else {
                                cpu.gprs[r]
                            };
                            write_u32_le(mem, (address as usize) & (SIZE_EWRAM - 4), val);
                            address = address.wrapping_add(4);
                        }
                    }
                }
                _ => {
                    while m != 0 {
                        let r = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let val = if r == ARM_PC {
                            cpu.gprs[ARM_PC].wrapping_add(WORD_SIZE_ARM)
                        } else {
                            cpu.gprs[r]
                        };
                        self.store32_lsm(cpu, region, address, val, &mut wait, cycles);
                        wait += 1;
                        address = address.wrapping_add(4);
                    }
                }
            }
        }

        if address < BASE_ROM0 {
            wait = self.memory_stall(cpu, wait);
        }
        *cycles += wait;

        if direction.is_before() {
            address = address.wrapping_sub(offset);
        }
        if direction.is_decrement() {
            address = address.wrapping_sub((popcount << 2).wrapping_add(4));
        }
        address | misalign
    }

    #[inline(always)]
    fn stall(&mut self, cpu: &mut Arm7Tdmi, wait: i32) -> i32 {
        self.memory_stall(cpu, wait)
    }

    fn process_events(&mut self, cpu: &mut Arm7Tdmi) {
        if self.wait_loop.stage != 3 || self.wait_loop.read_io {
            self.wait_loop.reset();
        }
        self.bus = cpu.prefetch[1];
        if cpu.execution_mode == ExecutionMode::Thumb {
            self.bus |= cpu.prefetch[1] << 16;
        }

        let mut next_event = cpu.next_event;
        while cpu.cycles >= next_event {
            cpu.next_event = i32::MAX;
            next_event = 0;
            loop {
                let cycles = cpu.cycles;
                cpu.cycles = 0;
                let step = if cycles < next_event { next_event } else { cycles };
                next_event = self.timing_tick(cpu, step);
                if !self.cpu_blocked || self.early_exit {
                    break;
                }
            }
            cpu.next_event = next_event;
            if cpu.halted {
                cpu.cycles = next_event;
                if self.io[reg(REG_IME)] == 0 || self.io[reg(REG_IE)] == 0 {
                    break;
                }
            }
            if self.early_exit {
                break;
            }
        }
        self.early_exit = false;
        if self.cpu_blocked || cpu.halted {
            self.wait_loop.reset();
        }
        if self.cpu_blocked {
            cpu.cycles = cpu.next_event;
        }
    }

    fn swi16(&mut self, cpu: &mut Arm7Tdmi, immediate: u8) {
        self.wait_loop.reset();
        bios::swi16(self, cpu, immediate);
    }

    fn swi32(&mut self, cpu: &mut Arm7Tdmi, immediate: u32) {
        self.wait_loop.reset();
        bios::swi16(self, cpu, (immediate >> 16) as u8);
    }

    fn hit_illegal(&mut self, cpu: &mut Arm7Tdmi, opcode: u32) {
        self.wait_loop.reset();
        if cpu.execution_mode == ExecutionMode::Thumb && (opcode & 0xFFC0) == 0xE800 {
            // Wii U VC opcode (no-op as in mGBA).
            return;
        }
        cpu.raise_undefined(self);
    }

    fn bkpt16(&mut self, cpu: &mut Arm7Tdmi, _immediate: u8) {
        self.wait_loop.reset();
        cpu.raise_undefined(self);
    }

    fn bkpt32(&mut self, cpu: &mut Arm7Tdmi, _immediate: u16) {
        self.wait_loop.reset();
        cpu.raise_undefined(self);
    }

    fn read_cpsr(&mut self, cpu: &mut Arm7Tdmi) {
        self.wait_loop.reset();
        self.test_irq(cpu, 0);
    }

    fn on_reset(&mut self, cpu: &mut Arm7Tdmi) {
        self.wait_loop.reset();
        cpu.set_privilege_mode(PrivilegeMode::Irq);
        cpu.gprs[ARM_SP] = SP_BASE_IRQ;
        cpu.set_privilege_mode(PrivilegeMode::Supervisor);
        cpu.gprs[ARM_SP] = SP_BASE_SUPERVISOR;
        cpu.set_privilege_mode(PrivilegeMode::System);
        cpu.gprs[ARM_SP] = SP_BASE_SYSTEM;

        self.cpu_blocked = false;
        self.early_exit = false;
        self.performing_dma = 0;
        self.dma_pc = 0;
        self.bios_stall = 0;
        self.bios_prefetch = 0;
        self.keys_last = 0x400;
        self.bus = 0;
        self.rumble_strength = 0.0;

        self.timing.clear();

        if !self.rom.is_empty() {
            self.ewram.fill(0);
        }
        self.iwram.fill(0);
        self.io.fill(0);
        self.init_base_waitstates();
        self.prefetch = false;
        self.last_prefetched_pc = 0;
        self.adjust_waitstates(cpu, 0);
        self.adjust_ewram_waitstates(cpu, 0x0D00);

        self.savedata.reset();
        self.hw.reset();
        dma::reset(self);
        self.video.reset();
        self.audio.reset(&mut self.timing, cpu.cycles, &mut cpu.next_event);

        // Initialize power-on I/O registers (matching `GBAIOInit` with HLE BIOS).
        self.io[reg(REG_DISPCNT)] = 0x0080;
        self.io[reg(REG_RCNT)] = RCNT_INITIAL;
        self.io[reg(REG_KEYINPUT)] = 0x03FF;
        self.io[reg(REG_SOUNDBIAS)] = 0x0200;
        self.io[reg(REG_BG2PA)] = 0x0100;
        self.io[reg(REG_BG2PD)] = 0x0100;
        self.io[reg(REG_BG3PA)] = 0x0100;
        self.io[reg(REG_BG3PD)] = 0x0100;
        self.io[reg(REG_INTERNAL_EXWAITCNT_LO)] = 0x20;
        self.io[reg(REG_INTERNAL_EXWAITCNT_HI)] = 0x0D00;
        self.io[reg(REG_VCOUNT)] = 0x7E;
        self.io[reg(REG_POSTFLG)] = 1;

        // Schedule initial video HBlank transition (120 cycles with HLE BIOS, matching mGBA).
        self.video.vcount = 0x7E;
        self.video.next_is_hblank = true;
        self.timing.schedule(EventKind::Video, 120, cpu.cycles, &mut cpu.next_event);

        timer::reset(self);
        self.sio.reset();

        // Ensure CPU fetch region and active waitstates reflect BIOS at PC=0.
        self.active_region = -1;
        self.set_active_region(cpu, 0);
    }

    fn cp_mrc(
        &mut self,
        cpu: &mut Arm7Tdmi,
        cp: u8,
        _crn: u8,
        _crm: u8,
        _op1: u8,
        _op2: u8,
    ) -> Option<u32> {
        if cp == 14 { Some(self.load_bad(cpu)) } else { None }
    }

    fn cp_mcr(
        &mut self,
        _cpu: &mut Arm7Tdmi,
        cp: u8,
        _crn: u8,
        _crm: u8,
        _op1: u8,
        _op2: u8,
        _value: u32,
    ) -> bool {
        cp == 14
    }

    fn cp_cdp(
        &mut self,
        _cpu: &mut Arm7Tdmi,
        cp: u8,
        _crn: u8,
        _crm: u8,
        _crd: u8,
        _op1: u8,
        _op2: u8,
    ) -> bool {
        cp == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_stall_fast_path_matches_full_implementation() {
        let mut cpu = Arm7Tdmi::new();
        for &s in &[1i32, 2, 4, 8] {
            for &nonseq in &[2i32, 3, 4, 8] {
                cpu.active_seq_cycles16 = s;
                cpu.active_nonseq_cycles16 = nonseq;
                for &wait in &[1i32, 2, 3, 4, 5, 7, 12] {
                    for dist in 0u32..24 {
                        let pc = 0x0800_1000u32;
                        cpu.gprs[ARM_PC] = pc;
                        let mut slow = GbaState::new();
                        let mut fast = GbaState::new();
                        slow.last_prefetched_pc = pc.wrapping_add(dist);
                        fast.last_prefetched_pc = pc.wrapping_add(dist);

                        let w_slow = slow.memory_stall_active(&cpu, wait);
                        let w_fast = fast.memory_stall_active_fast(&cpu, wait);
                        assert_eq!(
                            w_fast, w_slow,
                            "wait mismatch for s={s}, nonseq={nonseq}, wait={wait}, dist={dist}"
                        );
                        assert_eq!(
                            fast.last_prefetched_pc, slow.last_prefetched_pc,
                            "last_prefetched_pc mismatch for s={s}, wait={wait}, dist={dist}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn inline_fetch32_reads_every_fetch_region() {
        let mut gba = GbaState::new();
        gba.load_rom(&0x1122_3344u32.to_le_bytes());
        gba.iwram[0..4].copy_from_slice(&0x2233_4455u32.to_le_bytes());
        gba.ewram[0..4].copy_from_slice(&0x3344_5566u32.to_le_bytes());
        gba.video.vram[0..4].copy_from_slice(&0x4455_6677u32.to_le_bytes());
        gba.video.vram[0x10000..0x10004].copy_from_slice(&0x5566_7788u32.to_le_bytes());
        gba.video.palette[0] = 0x1234;
        gba.video.palette[1] = 0x5678;
        gba.video.oam[0] = 0x9ABC;
        gba.video.oam[1] = 0xDEF0;

        let cases = [
            (FetchRegion::Rom, 0x1122_3344),
            (FetchRegion::Iwram, 0x2233_4455),
            (FetchRegion::Ewram, 0x3344_5566),
            (FetchRegion::Bios, read_u32_le(&HLE_BIOS, 0)),
            (FetchRegion::VramLo, 0x4455_6677),
            (FetchRegion::VramHi, 0x5566_7788),
            (FetchRegion::Palette, 0x5678_1234),
            (FetchRegion::Oam, 0xDEF0_9ABC),
            (FetchRegion::Dead, DEADBEEF_WORD),
        ];
        for (region, expected) in cases {
            gba.fetch_region = region;
            assert_eq!(gba.fetch32(0), expected, "fetch32 mismatch for {region:?}");
        }
    }
}

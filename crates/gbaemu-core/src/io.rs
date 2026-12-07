//! GBA memory-mapped I/O register offsets and IRQ bit numbers, ported from mGBA's
//! `include/mgba/internal/gba/io.h` (MPL-2.0).
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(dead_code)]

// Video registers
pub const REG_DISPCNT: usize = 0x000;
pub const REG_STEREOCNT: usize = 0x002;
pub const REG_DISPSTAT: usize = 0x004;
pub const REG_VCOUNT: usize = 0x006;
pub const REG_BG0CNT: usize = 0x008;
pub const REG_BG1CNT: usize = 0x00A;
pub const REG_BG2CNT: usize = 0x00C;
pub const REG_BG3CNT: usize = 0x00E;
pub const REG_BG0HOFS: usize = 0x010;
pub const REG_BG0VOFS: usize = 0x012;
pub const REG_BG1HOFS: usize = 0x014;
pub const REG_BG1VOFS: usize = 0x016;
pub const REG_BG2HOFS: usize = 0x018;
pub const REG_BG2VOFS: usize = 0x01A;
pub const REG_BG3HOFS: usize = 0x01C;
pub const REG_BG3VOFS: usize = 0x01E;
pub const REG_BG2PA: usize = 0x020;
pub const REG_BG2PB: usize = 0x022;
pub const REG_BG2PC: usize = 0x024;
pub const REG_BG2PD: usize = 0x026;
pub const REG_BG2X_LO: usize = 0x028;
pub const REG_BG2X_HI: usize = 0x02A;
pub const REG_BG2Y_LO: usize = 0x02C;
pub const REG_BG2Y_HI: usize = 0x02E;
pub const REG_BG3PA: usize = 0x030;
pub const REG_BG3PB: usize = 0x032;
pub const REG_BG3PC: usize = 0x034;
pub const REG_BG3PD: usize = 0x036;
pub const REG_BG3X_LO: usize = 0x038;
pub const REG_BG3X_HI: usize = 0x03A;
pub const REG_BG3Y_LO: usize = 0x03C;
pub const REG_BG3Y_HI: usize = 0x03E;
pub const REG_WIN0H: usize = 0x040;
pub const REG_WIN1H: usize = 0x042;
pub const REG_WIN0V: usize = 0x044;
pub const REG_WIN1V: usize = 0x046;
pub const REG_WININ: usize = 0x048;
pub const REG_WINOUT: usize = 0x04A;
pub const REG_MOSAIC: usize = 0x04C;
pub const REG_BLDCNT: usize = 0x050;
pub const REG_BLDALPHA: usize = 0x052;
pub const REG_BLDY: usize = 0x054;

// Sound registers
pub const REG_SOUND1CNT_LO: usize = 0x060;
pub const REG_SOUND1CNT_HI: usize = 0x062;
pub const REG_SOUND1CNT_X: usize = 0x064;
pub const REG_SOUND2CNT_LO: usize = 0x068;
pub const REG_SOUND2CNT_HI: usize = 0x06C;
pub const REG_SOUND3CNT_LO: usize = 0x070;
pub const REG_SOUND3CNT_HI: usize = 0x072;
pub const REG_SOUND3CNT_X: usize = 0x074;
pub const REG_SOUND4CNT_LO: usize = 0x078;
pub const REG_SOUND4CNT_HI: usize = 0x07C;
pub const REG_SOUNDCNT_LO: usize = 0x080;
pub const REG_SOUNDCNT_HI: usize = 0x082;
pub const REG_SOUNDCNT_X: usize = 0x084;
pub const REG_SOUNDBIAS: usize = 0x088;
pub const REG_WAVE_RAM0_LO: usize = 0x090;
pub const REG_WAVE_RAM0_HI: usize = 0x092;
pub const REG_WAVE_RAM1_LO: usize = 0x094;
pub const REG_WAVE_RAM1_HI: usize = 0x096;
pub const REG_WAVE_RAM2_LO: usize = 0x098;
pub const REG_WAVE_RAM2_HI: usize = 0x09A;
pub const REG_WAVE_RAM3_LO: usize = 0x09C;
pub const REG_WAVE_RAM3_HI: usize = 0x09E;
pub const REG_FIFO_A_LO: usize = 0x0A0;
pub const REG_FIFO_A_HI: usize = 0x0A2;
pub const REG_FIFO_B_LO: usize = 0x0A4;
pub const REG_FIFO_B_HI: usize = 0x0A6;

// DMA registers
pub const REG_DMA0SAD_LO: usize = 0x0B0;
pub const REG_DMA0SAD_HI: usize = 0x0B2;
pub const REG_DMA0DAD_LO: usize = 0x0B4;
pub const REG_DMA0DAD_HI: usize = 0x0B6;
pub const REG_DMA0CNT_LO: usize = 0x0B8;
pub const REG_DMA0CNT_HI: usize = 0x0BA;
pub const REG_DMA1SAD_LO: usize = 0x0BC;
pub const REG_DMA1SAD_HI: usize = 0x0BE;
pub const REG_DMA1DAD_LO: usize = 0x0C0;
pub const REG_DMA1DAD_HI: usize = 0x0C2;
pub const REG_DMA1CNT_LO: usize = 0x0C4;
pub const REG_DMA1CNT_HI: usize = 0x0C6;
pub const REG_DMA2SAD_LO: usize = 0x0C8;
pub const REG_DMA2SAD_HI: usize = 0x0CA;
pub const REG_DMA2DAD_LO: usize = 0x0CC;
pub const REG_DMA2DAD_HI: usize = 0x0CE;
pub const REG_DMA2CNT_LO: usize = 0x0D0;
pub const REG_DMA2CNT_HI: usize = 0x0D2;
pub const REG_DMA3SAD_LO: usize = 0x0D4;
pub const REG_DMA3SAD_HI: usize = 0x0D6;
pub const REG_DMA3DAD_LO: usize = 0x0D8;
pub const REG_DMA3DAD_HI: usize = 0x0DA;
pub const REG_DMA3CNT_LO: usize = 0x0DC;
pub const REG_DMA3CNT_HI: usize = 0x0DE;

// Timer registers
pub const REG_TM0CNT_LO: usize = 0x100;
pub const REG_TM0CNT_HI: usize = 0x102;
pub const REG_TM1CNT_LO: usize = 0x104;
pub const REG_TM1CNT_HI: usize = 0x106;
pub const REG_TM2CNT_LO: usize = 0x108;
pub const REG_TM2CNT_HI: usize = 0x10A;
pub const REG_TM3CNT_LO: usize = 0x10C;
pub const REG_TM3CNT_HI: usize = 0x10E;

// SIO & Keypad
pub const REG_SIODATA32_LO: usize = 0x120;
pub const REG_SIOMULTI0: usize = 0x120;
pub const REG_SIODATA32_HI: usize = 0x122;
pub const REG_SIOMULTI1: usize = 0x122;
pub const REG_SIOMULTI2: usize = 0x124;
pub const REG_SIOMULTI3: usize = 0x126;
pub const REG_SIOCNT: usize = 0x128;
pub const REG_SIOMLT_SEND: usize = 0x12A;
pub const REG_KEYINPUT: usize = 0x130;
pub const REG_KEYCNT: usize = 0x132;
pub const REG_RCNT: usize = 0x134;
pub const REG_JOYCNT: usize = 0x140;
pub const REG_JOY_RECV_LO: usize = 0x150;
pub const REG_JOY_RECV_HI: usize = 0x152;
pub const REG_JOY_TRANS_LO: usize = 0x154;
pub const REG_JOY_TRANS_HI: usize = 0x156;
pub const REG_JOYSTAT: usize = 0x158;

// Interrupts & System
pub const REG_IE: usize = 0x200;
pub const REG_IF: usize = 0x202;
pub const REG_WAITCNT: usize = 0x204;
pub const REG_IME: usize = 0x208;
pub const REG_MAX: usize = 0x20A;

pub const REG_POSTFLG: usize = 0x300;
pub const REG_HALTCNT: usize = 0x301;

pub const REG_EXWAITCNT_LO: usize = 0x800;
pub const REG_EXWAITCNT_HI: usize = 0x802;

pub const REG_INTERNAL_EXWAITCNT_LO: usize = 0x210;
pub const REG_INTERNAL_EXWAITCNT_HI: usize = 0x212;

/// Number of 16-bit entries in the I/O register table (`0x400` bytes).
pub const IO_LEN: usize = 0x200;

/// Hardware IRQ bit positions (`IE` / `IF`).
pub const IRQ_VBLANK: u16 = 0;
pub const IRQ_HBLANK: u16 = 1;
pub const IRQ_VCOUNTER: u16 = 2;
pub const IRQ_TIMER0: u16 = 3;
pub const IRQ_TIMER1: u16 = 4;
pub const IRQ_TIMER2: u16 = 5;
pub const IRQ_TIMER3: u16 = 6;
pub const IRQ_SIO: u16 = 7;
pub const IRQ_DMA0: u16 = 8;
pub const IRQ_DMA1: u16 = 9;
pub const IRQ_DMA2: u16 = 10;
pub const IRQ_DMA3: u16 = 11;
pub const IRQ_KEYPAD: u16 = 12;
pub const IRQ_GAMEPAK: u16 = 13;

/// Initial value of `RCNT` on reset.
pub const RCNT_INITIAL: u16 = 0x8000;
/// `JOYSTAT` receive flag.
pub const JOYSTAT_RECV: u16 = 0x0002;
/// `JOYSTAT` transmit flag.
pub const JOYSTAT_TRANS: u16 = 0x0008;

/// Convert a byte I/O offset to a halfword index in `io: [u16; IO_LEN]`.
#[inline(always)]
pub const fn reg(offset: usize) -> usize {
    offset >> 1
}

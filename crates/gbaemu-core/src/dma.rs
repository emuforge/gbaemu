//! GBA 4-channel DMA controller, ported from mGBA's `src/gba/dma.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::io::{
    IRQ_DMA0, REG_DMA0CNT_HI, REG_DMA0CNT_LO, REG_DMA1CNT_HI, REG_DMA1CNT_LO, REG_FIFO_A_LO,
    REG_FIFO_B_LO, reg,
};
use crate::memory::{
    BASE_EWRAM, BASE_IO, BASE_OFFSET, BASE_ROM0, BASE_SRAM, GbaState, REGION_ROM0, REGION_ROM2_EX,
};
use crate::timing::EventKind;
use crate::video::SCREEN_HEIGHT;
use forge_arm7tdmi::{ARM_PC, Arm7Tdmi};

const DMA_OFFSET: [i32; 4] = [1, -1, 0, 1];

const DMA_SRC_MASK: [u32; 4] = [0x07FF_FFFE, 0x0FFF_FFFE, 0x0FFF_FFFE, 0x0FFF_FFFE];
const DMA_DST_MASK: [u32; 4] = [0x07FF_FFFE, 0x07FF_FFFE, 0x07FF_FFFE, 0x0FFF_FFFE];

/// DMA start timing modes (`DMAxCNT_HI[13:12]`).
pub const DMA_TIMING_NOW: u16 = 0;
pub const DMA_TIMING_VBLANK: u16 = 1;
pub const DMA_TIMING_HBLANK: u16 = 2;
pub const DMA_TIMING_CUSTOM: u16 = 3;

/// DMA destination control modes (`DMAxCNT_HI[6:5]`).
pub const DMA_FIXED: u16 = 2;
pub const DMA_INCREMENT_RELOAD: u16 = 3;

/// Per-channel DMA state.
#[derive(Debug, Clone, Default)]
pub struct DmaChannel {
    pub reg: u16,
    pub source: u32,
    pub dest: u32,
    pub count: u32,
    pub source_offset: i32,
    pub dest_offset: i32,
    pub next_source: u32,
    pub next_dest: u32,
    pub next_count: u32,
    pub when: i32,
    pub cycles: i32,
    pub latch: u32,
}

impl DmaChannel {
    #[inline(always)]
    pub const fn dest_control(&self) -> u16 {
        (self.reg >> 5) & 3
    }

    #[inline(always)]
    pub const fn src_control(&self) -> u16 {
        (self.reg >> 7) & 3
    }

    #[inline(always)]
    pub const fn is_repeat(&self) -> bool {
        (self.reg & 0x0200) != 0
    }

    #[inline(always)]
    pub const fn width_bit(&self) -> u16 {
        (self.reg >> 10) & 1
    }

    #[inline(always)]
    pub const fn timing(&self) -> u16 {
        (self.reg >> 12) & 3
    }

    #[inline(always)]
    pub const fn is_do_irq(&self) -> bool {
        (self.reg & 0x4000) != 0
    }

    #[inline(always)]
    pub const fn is_enable(&self) -> bool {
        (self.reg & 0x8000) != 0
    }

    #[inline(always)]
    pub fn clear_enable(&mut self) {
        self.reg &= !0x8000;
    }

    #[inline(always)]
    pub fn set_dest_control(&mut self, ctrl: u16) {
        self.reg = (self.reg & !0x0060) | ((ctrl & 3) << 5);
    }

    #[inline(always)]
    pub fn set_width(&mut self, w: u16) {
        self.reg = (self.reg & !0x0400) | ((w & 1) << 10);
    }
}

/// Reset all four DMA channels to power-on state.
pub fn reset(gba: &mut GbaState) {
    gba.dma = [
        DmaChannel::default(),
        DmaChannel::default(),
        DmaChannel::default(),
        DmaChannel::default(),
    ];
    for ch in &mut gba.dma {
        ch.count = 0x4000;
        ch.latch = 0;
    }
    gba.dma[3].count = 0x10000;
    gba.active_dma = -1;
}

/// Write a DMA channel source address register (`DMAxSAD`).
pub fn write_sad(gba: &mut GbaState, dma: usize, address: u32) -> u32 {
    gba.dma[dma].source = address & DMA_SRC_MASK[dma];
    gba.dma[dma].source
}

/// Write a DMA channel destination address register (`DMAxDAD`).
pub fn write_dad(gba: &mut GbaState, dma: usize, address: u32) -> u32 {
    gba.dma[dma].dest = address & DMA_DST_MASK[dma];
    gba.dma[dma].dest
}

/// Reload a DMA channel's word count from `DMAxCNT_LO`.
pub fn reload(gba: &mut GbaState, dma: usize) {
    let reg_off = REG_DMA0CNT_LO + dma * (REG_DMA1CNT_LO - REG_DMA0CNT_LO);
    let mut count = u32::from(gba.io[reg(reg_off)]);
    if dma == 3 {
        if count == 0 {
            count = 0x10000;
        }
    } else {
        count &= 0x3FFF;
        if count == 0 {
            count = 0x4000;
        }
    }
    gba.dma[dma].count = count;
}

/// Write `DMAxCNT_HI` and schedule immediate transfers if enabled.
pub fn write_cnt_hi(gba: &mut GbaState, cpu: &mut Arm7Tdmi, dma: usize, mut control: u16) -> u16 {
    let was_enabled = gba.dma[dma].is_enable();
    control &= if dma < 3 { 0xF7E0 } else { 0xFFE0 };
    gba.dma[dma].reg = control;

    let width = 2i32 << gba.dma[dma].width_bit();
    let src = gba.dma[dma].source;
    gba.dma[dma].source_offset = if (BASE_ROM0..BASE_SRAM).contains(&src) {
        width
    } else {
        DMA_OFFSET[usize::from(gba.dma[dma].src_control())] * width
    };
    gba.dma[dma].dest_offset = DMA_OFFSET[usize::from(gba.dma[dma].dest_control())] * width;

    if !was_enabled && gba.dma[dma].is_enable() {
        gba.dma[dma].next_source = gba.dma[dma].source;
        gba.dma[dma].next_dest = gba.dma[dma].dest;
        reload(gba, dma);

        let align_mask = !(width as u32 - 1);
        gba.dma[dma].next_source &= align_mask;
        gba.dma[dma].next_dest &= align_mask;

        if gba.dma[dma].timing() == DMA_TIMING_NOW {
            gba.dma[dma].next_count = gba.dma[dma].count;
            gba.dma[dma].when = gba.timing.current_time(cpu.cycles).wrapping_add(3);
            update(gba, cpu);
        }
    }
    gba.dma[dma].reg
}

/// Trigger any HBlank-timed DMA channels.
pub fn run_hblank(gba: &mut GbaState, cpu: &mut Arm7Tdmi, cycles: i32) {
    let mut found = false;
    let now = gba.timing.current_time(cpu.cycles);
    for dma in &mut gba.dma {
        if dma.is_enable() && dma.timing() == DMA_TIMING_HBLANK {
            dma.when = now.wrapping_add(3).wrapping_add(cycles);
            if dma.next_count == 0 {
                dma.next_count = dma.count;
            }
            found = true;
        }
    }
    if found {
        update(gba, cpu);
    }
}

/// Trigger any VBlank-timed DMA channels.
pub fn run_vblank(gba: &mut GbaState, cpu: &mut Arm7Tdmi, cycles: i32) {
    let mut found = false;
    let now = gba.timing.current_time(cpu.cycles);
    for dma in &mut gba.dma {
        if dma.is_enable() && dma.timing() == DMA_TIMING_VBLANK {
            dma.when = now.wrapping_add(3).wrapping_add(cycles);
            if dma.next_count == 0 {
                dma.next_count = dma.count;
            }
            found = true;
        }
    }
    if found {
        update(gba, cpu);
    }
}

/// Trigger DMA3 Video Capture (display start) mode.
pub fn run_display_start(gba: &mut GbaState, cpu: &mut Arm7Tdmi, cycles: i32) {
    let dma = &mut gba.dma[3];
    if dma.is_enable() && dma.timing() == DMA_TIMING_CUSTOM {
        dma.when = gba.timing.current_time(cpu.cycles).wrapping_add(3).wrapping_add(cycles);
        if dma.next_count == 0 {
            dma.next_count = dma.count;
        }
        update(gba, cpu);
    }
}

/// Configure and trigger a Direct Sound FIFO refill DMA (channels 1 or 2).
pub fn schedule_fifo_dma(gba: &mut GbaState, cpu: &mut Arm7Tdmi, number: usize, cycles_late: i32) {
    if !gba.dma[number].is_enable() || gba.dma[number].timing() != DMA_TIMING_CUSTOM {
        return;
    }
    gba.dma[number].when = gba.timing.current_time(cpu.cycles).wrapping_sub(cycles_late);
    gba.dma[number].next_count = 4;
    recalculate_cycles(gba);

    let info = &mut gba.dma[number];
    info.set_dest_control(DMA_FIXED);
    info.set_width(1);
    info.dest_offset = 0;
    if info.source_offset > 0 {
        info.source_offset = 4;
    } else if info.source_offset < 0 {
        info.source_offset = -4;
    }
    let dest = info.dest;
    match dest {
        x if x == BASE_IO | (REG_FIFO_A_LO as u32) => gba.audio.ch_a.dma_source = number,
        x if x == BASE_IO | (REG_FIFO_B_LO as u32) => gba.audio.ch_b.dma_source = number,
        _ => {}
    }
    update(gba, cpu);
}

/// Pick the highest-priority pending DMA channel and schedule the `EventKind::Dma` event.
pub fn update(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let current_time = gba.timing.current_time(cpu.cycles);
    let mut least_time = i32::MAX;
    gba.active_dma = -1;
    for (i, dma) in gba.dma.iter().enumerate() {
        if dma.is_enable() && dma.next_count != 0 {
            let time = dma.when.wrapping_sub(current_time);
            if gba.active_dma == -1 || time < least_time {
                least_time = time;
                gba.active_dma = i as i8;
            }
        }
    }

    if gba.active_dma >= 0 {
        gba.dma_pc = cpu.gprs[ARM_PC];
        gba.timing.deschedule(EventKind::Dma);
        let when = gba.dma[gba.active_dma as usize].when.wrapping_sub(current_time);
        gba.timing.schedule(EventKind::Dma, when, cpu.cycles, &mut cpu.next_event);
    } else {
        gba.cpu_blocked = false;
    }
}

/// Execute one DMA service event (`EventKind::Dma`).
pub fn on_event(gba: &mut GbaState, cpu: &mut Arm7Tdmi, cycles_late: i32) {
    let active = gba.active_dma;
    if active < 0 {
        return;
    }
    let idx = active as usize;
    if gba.dma[idx].next_count == gba.dma[idx].count {
        gba.dma[idx].when = gba.timing.current_time(cpu.cycles);
    }
    if (gba.dma[idx].next_count & 0xF_FFFF) != 0 {
        service(gba, cpu, idx);
    } else {
        gba.dma[idx].next_count = 0;
        let mut no_repeat = !gba.dma[idx].is_repeat();
        no_repeat |= gba.dma[idx].timing() == DMA_TIMING_NOW;
        no_repeat |= idx == 3
            && gba.dma[idx].timing() == DMA_TIMING_CUSTOM
            && gba.video.vcount == (SCREEN_HEIGHT as i32) + 1;
        if no_repeat {
            gba.dma[idx].clear_enable();
            let reg_off = REG_DMA0CNT_HI + idx * (REG_DMA1CNT_HI - REG_DMA0CNT_HI);
            gba.io[reg(reg_off)] &= 0x7FE0;
        } else {
            reload(gba, idx);
        }
        if gba.dma[idx].dest_control() == DMA_INCREMENT_RELOAD {
            gba.dma[idx].next_dest = gba.dma[idx].dest;
        }
        if gba.dma[idx].is_do_irq() {
            gba.raise_irq(cpu, IRQ_DMA0 + (idx as u16), cycles_late);
        }
        update(gba, cpu);
    }
}

fn service(gba: &mut GbaState, cpu: &mut Arm7Tdmi, number: usize) {
    let width = 2u32 << gba.dma[number].width_bit();
    let source = gba.dma[number].next_source;
    let dest = gba.dma[number].next_dest;
    let source_region = (source >> BASE_OFFSET) as usize;
    let dest_region = (dest >> BASE_OFFSET) as usize;
    let mut cycles = 2i32;

    gba.cpu_blocked = true;
    gba.performing_dma = 1 | ((number as u8) << 1);

    if gba.dma[number].count == gba.dma[number].next_count {
        if width == 4 {
            cycles += i32::from(gba.waitstates_nonseq32[source_region])
                + i32::from(gba.waitstates_nonseq32[dest_region]);
            gba.dma[number].cycles = i32::from(gba.waitstates_seq32[source_region])
                + i32::from(gba.waitstates_seq32[dest_region]);
        } else {
            if source >= BASE_EWRAM {
                let word = gba.load32_raw(cpu, source, None);
                gba.dma[number].latch = word;
            }
            cycles += i32::from(gba.waitstates_nonseq16[source_region])
                + i32::from(gba.waitstates_nonseq16[dest_region]);
            gba.dma[number].cycles = i32::from(gba.waitstates_seq16[source_region])
                + i32::from(gba.waitstates_seq16[dest_region]);
        }
    } else {
        cycles += gba.dma[number].cycles;
    }
    gba.dma[number].when = gba.dma[number].when.wrapping_add(cycles);

    if width == 4 {
        if source >= BASE_EWRAM {
            let word = gba.load32_raw(cpu, source, None);
            gba.dma[number].latch = word;
        }
        let latch = gba.dma[number].latch;
        gba.store32_raw(cpu, dest, latch, None);
        gba.bus = latch;
    } else {
        if source_region == REGION_ROM2_EX && gba.savedata.kind.is_eeprom() {
            let half = u32::from(gba.savedata.read_eeprom(&gba.timing));
            gba.dma[number].latch = half | (half << 16);
        } else if source >= BASE_EWRAM {
            let half = gba.load16_raw(cpu, source, None) & 0xFFFF;
            gba.dma[number].latch = half | (half << 16);
        }
        let latch = gba.dma[number].latch;
        if dest_region == REGION_ROM2_EX {
            if gba.savedata.kind == crate::savedata::SaveType::Autodetect {
                gba.savedata.init_eeprom();
            }
            if gba.savedata.kind.is_eeprom() {
                let next_count = gba.dma[number].next_count;
                gba.savedata.write_eeprom(
                    latch as u16,
                    next_count,
                    &mut gba.timing,
                    cpu.cycles,
                    &mut cpu.next_event,
                );
            }
        } else {
            let val16 = (latch >> (8 * (dest & 2))) as u16;
            gba.store16_raw(cpu, dest, val16, None);
        }
        gba.bus = (latch & 0xFFFF) | (latch << 16);
    }

    let next_src = gba.dma[number].next_source.wrapping_add(gba.dma[number].source_offset as u32);
    let next_dst = gba.dma[number].next_dest.wrapping_add(gba.dma[number].dest_offset as u32);
    gba.dma[number].next_source = next_src;
    gba.dma[number].next_dest = next_dst;

    let new_src_region = (next_src >> BASE_OFFSET) as usize;
    let new_dst_region = (next_dst >> BASE_OFFSET) as usize;
    if new_src_region != source_region || new_dst_region != dest_region {
        if (BASE_ROM0..BASE_SRAM).contains(&next_src) {
            gba.dma[number].source_offset = width as i32;
        } else {
            let ctrl = usize::from(gba.dma[number].src_control());
            gba.dma[number].source_offset = DMA_OFFSET[ctrl] * (width as i32);
        }
        if width == 4 {
            gba.dma[number].cycles = i32::from(gba.waitstates_seq32[new_src_region])
                + i32::from(gba.waitstates_seq32[new_dst_region]);
        } else {
            gba.dma[number].cycles = i32::from(gba.waitstates_seq16[new_src_region])
                + i32::from(gba.waitstates_seq16[new_dst_region]);
        }
    }

    gba.dma[number].next_count = gba.dma[number].next_count.wrapping_sub(1);
    gba.performing_dma = 0;

    let info_when = gba.dma[number].when;
    for dma in &mut gba.dma {
        if dma.is_enable() && dma.next_count != 0 && dma.when.wrapping_sub(info_when) < 0 {
            dma.when = info_when;
        }
    }

    if gba.dma[number].next_count == 0 {
        gba.dma[number].next_count |= 0x8000_0000;
        if source_region < REGION_ROM0 || dest_region < REGION_ROM0 {
            gba.dma[number].when = gba.dma[number].when.wrapping_add(2);
        }
    }

    update(gba, cpu);
}

/// Recompute cached sequential waitstate cycles for all enabled DMA channels (after `WAITCNT` change).
pub fn recalculate_cycles(gba: &mut GbaState) {
    for dma in &mut gba.dma {
        if !dma.is_enable() {
            continue;
        }
        let src_region = (dma.next_source >> BASE_OFFSET) as usize;
        let dst_region = (dma.next_dest >> BASE_OFFSET) as usize;
        if dma.width_bit() != 0 {
            dma.cycles = i32::from(gba.waitstates_seq32[src_region])
                + i32::from(gba.waitstates_seq32[dst_region]);
        } else {
            dma.cycles = i32::from(gba.waitstates_seq16[src_region])
                + i32::from(gba.waitstates_seq16[dst_region]);
        }
    }
}

//! GBA 4-channel DMA controller, ported from mGBA's `src/gba/dma.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::gpio::HW_GPIO;
use crate::io::{
    IRQ_DMA0, REG_DMA0CNT_HI, REG_DMA0CNT_LO, REG_DMA1CNT_HI, REG_DMA1CNT_LO, REG_FIFO_A_LO,
    REG_FIFO_B_LO, reg,
};
use crate::memory::{
    BASE_EWRAM, BASE_IO, BASE_OFFSET, BASE_ROM0, BASE_SRAM, GbaState, REGION_EWRAM, REGION_IWRAM,
    REGION_OAM, REGION_PALETTE_RAM, REGION_ROM0, REGION_ROM2_EX, REGION_VRAM, SIZE_EWRAM,
    SIZE_IWRAM, SIZE_ROM0,
};
use crate::timing::EventKind;
use crate::video::{SCREEN_HEIGHT, SIZE_OAM, SIZE_PALETTE_RAM, SIZE_VRAM};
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

    let mut last_src_region = source_region;
    let mut last_dst_region = dest_region;
    if gba.dma[number].next_count != 0
        && let Some((bs, bd)) = batch_remaining(gba, cpu, number)
    {
        last_src_region = bs;
        last_dst_region = bd;
    }

    gba.performing_dma = 0;

    let info_when = gba.dma[number].when;
    for dma in &mut gba.dma {
        if dma.is_enable() && dma.next_count != 0 && dma.when.wrapping_sub(info_when) < 0 {
            dma.when = info_when;
        }
    }

    if gba.dma[number].next_count == 0 {
        gba.dma[number].next_count |= 0x8000_0000;
        if last_src_region < REGION_ROM0 || last_dst_region < REGION_ROM0 {
            gba.dma[number].when = gba.dma[number].when.wrapping_add(2);
        }
    }

    update(gba, cpu);
}

#[inline(always)]
fn read_u32_le(mem: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([mem[off], mem[off + 1], mem[off + 2], mem[off + 3]])
}

#[inline(always)]
fn write_u32_le(mem: &mut [u8], off: usize, val: u32) {
    let b = val.to_le_bytes();
    mem[off] = b[0];
    mem[off + 1] = b[1];
    mem[off + 2] = b[2];
    mem[off + 3] = b[3];
}

#[inline(always)]
fn read_u16_le(mem: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([mem[off], mem[off + 1]])
}

#[inline(always)]
fn write_u16_le(mem: &mut [u8], off: usize, val: u16) {
    let b = val.to_le_bytes();
    mem[off] = b[0];
    mem[off + 1] = b[1];
}

#[inline(always)]
fn words_in_region(addr: u32, offset: i32) -> u32 {
    let off = addr & 0x00FF_FFFF;
    if offset > 0 {
        let step = offset as u32;
        (0x0100_0000 - off).div_ceil(step)
    } else if offset < 0 {
        let step = (-offset) as u32;
        1 + (off / step)
    } else {
        u32::MAX
    }
}

/// Execute as many subsequent sequential words of DMA `number` as possible without crossing
/// any scheduled event, higher-priority DMA channel, region boundary, or side-effecting region.
///
/// Returns `Some((source_region, dest_region))` of the last transferred word if at least one
/// word was batched.
#[inline(never)]
fn batch_remaining(gba: &mut GbaState, cpu: &Arm7Tdmi, number: usize) -> Option<(usize, usize)> {
    if cpu.cycles != 0 || gba.timing.interrupted || gba.early_exit {
        return None;
    }
    let rem = gba.dma[number].next_count;
    if rem == 0 || (rem & 0x8000_0000) != 0 {
        return None;
    }

    let width = 2u32 << gba.dma[number].width_bit();
    let source = gba.dma[number].next_source;
    let dest = gba.dma[number].next_dest;
    if ((source | dest) & (width - 1)) != 0 {
        return None;
    }

    let source_region = (source >> BASE_OFFSET) as usize;
    let dest_region = (dest >> BASE_OFFSET) as usize;
    let src_off_step = gba.dma[number].source_offset;
    let dst_off_step = gba.dma[number].dest_offset;

    // Only batch pure-memory source and destination regions (no I/O, SRAM, EEPROM, or GPIO).
    let src_ok = match source_region {
        REGION_EWRAM | REGION_IWRAM | REGION_PALETTE_RAM | REGION_OAM => true,
        REGION_VRAM => ((source & 0x0001_FFFF) as usize) < SIZE_VRAM,
        REGION_ROM0..=REGION_ROM2_EX => {
            if source_region == REGION_ROM2_EX && gba.savedata.kind.is_eeprom() {
                false
            } else {
                let off = source & ((SIZE_ROM0 as u32) - width);
                let gpio_safe =
                    (gba.hw.devices & HW_GPIO) == 0 || (src_off_step >= 0 && off >= 0xCC);
                gpio_safe && off < gba.rom_size
            }
        }
        _ => false,
    };
    let dst_ok = match dest_region {
        REGION_EWRAM | REGION_IWRAM | REGION_PALETTE_RAM | REGION_OAM => true,
        REGION_VRAM => ((dest & 0x0001_FFFF) as usize) < SIZE_VRAM,
        _ => false,
    };
    if !src_ok || !dst_ok {
        return None;
    }

    let t_next = gba.dma[number].when;
    let now = gba.timing.master_cycles as i32;
    if t_next.wrapping_sub(now) <= 0 {
        return None;
    }

    let step_cycles = 2i32 + gba.dma[number].cycles;
    if step_cycles <= 0 {
        return None;
    }

    // Find the earliest timestamp of any non-DMA scheduled event or higher-priority DMA channel.
    let mut min_delta = i32::MAX;
    let mut active = gba.timing.active & !(1u16 << (EventKind::Dma as usize));
    while active != 0 {
        let ev = active.trailing_zeros() as usize;
        active &= active - 1;
        let d = (gba.timing.when[ev] as i32).wrapping_sub(t_next);
        if d <= 0 {
            return None;
        }
        if d < min_delta {
            min_delta = d;
        }
    }
    for other in gba.dma.iter().take(number) {
        if other.is_enable() && other.next_count != 0 {
            let d = other.when.wrapping_sub(t_next);
            if d <= 0 {
                return None;
            }
            if d < min_delta {
                min_delta = d;
            }
        }
    }

    let max_by_time =
        if min_delta == i32::MAX { rem } else { (1 + (min_delta - 1) / step_cycles) as u32 };

    let mut max_words = rem
        .min(max_by_time)
        .min(words_in_region(source, src_off_step))
        .min(words_in_region(dest, dst_off_step));

    // Keep ROM sources strictly inside `gba.rom_size` and VRAM accesses strictly inside `0..SIZE_VRAM`.
    if (REGION_ROM0..=REGION_ROM2_EX).contains(&source_region) {
        let off = source & ((SIZE_ROM0 as u32) - width);
        let rom_limit = if src_off_step > 0 {
            (gba.rom_size - off) / (src_off_step as u32)
        } else if src_off_step < 0 {
            let step = (-src_off_step) as u32;
            if (gba.hw.devices & HW_GPIO) != 0 {
                return None;
            }
            1 + (off / step)
        } else {
            u32::MAX
        };
        max_words = max_words.min(rom_limit);
    }
    if source_region == REGION_VRAM {
        let off = source & 0x0001_FFFF;
        let vram_limit = if src_off_step > 0 {
            (SIZE_VRAM as u32 - off) / (src_off_step as u32)
        } else if src_off_step < 0 {
            1 + (off / ((-src_off_step) as u32))
        } else {
            u32::MAX
        };
        max_words = max_words.min(vram_limit);
    }
    if dest_region == REGION_VRAM {
        let off = dest & 0x0001_FFFF;
        let vram_limit = if dst_off_step > 0 {
            (SIZE_VRAM as u32 - off) / (dst_off_step as u32)
        } else if dst_off_step < 0 {
            1 + (off / ((-dst_off_step) as u32))
        } else {
            u32::MAX
        };
        max_words = max_words.min(vram_limit);
    }

    if max_words == 0 {
        return None;
    }

    let n = max_words as usize;
    let w_usize = width as usize;
    let nbytes = n * w_usize;

    // Fast path 1: contiguous ascending non-aliasing bulk copy (ROM/EWRAM/IWRAM/VRAM -> EWRAM/IWRAM/VRAM).
    let mut done = false;
    if src_off_step == width as i32 && dst_off_step == width as i32 && source_region != dest_region
    {
        let copy_bulk = |src: &[u8], dst: &mut [u8], is_vram: bool| -> (u32, bool) {
            let latch = if width == 4 {
                read_u32_le(src, nbytes - 4)
            } else {
                let h = u32::from(read_u16_le(src, nbytes - 2));
                h | (h << 16)
            };
            if is_vram {
                if dst != src {
                    dst.copy_from_slice(src);
                    (latch, true)
                } else {
                    (latch, false)
                }
            } else {
                dst.copy_from_slice(src);
                (latch, false)
            }
        };
        let src_off = match source_region {
            REGION_EWRAM => {
                let off = (source as usize) & (SIZE_EWRAM - w_usize);
                (off + nbytes <= SIZE_EWRAM).then_some(off)
            }
            REGION_IWRAM => {
                let off = (source as usize) & (SIZE_IWRAM - w_usize);
                (off + nbytes <= SIZE_IWRAM).then_some(off)
            }
            REGION_VRAM => {
                let off = (source as usize) & (0x0001_FFFF & !(w_usize - 1));
                (off + nbytes <= SIZE_VRAM).then_some(off)
            }
            REGION_ROM0..=REGION_ROM2_EX => {
                let off = (source as usize) & (SIZE_ROM0 - w_usize);
                (off + nbytes <= gba.rom.len()).then_some(off)
            }
            _ => None,
        };
        let dst_off = match dest_region {
            REGION_EWRAM => {
                let off = (dest as usize) & (SIZE_EWRAM - w_usize);
                (off + nbytes <= SIZE_EWRAM).then_some(off)
            }
            REGION_IWRAM => {
                let off = (dest as usize) & (SIZE_IWRAM - w_usize);
                (off + nbytes <= SIZE_IWRAM).then_some(off)
            }
            REGION_VRAM => {
                let off = (dest as usize) & (0x0001_FFFF & !(w_usize - 1));
                (off + nbytes <= SIZE_VRAM).then_some(off)
            }
            _ => None,
        };
        if let (Some(so), Some(doff)) = (src_off, dst_off) {
            let result = match (source_region, dest_region) {
                (REGION_ROM0..=REGION_ROM2_EX, REGION_EWRAM) => Some(copy_bulk(
                    &gba.rom[so..so + nbytes],
                    &mut gba.ewram[doff..doff + nbytes],
                    false,
                )),
                (REGION_ROM0..=REGION_ROM2_EX, REGION_IWRAM) => Some(copy_bulk(
                    &gba.rom[so..so + nbytes],
                    &mut gba.iwram[doff..doff + nbytes],
                    false,
                )),
                (REGION_ROM0..=REGION_ROM2_EX, REGION_VRAM) => Some(copy_bulk(
                    &gba.rom[so..so + nbytes],
                    &mut gba.video.vram[doff..doff + nbytes],
                    true,
                )),
                (REGION_EWRAM, REGION_IWRAM) => Some(copy_bulk(
                    &gba.ewram[so..so + nbytes],
                    &mut gba.iwram[doff..doff + nbytes],
                    false,
                )),
                (REGION_EWRAM, REGION_VRAM) => Some(copy_bulk(
                    &gba.ewram[so..so + nbytes],
                    &mut gba.video.vram[doff..doff + nbytes],
                    true,
                )),
                (REGION_IWRAM, REGION_EWRAM) => Some(copy_bulk(
                    &gba.iwram[so..so + nbytes],
                    &mut gba.ewram[doff..doff + nbytes],
                    false,
                )),
                (REGION_IWRAM, REGION_VRAM) => Some(copy_bulk(
                    &gba.iwram[so..so + nbytes],
                    &mut gba.video.vram[doff..doff + nbytes],
                    true,
                )),
                (REGION_VRAM, REGION_EWRAM) => Some(copy_bulk(
                    &gba.video.vram[so..so + nbytes],
                    &mut gba.ewram[doff..doff + nbytes],
                    false,
                )),
                (REGION_VRAM, REGION_IWRAM) => Some(copy_bulk(
                    &gba.video.vram[so..so + nbytes],
                    &mut gba.iwram[doff..doff + nbytes],
                    false,
                )),
                _ => None,
            };
            if let Some((latch, vram_changed)) = result {
                if vram_changed {
                    gba.video.write_vram_notify();
                }
                gba.dma[number].latch = latch;
                gba.bus = latch;
                done = true;
            }
        }
    }

    // Fast path 2: general batched word loop (covers fixed-source fills, OAM/Palette, wrapping,
    // decrementing, and same-region copies).
    if !done {
        let mut s_addr = source;
        let mut d_addr = dest;
        let s_step = src_off_step as u32;
        let d_step = dst_off_step as u32;
        let mut vram_changed = false;
        let mut oam_changed = false;
        let mut latch = gba.dma[number].latch;

        if width == 4 {
            for _ in 0..n {
                let word = match source_region {
                    REGION_EWRAM => read_u32_le(&*gba.ewram, (s_addr as usize) & (SIZE_EWRAM - 4)),
                    REGION_IWRAM => read_u32_le(&*gba.iwram, (s_addr as usize) & (SIZE_IWRAM - 4)),
                    REGION_PALETTE_RAM => {
                        let idx = ((s_addr as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                        u32::from(gba.video.palette[idx])
                            | (u32::from(gba.video.palette[idx + 1]) << 16)
                    }
                    REGION_VRAM => read_u32_le(&*gba.video.vram, (s_addr as usize) & 0x0001_FFFC),
                    REGION_OAM => {
                        let idx = ((s_addr as usize) & (SIZE_OAM - 4)) >> 1;
                        u32::from(gba.video.oam[idx]) | (u32::from(gba.video.oam[idx + 1]) << 16)
                    }
                    _ => read_u32_le(&gba.rom, (s_addr as usize) & (SIZE_ROM0 - 4)),
                };
                latch = word;
                match dest_region {
                    REGION_EWRAM => {
                        write_u32_le(&mut *gba.ewram, (d_addr as usize) & (SIZE_EWRAM - 4), word);
                    }
                    REGION_IWRAM => {
                        write_u32_le(&mut *gba.iwram, (d_addr as usize) & (SIZE_IWRAM - 4), word);
                    }
                    REGION_PALETTE_RAM => {
                        let idx = ((d_addr as usize) & (SIZE_PALETTE_RAM - 4)) >> 1;
                        let lo = word as u16;
                        let hi = (word >> 16) as u16;
                        if gba.video.palette[idx] != lo || gba.video.palette[idx + 1] != hi {
                            gba.video.write_palette_entry(idx + 1, hi);
                            gba.video.write_palette_entry(idx, lo);
                        }
                    }
                    REGION_VRAM => {
                        let idx = (d_addr as usize) & 0x0001_FFFC;
                        if read_u32_le(&*gba.video.vram, idx) != word {
                            write_u32_le(&mut *gba.video.vram, idx, word);
                            vram_changed = true;
                        }
                    }
                    REGION_OAM => {
                        let idx = ((d_addr as usize) & (SIZE_OAM - 4)) >> 1;
                        let lo = word as u16;
                        let hi = (word >> 16) as u16;
                        if gba.video.oam[idx] != lo || gba.video.oam[idx + 1] != hi {
                            gba.video.oam[idx] = lo;
                            gba.video.oam[idx + 1] = hi;
                            oam_changed = true;
                        }
                    }
                    _ => {}
                }
                s_addr = s_addr.wrapping_add(s_step);
                d_addr = d_addr.wrapping_add(d_step);
            }
            gba.dma[number].latch = latch;
            gba.bus = latch;
        } else {
            for _ in 0..n {
                let half = match source_region {
                    REGION_EWRAM => read_u16_le(&*gba.ewram, (s_addr as usize) & (SIZE_EWRAM - 2)),
                    REGION_IWRAM => read_u16_le(&*gba.iwram, (s_addr as usize) & (SIZE_IWRAM - 2)),
                    REGION_PALETTE_RAM => {
                        let idx = ((s_addr as usize) & (SIZE_PALETTE_RAM - 2)) >> 1;
                        gba.video.palette[idx]
                    }
                    REGION_VRAM => read_u16_le(&*gba.video.vram, (s_addr as usize) & 0x0001_FFFE),
                    REGION_OAM => {
                        let idx = ((s_addr as usize) & (SIZE_OAM - 2)) >> 1;
                        gba.video.oam[idx]
                    }
                    _ => read_u16_le(&gba.rom, (s_addr as usize) & (SIZE_ROM0 - 2)),
                };
                let h32 = u32::from(half);
                latch = h32 | (h32 << 16);
                match dest_region {
                    REGION_EWRAM => {
                        write_u16_le(&mut *gba.ewram, (d_addr as usize) & (SIZE_EWRAM - 2), half);
                    }
                    REGION_IWRAM => {
                        write_u16_le(&mut *gba.iwram, (d_addr as usize) & (SIZE_IWRAM - 2), half);
                    }
                    REGION_PALETTE_RAM => {
                        let idx = ((d_addr as usize) & (SIZE_PALETTE_RAM - 2)) >> 1;
                        if gba.video.palette[idx] != half {
                            gba.video.write_palette_entry(idx, half);
                        }
                    }
                    REGION_VRAM => {
                        let idx = (d_addr as usize) & 0x0001_FFFE;
                        if read_u16_le(&*gba.video.vram, idx) != half {
                            write_u16_le(&mut *gba.video.vram, idx, half);
                            vram_changed = true;
                        }
                    }
                    REGION_OAM => {
                        let idx = ((d_addr as usize) & (SIZE_OAM - 2)) >> 1;
                        if gba.video.oam[idx] != half {
                            gba.video.oam[idx] = half;
                            oam_changed = true;
                        }
                    }
                    _ => {}
                }
                s_addr = s_addr.wrapping_add(s_step);
                d_addr = d_addr.wrapping_add(d_step);
            }
            gba.dma[number].latch = latch;
            gba.bus = latch;
        }
        if vram_changed {
            gba.video.write_vram_notify();
        }
        if oam_changed {
            gba.video.write_oam_notify();
        }
    }

    let next_src = source.wrapping_add((src_off_step as u32).wrapping_mul(max_words));
    let next_dst = dest.wrapping_add((dst_off_step as u32).wrapping_mul(max_words));
    gba.dma[number].next_source = next_src;
    gba.dma[number].next_dest = next_dst;
    gba.dma[number].next_count = rem - max_words;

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

    // Word `max_words - 1` ran at `t_next + (max_words - 1) * step_cycles`, scheduling the next
    // word at `t_next + max_words * step_cycles`.
    let last_word_time = t_next.wrapping_add(((max_words - 1) as i32).wrapping_mul(step_cycles));
    gba.timing.master_cycles = last_word_time as u32;
    gba.dma[number].when = last_word_time.wrapping_add(step_cycles);

    Some((source_region, dest_region))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::{REG_DMA3CNT_LO, reg};
    use forge_arm7tdmi::ArmBus;

    const BASE_IWRAM: u32 = 0x0300_0000;
    const BASE_VRAM: u32 = 0x0600_0000;

    fn run_dma_until_done(gba: &mut GbaState, cpu: &mut Arm7Tdmi, max_steps: usize) {
        for _ in 0..max_steps {
            if gba.active_dma < 0 {
                break;
            }
            let next = gba.timing.next_event_delta(cpu.cycles).max(0);
            cpu.cycles = next;
            gba.process_events(cpu);
        }
    }

    #[test]
    fn batched_dma32_rom_to_vram_matches_exact_bytes_and_timing() {
        let mut rom = vec![0u8; 0x1000];
        for (i, chunk) in rom.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *chunk = (0x1000_0000u32 + i as u32).to_le_bytes();
        }
        let mut gba = GbaState::new();
        let mut cpu = Arm7Tdmi::new();
        gba.load_rom(&rom);
        cpu.reset(&mut gba);
        // Clear unrelated scheduled events so the whole burst runs uninterrupted.
        gba.timing.clear();
        cpu.cycles = 0;
        cpu.next_event = i32::MAX;

        write_sad(&mut gba, 3, BASE_ROM0 + 0x100);
        write_dad(&mut gba, 3, BASE_VRAM + 0x200);
        gba.io[reg(REG_DMA3CNT_LO)] = 64;
        // Enable, 32-bit, immediate, increment src & dst.
        write_cnt_hi(&mut gba, &mut cpu, 3, 0x8400);

        run_dma_until_done(&mut gba, &mut cpu, 16);
        assert_eq!(gba.active_dma, -1);
        assert_eq!(&gba.video.vram[0x200..0x300], &rom[0x100..0x200]);
        let expected_last = u32::from_le_bytes(rom[0x1FC..0x200].try_into().unwrap());
        assert_eq!(gba.dma[3].latch, expected_last);
        assert_eq!(gba.bus, expected_last);
        // 3 cycle start + word 0 (2 + nonseq32[ROM0] + nonseq32[VRAM]) + 63 * (2 + seq32[ROM0] + seq32[VRAM]) + 2 end
        let w0 = 2
            + i32::from(gba.waitstates_nonseq32[REGION_ROM0])
            + i32::from(gba.waitstates_nonseq32[REGION_VRAM]);
        let ws = 2
            + i32::from(gba.waitstates_seq32[REGION_ROM0])
            + i32::from(gba.waitstates_seq32[REGION_VRAM]);
        assert_eq!(gba.timing.master_cycles as i32, 3 + w0 + 63 * ws + 2);
    }

    #[test]
    fn batched_dma_yields_to_scheduled_event_and_higher_priority_dma() {
        let mut gba = GbaState::new();
        let mut cpu = Arm7Tdmi::new();
        cpu.reset(&mut gba);
        gba.timing.clear();
        cpu.cycles = 0;
        cpu.next_event = i32::MAX;

        for i in 0..128usize {
            let v = (0xA000_0000u32 + i as u32).to_le_bytes();
            gba.ewram[i * 4..i * 4 + 4].copy_from_slice(&v);
        }
        // Schedule a higher-priority DMA0 mid-way through DMA3's burst.
        write_sad(&mut gba, 3, BASE_EWRAM);
        write_dad(&mut gba, 3, BASE_IWRAM);
        gba.io[reg(REG_DMA3CNT_LO)] = 64;
        write_cnt_hi(&mut gba, &mut cpu, 3, 0x8400);

        // Pre-arm DMA0 (higher priority) to fire 40 cycles later from IWRAM -> EWRAM[0x400..].
        gba.iwram[0x100..0x104].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        write_sad(&mut gba, 0, BASE_IWRAM + 0x100);
        write_dad(&mut gba, 0, BASE_EWRAM + 0x400);
        gba.dma[0].reg = 0x8500; // enabled, 32-bit, fixed src, inc dst
        gba.dma[0].source_offset = 0;
        gba.dma[0].dest_offset = 4;
        gba.dma[0].next_source = BASE_IWRAM + 0x100;
        gba.dma[0].next_dest = BASE_EWRAM + 0x400;
        gba.dma[0].count = 8;
        gba.dma[0].next_count = 8;
        gba.dma[0].when = 40;
        update(&mut gba, &mut cpu);

        run_dma_until_done(&mut gba, &mut cpu, 32);
        assert_eq!(gba.active_dma, -1);
        assert_eq!(&gba.iwram[0..256], &gba.ewram[0..256]);
        for i in 0..8usize {
            let got =
                u32::from_le_bytes(gba.ewram[0x400 + i * 4..0x404 + i * 4].try_into().unwrap());
            assert_eq!(got, 0xDEAD_BEEF);
        }
    }
}

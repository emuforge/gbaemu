//! GBA 4-channel hardware timers (with cascade mode and audio FIFO clocking), ported from mGBA's
//! `src/gba/timer.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2018 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::dma;
use crate::io::{IRQ_TIMER0, REG_TM0CNT_LO, reg};
use crate::memory::GbaState;
use crate::timing::EventKind;
use forge_arm7tdmi::Arm7Tdmi;

const PRESCALE_TABLE: [u8; 4] = [0, 6, 8, 10];

/// Per-channel timer state.
#[derive(Debug, Clone, Default)]
pub struct Timer {
    pub reload: u16,
    pub last_event: i32,
    /// Bit-packed timer flags:
    /// - bits 0..3: `prescale_bits` (`0, 6, 8, 10`)
    /// - bit 4: `count_up` (cascade)
    /// - bit 6: `do_irq`
    /// - bit 7: `enable`
    pub flags: u32,
}

impl Timer {
    #[inline(always)]
    pub const fn is_count_up(&self) -> bool {
        (self.flags & 0x10) != 0
    }

    #[inline(always)]
    pub const fn is_do_irq(&self) -> bool {
        (self.flags & 0x40) != 0
    }

    #[inline(always)]
    pub const fn is_enable(&self) -> bool {
        (self.flags & 0x80) != 0
    }
}

#[inline(always)]
const fn tmcnt_lo_reg(timer: usize) -> usize {
    reg(REG_TM0CNT_LO + (timer << 2))
}

/// Reset all 4 hardware timers.
pub fn reset(gba: &mut GbaState) {
    gba.timers = [Timer::default(), Timer::default(), Timer::default(), Timer::default()];
}

/// Update `TMxCNT_LO` to its current counter value and reschedule its next overflow event.
pub fn update_register(gba: &mut GbaState, cpu: &mut Arm7Tdmi, timer: usize, cycles_late: i32) {
    let flags = gba.timers[timer].flags;
    if (flags & 0x80) == 0 || (flags & 0x10) != 0 {
        return;
    }

    let prescale_bits = flags & 0xF;
    let tick_mask = (1i32 << prescale_bits) - 1;
    let mut current_time = gba.timing.current_time(cpu.cycles).wrapping_sub(cycles_late);
    current_time &= !tick_mask;

    let mut tick_increment = current_time.wrapping_sub(gba.timers[timer].last_event);
    gba.timers[timer].last_event = current_time;
    tick_increment >>= prescale_bits;
    tick_increment += i32::from(gba.io[tmcnt_lo_reg(timer)]);
    let reload_step = 0x10000 - i32::from(gba.timers[timer].reload);
    while tick_increment >= 0x10000 {
        tick_increment -= reload_step;
    }
    gba.io[tmcnt_lo_reg(timer)] = tick_increment as u16;

    let next_delta = (0x10000 - tick_increment) << prescale_bits;
    current_time = current_time.wrapping_add(next_delta) & !tick_mask;
    let ev = EventKind::timer(timer);
    gba.timing.deschedule(ev);
    gba.timing.schedule_abs(ev, current_time, cpu.cycles, &mut cpu.next_event);
}

/// Write `TMxCNT_LO` (reload latch).
#[inline(always)]
pub fn write_lo(gba: &mut GbaState, timer: usize, reload: u16) {
    gba.timers[timer].reload = reload;
}

/// Write `TMxCNT_HI` (control register).
pub fn write_hi(gba: &mut GbaState, cpu: &mut Arm7Tdmi, timer: usize, control: u16) {
    update_register(gba, cpu, timer, 0);

    let prescale_bits = u32::from(PRESCALE_TABLE[(control & 3) as usize]);
    let old_flags = gba.timers[timer].flags;
    let count_up = timer > 0 && (control & 0x0004) != 0;
    let do_irq = (control & 0x0040) != 0;
    let enable = (control & 0x0080) != 0;
    let new_flags = prescale_bits
        | (u32::from(count_up) << 4)
        | (u32::from(do_irq) << 6)
        | (u32::from(enable) << 7);
    gba.timers[timer].flags = new_flags;

    let old_enable = (old_flags & 0x80) != 0;
    let old_count_up = (old_flags & 0x10) != 0;
    let old_prescale = old_flags & 0xF;

    let mut reschedule = false;
    if old_enable != enable {
        reschedule = true;
        if enable {
            gba.io[tmcnt_lo_reg(timer)] = gba.timers[timer].reload;
        }
    } else if old_count_up != count_up || prescale_bits != old_prescale {
        reschedule = true;
    }

    if reschedule {
        let ev = EventKind::timer(timer);
        gba.timing.deschedule(ev);
        if enable && !count_up {
            let tick_mask = (1i32 << prescale_bits) - 1;
            gba.timers[timer].last_event = gba.timing.current_time(cpu.cycles) & !tick_mask;
            update_register(gba, cpu, timer, 0);
        }
    }
}

/// Handle a timer overflow event (`EventKind::Timer0..=Timer3`).
pub fn on_event(gba: &mut GbaState, cpu: &mut Arm7Tdmi, timer_id: usize, cycles_late: i32) {
    if gba.timers[timer_id].is_count_up() {
        gba.io[tmcnt_lo_reg(timer_id)] = gba.timers[timer_id].reload;
    } else {
        update_register(gba, cpu, timer_id, cycles_late);
    }

    if gba.timers[timer_id].is_do_irq() {
        gba.raise_irq(cpu, IRQ_TIMER0 + (timer_id as u16), cycles_late);
    }

    if gba.audio.enable && timer_id < 2 {
        let tid = timer_id as u8;
        if (gba.audio.ch_a_left || gba.audio.ch_a_right)
            && gba.audio.ch_a_timer == tid
            && let Some(dma_ch) = gba.audio.sample_fifo(0, &gba.timing, cpu.cycles)
        {
            dma::schedule_fifo_dma(gba, cpu, dma_ch, cycles_late);
        }
        if (gba.audio.ch_b_left || gba.audio.ch_b_right)
            && gba.audio.ch_b_timer == tid
            && let Some(dma_ch) = gba.audio.sample_fifo(1, &gba.timing, cpu.cycles)
        {
            dma::schedule_fifo_dma(gba, cpu, dma_ch, cycles_late);
        }
    }

    if timer_id < 3 {
        let next = timer_id + 1;
        if gba.timers[next].is_count_up() && gba.timers[next].is_enable() {
            let val = gba.io[tmcnt_lo_reg(next)].wrapping_add(1);
            gba.io[tmcnt_lo_reg(next)] = val;
            if val == 0 && gba.timers[next].is_enable() {
                on_event(gba, cpu, next, cycles_late);
            }
        }
    }
}

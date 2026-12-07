//! Cycle-accurate event scheduler, ported from mGBA's `src/core/timing.c` (MPL-2.0).
//!
//! Copyright (c) 2013-2016 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

/// Scheduled hardware event kinds, ordered strictly by mGBA's tie-breaking priority
/// (lowest index = highest priority).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum EventKind {
    /// Delayed IRQ assertion (priority 0x00).
    Irq = 0,
    /// Video HDraw / HBlank transition (priority 0x08).
    Video = 1,
    /// PSG 512 Hz frame sequencer (priority 0x10).
    AudioPsg = 2,
    /// Audio sample batch output (priority 0x18).
    AudioSample = 3,
    /// Hardware timer 0 overflow (priority 0x20).
    Timer0 = 4,
    /// Hardware timer 1 overflow (priority 0x21).
    Timer1 = 5,
    /// Hardware timer 2 overflow (priority 0x22).
    Timer2 = 6,
    /// Hardware timer 3 overflow (priority 0x23).
    Timer3 = 7,
    /// DMA service step (priority 0x40).
    Dma = 8,
    /// Flash / EEPROM settling timer (priority 0x70).
    SaveDust = 9,
    /// Serial I/O transfer completion (priority 0x80).
    Sio = 10,
}

impl EventKind {
    /// Total number of event slots.
    pub const COUNT: usize = 11;

    /// Convert a timer index `0..4` to its `EventKind`.
    #[inline(always)]
    pub const fn timer(idx: usize) -> Self {
        match idx {
            0 => Self::Timer0,
            1 => Self::Timer1,
            2 => Self::Timer2,
            _ => Self::Timer3,
        }
    }

    #[inline(always)]
    pub(crate) const fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Irq,
            1 => Self::Video,
            2 => Self::AudioPsg,
            3 => Self::AudioSample,
            4 => Self::Timer0,
            5 => Self::Timer1,
            6 => Self::Timer2,
            7 => Self::Timer3,
            8 => Self::Dma,
            9 => Self::SaveDust,
            _ => Self::Sio,
        }
    }
}

/// Fixed-size bitmask event queue with zero allocation and exact mGBA priority tie-breaking.
#[derive(Debug, Clone)]
pub struct Timing {
    /// Accumulated master cycles (wrapping 32-bit, matching mGBA's `masterCycles`).
    pub master_cycles: u32,
    /// Bitmask of currently scheduled events (bit `i` corresponds to `EventKind` `i`).
    pub active: u16,
    /// Absolute `master_cycles` timestamp for each event.
    pub when: [u32; EventKind::COUNT],
    /// Set by `interrupt()` (at VBlank) so the current tick loop yields cleanly to the frame loop.
    pub interrupted: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Self::new()
    }
}

impl Timing {
    /// Create an empty scheduler.
    #[must_use]
    pub const fn new() -> Self {
        Self { master_cycles: 0, active: 0, when: [0; EventKind::COUNT], interrupted: false }
    }

    /// Clear all scheduled events and reset master cycles.
    pub fn clear(&mut self) {
        self.master_cycles = 0;
        self.active = 0;
        self.when = [0; EventKind::COUNT];
        self.interrupted = false;
    }

    /// Current cycle timestamp (`master_cycles + cpu_cycles`).
    #[inline(always)]
    pub const fn current_time(&self, cpu_cycles: i32) -> i32 {
        self.master_cycles.wrapping_add(cpu_cycles as u32) as i32
    }

    /// Cycles remaining until `event` fires (relative to current CPU cycle).
    #[inline(always)]
    pub const fn until(&self, event: EventKind, cpu_cycles: i32) -> i32 {
        self.when[event as usize].wrapping_sub(self.master_cycles).wrapping_sub(cpu_cycles as u32)
            as i32
    }

    /// Whether `event` is currently scheduled.
    #[inline(always)]
    pub const fn is_scheduled(&self, event: EventKind) -> bool {
        (self.active & (1 << (event as usize))) != 0
    }

    /// Schedule `event` to fire `when` cycles from now (`current_time`), updating `next_event`.
    #[inline(always)]
    pub fn schedule(&mut self, event: EventKind, when: i32, cpu_cycles: i32, next_event: &mut i32) {
        let next = when.wrapping_add(cpu_cycles);
        self.when[event as usize] = self.master_cycles.wrapping_add(next as u32);
        self.active |= 1 << (event as usize);
        if next < *next_event {
            *next_event = next;
        }
    }

    /// Schedule `event` at an absolute `master_cycles` timestamp `abs_when`.
    #[inline(always)]
    pub fn schedule_abs(
        &mut self,
        event: EventKind,
        abs_when: i32,
        cpu_cycles: i32,
        next_event: &mut i32,
    ) {
        let rel = abs_when.wrapping_sub(self.current_time(cpu_cycles));
        self.schedule(event, rel, cpu_cycles, next_event);
    }

    /// Remove `event` from the schedule if present.
    #[inline(always)]
    pub fn deschedule(&mut self, event: EventKind) {
        self.active &= !(1 << (event as usize));
    }

    /// Stop the current tick loop cleanly (called at VBlank end-of-frame).
    #[inline(always)]
    pub fn interrupt(&mut self) {
        self.interrupted = true;
    }

    /// Cycles from `master_cycles + cpu_cycles` until the earliest scheduled event.
    #[inline(always)]
    pub fn next_event_delta(&self, cpu_cycles: i32) -> i32 {
        let mut mask = self.active;
        if mask == 0 {
            return i32::MAX;
        }
        let mut best = i32::MAX;
        while mask != 0 {
            let idx = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let delta = self.when[idx].wrapping_sub(self.master_cycles) as i32;
            if delta < best {
                best = delta;
            }
        }
        best.wrapping_sub(cpu_cycles)
    }

    /// Pop the next due event (`when <= master_cycles`), returning `(event, cycles_late)`.
    /// If no event is due yet (or `interrupted` is set), returns `Err(cycles_until_next)`.
    #[inline(always)]
    pub fn pop_due(&mut self) -> Result<(EventKind, i32), i32> {
        if self.interrupted {
            self.interrupted = false;
            return Err(self.next_event_delta(0));
        }
        let mut mask = self.active;
        if mask == 0 {
            return Err(i32::MAX);
        }
        let mut best_idx = 0usize;
        let mut best_delta = i32::MAX;
        while mask != 0 {
            let idx = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let delta = self.when[idx].wrapping_sub(self.master_cycles) as i32;
            if delta < best_delta {
                best_delta = delta;
                best_idx = idx;
            }
        }
        if best_delta > 0 {
            return Err(best_delta);
        }
        self.active &= !(1 << best_idx);
        Ok((EventKind::from_index(best_idx), -best_delta))
    }
}

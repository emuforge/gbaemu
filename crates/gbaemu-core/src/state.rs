//! Deterministic savestates for `gbaemu-core` via `forge-state`.
//!
//! Every hardware component is written in fixed, versioned little-endian sections. On load, the
//! whole stream is checked first (`forge_state::check`) and derived caches (waitstates, active
//! code region, converted palette colors, scanline dirty flags) are reconstructed deterministically.

use forge_state::{StateIo, Stateful};

use crate::Gba;
use crate::audio::{
    AudioFifo, FIFO_WORDS, MAX_BATCH_SAMPLES, PsgEnvelope, PsgNoise, PsgSquare, PsgSweep, PsgWave,
};
use crate::dma::DmaChannel;
use crate::io::{REG_INTERNAL_EXWAITCNT_HI, REG_WAITCNT, reg};
use crate::savedata::SaveType;
use crate::sio::SioMode;
use crate::timing::EventKind;
use crate::video::{SCREEN_HEIGHT, SCREEN_WIDTH};
use forge_arm7tdmi::{ARM_PC, ArmBus};

fn state_envelope(env: &mut PsgEnvelope, io: &mut StateIo) {
    env.length.state(io);
    env.duty.state(io);
    env.step_time.state(io);
    env.initial_volume.state(io);
    env.current_volume.state(io);
    env.direction.state(io);
    env.dead.state(io);
    env.next_step.state(io);
}

fn state_sweep(sw: &mut PsgSweep, io: &mut StateIo) {
    sw.shift.state(io);
    sw.time.state(io);
    sw.step.state(io);
    sw.direction.state(io);
    sw.enable.state(io);
    sw.occurred.state(io);
    sw.real_frequency.state(io);
}

fn state_square(sq: &mut PsgSquare, io: &mut StateIo) {
    state_sweep(&mut sq.sweep, io);
    state_envelope(&mut sq.envelope, io);
    sq.frequency.state(io);
    sq.length.state(io);
    sq.stop.state(io);
    sq.last_update.state(io);
    sq.index.state(io);
    sq.sample.state(io);
}

fn state_wave(w: &mut PsgWave, io: &mut StateIo) {
    w.size.state(io);
    w.bank.state(io);
    w.enable.state(io);
    w.volume.state(io);
    w.rate.state(io);
    w.length.state(io);
    w.stop.state(io);
    for word in &mut w.wavedata {
        word.state(io);
    }
    w.next_update.state(io);
    w.readable.state(io);
    w.sample.state(io);
}

fn state_noise(n: &mut PsgNoise, io: &mut StateIo) {
    state_envelope(&mut n.envelope, io);
    n.ratio.state(io);
    n.frequency.state(io);
    n.power.state(io);
    n.length.state(io);
    n.stop.state(io);
    n.lfsr.state(io);
    n.last_event.state(io);
    n.n_samples.state(io);
    n.samples.state(io);
    n.sample.state(io);
}

fn state_fifo(f: &mut AudioFifo, io: &mut StateIo) {
    for word in &mut f.fifo {
        word.state(io);
    }
    let mut w = f.fifo_write as u8;
    let mut r = f.fifo_read as u8;
    let mut dma = f.dma_source as u8;
    w.state(io);
    r.state(io);
    dma.state(io);
    if usize::from(w) >= FIFO_WORDS || usize::from(r) >= FIFO_WORDS || dma > 3 {
        io.fail("invalid audio FIFO index");
    } else {
        f.fifo_write = usize::from(w);
        f.fifo_read = usize::from(r);
        f.dma_source = usize::from(dma);
    }
    f.internal_sample.state(io);
    f.internal_remaining.state(io);
    for s in &mut f.samples {
        s.state(io);
    }
}

fn state_dma(d: &mut DmaChannel, io: &mut StateIo) {
    d.reg.state(io);
    d.source.state(io);
    d.dest.state(io);
    d.count.state(io);
    d.source_offset.state(io);
    d.dest_offset.state(io);
    d.next_source.state(io);
    d.next_dest.state(io);
    d.next_count.state(io);
    d.when.state(io);
    d.cycles.state(io);
    d.latch.state(io);
}

impl Stateful for Gba {
    fn state(&mut self, io: &mut StateIo) {
        let is_loading = io.loading();

        // 1. ARM7TDMI CPU state
        self.cpu.state(io);

        // 2. Timing scheduler & bus misc
        io.section(*b"TIME", 1, |io, _| {
            self.state.timing.master_cycles.state(io);
            self.state.timing.active.state(io);
            for w in &mut self.state.timing.when {
                w.state(io);
            }
            self.state.timing.interrupted.state(io);
            self.state.active_region.state(io);
            self.state.bios_prefetch.state(io);
            self.state.prefetch.state(io);
            self.state.last_prefetched_pc.state(io);
            self.state.bus.state(io);
            self.state.keys_active.state(io);
            self.state.keys_last.state(io);
            self.state.cpu_blocked.state(io);
            self.state.early_exit.state(io);
            self.state.performing_dma.state(io);
            self.state.dma_pc.state(io);
            self.state.bios_stall.state(io);
            self.state.total_frames.state(io);
        });

        // 3. RAM & I/O registers
        io.section(*b"MEM ", 1, |io, _| {
            io.bytes(&mut *self.state.ewram);
            io.bytes(&mut *self.state.iwram);
            for r in &mut self.state.io {
                r.state(io);
            }
        });

        // 4. DMA & Timers
        io.section(*b"DMA ", 1, |io, _| {
            for ch in &mut self.state.dma {
                state_dma(ch, io);
            }
            self.state.active_dma.state(io);
            if self.state.active_dma < -1 || self.state.active_dma > 3 {
                io.fail("invalid active DMA channel");
            }
            for t in &mut self.state.timers {
                t.reload.state(io);
                t.last_event.state(io);
                t.flags.state(io);
            }
        });

        // 5. Video PPU & VRAM/Palette/OAM
        io.section(*b"VID ", 1, |io, _| {
            self.state.video.vcount.state(io);
            self.state.video.next_is_hblank.state(io);
            self.state.video.stall_mask.state(io);
            self.state.video.frame_counter.state(io);
            if self.state.video.vcount < 0 || self.state.video.vcount >= 228 {
                io.fail("invalid video vcount");
            }
            for p in &mut self.state.video.palette {
                p.state(io);
            }
            io.bytes(&mut *self.state.video.vram);
            for o in &mut self.state.video.oam {
                o.state(io);
            }
            self.state.video.dispcnt.state(io);
            self.state.video.target1_obj.state(io);
            self.state.video.target1_bd.state(io);
            self.state.video.target2_obj.state(io);
            self.state.video.target2_bd.state(io);
            self.state.video.blend_dirty.state(io);
            self.state.video.blend_effect.state(io);
            self.state.video.blda.state(io);
            self.state.video.bldb.state(io);
            self.state.video.bldy.state(io);
            self.state.video.mosaic.state(io);
            self.state.video.stereo.state(io);
            for w in &mut self.state.video.win_n {
                w.h_start.state(io);
                w.h_end.state(io);
                w.v_start.state(io);
                w.v_end.state(io);
                w.on.state(io);
                w.control.packed.state(io);
            }
            self.state.video.winout.packed.state(io);
            self.state.video.objwin.packed.state(io);
            for bg in &mut self.state.video.bg {
                bg.index.state(io);
                bg.enabled.state(io);
                bg.priority.state(io);
                bg.char_base.state(io);
                bg.mosaic.state(io);
                bg.multipalette.state(io);
                bg.screen_base.state(io);
                bg.overflow.state(io);
                bg.size.state(io);
                bg.target1.state(io);
                bg.target2.state(io);
                bg.x.state(io);
                bg.y.state(io);
                bg.refx.state(io);
                bg.refy.state(io);
                bg.dx.state(io);
                bg.dmx.state(io);
                bg.dy.state(io);
                bg.dmy.state(io);
                bg.sx.state(io);
                bg.sy.state(io);
            }
            for r in &mut self.state.video.next_io {
                r.state(io);
            }
            let mut next_y = self.state.video.next_y as u16;
            next_y.state(io);
            if usize::from(next_y) > SCREEN_HEIGHT {
                io.fail("invalid video next_y");
            } else {
                self.state.video.next_y = usize::from(next_y);
            }
        });

        // 6. Audio APU
        io.section(*b"APU ", 1, |io, _| {
            state_square(&mut self.state.audio.ch1, io);
            state_square(&mut self.state.audio.ch2, io);
            state_wave(&mut self.state.audio.ch3, io);
            state_noise(&mut self.state.audio.ch4, io);
            self.state.audio.playing_ch1.state(io);
            self.state.audio.playing_ch2.state(io);
            self.state.audio.playing_ch3.state(io);
            self.state.audio.playing_ch4.state(io);
            self.state.audio.ch1_left.state(io);
            self.state.audio.ch1_right.state(io);
            self.state.audio.ch2_left.state(io);
            self.state.audio.ch2_right.state(io);
            self.state.audio.ch3_left.state(io);
            self.state.audio.ch3_right.state(io);
            self.state.audio.ch4_left.state(io);
            self.state.audio.ch4_right.state(io);
            self.state.audio.volume_left.state(io);
            self.state.audio.volume_right.state(io);
            self.state.audio.psg_frame.state(io);
            state_fifo(&mut self.state.audio.ch_a, io);
            state_fifo(&mut self.state.audio.ch_b, io);
            self.state.audio.enable.state(io);
            self.state.audio.soundbias.state(io);
            self.state.audio.volume.state(io);
            self.state.audio.volume_ch_a.state(io);
            self.state.audio.volume_ch_b.state(io);
            self.state.audio.ch_a_right.state(io);
            self.state.audio.ch_a_left.state(io);
            self.state.audio.ch_a_timer.state(io);
            self.state.audio.ch_b_right.state(io);
            self.state.audio.ch_b_left.state(io);
            self.state.audio.ch_b_timer.state(io);
            self.state.audio.sample_interval.state(io);
            self.state.audio.last_sample.state(io);
            let mut sidx = self.state.audio.sample_index as u8;
            sidx.state(io);
            if usize::from(sidx) > MAX_BATCH_SAMPLES {
                io.fail("invalid audio sample_index");
            } else {
                self.state.audio.sample_index = usize::from(sidx);
            }
            for (l, r) in &mut self.state.audio.current_samples {
                l.state(io);
                r.state(io);
            }
            self.state.audio.resample_phase.state(io);
            self.state.audio.prev_sample.0.state(io);
            self.state.audio.prev_sample.1.state(io);
        });

        // 7. Save memory, GPIO/RTC, and SIO
        io.section(*b"CART", 1, |io, _| {
            let mut kind = self.state.savedata.kind as u8;
            kind.state(io);
            if let Some(k) = SaveType::from_u8(kind) {
                self.state.savedata.kind = k;
            } else {
                io.fail("invalid savedata type");
            }
            io.blob(&mut self.state.savedata.data);
            self.state.savedata.flash_bank.state(io);
            self.state.savedata.flash_state.state(io);
            self.state.savedata.command.state(io);
            self.state.savedata.settling.state(io);
            self.state.savedata.write_address.state(io);
            self.state.savedata.read_bits_remaining.state(io);
            self.state.savedata.read_address.state(io);
            self.state.savedata.dirty.state(io);

            self.state.hw.devices.state(io);
            self.state.hw.read_write.state(io);
            self.state.hw.write_latch.state(io);
            self.state.hw.pin_state.state(io);
            self.state.hw.direction.state(io);
            self.state.hw.rtc.bytes_remaining.state(io);
            self.state.hw.rtc.bits_read.state(io);
            self.state.hw.rtc.bits.state(io);
            self.state.hw.rtc.command_active.state(io);
            self.state.hw.rtc.sck_edge.state(io);
            self.state.hw.rtc.sio_output.state(io);
            self.state.hw.rtc.command.state(io);
            self.state.hw.rtc.control.state(io);
            io.bytes(&mut self.state.hw.rtc.time);
            self.state.hw.rtc.base_unix_secs.state(io);
            self.state.hw.light_counter.state(io);
            self.state.hw.light_edge.state(io);
            self.state.hw.light_sample.state(io);
            self.state.hw.gyro_sample.state(io);
            self.state.hw.gyro_edge.state(io);
            self.state.hw.tilt_x.state(io);
            self.state.hw.tilt_y.state(io);
            self.state.hw.tilt_state.state(io);
            self.state.hw.rumble_active.state(io);
            self.state.hw.rumble_on_cycles.state(io);
            self.state.hw.rumble_last_cycle.state(io);

            self.state.sio.rcnt.state(io);
            self.state.sio.siocnt.state(io);
            let mut smode = self.state.sio.mode as u8;
            smode.state(io);
            self.state.sio.mode = match smode {
                0 => SioMode::Normal8,
                1 => SioMode::Normal32,
                2 => SioMode::Multi,
                3 => SioMode::Uart,
                8 => SioMode::Gpio,
                12 => SioMode::Joybus,
                _ => {
                    io.fail("invalid SIO mode");
                    SioMode::Gpio
                }
            };
        });

        // 8. Framebuffer (so a loaded state immediately displays the saved picture)
        io.section(*b"PICT", 1, |io, _| {
            if self.state.video.framebuffer.len() != SCREEN_WIDTH * SCREEN_HEIGHT {
                self.state.video.framebuffer.resize(SCREEN_WIDTH * SCREEN_HEIGHT, 0xFFFF_FFFF);
            }
            for px in &mut self.state.video.framebuffer {
                px.state(io);
            }
        });

        if is_loading && io.failed().is_none() {
            // Recompute derived waitstate tables, active code region, and video renderer caches
            // without clobbering serialized prefetch or palette-blend state.
            let waitcnt = self.state.io[reg(REG_WAITCNT)];
            let exwait = self.state.io[reg(REG_INTERNAL_EXWAITCNT_HI)];
            let saved_last_prefetched_pc = self.state.last_prefetched_pc;
            let saved_bios_prefetch = self.state.bios_prefetch;
            let saved_active_region = self.state.active_region;
            self.state.adjust_waitstates(&mut self.cpu, waitcnt);
            self.state.adjust_ewram_waitstates(&mut self.cpu, exwait);
            self.state.active_region = -1;
            let pc = self.cpu.gprs[ARM_PC];
            self.state.set_active_region(&mut self.cpu, pc);
            self.state.last_prefetched_pc = saved_last_prefetched_pc;
            self.state.bios_prefetch = saved_bios_prefetch;
            self.state.active_region = saved_active_region;
            // Restore converted palette cache and force full redraw.
            for i in 0..512 {
                let p = self.state.video.palette[i];
                self.state.video.write_palette_entry(i, p);
            }
            self.state.video.mark_all_dirty();
            self.state.video.write_oam_notify();
            self.state.audio.recompute_resample_step();
            // Validate timing bitmask only references valid events.
            self.state.timing.active &= (1u16 << EventKind::COUNT) - 1;
            self.state.wait_loop.reset();
        }
    }
}

impl Gba {
    /// Serialize the complete console state into deterministic little-endian bytes.
    #[must_use]
    pub fn save_state(&mut self) -> Vec<u8> {
        let mut io = StateIo::save();
        self.state(&mut io);
        io.into_bytes()
    }

    /// Restore the complete console state from bytes produced by [`Gba::save_state`].
    ///
    /// On error, the existing machine state is preserved unchanged.
    ///
    /// # Errors
    /// Returns a human-readable error string if the savestate is malformed, truncated, or
    /// contains out-of-range values.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        forge_state::check(bytes)?;
        let backup = self.save_state();
        let mut io = StateIo::load(bytes.to_vec());
        self.state(&mut io);
        if let Some(why) = io.failed() {
            let msg = why.to_owned();
            let mut restore = StateIo::load(backup);
            self.state(&mut restore);
            return Err(msg);
        }
        Ok(())
    }
}

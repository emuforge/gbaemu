//! GBA HLE BIOS software interrupts (SWIs), ported from mGBA's `src/gba/bios.c` (MPL-2.0).
//!
//! Uses `libm` (`cosf`, `sinf`, `exp2f`) so transcendental SWIs are bit-for-bit identical across
//! platforms and toolchains.
//!
//! Copyright (c) 2013-2015 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::io::{
    RCNT_INITIAL, REG_BG0CNT, REG_BG0HOFS, REG_BG0VOFS, REG_BG1CNT, REG_BG1HOFS, REG_BG1VOFS,
    REG_BG2CNT, REG_BG2HOFS, REG_BG2PA, REG_BG2PB, REG_BG2PC, REG_BG2PD, REG_BG2VOFS, REG_BG2X_LO,
    REG_BG2Y_LO, REG_BG3CNT, REG_BG3HOFS, REG_BG3PA, REG_BG3PB, REG_BG3PC, REG_BG3PD, REG_BG3VOFS,
    REG_BG3X_LO, REG_BG3Y_LO, REG_BLDALPHA, REG_BLDCNT, REG_BLDY, REG_DISPCNT, REG_DISPSTAT,
    REG_DMA0CNT_HI, REG_DMA0CNT_LO, REG_DMA0DAD_HI, REG_DMA0DAD_LO, REG_DMA0SAD_HI, REG_DMA0SAD_LO,
    REG_DMA1CNT_HI, REG_DMA1CNT_LO, REG_DMA1DAD_HI, REG_DMA1DAD_LO, REG_DMA1SAD_HI, REG_DMA1SAD_LO,
    REG_DMA2CNT_HI, REG_DMA2CNT_LO, REG_DMA2DAD_HI, REG_DMA2DAD_LO, REG_DMA2SAD_HI, REG_DMA2SAD_LO,
    REG_DMA3CNT_HI, REG_DMA3CNT_LO, REG_DMA3DAD_HI, REG_DMA3DAD_LO, REG_DMA3SAD_HI, REG_DMA3SAD_LO,
    REG_IE, REG_IF, REG_IME, REG_JOY_RECV_LO, REG_JOY_TRANS_LO, REG_JOYCNT, REG_MOSAIC, REG_RCNT,
    REG_SIOCNT, REG_SIOMLT_SEND, REG_SOUND1CNT_HI, REG_SOUND1CNT_LO, REG_SOUND1CNT_X,
    REG_SOUND2CNT_HI, REG_SOUND2CNT_LO, REG_SOUND3CNT_HI, REG_SOUND3CNT_LO, REG_SOUND3CNT_X,
    REG_SOUND4CNT_HI, REG_SOUND4CNT_LO, REG_SOUNDBIAS, REG_SOUNDCNT_HI, REG_SOUNDCNT_LO,
    REG_SOUNDCNT_X, REG_TM0CNT_HI, REG_TM0CNT_LO, REG_TM1CNT_HI, REG_TM1CNT_LO, REG_TM2CNT_HI,
    REG_TM2CNT_LO, REG_TM3CNT_HI, REG_TM3CNT_LO, REG_VCOUNT, REG_WAITCNT, REG_WIN0H, REG_WIN0V,
    REG_WIN1H, REG_WIN1V, REG_WININ, REG_WINOUT, reg,
};
use crate::memory::{
    BASE_EWRAM, BASE_IO, BASE_OFFSET, GbaState, REGION_BIOS, REGION_EWRAM, REGION_IWRAM,
    REGION_VRAM, SIZE_BIOS, SIZE_IWRAM,
};
use forge_arm7tdmi::{
    ARM_LR, ARM_PC, ARM_SP, Arm7Tdmi, ArmBus, ExecutionMode, LsmDirection, PrivilegeMode,
};

/// Official GBA BIOS checksum returned by `SWI 0x0D` (`GetBiosChecksum`).
pub const GBA_BIOS_CHECKSUM: u32 = 0xBAAE_187F;

const SWI_SOFT_RESET: u8 = 0x00;
const SWI_REGISTER_RAM_RESET: u8 = 0x01;
const SWI_HALT: u8 = 0x02;
const SWI_STOP: u8 = 0x03;
const SWI_INTR_WAIT: u8 = 0x04;
const SWI_VBLANK_INTR_WAIT: u8 = 0x05;
const SWI_DIV: u8 = 0x06;
const SWI_DIV_ARM: u8 = 0x07;
const SWI_SQRT: u8 = 0x08;
const SWI_ARCTAN: u8 = 0x09;
const SWI_ARCTAN2: u8 = 0x0A;
const SWI_CPU_SET: u8 = 0x0B;
const SWI_CPU_FAST_SET: u8 = 0x0C;
const SWI_GET_BIOS_CHECKSUM: u8 = 0x0D;
const SWI_BG_AFFINE_SET: u8 = 0x0E;
const SWI_OBJ_AFFINE_SET: u8 = 0x0F;
const SWI_BIT_UNPACK: u8 = 0x10;
const SWI_LZ77_UNCOMP_WRAM: u8 = 0x11;
const SWI_LZ77_UNCOMP_VRAM: u8 = 0x12;
const SWI_HUFFMAN_UNCOMP: u8 = 0x13;
const SWI_RL_UNCOMP_WRAM: u8 = 0x14;
const SWI_RL_UNCOMP_VRAM: u8 = 0x15;
const SWI_DIFF_8BIT_UNFILTER_WRAM: u8 = 0x16;
const SWI_DIFF_8BIT_UNFILTER_VRAM: u8 = 0x17;
const SWI_DIFF_16BIT_UNFILTER: u8 = 0x18;
const SWI_SOUND_BIAS: u8 = 0x19;
const SWI_MIDI_KEY_2_FREQ: u8 = 0x1F;
const SWI_SOUND_DRIVER_GET_JUMP_LIST: u8 = 0x2A;
const SWI_BUG_JUMP_TO_EWRAM: u8 = 0xD4;

const PI_F32: f32 = core::f32::consts::PI;

#[inline(always)]
fn mul_wait(r: i32) -> u32 {
    let u = r as u32;
    if (u & 0xFFFF_FF00) == 0xFFFF_FF00 || (u & 0xFFFF_FF00) == 0 {
        1
    } else if (u & 0xFFFF_0000) == 0xFFFF_0000 || (u & 0xFFFF_0000) == 0 {
        2
    } else if (u & 0xFF00_0000) == 0xFF00_0000 || (u & 0xFF00_0000) == 0 {
        3
    } else {
        4
    }
}

fn register_ram_reset(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let flags = cpu.gprs[0];
    gba.store16_raw(cpu, BASE_IO | (REG_DISPCNT as u32), 0x0080, None);
    if (flags & 0x01) != 0 {
        gba.ewram.fill(0);
    }
    if (flags & 0x02) != 0 {
        gba.iwram[..SIZE_IWRAM - 0x200].fill(0);
    }
    if (flags & 0x04) != 0 {
        gba.video.palette.fill(0);
    }
    if (flags & 0x08) != 0 {
        gba.video.vram.fill(0);
    }
    if (flags & 0x10) != 0 {
        gba.video.oam.fill(0);
    }
    if (flags & 0x20) != 0 {
        gba.store16_raw(cpu, BASE_IO | (REG_SIOCNT as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_RCNT as u32), RCNT_INITIAL, None);
        gba.store16_raw(cpu, BASE_IO | (REG_SIOMLT_SEND as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_JOYCNT as u32), 0, None);
        gba.store32_raw(cpu, BASE_IO | (REG_JOY_RECV_LO as u32), 0, None);
        gba.store32_raw(cpu, BASE_IO | (REG_JOY_TRANS_LO as u32), 0, None);
    }
    if (flags & 0x40) != 0 {
        for r in [
            REG_SOUND1CNT_LO,
            REG_SOUND1CNT_HI,
            REG_SOUND1CNT_X,
            REG_SOUND2CNT_LO,
            REG_SOUND2CNT_HI,
            REG_SOUND3CNT_LO,
            REG_SOUND3CNT_HI,
            REG_SOUND3CNT_X,
            REG_SOUND4CNT_LO,
            REG_SOUND4CNT_HI,
            REG_SOUNDCNT_LO,
            REG_SOUNDCNT_HI,
            REG_SOUNDCNT_X,
        ] {
            gba.store16_raw(cpu, BASE_IO | (r as u32), 0, None);
        }
        gba.store16_raw(cpu, BASE_IO | (REG_SOUNDBIAS as u32), 0x0200, None);
        gba.audio.ch3.wavedata.fill(0);
    }
    if (flags & 0x80) != 0 {
        for r in [
            REG_DISPSTAT,
            REG_VCOUNT,
            REG_BG0CNT,
            REG_BG1CNT,
            REG_BG2CNT,
            REG_BG3CNT,
            REG_BG0HOFS,
            REG_BG0VOFS,
            REG_BG1HOFS,
            REG_BG1VOFS,
            REG_BG2HOFS,
            REG_BG2VOFS,
            REG_BG3HOFS,
            REG_BG3VOFS,
        ] {
            gba.store16_raw(cpu, BASE_IO | (r as u32), 0, None);
        }
        gba.store16_raw(cpu, BASE_IO | (REG_BG2PA as u32), 0x0100, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG2PB as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG2PC as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG2PD as u32), 0x0100, None);
        gba.store32_raw(cpu, BASE_IO | (REG_BG2X_LO as u32), 0, None);
        gba.store32_raw(cpu, BASE_IO | (REG_BG2Y_LO as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG3PA as u32), 0x0100, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG3PB as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG3PC as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_BG3PD as u32), 0x0100, None);
        gba.store32_raw(cpu, BASE_IO | (REG_BG3X_LO as u32), 0, None);
        gba.store32_raw(cpu, BASE_IO | (REG_BG3Y_LO as u32), 0, None);
        for r in [
            REG_WIN0H,
            REG_WIN1H,
            REG_WIN0V,
            REG_WIN1V,
            REG_WININ,
            REG_WINOUT,
            REG_MOSAIC,
            REG_BLDCNT,
            REG_BLDALPHA,
            REG_BLDY,
            REG_DMA0SAD_LO,
            REG_DMA0SAD_HI,
            REG_DMA0DAD_LO,
            REG_DMA0DAD_HI,
            REG_DMA0CNT_LO,
            REG_DMA0CNT_HI,
            REG_DMA1SAD_LO,
            REG_DMA1SAD_HI,
            REG_DMA1DAD_LO,
            REG_DMA1DAD_HI,
            REG_DMA1CNT_LO,
            REG_DMA1CNT_HI,
            REG_DMA2SAD_LO,
            REG_DMA2SAD_HI,
            REG_DMA2DAD_LO,
            REG_DMA2DAD_HI,
            REG_DMA2CNT_LO,
            REG_DMA2CNT_HI,
            REG_DMA3SAD_LO,
            REG_DMA3SAD_HI,
            REG_DMA3DAD_LO,
            REG_DMA3DAD_HI,
            REG_DMA3CNT_LO,
            REG_DMA3CNT_HI,
            REG_TM0CNT_LO,
            REG_TM0CNT_HI,
            REG_TM1CNT_LO,
            REG_TM1CNT_HI,
            REG_TM2CNT_LO,
            REG_TM2CNT_HI,
            REG_TM3CNT_LO,
            REG_TM3CNT_HI,
            REG_IE,
        ] {
            gba.store16_raw(cpu, BASE_IO | (r as u32), 0, None);
        }
        gba.store16_raw(cpu, BASE_IO | (REG_IF as u32), 0xFFFF, None);
        gba.store16_raw(cpu, BASE_IO | (REG_WAITCNT as u32), 0, None);
        gba.store16_raw(cpu, BASE_IO | (REG_IME as u32), 0, None);
    }
    if (flags & 0x9C) != 0 {
        gba.video.reset_renderer();
        let dispcnt = gba.io[reg(REG_DISPCNT)];
        gba.video.write_video_register(REG_DISPCNT, dispcnt);
        for off in (REG_BG0CNT..REG_SOUND1CNT_LO).step_by(2) {
            let v = gba.io[reg(off)];
            gba.video.write_video_register(off, v);
        }
        // Re-sync converted palette cache with palette RAM.
        for i in 0..512 {
            let p = gba.video.palette[i];
            gba.video.write_palette_entry(i, p);
        }
    }
}

fn bg_affine_set(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let mut count = cpu.gprs[2] as i32;
    let mut offset = cpu.gprs[0];
    let mut dest = cpu.gprs[1];
    while count != 0 {
        count = count.wrapping_sub(1);
        let ox = (gba.load32_raw(cpu, offset, None) as i32) as f32 / 256.0;
        let oy = (gba.load32_raw(cpu, offset.wrapping_add(4), None) as i32) as f32 / 256.0;
        let cx = (gba.load16_raw(cpu, offset.wrapping_add(8), None) as i16) as f32;
        let cy = (gba.load16_raw(cpu, offset.wrapping_add(10), None) as i16) as f32;
        let sx = (gba.load16_raw(cpu, offset.wrapping_add(12), None) as i16) as f32 / 256.0;
        let sy = (gba.load16_raw(cpu, offset.wrapping_add(14), None) as i16) as f32 / 256.0;
        let theta_raw = (gba.load16_raw(cpu, offset.wrapping_add(16), None) >> 8) & 0xFF;
        let theta = (theta_raw as f32 / 128.0) * PI_F32;
        offset = offset.wrapping_add(20);

        let cos_t = libm::cosf(theta);
        let sin_t = libm::sinf(theta);
        let a = cos_t * sx;
        let b = -sin_t * sx;
        let c = sin_t * sy;
        let d = cos_t * sy;
        let rx = ox - (a * cx + b * cy);
        let ry = oy - (c * cx + d * cy);

        gba.store16_raw(cpu, dest, (a * 256.0) as i32 as u16, None);
        gba.store16_raw(cpu, dest.wrapping_add(2), (b * 256.0) as i32 as u16, None);
        gba.store16_raw(cpu, dest.wrapping_add(4), (c * 256.0) as i32 as u16, None);
        gba.store16_raw(cpu, dest.wrapping_add(6), (d * 256.0) as i32 as u16, None);
        gba.store32_raw(cpu, dest.wrapping_add(8), (rx * 256.0) as i32 as u32, None);
        gba.store32_raw(cpu, dest.wrapping_add(12), (ry * 256.0) as i32 as u32, None);
        dest = dest.wrapping_add(16);
    }
}

fn obj_affine_set(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let mut count = cpu.gprs[2] as i32;
    let mut offset = cpu.gprs[0];
    let mut dest = cpu.gprs[1];
    let diff = cpu.gprs[3];
    while count != 0 {
        count = count.wrapping_sub(1);
        let sx = (gba.load16_raw(cpu, offset, None) as i16) as f32 / 256.0;
        let sy = (gba.load16_raw(cpu, offset.wrapping_add(2), None) as i16) as f32 / 256.0;
        let theta_raw = (gba.load16_raw(cpu, offset.wrapping_add(4), None) >> 8) & 0xFF;
        let theta = (theta_raw as f32 / 128.0) * PI_F32;
        offset = offset.wrapping_add(8);

        let cos_t = libm::cosf(theta);
        let sin_t = libm::sinf(theta);
        let a = cos_t * sx;
        let b = -sin_t * sx;
        let c = sin_t * sy;
        let d = cos_t * sy;

        gba.store16_raw(cpu, dest, (a * 256.0) as i32 as u16, None);
        gba.store16_raw(cpu, dest.wrapping_add(diff), (b * 256.0) as i32 as u16, None);
        gba.store16_raw(
            cpu,
            dest.wrapping_add(diff.wrapping_mul(2)),
            (c * 256.0) as i32 as u16,
            None,
        );
        gba.store16_raw(
            cpu,
            dest.wrapping_add(diff.wrapping_mul(3)),
            (d * 256.0) as i32 as u16,
            None,
        );
        dest = dest.wrapping_add(diff.wrapping_mul(4));
    }
}

fn midi_key_2_freq(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let old_region = gba.active_region;
    gba.active_region = REGION_BIOS as i8;
    let key = gba.load32_raw(cpu, cpu.gprs[0].wrapping_add(4), None);
    gba.active_region = old_region;

    let exp = (180.0 - (cpu.gprs[1] as f32) - (cpu.gprs[2] as f32) / 256.0) / 12.0;
    cpu.gprs[0] = ((key as f32) / libm::exp2f(exp)) as u32;
}

fn swi_div(gba: &mut GbaState, cpu: &mut Arm7Tdmi, num: i32, denom: i32) {
    if denom == 0 {
        cpu.gprs[0] = if num < 0 { u32::MAX } else { 1 };
        cpu.gprs[1] = num as u32;
        cpu.gprs[3] = 1;
    } else if denom == -1 && num == i32::MIN {
        cpu.gprs[0] = i32::MIN as u32;
        cpu.gprs[1] = 0;
        cpu.gprs[3] = i32::MIN as u32;
    } else {
        let quot = num / denom;
        let rem = num % denom;
        cpu.gprs[0] = quot as u32;
        cpu.gprs[1] = rem as u32;
        cpu.gprs[3] = quot.unsigned_abs();
    }
    let mut loops = (denom as u32).leading_zeros() as i32 - (num as u32).leading_zeros() as i32;
    if loops < 1 {
        loops = 1;
    }
    gba.bios_stall = (4 + 13 * loops + 7) as u32;
}

fn arctan(i: i32) -> (i16, i32, i32, u32) {
    let mut current_cycles = 37u32;
    let ii = i.wrapping_mul(i);
    current_cycles += mul_wait(ii);
    let a = -(ii >> 14);
    let mut prod = 0xA9i32.wrapping_mul(a);
    current_cycles += mul_wait(prod);
    let mut b = (prod >> 14).wrapping_add(0x390);

    for k in [0x91C, 0xFB6, 0x16AA, 0x2081, 0x3651, 0xA2F9] {
        prod = b.wrapping_mul(a);
        current_cycles += mul_wait(prod);
        b = (prod >> 14).wrapping_add(k);
    }
    let res = (i.wrapping_mul(b) >> 16) as i16;
    (res, a, b, current_cycles)
}

fn arctan2(x: i32, y: i32) -> (i16, Option<i32>, u32) {
    if y == 0 {
        return (if x >= 0 { 0 } else { -0x8000i16 }, None, 11);
    }
    if x == 0 {
        return (if y >= 0 { 0x4000 } else { -0x4000i16 }, None, 11);
    }
    if y >= 0 {
        if x >= 0 {
            if x >= y {
                let (v, r1, _, c) = arctan((y.wrapping_shl(14)) / x);
                return (v, Some(r1), c);
            }
        } else if -x >= y {
            let (v, r1, _, c) = arctan((y.wrapping_shl(14)) / x);
            return (v.wrapping_add(-0x8000i16), Some(r1), c);
        }
        let (v, r1, _, c) = arctan((x.wrapping_shl(14)) / y);
        (0x4000i16.wrapping_sub(v), Some(r1), c)
    } else {
        if x <= 0 {
            if -x > -y {
                let (v, r1, _, c) = arctan((y.wrapping_shl(14)) / x);
                return (v.wrapping_add(-0x8000i16), Some(r1), c);
            }
        } else if x >= -y {
            let (v, r1, _, c) = arctan((y.wrapping_shl(14)) / x);
            return (v, Some(r1), c);
        }
        let (v, r1, _, c) = arctan((x.wrapping_shl(14)) / y);
        ((-0x4000i16).wrapping_sub(v), Some(r1), c)
    }
}

fn swi_sqrt(x: u32) -> (u32, u32) {
    if x == 0 {
        return (0, 53);
    }
    let mut current_cycles = 15u32;
    let mut upper = x;
    let mut bound = 1u32;
    while bound < upper {
        upper >>= 1;
        bound <<= 1;
        current_cycles += 6;
    }
    loop {
        current_cycles += 6;
        upper = x;
        let mut accum = 0u32;
        let mut lower = bound;
        loop {
            current_cycles += 5;
            let old_lower = lower;
            if lower <= (upper >> 1) {
                lower <<= 1;
            }
            if old_lower >= (upper >> 1) {
                break;
            }
        }
        loop {
            current_cycles += 8;
            accum <<= 1;
            if upper >= lower {
                accum += 1;
                upper -= lower;
            }
            if lower == bound {
                break;
            }
            lower >>= 1;
        }
        let old_bound = bound;
        bound = bound.wrapping_add(accum) >> 1;
        if bound >= old_bound {
            bound = old_bound;
            break;
        }
    }
    (bound, current_cycles)
}

fn un_lz77(gba: &mut GbaState, cpu: &mut Arm7Tdmi, width: i32) {
    let mut source = cpu.gprs[0];
    let mut dest = cpu.gprs[1];
    let mut cycles = 20i32;
    let mut remaining =
        ((gba.load32_raw(cpu, source, Some(&mut cycles)) & 0xFFFF_FF00) >> 8) as i32;
    let mut blockheader = 0i32;
    source = source.wrapping_add(4);
    let mut blocks_remaining = 0i32;
    let mut halfword = 0i32;

    while remaining > 0 {
        cycles += 14;
        if blocks_remaining != 0 {
            cycles += 18;
            if (blockheader & 0x80) != 0 {
                let b1 = gba.load8_raw(cpu, source.wrapping_add(1), Some(&mut cycles)) as i32;
                let b0 = gba.load8_raw(cpu, source, Some(&mut cycles)) as i32;
                let block = b1 | (b0 << 8);
                source = source.wrapping_add(2);
                let mut disp = dest.wrapping_sub((block & 0x0FFF) as u32).wrapping_sub(1);
                let mut bytes = (block >> 12) + 3;
                while bytes > 0 {
                    bytes -= 1;
                    cycles += 10;
                    if remaining != 0 {
                        remaining -= 1;
                    }
                    if width == 2 {
                        let mut byte =
                            (gba.load16_raw(cpu, disp & !1, Some(&mut cycles)) as i16) as i32;
                        if (dest & 1) != 0 {
                            byte >>= (disp & 1) * 8;
                            halfword |= byte << 8;
                            gba.store16_raw(cpu, dest ^ 1, halfword as u16, Some(&mut cycles));
                        } else {
                            byte >>= (disp & 1) * 8;
                            halfword = byte & 0xFF;
                        }
                        cycles += 4;
                    } else {
                        let byte = gba.load8_raw(cpu, disp, Some(&mut cycles)) as u8;
                        gba.store8_raw(cpu, dest, byte, Some(&mut cycles));
                    }
                    disp = disp.wrapping_add(1);
                    dest = dest.wrapping_add(1);
                }
            } else {
                let byte = gba.load8_raw(cpu, source, Some(&mut cycles)) as i32;
                source = source.wrapping_add(1);
                if width == 2 {
                    if (dest & 1) != 0 {
                        halfword |= byte << 8;
                        gba.store16_raw(cpu, dest ^ 1, halfword as u16, Some(&mut cycles));
                    } else {
                        halfword = byte;
                    }
                } else {
                    gba.store8_raw(cpu, dest, byte as u8, Some(&mut cycles));
                }
                dest = dest.wrapping_add(1);
                remaining -= 1;
            }
            blockheader <<= 1;
            blocks_remaining -= 1;
        } else {
            blockheader = gba.load8_raw(cpu, source, Some(&mut cycles)) as i32;
            source = source.wrapping_add(1);
            blocks_remaining = 8;
        }
    }

    cpu.gprs[0] = source;
    cpu.gprs[1] = dest;
    cpu.gprs[3] = 0;
    gba.bios_stall = cycles as u32;
}

fn un_huffman(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let mut source = cpu.gprs[0] & 0xFFFF_FFFC;
    let mut dest = cpu.gprs[1];
    let header = gba.load32_raw(cpu, source, None);
    let mut remaining = (header >> 8) as i32;
    let mut bits = header & 0xF;
    if bits == 0 {
        bits = 8;
    }
    if 32 % bits != 0 || bits == 1 {
        return;
    }
    let treesize = (gba.load8_raw(cpu, source.wrapping_add(4), None) << 1) + 1;
    let mut block = 0u32;
    let tree_base = source.wrapping_add(5);
    source = source.wrapping_add(5 + treesize);
    let mut n_pointer = tree_base;
    let mut node = gba.load8_raw(cpu, n_pointer, None) as u8;
    let mut bits_seen = 0u32;
    let mask = (1u32 << bits) - 1;

    while remaining > 0 {
        let mut bitstream = gba.load32_raw(cpu, source, None);
        source = source.wrapping_add(4);
        let mut bits_remaining = 32;
        while bits_remaining > 0 && remaining > 0 {
            let next = (n_pointer & !1).wrapping_add(u32::from(node & 0x3F) * 2 + 2);
            let read_bits = if (bitstream & 0x8000_0000) != 0 {
                if (node & 0x40) != 0 {
                    gba.load8_raw(cpu, next.wrapping_add(1), None)
                } else {
                    n_pointer = next.wrapping_add(1);
                    node = gba.load8_raw(cpu, n_pointer, None) as u8;
                    bits_remaining -= 1;
                    bitstream <<= 1;
                    continue;
                }
            } else if (node & 0x80) != 0 {
                gba.load8_raw(cpu, next, None)
            } else {
                n_pointer = next;
                node = gba.load8_raw(cpu, n_pointer, None) as u8;
                bits_remaining -= 1;
                bitstream <<= 1;
                continue;
            };

            block |= (read_bits & mask) << bits_seen;
            bits_seen += bits;
            n_pointer = tree_base;
            node = gba.load8_raw(cpu, n_pointer, None) as u8;
            if bits_seen == 32 {
                bits_seen = 0;
                gba.store32_raw(cpu, dest, block, None);
                dest = dest.wrapping_add(4);
                remaining -= 4;
                block = 0;
            }
            bits_remaining -= 1;
            bitstream <<= 1;
        }
    }
    cpu.gprs[0] = source;
    cpu.gprs[1] = dest;
}

fn un_rl(gba: &mut GbaState, cpu: &mut Arm7Tdmi, width: i32) {
    let mut source = cpu.gprs[0];
    let mut remaining =
        ((gba.load32_raw(cpu, source & 0xFFFF_FFFC, None) & 0xFFFF_FF00) >> 8) as i32;
    let mut padding = (4 - remaining) & 3;
    source = source.wrapping_add(4);
    let mut dest = cpu.gprs[1];
    let mut halfword = 0u16;

    while remaining > 0 {
        let mut blockheader = gba.load8_raw(cpu, source, None) as i32;
        source = source.wrapping_add(1);
        if (blockheader & 0x80) != 0 {
            blockheader = (blockheader & 0x7F) + 3;
            let block = gba.load8_raw(cpu, source, None) as u16;
            source = source.wrapping_add(1);
            while blockheader > 0 && remaining > 0 {
                blockheader -= 1;
                remaining -= 1;
                if width == 2 {
                    if (dest & 1) != 0 {
                        halfword |= block << 8;
                        gba.store16_raw(cpu, dest ^ 1, halfword, None);
                    } else {
                        halfword = block;
                    }
                } else {
                    gba.store8_raw(cpu, dest, block as u8, None);
                }
                dest = dest.wrapping_add(1);
            }
        } else {
            blockheader += 1;
            while blockheader > 0 && remaining > 0 {
                blockheader -= 1;
                remaining -= 1;
                let byte = gba.load8_raw(cpu, source, None) as u16;
                source = source.wrapping_add(1);
                if width == 2 {
                    if (dest & 1) != 0 {
                        halfword |= byte << 8;
                        gba.store16_raw(cpu, dest ^ 1, halfword, None);
                    } else {
                        halfword = byte;
                    }
                } else {
                    gba.store8_raw(cpu, dest, byte as u8, None);
                }
                dest = dest.wrapping_add(1);
            }
        }
    }
    if width == 2 {
        if (dest & 1) != 0 {
            padding -= 1;
            dest = dest.wrapping_add(1);
        }
        while padding > 0 {
            gba.store16_raw(cpu, dest, 0, None);
            padding -= 2;
            dest = dest.wrapping_add(2);
        }
    } else {
        while padding > 0 {
            padding -= 1;
            gba.store8_raw(cpu, dest, 0, None);
            dest = dest.wrapping_add(1);
        }
    }
    cpu.gprs[0] = source;
    cpu.gprs[1] = dest;
}

fn un_filter(gba: &mut GbaState, cpu: &mut Arm7Tdmi, in_width: u32, out_width: u32) {
    let mut source = cpu.gprs[0] & 0xFFFF_FFFC;
    let mut dest = cpu.gprs[1];
    let header = gba.load32_raw(cpu, source, None);
    let mut remaining = (header >> 8) as i32;
    let mut halfword = 0u16;
    let mut old = 0u16;
    source = source.wrapping_add(4);

    while remaining > 0 {
        let mut new_val = if in_width == 1 {
            gba.load8_raw(cpu, source, None) as u16
        } else {
            gba.load16_raw(cpu, source, None) as u16
        };
        new_val = new_val.wrapping_add(old);
        if out_width > in_width {
            halfword >>= 8;
            halfword |= new_val << 8;
            if (source & 1) != 0 {
                gba.store16_raw(cpu, dest, halfword, None);
                dest = dest.wrapping_add(out_width);
                remaining -= out_width as i32;
            }
        } else if out_width == 1 {
            gba.store8_raw(cpu, dest, new_val as u8, None);
            dest = dest.wrapping_add(out_width);
            remaining -= out_width as i32;
        } else {
            gba.store16_raw(cpu, dest, new_val, None);
            dest = dest.wrapping_add(out_width);
            remaining -= out_width as i32;
        }
        old = new_val;
        source = source.wrapping_add(in_width);
    }
    cpu.gprs[0] = source;
    cpu.gprs[1] = dest;
}

fn un_bit_pack(gba: &mut GbaState, cpu: &mut Arm7Tdmi) {
    let mut source = cpu.gprs[0];
    let mut dest = cpu.gprs[1];
    let info = cpu.gprs[2];
    let mut source_len = gba.load16_raw(cpu, info, None);
    let source_width = gba.load8_raw(cpu, info.wrapping_add(2), None);
    let dest_width = gba.load8_raw(cpu, info.wrapping_add(3), None);
    if !matches!(source_width, 1 | 2 | 4 | 8) || !matches!(dest_width, 1 | 2 | 4 | 8 | 16 | 32) {
        return;
    }
    let bias = gba.load32_raw(cpu, info.wrapping_add(4), None);
    let mut in_byte = 0u8;
    let mut out = 0u32;
    let mut bits_remaining = 0u32;
    let mut bits_eaten = 0u32;
    let src_mask = (1u32 << source_width) - 1;

    while source_len > 0 || bits_remaining > 0 {
        if bits_remaining == 0 {
            in_byte = gba.load8_raw(cpu, source, None) as u8;
            bits_remaining = 8;
            source = source.wrapping_add(1);
            source_len -= 1;
        }
        let mut scaled = u32::from(in_byte) & src_mask;
        in_byte >>= source_width;
        if scaled != 0 || (bias & 0x8000_0000) != 0 {
            scaled = scaled.wrapping_add(bias & 0x7FFF_FFFF);
        }
        bits_remaining -= source_width;
        out |= scaled << bits_eaten;
        bits_eaten += dest_width;
        if bits_eaten == 32 {
            gba.store32_raw(cpu, dest, out, None);
            bits_eaten = 0;
            out = 0;
            dest = dest.wrapping_add(4);
        }
    }
    cpu.gprs[0] = source;
    cpu.gprs[1] = dest;
}

/// Dispatch a GBA software interrupt (`SWI`).
pub fn swi16(gba: &mut GbaState, cpu: &mut Arm7Tdmi, immediate: u8) {
    match immediate {
        0xF0 => {
            // Internal stall counter read by mGBA's `hle-bios.s`.
            cpu.gprs[11] = gba.bios_stall;
            return;
        }
        0xFA => {
            // AGBPrint flush (no-op).
            return;
        }
        _ => {}
    }

    let mut use_stall = false;
    match immediate {
        SWI_SOFT_RESET => {
            cpu.raise_swi(gba);
        }
        SWI_REGISTER_RAM_RESET => {
            register_ram_reset(gba, cpu);
        }
        SWI_HALT => {
            cpu.raise_swi(gba);
            return;
        }
        SWI_STOP => {
            gba.stop(cpu);
        }
        SWI_VBLANK_INTR_WAIT | SWI_INTR_WAIT => {
            cpu.raise_swi(gba);
            return;
        }
        SWI_DIV => {
            use_stall = true;
            swi_div(gba, cpu, cpu.gprs[0] as i32, cpu.gprs[1] as i32);
        }
        SWI_DIV_ARM => {
            use_stall = true;
            swi_div(gba, cpu, cpu.gprs[1] as i32, cpu.gprs[0] as i32);
        }
        SWI_SQRT => {
            use_stall = true;
            let (res, cycles) = swi_sqrt(cpu.gprs[0]);
            cpu.gprs[0] = res;
            gba.bios_stall = cycles;
        }
        SWI_ARCTAN => {
            use_stall = true;
            let (res, r1, r3, cycles) = arctan(cpu.gprs[0] as i32);
            cpu.gprs[0] = i32::from(res) as u32;
            cpu.gprs[1] = r1 as u32;
            cpu.gprs[3] = r3 as u32;
            gba.bios_stall = cycles;
        }
        SWI_ARCTAN2 => {
            use_stall = true;
            let (res, r1, cycles) = arctan2(cpu.gprs[0] as i32, cpu.gprs[1] as i32);
            cpu.gprs[0] = u32::from(res as u16);
            if let Some(v) = r1 {
                cpu.gprs[1] = v as u32;
            }
            cpu.gprs[3] = 0x170;
            gba.bios_stall = cycles;
        }
        SWI_CPU_SET | SWI_CPU_FAST_SET => {
            if ((cpu.gprs[0] >> BASE_OFFSET) as usize) < REGION_EWRAM {
                // Cannot CpuSet from BIOS
            } else {
                cpu.raise_swi(gba);
                return;
            }
        }
        SWI_GET_BIOS_CHECKSUM => {
            cpu.gprs[0] = GBA_BIOS_CHECKSUM;
            cpu.gprs[1] = 1;
            cpu.gprs[3] = SIZE_BIOS as u32;
        }
        SWI_BG_AFFINE_SET => {
            bg_affine_set(gba, cpu);
        }
        SWI_OBJ_AFFINE_SET => {
            obj_affine_set(gba, cpu);
        }
        SWI_BIT_UNPACK => {
            if cpu.gprs[0] >= BASE_EWRAM {
                un_bit_pack(gba, cpu);
            }
        }
        SWI_LZ77_UNCOMP_WRAM | SWI_LZ77_UNCOMP_VRAM => {
            if (cpu.gprs[0] & 0x0E00_0000) != 0 {
                let dst_region = (cpu.gprs[1] >> BASE_OFFSET) as usize;
                let _ = matches!(dst_region, REGION_EWRAM | REGION_IWRAM | REGION_VRAM);
                use_stall = true;
                let width = if immediate == SWI_LZ77_UNCOMP_WRAM { 1 } else { 2 };
                un_lz77(gba, cpu, width);
            }
        }
        SWI_HUFFMAN_UNCOMP => {
            if (cpu.gprs[0] & 0x0E00_0000) != 0 {
                un_huffman(gba, cpu);
            }
        }
        SWI_RL_UNCOMP_WRAM | SWI_RL_UNCOMP_VRAM => {
            if (cpu.gprs[0] & 0x0E00_0000) != 0 {
                let width = if immediate == SWI_RL_UNCOMP_WRAM { 1 } else { 2 };
                un_rl(gba, cpu, width);
            }
        }
        SWI_DIFF_8BIT_UNFILTER_WRAM | SWI_DIFF_8BIT_UNFILTER_VRAM | SWI_DIFF_16BIT_UNFILTER => {
            if (cpu.gprs[0] & 0x0E00_0000) != 0 {
                let in_w = if immediate == SWI_DIFF_16BIT_UNFILTER { 2 } else { 1 };
                let out_w = if immediate == SWI_DIFF_8BIT_UNFILTER_WRAM { 1 } else { 2 };
                un_filter(gba, cpu, in_w, out_w);
            }
        }
        SWI_SOUND_BIAS => {}
        SWI_MIDI_KEY_2_FREQ => {
            midi_key_2_freq(gba, cpu);
        }
        SWI_SOUND_DRIVER_GET_JUMP_LIST => {
            cpu.raise_swi(gba);
            return;
        }
        SWI_BUG_JUMP_TO_EWRAM => {
            cpu.raise_swi(gba);
            let mut dummy = 0i32;
            cpu.gprs[ARM_SP] = gba.store_multiple(
                cpu,
                cpu.gprs[ARM_SP],
                (1 << 11) | (1 << 12) | (1 << ARM_LR),
                LsmDirection::Db,
                &mut dummy,
            );
            cpu.gprs[11] = cpu.spsr.0;
            cpu.gprs[ARM_SP] =
                gba.store_multiple(cpu, cpu.gprs[ARM_SP], 1 << 11, LsmDirection::Db, &mut dummy);
            cpu.gprs[11] &= 0x80;
            cpu.gprs[11] |= PrivilegeMode::System as u32;
            cpu.cpsr.0 = cpu.gprs[11];
            cpu.read_cpsr(gba);
            cpu.gprs[ARM_SP] = gba.store_multiple(
                cpu,
                cpu.gprs[ARM_SP],
                (1 << 2) | (1 << ARM_LR),
                LsmDirection::Db,
                &mut dummy,
            );
            cpu.gprs[ARM_LR] = 0xA4;
            cpu.gprs[12] = 0x0200_2040;
            cpu.gprs[ARM_PC] = 0x0200_2040;
            cpu.write_pc_arm(gba);
            return;
        }
        _ => {}
    }

    if use_stall {
        if gba.bios_stall >= 18 {
            gba.bios_stall -= 18;
            cpu.cycles += (gba.bios_stall & 3) as i32;
            gba.bios_stall &= !3;
            cpu.raise_swi(gba);
        } else {
            cpu.cycles += gba.bios_stall as i32;
            use_stall = false;
        }
    }
    if !use_stall {
        cpu.cycles += 45 + cpu.active_nonseq_cycles16;
        if cpu.execution_mode == ExecutionMode::Arm {
            cpu.cycles += cpu.active_nonseq_cycles32 + cpu.active_seq_cycles32;
        } else {
            cpu.cycles += cpu.active_nonseq_cycles16 + cpu.active_seq_cycles16;
        }
    }
    gba.bios_prefetch = 0xE3A0_2004;
}

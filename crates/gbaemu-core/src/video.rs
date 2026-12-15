//! GBA PPU timing and software scanline renderer (modes 0–5, normal and affine sprites, windows,
//! color blending, mosaic), ported from mGBA's `src/gba/video.c` and `src/gba/renderers/*`
//! (MPL-2.0).
//!
//! Copyright (c) 2013-2019 Jeffrey Pfau
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::io::{REG_BG0CNT, REG_BG1CNT, REG_BG2CNT, REG_BG3CNT, REG_DISPCNT, reg};

/// Visible display width in pixels.
pub const SCREEN_WIDTH: usize = 240;
/// Visible display height in pixels.
pub const SCREEN_HEIGHT: usize = 160;
/// Total scanlines per frame (160 visible + 68 VBlank).
pub const VIDEO_VERTICAL_TOTAL_PIXELS: i32 = 228;
/// HDraw duration in cycles.
pub const VIDEO_HDRAW_LENGTH: i32 = 1008;
/// HBlank duration in cycles.
pub const VIDEO_HBLANK_LENGTH: i32 = 224;
/// Total cycles per scanline (`1008 + 224 = 1232`).
pub const VIDEO_HORIZONTAL_LENGTH: i32 = 1232;
/// Total cycles per frame (`228 * 1232 = 280,896`).
pub const VIDEO_TOTAL_LENGTH: i32 = 280_896;

/// VRAM size (96 KiB).
pub const SIZE_VRAM: usize = 0x18000;
/// Palette RAM size (1 KiB).
pub const SIZE_PALETTE_RAM: usize = 0x400;
/// OAM size (1 KiB).
pub const SIZE_OAM: usize = 0x400;

const OBJ_HBLANK_FREE_LENGTH: i32 = 954;
const OBJ_LENGTH: i32 = 1210;
const BASE_TILE: usize = 0x10000;
const ENABLED_MAX: i8 = 4;

const OFFSET_PRIORITY: u32 = 30;
const OFFSET_INDEX: u32 = 28;
const FLAG_PRIORITY: u32 = 0xC000_0000;
const FLAG_IS_BACKGROUND: u32 = 0x0800_0000;
const FLAG_UNWRITTEN: u32 = 0xFC00_0000;
const FLAG_REBLEND: u32 = 0x0400_0000;
const FLAG_TARGET_1: u32 = 0x0200_0000;
const FLAG_TARGET_2: u32 = 0x0100_0000;
const FLAG_OBJWIN: u32 = 0x0100_0000;
const FLAG_ORDER_MASK: u32 = 0xF800_0000;

const WHITE_RGBA: u32 = 0xFFFF_FFFF;

const OBJ_SIZES: [[i32; 2]; 16] = [
    [8, 8],
    [16, 16],
    [32, 32],
    [64, 64],
    [16, 8],
    [32, 8],
    [32, 16],
    [64, 32],
    [8, 16],
    [8, 32],
    [16, 32],
    [32, 64],
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 0],
];

const BLEND_NONE: u8 = 0;
const BLEND_ALPHA: u8 = 1;
const BLEND_BRIGHTEN: u8 = 2;
const BLEND_DARKEN: u8 = 3;

const OBJ_MODE_SEMITRANSPARENT: u16 = 1;
const OBJ_MODE_OBJWIN: u16 = 2;

const MAX_WINDOW: usize = 5;

#[inline(always)]
pub const fn color_from_555(value: u16) -> u32 {
    let r = (value & 0x001F) as u32;
    let g = ((value >> 5) & 0x001F) as u32;
    let b = ((value >> 10) & 0x001F) as u32;
    let r8 = (r << 3) | (r >> 2);
    let g8 = (g << 3) | (g >> 2);
    let b8 = (b << 3) | (b >> 2);
    r8 | (g8 << 8) | (b8 << 16)
}

#[inline(always)]
fn color_mix_5bit(weight_a: u32, color_a: u32, weight_b: u32, color_b: u32) -> u32 {
    let mut r = (((color_a & 0xFF) * weight_a + (color_b & 0xFF) * weight_b) >> 4) & 0x1FF;
    if r >= 0x100 {
        r = 0xFF;
    }
    let mut g = (((color_a & 0xFF00) * weight_a + (color_b & 0xFF00) * weight_b) >> 4) & 0x1FF00;
    if g >= 0x10000 {
        g = 0xFF00;
    }
    let mut b =
        (((color_a & 0xFF_0000) * weight_a + (color_b & 0xFF_0000) * weight_b) >> 4) & 0x1FF_0000;
    if b >= 0x100_0000 {
        b = 0xFF_0000;
    }
    r | g | b
}

#[inline(always)]
fn brighten(color: u32, y: u32) -> u32 {
    let r = color & 0xFF;
    let g = color & 0xFF00;
    let b = color & 0xFF_0000;
    let nr = (r + (((0xFF - r) * y) >> 4)) & 0xFF;
    let ng = (g + (((0xFF00 - g) * y) >> 4)) & 0xFF00;
    let nb = (b + (((0xFF_0000 - b) * y) >> 4)) & 0xFF_0000;
    nr | ng | nb
}

#[inline(always)]
fn darken(color: u32, y: u32) -> u32 {
    let r = color & 0xFF;
    let g = color & 0xFF00;
    let b = color & 0xFF_0000;
    let nr = (r - ((r * y) >> 4)) & 0xFF;
    let ng = (g - ((g * y) >> 4)) & 0xFF00;
    let nb = (b - ((b * y) >> 4)) & 0xFF_0000;
    nr | ng | nb
}

#[inline(always)]
fn is_writable(pixel: u32) -> bool {
    (pixel & 0xFE00_0000) != 0
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowControl {
    pub packed: u8,
    pub priority: i8,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowN {
    pub h_start: u8,
    pub h_end: u8,
    pub v_start: u8,
    pub v_end: u8,
    pub control: WindowControl,
    pub on: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct ActiveWindow {
    end_x: u8,
    control: WindowControl,
}

#[derive(Debug, Clone, Copy)]
pub struct BgState {
    pub index: u8,
    pub enabled: i8,
    pub priority: u8,
    pub char_base: usize,
    pub mosaic: bool,
    pub multipalette: bool,
    pub screen_base: usize,
    pub overflow: bool,
    pub size: u8,
    pub target1: bool,
    pub target2: bool,
    pub x: u16,
    pub y: u16,
    pub refx: i32,
    pub refy: i32,
    pub dx: i16,
    pub dmx: i16,
    pub dy: i16,
    pub dmy: i16,
    pub sx: i32,
    pub sy: i32,
    pub y_cache: i32,
    pub map_cache: [u16; 64],
    pub flags: u32,
    pub objwin_flags: u32,
    pub objwin_force_enable: bool,
    pub objwin_only: bool,
    pub variant: bool,
}

impl Default for BgState {
    fn default() -> Self {
        Self {
            index: 0,
            enabled: 0,
            priority: 0,
            char_base: 0,
            mosaic: false,
            multipalette: false,
            screen_base: 0,
            overflow: false,
            size: 0,
            target1: false,
            target2: false,
            x: 0,
            y: 0,
            refx: 0,
            refy: 0,
            dx: 0,
            dmx: 0,
            dy: 0,
            dmy: 0,
            sx: 0,
            sy: 0,
            y_cache: -1,
            map_cache: [0; 64],
            flags: 0,
            objwin_flags: 0,
            objwin_force_enable: false,
            objwin_only: false,
            variant: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct CleanedSprite {
    a: u16,
    b: u16,
    c: u16,
    y: i32,
    end_y: i32,
    cycles: i32,
    index: i32,
}

#[derive(Debug, Clone)]
struct ScanlineCache {
    io: [u16; 0x30],
    scale: [[i32; 2]; 2],
    window_on: [bool; 2],
}

impl Default for ScanlineCache {
    fn default() -> Self {
        Self { io: [0; 0x30], scale: [[0; 2]; 2], window_on: [false; 2] }
    }
}

/// Complete GBA PPU + software renderer state.
#[derive(Debug, Clone)]
pub struct Video {
    /// Current scanline (`0..228`).
    pub vcount: i32,
    /// Whether the next video event is HBlank (`true`) or HDraw (`false`).
    pub next_is_hblank: bool,
    /// VRAM access stall bitmask during active HDraw.
    pub stall_mask: u16,
    /// Completed frames counter.
    pub frame_counter: u32,

    /// 1 KiB Palette RAM (512 BGR555 halfwords).
    pub palette: [u16; 512],
    /// 96 KiB Video RAM (bytes, little-endian).
    pub vram: Box<[u8; SIZE_VRAM]>,
    /// 1 KiB OAM (512 halfwords).
    pub oam: [u16; 512],

    /// Output RGBA8888 framebuffer (`240 * 160` u32s, `0xFFBBGGRR`).
    pub framebuffer: Vec<u32>,
    /// Skip pixel rendering when true (headless lab/benchmark mode).
    pub headless: bool,
    /// Debug layer visibility mask (bits 0..=3 = BG0..=BG3, bit 4 = OBJ; default `0x1F`).
    pub layer_mask: u8,
    /// Lift the per-scanline hardware OBJ cycle limit when true (default `false`).
    pub no_sprite_limit: bool,

    // Software renderer state
    pub dispcnt: u16,
    pub target1_obj: bool,
    pub target1_bd: bool,
    pub target2_obj: bool,
    pub target2_bd: bool,
    pub blend_dirty: bool,
    pub blend_effect: u8,
    pub normal_palette: [u32; 512],
    pub variant_palette: [u32; 512],
    pub blda: u32,
    pub bldb: u32,
    pub bldy: u32,
    pub mosaic: u16,
    pub stereo: bool,
    pub win_n: [WindowN; 2],
    pub winout: WindowControl,
    pub objwin: WindowControl,
    pub bg: [BgState; 4],
    pub next_y: usize,

    // Transient per-scanline / dirty-cache buffers
    row: [u32; SCREEN_WIDTH],
    sprite_layer: [u32; SCREEN_WIDTH],
    sprite_layer_dirty: bool,
    objwin_drawn: bool,
    sprite_cycles_remaining: i32,
    current_window: WindowControl,
    n_windows: usize,
    windows: [ActiveWindow; MAX_WINDOW],
    force_target1: bool,
    oam_dirty: bool,
    oam_max: usize,
    oam_line_mask: [u128; SCREEN_HEIGHT],
    sprites: [CleanedSprite; 128],
    scanline_dirty: [u32; 5],
    pub(crate) next_io: [u16; 0x30],
    cache: Vec<ScanlineCache>,
    start: usize,
    end: usize,
}

impl Default for Video {
    fn default() -> Self {
        Self::new()
    }
}

impl Video {
    #[must_use]
    pub fn new() -> Self {
        let mut v = Self {
            vcount: 0x7E,
            next_is_hblank: true,
            stall_mask: 0,
            frame_counter: 0,
            palette: [0; 512],
            vram: vec![0u8; SIZE_VRAM].into_boxed_slice().try_into().unwrap(),
            oam: [0; 512],
            framebuffer: vec![WHITE_RGBA; SCREEN_WIDTH * SCREEN_HEIGHT],
            headless: false,
            layer_mask: 0x1F,
            no_sprite_limit: false,
            dispcnt: 0x0080,
            target1_obj: false,
            target1_bd: false,
            target2_obj: false,
            target2_bd: false,
            blend_dirty: false,
            blend_effect: BLEND_NONE,
            normal_palette: [0; 512],
            variant_palette: [0; 512],
            blda: 0,
            bldb: 0,
            bldy: 0,
            mosaic: 0,
            stereo: false,
            win_n: [
                WindowN { control: WindowControl { packed: 0, priority: 0 }, ..WindowN::default() },
                WindowN { control: WindowControl { packed: 0, priority: 1 }, ..WindowN::default() },
            ],
            winout: WindowControl { packed: 0, priority: 3 },
            objwin: WindowControl { packed: 0, priority: 2 },
            bg: [BgState::default(); 4],
            next_y: 0,
            row: [0; SCREEN_WIDTH],
            sprite_layer: [FLAG_UNWRITTEN; SCREEN_WIDTH],
            sprite_layer_dirty: false,
            objwin_drawn: false,
            sprite_cycles_remaining: OBJ_LENGTH,
            current_window: WindowControl::default(),
            n_windows: 1,
            windows: [ActiveWindow::default(); MAX_WINDOW],
            force_target1: false,
            oam_dirty: true,
            oam_max: 0,
            oam_line_mask: [0; SCREEN_HEIGHT],
            sprites: [CleanedSprite::default(); 128],
            scanline_dirty: [u32::MAX; 5],
            next_io: [0; 0x30],
            cache: vec![ScanlineCache::default(); SCREEN_HEIGHT],
            start: 0,
            end: SCREEN_WIDTH,
        };
        v.reset_renderer();
        v
    }

    pub fn reset(&mut self) {
        self.vcount = 0x7E;
        self.next_is_hblank = true;
        self.stall_mask = 0;
        self.frame_counter = 0;
        self.palette.fill(0);
        self.vram.fill(0);
        self.oam.fill(0);
        self.framebuffer.fill(WHITE_RGBA);
        self.reset_renderer();
    }

    pub fn reset_renderer(&mut self) {
        self.dispcnt = 0x0080;
        self.target1_obj = false;
        self.target1_bd = false;
        self.target2_obj = false;
        self.target2_bd = false;
        self.blend_effect = BLEND_NONE;
        for i in 0..512 {
            self.normal_palette[i] = color_from_555(self.palette[i]);
            self.variant_palette[i] = self.normal_palette[i];
        }
        self.blend_dirty = false;
        self.blda = 0;
        self.bldb = 0;
        self.bldy = 0;
        self.win_n = [
            WindowN { control: WindowControl { packed: 0, priority: 0 }, ..WindowN::default() },
            WindowN { control: WindowControl { packed: 0, priority: 1 }, ..WindowN::default() },
        ];
        self.objwin = WindowControl { packed: 0, priority: 2 };
        self.winout = WindowControl { packed: 0, priority: 3 };
        self.oam_dirty = true;
        self.oam_max = 0;
        self.oam_line_mask = [0; SCREEN_HEIGHT];
        if self.sprite_layer_dirty {
            self.sprite_layer.fill(FLAG_UNWRITTEN);
            self.sprite_layer_dirty = false;
        }
        self.mosaic = 0;
        self.stereo = false;
        self.next_y = 0;
        self.scanline_dirty = [u32::MAX; 5];
        self.next_io = [0; 0x30];
        for c in &mut self.cache {
            *c = ScanlineCache::default();
        }
        for (i, bg) in self.bg.iter_mut().enumerate() {
            *bg = BgState { index: i as u8, dx: 256, dmy: 256, y_cache: -1, ..BgState::default() };
        }
    }

    #[inline(always)]
    pub fn mark_all_dirty(&mut self) {
        self.scanline_dirty = [u32::MAX; 5];
        self.bg[0].y_cache = -1;
        self.bg[1].y_cache = -1;
        self.bg[2].y_cache = -1;
        self.bg[3].y_cache = -1;
    }

    #[inline(always)]
    fn dirty_scanline(&mut self, y: usize) {
        self.scanline_dirty[y >> 5] |= 1u32 << (y & 31);
    }

    #[inline(always)]
    fn clean_scanline(&mut self, y: usize) {
        self.scanline_dirty[y >> 5] &= !(1u32 << (y & 31));
    }

    #[inline(always)]
    pub fn write_vram_notify(&mut self) {
        self.mark_all_dirty();
    }

    #[inline(always)]
    pub fn write_oam_notify(&mut self) {
        self.oam_dirty = true;
        self.scanline_dirty = [u32::MAX; 5];
    }

    #[inline(always)]
    pub fn write_palette_entry(&mut self, index: usize, value: u16) {
        self.palette[index] = value;
        let color = color_from_555(value);
        self.normal_palette[index] = color;
        if self.blend_effect == BLEND_BRIGHTEN {
            self.variant_palette[index] = brighten(color, self.bldy);
        } else if self.blend_effect == BLEND_DARKEN {
            self.variant_palette[index] = darken(color, self.bldy);
        } else {
            self.variant_palette[index] = color;
        }
        self.scanline_dirty = [u32::MAX; 5];
    }

    pub fn calculate_stall_mask(io: &[u16], dispcnt: u16) -> u16 {
        if (dispcnt & 0x0080) != 0 {
            return 0;
        }
        let mut mask = 0u16;
        let t4 = |bg: u16| 0x011u16 << bg;
        let t8 = |bg: u16| 0x010u16 << bg;
        match dispcnt & 7 {
            0 => {
                if (dispcnt & 0x0100) != 0 {
                    mask |= if (io[reg(REG_BG0CNT)] & 0x80) != 0 { t8(0) } else { t4(0) };
                }
                if (dispcnt & 0x0200) != 0 {
                    mask |= if (io[reg(REG_BG1CNT)] & 0x80) != 0 { t8(1) } else { t4(1) };
                }
                if (dispcnt & 0x0400) != 0 {
                    mask |= if (io[reg(REG_BG2CNT)] & 0x80) != 0 { t8(2) } else { t4(2) };
                }
                if (dispcnt & 0x0800) != 0 {
                    mask |= if (io[reg(REG_BG3CNT)] & 0x80) != 0 { t8(3) } else { t4(3) };
                }
            }
            1 => {
                if (dispcnt & 0x0100) != 0 {
                    mask |= if (io[reg(REG_BG0CNT)] & 0x80) != 0 { t8(0) } else { t4(0) };
                }
                if (dispcnt & 0x0200) != 0 {
                    mask |= if (io[reg(REG_BG1CNT)] & 0x80) != 0 { t8(1) } else { t4(1) };
                }
                if (dispcnt & 0x0400) != 0 {
                    mask |= 0x100;
                }
            }
            2 => {
                if (dispcnt & 0x0400) != 0 {
                    mask |= 0x100;
                }
                if (dispcnt & 0x0800) != 0 {
                    mask |= 0x200;
                }
            }
            3..=5 if (dispcnt & 0x0400) != 0 => {
                mask |= 0x400;
            }
            _ => {}
        }
        mask
    }

    pub fn write_video_register(&mut self, address: usize, mut value: u16) -> u16 {
        match address {
            REG_DISPCNT => {
                value &= 0xFFF7;
                self.dispcnt = value;
                self.update_dispcnt();
            }
            0x002 => self.stereo = (value & 1) != 0,
            0x008 => {
                value &= 0xDFFF;
                self.write_bgcnt(0, value);
            }
            0x00A => {
                value &= 0xDFFF;
                self.write_bgcnt(1, value);
            }
            0x00C => self.write_bgcnt(2, value),
            0x00E => self.write_bgcnt(3, value),
            0x010 => {
                value &= 0x01FF;
                self.bg[0].x = value;
            }
            0x012 => {
                value &= 0x01FF;
                self.bg[0].y = value;
            }
            0x014 => {
                value &= 0x01FF;
                self.bg[1].x = value;
            }
            0x016 => {
                value &= 0x01FF;
                self.bg[1].y = value;
            }
            0x018 => {
                value &= 0x01FF;
                self.bg[2].x = value;
            }
            0x01A => {
                value &= 0x01FF;
                self.bg[2].y = value;
            }
            0x01C => {
                value &= 0x01FF;
                self.bg[3].x = value;
            }
            0x01E => {
                value &= 0x01FF;
                self.bg[3].y = value;
            }
            0x020 => self.bg[2].dx = value as i16,
            0x022 => self.bg[2].dmx = value as i16,
            0x024 => self.bg[2].dy = value as i16,
            0x026 => self.bg[2].dmy = value as i16,
            0x028 => {
                self.bg[2].refx = (self.bg[2].refx & !0xFFFF) | i32::from(value);
                self.bg[2].sx = self.bg[2].refx;
                if self.bg[2].sx != self.cache[self.next_y].scale[0][0] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x02A => {
                let raw = (self.bg[2].refx & 0xFFFF) | (i32::from(value) << 16);
                self.bg[2].refx = (raw << 4) >> 4;
                self.bg[2].sx = self.bg[2].refx;
                if self.bg[2].sx != self.cache[self.next_y].scale[0][0] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x02C => {
                self.bg[2].refy = (self.bg[2].refy & !0xFFFF) | i32::from(value);
                self.bg[2].sy = self.bg[2].refy;
                if self.bg[2].sy != self.cache[self.next_y].scale[0][1] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x02E => {
                let raw = (self.bg[2].refy & 0xFFFF) | (i32::from(value) << 16);
                self.bg[2].refy = (raw << 4) >> 4;
                self.bg[2].sy = self.bg[2].refy;
                if self.bg[2].sy != self.cache[self.next_y].scale[0][1] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x030 => self.bg[3].dx = value as i16,
            0x032 => self.bg[3].dmx = value as i16,
            0x034 => self.bg[3].dy = value as i16,
            0x036 => self.bg[3].dmy = value as i16,
            0x038 => {
                self.bg[3].refx = (self.bg[3].refx & !0xFFFF) | i32::from(value);
                self.bg[3].sx = self.bg[3].refx;
                if self.bg[3].sx != self.cache[self.next_y].scale[1][0] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x03A => {
                let raw = (self.bg[3].refx & 0xFFFF) | (i32::from(value) << 16);
                self.bg[3].refx = (raw << 4) >> 4;
                self.bg[3].sx = self.bg[3].refx;
                if self.bg[3].sx != self.cache[self.next_y].scale[1][0] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x03C => {
                self.bg[3].refy = (self.bg[3].refy & !0xFFFF) | i32::from(value);
                self.bg[3].sy = self.bg[3].refy;
                if self.bg[3].sy != self.cache[self.next_y].scale[1][1] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x03E => {
                let raw = (self.bg[3].refy & 0xFFFF) | (i32::from(value) << 16);
                self.bg[3].refy = (raw << 4) >> 4;
                self.bg[3].sy = self.bg[3].refy;
                if self.bg[3].sy != self.cache[self.next_y].scale[1][1] {
                    self.dirty_scanline(self.next_y);
                }
            }
            0x040 => self.write_winh(0, value),
            0x042 => self.write_winh(1, value),
            0x044 => {
                self.win_n[0].v_end = value as u8;
                self.win_n[0].v_start = (value >> 8) as u8;
            }
            0x046 => {
                self.win_n[1].v_end = value as u8;
                self.win_n[1].v_start = (value >> 8) as u8;
            }
            0x048 => {
                value &= 0x3F3F;
                self.win_n[0].control.packed = value as u8;
                self.win_n[1].control.packed = (value >> 8) as u8;
            }
            0x04A => {
                value &= 0x3F3F;
                self.winout.packed = value as u8;
                self.objwin.packed = (value >> 8) as u8;
            }
            0x04C => self.mosaic = value,
            0x050 => {
                self.write_bldcnt(value);
                value &= 0x3FFF;
            }
            0x052 => {
                self.blda = u32::from(value & 0x1F).min(0x10);
                self.bldb = u32::from((value >> 8) & 0x1F).min(0x10);
                value &= 0x1F1F;
            }
            0x054 => {
                let b = u32::from(value & 0x1F).min(0x10);
                if self.bldy != b {
                    self.bldy = b;
                    self.blend_dirty = true;
                }
                value = b as u16;
            }
            _ => {}
        }
        let slot = address >> 1;
        if slot < self.next_io.len() {
            self.next_io[slot] = value;
            if self.cache[self.next_y].io[slot] != value {
                self.cache[self.next_y].io[slot] = value;
                self.dirty_scanline(self.next_y);
            }
        }
        value
    }

    fn write_winh(&mut self, idx: usize, value: u16) {
        let win = &mut self.win_n[idx];
        win.h_end = value as u8;
        win.h_start = (value >> 8) as u8;
        if usize::from(win.h_start) > SCREEN_WIDTH && win.h_start > win.h_end {
            win.h_start = 0;
        }
        if usize::from(win.h_end) > SCREEN_WIDTH {
            win.h_end = SCREEN_WIDTH as u8;
            if usize::from(win.h_start) > SCREEN_WIDTH {
                win.h_start = SCREEN_WIDTH as u8;
            }
        }
    }

    fn enable_bg(&mut self, idx: usize, active: bool) {
        let was = self.bg[idx].enabled;
        if !active {
            if self.next_y == 0 || (was > 0 && was < ENABLED_MAX) {
                self.bg[idx].enabled = 0;
            } else if was == ENABLED_MAX {
                self.bg[idx].enabled = -2;
            }
        } else if was == 0 {
            if self.next_y == 0 {
                self.bg[idx].enabled = ENABLED_MAX;
            } else if (self.dispcnt & 7) > 2 {
                self.bg[idx].enabled = 2;
            } else {
                self.bg[idx].enabled = 1;
            }
        } else if was < 0 {
            self.bg[idx].enabled = ENABLED_MAX;
        }
    }

    fn update_dispcnt(&mut self) {
        let d = self.dispcnt;
        self.enable_bg(0, (d & 0x0100) != 0);
        self.enable_bg(1, (d & 0x0200) != 0);
        self.enable_bg(2, (d & 0x0400) != 0);
        self.enable_bg(3, (d & 0x0800) != 0);
    }

    fn write_bgcnt(&mut self, idx: usize, value: u16) {
        let bg = &mut self.bg[idx];
        bg.priority = (value & 3) as u8;
        bg.char_base = usize::from((value >> 2) & 3) << 14;
        bg.mosaic = (value & 0x40) != 0;
        bg.multipalette = (value & 0x80) != 0;
        bg.screen_base = usize::from((value >> 8) & 0x1F) << 11;
        bg.overflow = (value & 0x2000) != 0;
        bg.size = ((value >> 14) & 3) as u8;
        bg.y_cache = -1;
        self.update_bg_flags(idx);
    }

    fn write_bldcnt(&mut self, value: u16) {
        let old = self.blend_effect;
        self.bg[0].target1 = (value & 0x0001) != 0;
        self.bg[1].target1 = (value & 0x0002) != 0;
        self.bg[2].target1 = (value & 0x0004) != 0;
        self.bg[3].target1 = (value & 0x0008) != 0;
        self.target1_obj = (value & 0x0010) != 0;
        self.target1_bd = (value & 0x0020) != 0;
        self.blend_effect = ((value >> 6) & 3) as u8;
        self.bg[0].target2 = (value & 0x0100) != 0;
        self.bg[1].target2 = (value & 0x0200) != 0;
        self.bg[2].target2 = (value & 0x0400) != 0;
        self.bg[3].target2 = (value & 0x0800) != 0;
        self.target2_obj = (value & 0x1000) != 0;
        self.target2_bd = (value & 0x2000) != 0;
        if old != self.blend_effect {
            self.blend_dirty = true;
        }
    }

    fn update_palettes(&mut self) {
        match self.blend_effect {
            BLEND_BRIGHTEN => {
                for i in 0..512 {
                    self.variant_palette[i] = brighten(self.normal_palette[i], self.bldy);
                }
            }
            BLEND_DARKEN => {
                for i in 0..512 {
                    self.variant_palette[i] = darken(self.normal_palette[i], self.bldy);
                }
            }
            _ => {
                self.variant_palette = self.normal_palette;
            }
        }
    }

    fn update_bg_flags(&mut self, idx: usize) {
        let bg = &mut self.bg[idx];
        let mut flags = (u32::from(bg.priority) << OFFSET_PRIORITY)
            | (u32::from(bg.index) << OFFSET_INDEX)
            | FLAG_IS_BACKGROUND;
        if bg.target2 {
            flags |= FLAG_TARGET_2;
        }
        let mut objwin_flags = flags;
        if self.blend_effect == BLEND_ALPHA {
            if self.blda == 0x10 && self.bldb == 0 {
                flags &= !FLAG_TARGET_2;
                objwin_flags &= !FLAG_TARGET_2;
            } else if bg.target1 {
                if (self.current_window.packed & 0x20) != 0 {
                    flags |= FLAG_TARGET_1;
                }
                if (self.objwin.packed & 0x20) != 0 {
                    objwin_flags |= FLAG_TARGET_1;
                }
            }
        }
        bg.flags = flags;
        bg.objwin_flags = objwin_flags;
        bg.variant = bg.target1
            && (self.current_window.packed & 0x20) != 0
            && (self.blend_effect == BLEND_BRIGHTEN || self.blend_effect == BLEND_DARKEN);
    }

    fn step_window(&mut self, y: i32) {
        for win in &mut self.win_n {
            if y == i32::from(win.v_start) {
                win.on = true;
            }
            if y == i32::from(win.v_end) {
                win.on = false;
            }
        }
    }

    fn break_window(&mut self, idx: usize) {
        let win = self.win_n[idx];
        if usize::from(win.h_end) > SCREEN_WIDTH || win.h_end < win.h_start {
            self.break_window_inner(0, win.h_end, win.control);
            self.break_window_inner(win.h_start, SCREEN_WIDTH as u8, win.control);
        } else {
            self.break_window_inner(win.h_start, win.h_end, win.control);
        }
    }

    fn break_window_inner(&mut self, h_start: u8, h_end: u8, control: WindowControl) {
        if h_end == 0 {
            return;
        }
        let mut start_x = 0u8;
        let mut active = 0usize;
        while active < self.n_windows {
            if h_start < self.windows[active].end_x {
                let old_window = self.windows[active];
                if h_start > start_x {
                    let mut next = self.n_windows;
                    self.n_windows += 1;
                    while next > active {
                        self.windows[next] = self.windows[next - 1];
                        next -= 1;
                    }
                    self.windows[active].end_x = h_start;
                    active += 1;
                }
                self.windows[active].control = control;
                self.windows[active].end_x = h_end;
                if h_end >= old_window.end_x {
                    active += 1;
                    while self.n_windows > active + 1 && h_end >= self.windows[active].end_x {
                        self.windows[active] = self.windows[active + 1];
                        self.n_windows -= 1;
                        active += 1;
                    }
                } else {
                    active += 1;
                    let mut next = self.n_windows;
                    self.n_windows += 1;
                    while next > active {
                        self.windows[next] = self.windows[next - 1];
                        next -= 1;
                    }
                    self.windows[active] = old_window;
                }
                break;
            }
            start_x = self.windows[active].end_x;
            active += 1;
        }
    }

    fn prepare_window(&mut self) {
        if (self.dispcnt & 0x8000) != 0 {
            for i in 0..4 {
                let bit = 1u8 << i;
                let obj_en = (self.objwin.packed & bit) != 0;
                let cur_en = (self.current_window.packed & bit) != 0;
                self.bg[i].objwin_force_enable = obj_en && cur_en;
                self.bg[i].objwin_only = !obj_en;
            }
        }
        let mode = self.dispcnt & 7;
        match mode {
            0 => {
                for i in 0..4 {
                    if self.bg[i].enabled == ENABLED_MAX {
                        self.update_bg_flags(i);
                    }
                }
            }
            1 => {
                for i in 0..3 {
                    if self.bg[i].enabled == ENABLED_MAX {
                        self.update_bg_flags(i);
                    }
                }
            }
            2 => {
                if self.bg[2].enabled == ENABLED_MAX {
                    self.update_bg_flags(2);
                }
                if self.bg[3].enabled == ENABLED_MAX {
                    self.update_bg_flags(3);
                }
            }
            3..=5 if self.bg[2].enabled == ENABLED_MAX => {
                self.update_bg_flags(2);
            }
            _ => {}
        }
    }

    /// Render scanline `y` (`0..160`).
    pub fn draw_scanline(&mut self, y: usize) {
        self.next_y = if y == SCREEN_HEIGHT - 1 { 0 } else { y + 1 };

        self.step_window(y as i32);

        if self.headless {
            self.advance_scanline_state();
            return;
        }

        let mut dirty = (self.scanline_dirty[y >> 5] & (1u32 << (y & 31))) != 0 || self.blend_dirty;
        if self.next_io != self.cache[y].io {
            self.cache[y].io = self.next_io;
            dirty = true;
        }
        let mode = self.dispcnt & 7;
        if mode != 0
            && (self.cache[y].scale[0][0] != self.bg[2].sx
                || self.cache[y].scale[0][1] != self.bg[2].sy
                || self.cache[y].scale[1][0] != self.bg[3].sx
                || self.cache[y].scale[1][1] != self.bg[3].sy)
        {
            dirty = true;
        }
        self.cache[y].scale[0][0] = self.bg[2].sx;
        self.cache[y].scale[0][1] = self.bg[2].sy;
        self.cache[y].scale[1][0] = self.bg[3].sx;
        self.cache[y].scale[1][1] = self.bg[3].sy;

        if self.cache[y].window_on[0] != self.win_n[0].on
            || self.cache[y].window_on[1] != self.win_n[1].on
        {
            dirty = true;
        }
        self.cache[y].window_on[0] = self.win_n[0].on;
        self.cache[y].window_on[1] = self.win_n[1].on;

        if !dirty {
            if mode != 0 {
                if self.bg[2].enabled == ENABLED_MAX {
                    self.bg[2].sx = self.bg[2].sx.wrapping_add(i32::from(self.bg[2].dmx));
                    self.bg[2].sy = self.bg[2].sy.wrapping_add(i32::from(self.bg[2].dmy));
                }
                if self.bg[3].enabled == ENABLED_MAX {
                    self.bg[3].sx = self.bg[3].sx.wrapping_add(i32::from(self.bg[3].dmx));
                    self.bg[3].sy = self.bg[3].sy.wrapping_add(i32::from(self.bg[3].dmy));
                }
            }
            return;
        }

        self.clean_scanline(y);

        if (self.dispcnt & 0x0080) != 0 {
            let dst = &mut self.framebuffer[y * SCREEN_WIDTH..(y + 1) * SCREEN_WIDTH];
            dst.fill(WHITE_RGBA);
            return;
        }

        self.preprocess_buffer();
        self.sprite_cycles_remaining = if self.no_sprite_limit {
            i32::MAX / 2
        } else if (self.dispcnt & 0x0020) != 0 {
            OBJ_HBLANK_FREE_LENGTH
        } else {
            OBJ_LENGTH
        };
        let sprite_layers =
            if (self.layer_mask & 0x10) != 0 { self.preprocess_sprite_layer(y as i32) } else { 0 };
        let layer_mask = self.layer_mask;

        self.end = 0;
        let objwin_en = (self.dispcnt & 0x8000) != 0;
        for w in 0..self.n_windows {
            self.start = self.end;
            self.end = usize::from(self.windows[w].end_x);
            self.current_window = self.windows[w].control;
            self.prepare_window();

            for priority in 0u8..4 {
                if (sprite_layers & (1u8 << priority)) != 0 {
                    self.postprocess_sprite(priority);
                }
                let layer_on = |bg_idx: usize, cur_win: u8, obj_win: u8, bg: &BgState| -> bool {
                    let bit = 1u8 << bg_idx;
                    (layer_mask & bit) != 0
                        && bg.enabled == ENABLED_MAX
                        && ((cur_win & bit) != 0 || (objwin_en && (obj_win & bit) != 0))
                        && bg.priority == priority
                };
                let cw = self.current_window.packed;
                let ow = self.objwin.packed;
                if mode < 2 && layer_on(0, cw, ow, &self.bg[0]) {
                    self.draw_bg_mode0(0, y as i32);
                }
                if mode < 2 && layer_on(1, cw, ow, &self.bg[1]) {
                    self.draw_bg_mode0(1, y as i32);
                }
                if layer_on(2, cw, ow, &self.bg[2]) {
                    match mode {
                        0 => self.draw_bg_mode0(2, y as i32),
                        1 | 2 => self.draw_bg_mode2(2, y as i32),
                        3 => self.draw_bg_mode3(y as i32),
                        4 => self.draw_bg_mode4(y as i32),
                        5 => self.draw_bg_mode5(y as i32),
                        _ => {}
                    }
                }
                if layer_on(3, cw, ow, &self.bg[3]) {
                    match mode {
                        0 => self.draw_bg_mode0(3, y as i32),
                        2 => self.draw_bg_mode2(3, y as i32),
                        _ => {}
                    }
                }
            }
        }

        self.postprocess_buffer();

        // Advance affine reference points and BG enable warm-up counters.
        if mode != 0 {
            if self.bg[2].enabled == ENABLED_MAX {
                self.bg[2].sx = self.bg[2].sx.wrapping_add(i32::from(self.bg[2].dmx));
                self.bg[2].sy = self.bg[2].sy.wrapping_add(i32::from(self.bg[2].dmy));
            }
            if self.bg[3].enabled == ENABLED_MAX {
                self.bg[3].sx = self.bg[3].sx.wrapping_add(i32::from(self.bg[3].dmx));
                self.bg[3].sy = self.bg[3].sy.wrapping_add(i32::from(self.bg[3].dmy));
            }
        }
        for i in 0..4 {
            if self.bg[i].enabled > 0 && self.bg[i].enabled < ENABLED_MAX {
                self.bg[i].enabled += 1;
                self.dirty_scanline(y);
            }
        }

        let dst = &mut self.framebuffer[y * SCREEN_WIDTH..(y + 1) * SCREEN_WIDTH];
        for (out, &src) in dst.iter_mut().zip(self.row.iter()) {
            *out = (src & 0x00FF_FFFF) | 0xFF00_0000;
        }
    }

    fn advance_scanline_state(&mut self) {
        self.update_dispcnt();
        let mode = self.dispcnt & 7;
        if mode != 0 {
            if self.bg[2].enabled == ENABLED_MAX {
                self.bg[2].sx = self.bg[2].sx.wrapping_add(i32::from(self.bg[2].dmx));
                self.bg[2].sy = self.bg[2].sy.wrapping_add(i32::from(self.bg[2].dmy));
            }
            if self.bg[3].enabled == ENABLED_MAX {
                self.bg[3].sx = self.bg[3].sx.wrapping_add(i32::from(self.bg[3].dmx));
                self.bg[3].sy = self.bg[3].sy.wrapping_add(i32::from(self.bg[3].dmy));
            }
        }
        for bg in &mut self.bg {
            if bg.enabled > 0 && bg.enabled < ENABLED_MAX {
                bg.enabled += 1;
            }
        }
    }

    /// End-of-frame hook (called at VCount == 160).
    pub fn finish_frame(&mut self) {
        self.next_y = 0;
        self.bg[2].sx = self.bg[2].refx;
        self.bg[2].sy = self.bg[2].refy;
        self.bg[3].sx = self.bg[3].refx;
        self.bg[3].sy = self.bg[3].refy;
        for bg in &mut self.bg {
            if bg.enabled > 0 {
                bg.enabled = ENABLED_MAX;
            }
        }
        for win in &mut self.win_n {
            let ve = i32::from(win.v_end);
            let vs = i32::from(win.v_start);
            if ve >= SCREEN_HEIGHT as i32 && ve < VIDEO_VERTICAL_TOTAL_PIXELS {
                win.on = false;
            }
            if vs >= SCREEN_HEIGHT as i32 && vs < VIDEO_VERTICAL_TOTAL_PIXELS && vs > ve {
                win.on = true;
            }
        }
    }

    fn preprocess_buffer(&mut self) {
        if self.sprite_layer_dirty {
            self.sprite_layer.fill(FLAG_UNWRITTEN);
            self.sprite_layer_dirty = false;
        }
        self.objwin_drawn = false;
        self.windows[0].end_x = SCREEN_WIDTH as u8;
        self.n_windows = 1;
        if (self.dispcnt & 0xE000) != 0 {
            self.windows[0].control = self.winout;
            if (self.dispcnt & 0x4000) != 0 && self.win_n[1].on {
                self.break_window(1);
            }
            if (self.dispcnt & 0x2000) != 0 && self.win_n[0].on {
                self.break_window(0);
            }
        } else {
            self.windows[0].control.packed = 0xFF;
        }

        self.update_dispcnt();
        if self.blend_dirty {
            self.update_palettes();
            self.blend_dirty = false;
        }
        self.force_target1 = false;

        let mut x = 0usize;
        for w in 0..self.n_windows {
            let mut backdrop = FLAG_UNWRITTEN | FLAG_PRIORITY | FLAG_IS_BACKGROUND;
            if !self.target1_bd
                || self.blend_effect == BLEND_NONE
                || self.blend_effect == BLEND_ALPHA
                || (self.windows[w].control.packed & 0x20) == 0
            {
                backdrop |= self.normal_palette[0];
            } else {
                backdrop |= self.variant_palette[0];
            }
            let end = usize::from(self.windows[w].end_x);
            self.row[x..end].fill(backdrop);
            x = end;
        }
    }

    fn postprocess_buffer(&mut self) {
        if (self.force_target1
            || self.bg[0].target1
            || self.bg[1].target1
            || self.bg[2].target1
            || self.bg[3].target1)
            && self.target2_bd
        {
            let mut x = 0usize;
            for w in 0..self.n_windows {
                let backdrop = if !self.target1_bd
                    || self.blend_effect == BLEND_NONE
                    || self.blend_effect == BLEND_ALPHA
                    || (self.windows[w].control.packed & 0x20) == 0
                {
                    self.normal_palette[0]
                } else {
                    self.variant_palette[0]
                };
                let end = usize::from(self.windows[w].end_x);
                while x < end {
                    let color = self.row[x];
                    if (color & FLAG_TARGET_1) != 0 {
                        self.row[x] = color_mix_5bit(self.bldb, backdrop, self.blda, color);
                    }
                    x += 1;
                }
            }
        }
        if self.force_target1
            && (self.blend_effect == BLEND_DARKEN || self.blend_effect == BLEND_BRIGHTEN)
        {
            let mut x = 0usize;
            let objwin_en = (self.dispcnt & 0x8000) != 0;
            let obj_blend = (self.objwin.packed & 0x20) != 0;
            for w in 0..self.n_windows {
                let end = usize::from(self.windows[w].end_x);
                let mut mask = FLAG_REBLEND | FLAG_IS_BACKGROUND;
                let mut mat = FLAG_REBLEND;
                let win_blend = (self.windows[w].control.packed & 0x20) != 0;
                if objwin_en && obj_blend != win_blend {
                    mask |= FLAG_OBJWIN;
                    if obj_blend {
                        mat |= FLAG_OBJWIN;
                    }
                } else if !win_blend {
                    x = end;
                    continue;
                }
                if self.blend_effect == BLEND_DARKEN {
                    while x < end {
                        let color = self.row[x];
                        if (color & mask) == mat {
                            self.row[x] = darken(color, self.bldy);
                        }
                        x += 1;
                    }
                } else {
                    while x < end {
                        let color = self.row[x];
                        if (color & mask) == mat {
                            self.row[x] = brighten(color, self.bldy);
                        }
                        x += 1;
                    }
                }
            }
        }
    }

    fn clean_oam(&mut self) {
        let mut count = 0usize;
        self.oam_line_mask = [0; SCREEN_HEIGHT];
        for i in 0..128 {
            let a = self.oam[i * 4];
            let b = self.oam[i * 4 + 1];
            let c = self.oam[i * 4 + 2];
            let transformed = (a & 0x0100) != 0;
            let disable = (a & 0x0200) != 0;
            if transformed || !disable {
                let shape = ((a >> 14) & 3) as usize;
                let size = ((b >> 14) & 3) as usize;
                let mut width = OBJ_SIZES[shape * 4 + size][0];
                let mut height = OBJ_SIZES[shape * 4 + size][1];
                let x = (((b & 0x1FF) as i32) << 23) >> 23;
                let cycles = if transformed {
                    let dbl = usize::from((a & 0x0200) != 0);
                    height <<= dbl;
                    width <<= dbl;
                    let mut cyc = 8 + width * 2;
                    if x < 0 {
                        cyc += x;
                    }
                    cyc
                } else {
                    let mut cyc = width - 2;
                    if x < 0 {
                        if x + width < 0 {
                            continue;
                        }
                        cyc += x >> 1;
                    }
                    cyc
                };
                let raw_y = i32::from(a & 0xFF);
                if raw_y >= SCREEN_HEIGHT as i32 && raw_y + height < VIDEO_VERTICAL_TOTAL_PIXELS {
                    continue;
                }
                let raw_x = i32::from(b & 0x1FF);
                if raw_x >= SCREEN_WIDTH as i32 && raw_x + width < 512 {
                    continue;
                }
                let mut sy = raw_y;
                if sy + height > 256 {
                    sy -= 256;
                }
                let end_y = sy + height;
                self.sprites[count] =
                    CleanedSprite { a, b, c, y: sy, end_y, cycles, index: i as i32 };
                let y0 = sy.clamp(0, SCREEN_HEIGHT as i32) as usize;
                let y1 = end_y.clamp(0, SCREEN_HEIGHT as i32) as usize;
                if y0 < y1 {
                    let bit = 1u128 << count;
                    for mask in &mut self.oam_line_mask[y0..y1] {
                        *mask |= bit;
                    }
                }
                count += 1;
            }
        }
        self.oam_max = count;
        self.oam_dirty = false;
    }

    fn preprocess_sprite_layer(&mut self, y: i32) -> u8 {
        let mut sprite_layers = 0u8;
        if (self.dispcnt & 0x1000) == 0 {
            return 0;
        }
        if self.oam_dirty {
            self.clean_oam();
        }
        let mut mask = self.oam_line_mask[y as usize];
        if mask == 0 {
            return 0;
        }
        let mosaic_v = i32::from((self.mosaic >> 12) & 0xF) + 1;
        let mosaic_y = y - (y % mosaic_v);
        let mut last_index = 0i32;

        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let sprite = self.sprites[i];
            self.end = 0;
            self.sprite_cycles_remaining -= 2 * (sprite.index - last_index);
            last_index = sprite.index;
            if self.sprite_cycles_remaining <= 0 {
                break;
            }
            let mut local_y = y;
            if (sprite.a & 0x1000) != 0 && mosaic_v > 1 {
                local_y = mosaic_y;
                if local_y < sprite.y && sprite.y < SCREEN_HEIGHT as i32 {
                    local_y = sprite.y;
                }
                if local_y >= (sprite.end_y & 0xFF) {
                    local_y = sprite.end_y - 1;
                }
            }
            for w in 0..self.n_windows {
                self.current_window = self.windows[w].control;
                self.start = self.end;
                self.end = usize::from(self.windows[w].end_x);
                if (self.current_window.packed & 0x10) == 0 && (self.dispcnt & 0x8000) == 0 {
                    continue;
                }
                if self.preprocess_sprite(sprite, local_y) {
                    let prio = ((sprite.c >> 10) & 3) as u8;
                    sprite_layers |= 1u8 << prio;
                }
            }
            self.sprite_cycles_remaining -= sprite.cycles;
        }
        sprite_layers
    }

    fn preprocess_sprite(&mut self, sprite: CleanedSprite, y: i32) -> bool {
        let shape = ((sprite.a >> 14) & 3) as usize;
        let size = ((sprite.b >> 14) & 3) as usize;
        let width = OBJ_SIZES[shape * 4 + size][0];
        let height = OBJ_SIZES[shape * 4 + size][1];
        if width == 0 || height == 0 {
            return false;
        }
        let start = self.start as i32;
        let end = self.end as i32;

        let obj_mode = (sprite.a >> 10) & 3;
        let prio = u32::from((sprite.c >> 10) & 3);
        let mut flags = prio << OFFSET_PRIORITY;
        if ((self.current_window.packed & 0x20) != 0
            && self.target1_obj
            && self.blend_effect == BLEND_ALPHA)
            || obj_mode == OBJ_MODE_SEMITRANSPARENT
        {
            flags |= FLAG_TARGET_1;
        }
        let is_objwin = obj_mode == OBJ_MODE_OBJWIN;
        if is_objwin {
            flags |= FLAG_OBJWIN;
            if self.current_window.priority < self.objwin.priority {
                return false;
            }
        }

        let tile_num = usize::from(sprite.c & 0x3FF);
        if (self.dispcnt & 7) >= 3 && tile_num < 512 {
            return false;
        }

        let x = (((sprite.b & 0x1FF) as i32) << 23) >> 23;
        let is_256 = (sprite.a & 0x2000) != 0;
        let mapping_1d = (self.dispcnt & 0x0040) != 0;
        let align = usize::from(is_256 && !mapping_1d);
        let char_base = (tile_num & !align) * 0x20;
        let mask_lo = if mapping_1d { 0x7FFEu32 } else { 0x3FEu32 };
        let mask_hi = if mapping_1d { 0u32 } else { (char_base as u32) & 0x7C00 };

        let objwin_slow = (self.dispcnt & 0x8000) != 0
            && ((self.objwin.packed & 0x20) != 0) != ((self.current_window.packed & 0x20) != 0);
        let mut variant = self.target1_obj
            && (self.current_window.packed & 0x20) != 0
            && (self.blend_effect == BLEND_BRIGHTEN || self.blend_effect == BLEND_DARKEN);
        if obj_mode == OBJ_MODE_SEMITRANSPARENT
            || (self.target1_obj && self.blend_effect == BLEND_ALPHA)
            || objwin_slow
        {
            let target2 = self.target2_bd
                || (self.bg[0].target2 && self.bg[0].enabled != 0)
                || (self.bg[1].target2 && self.bg[1].enabled != 0)
                || (self.bg[2].target2 && self.bg[2].enabled != 0)
                || (self.bg[3].target2 && self.bg[3].enabled != 0);
            if target2 {
                self.force_target1 = true;
                flags |= FLAG_REBLEND;
                variant = false;
            } else {
                flags &= !FLAG_TARGET_1;
            }
        }

        let pal_base = if is_256 {
            0x100usize
        } else {
            0x100usize + (usize::from((sprite.c >> 12) & 0xF) << 4)
        };
        let use_variant = variant;
        let use_objwin_variant = variant && (self.objwin.packed & 0x20) != 0;

        let mut in_y = y - i32::from(sprite.a & 0xFF);
        let stride: u32 = if mapping_1d { (width as u32) >> u32::from(!is_256) } else { 0x80 };
        let is_mosaic = (sprite.a & 0x1000) != 0;
        let mosaic_h = if is_mosaic { i32::from((self.mosaic >> 8) & 0xF) + 1 } else { 1 };

        let mut objwin_hit = false;
        let mut draw_pixel = |vram: &[u8],
                              normal_pal: &[u32; 512],
                              variant_pal: &[u32; 512],
                              row: &mut [u32; SCREEN_WIDTH],
                              sprite_layer: &mut [u32; SCREEN_WIDTH],
                              out_x: usize,
                              local_x: i32,
                              local_y: i32| {
            let tile_pixel = if !is_256 {
                let y_base =
                    ((local_y as u32 & !7) * stride) + ((local_y as u32 & 7) * 4) + mask_hi;
                let x_base = ((local_x as u32 & !7) * 4) + (((local_x as u32) >> 1) & 2);
                let off = BASE_TILE
                    + ((y_base + ((x_base + char_base as u32) & mask_lo)) & 0x7FFE) as usize;
                let hw = u16::from_le_bytes([vram[off], vram[off + 1]]);
                ((hw >> ((local_x & 3) << 2)) & 0xF) as usize
            } else {
                let y_base =
                    ((local_y as u32 & !7) * stride) + ((local_y as u32 & 7) * 8) + mask_hi;
                let x_base = ((local_x as u32 & !7) * 8) + (local_x as u32 & 6);
                let off = BASE_TILE
                    + ((y_base + ((x_base + char_base as u32) & mask_lo)) & 0x7FFE) as usize;
                let hw = u16::from_le_bytes([vram[off], vram[off + 1]]);
                ((hw >> ((local_x & 1) << 3)) & 0xFF) as usize
            };

            if is_objwin {
                if tile_pixel != 0 {
                    row[out_x] |= FLAG_OBJWIN;
                    objwin_hit = true;
                } else {
                    let cur = sprite_layer[out_x];
                    if cur != FLAG_UNWRITTEN && (cur & FLAG_ORDER_MASK) > flags {
                        sprite_layer[out_x] = (cur
                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                            | (flags & (FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1));
                    }
                }
            } else {
                let cur = sprite_layer[out_x];
                if (cur & FLAG_ORDER_MASK) > flags {
                    if tile_pixel != 0 {
                        let color = if objwin_slow && (row[out_x] & FLAG_OBJWIN) != 0 {
                            if use_objwin_variant {
                                variant_pal[pal_base + tile_pixel]
                            } else {
                                normal_pal[pal_base + tile_pixel]
                            }
                        } else if use_variant {
                            variant_pal[pal_base + tile_pixel]
                        } else {
                            normal_pal[pal_base + tile_pixel]
                        };
                        sprite_layer[out_x] = color | flags;
                    } else if cur != FLAG_UNWRITTEN {
                        sprite_layer[out_x] = (cur
                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                            | (flags & (FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1));
                    }
                }
            }
        };

        if (sprite.a & 0x0100) != 0 {
            // Affine sprite
            let dbl = usize::from((sprite.a & 0x0200) != 0);
            let total_w = width << dbl;
            let total_h = height << dbl;
            let mat_idx = usize::from((sprite.b >> 9) & 0x1F) * 16;
            let mat_a = self.oam[mat_idx + 3] as i16 as i32;
            let mat_b = self.oam[mat_idx + 7] as i16 as i32;
            let mat_c = self.oam[mat_idx + 11] as i16 as i32;
            let mat_d = self.oam[mat_idx + 15] as i16 as i32;

            if in_y < 0 {
                in_y += 256;
            }
            let mut out_x = x.max(start);
            let mut cond = x + total_w;
            let in_x = out_x - x;
            if is_mosaic && cond < end && cond % mosaic_h != 0 {
                cond += mosaic_h - (cond % mosaic_h);
            }
            if end < cond {
                cond = end;
            }

            let mut x_accum = mat_a * (in_x - 1 - (total_w >> 1))
                + mat_b * (in_y - (total_h >> 1))
                + (width << 7);
            let mut y_accum = mat_c * (in_x - 1 - (total_w >> 1))
                + mat_d * (in_y - (total_h >> 1))
                + (height << 7);

            if mat_a != 0 {
                if (x_accum >> 8) < 0 {
                    let dx = (-x_accum - 1) / mat_a;
                    x_accum += mat_a * dx;
                    y_accum += mat_c * dx;
                    out_x += dx;
                } else if (x_accum >> 8) >= width {
                    let dx = ((width << 8) - x_accum) / mat_a;
                    x_accum += mat_a * dx;
                    y_accum += mat_c * dx;
                    out_x += dx;
                }
            }
            if mat_c != 0 {
                if (y_accum >> 8) < 0 {
                    let dy = (-y_accum - 1) / mat_c;
                    x_accum += mat_a * dy;
                    y_accum += mat_c * dy;
                    out_x += dy;
                } else if (y_accum >> 8) >= height {
                    let dy = ((height << 8) - y_accum) / mat_c;
                    x_accum += mat_a * dy;
                    y_accum += mat_c * dy;
                    out_x += dy;
                }
            }
            if out_x < start || out_x >= cond {
                return false;
            }
            self.sprite_layer_dirty = true;

            let w_mask = !(width - 1);
            let h_mask = !(height - 1);
            if mosaic_h > 1 && !is_objwin {
                let mut local_x = x_accum >> 8;
                let mut local_y = y_accum >> 8;
                while out_x < cond {
                    x_accum += mat_a;
                    y_accum += mat_c;
                    if out_x % mosaic_h == 0 {
                        local_x = x_accum >> 8;
                        local_y = y_accum >> 8;
                    }
                    if (local_x & w_mask) == 0 && (local_y & h_mask) == 0 {
                        draw_pixel(
                            &*self.vram,
                            &self.normal_palette,
                            &self.variant_palette,
                            &mut self.row,
                            &mut self.sprite_layer,
                            out_x as usize,
                            local_x,
                            local_y,
                        );
                    }
                    out_x += 1;
                }
            } else {
                while out_x < cond {
                    x_accum += mat_a;
                    y_accum += mat_c;
                    let local_x = x_accum >> 8;
                    let local_y = y_accum >> 8;
                    if (local_x & w_mask) != 0 || (local_y & h_mask) != 0 {
                        break;
                    }
                    draw_pixel(
                        &*self.vram,
                        &self.normal_palette,
                        &self.variant_palette,
                        &mut self.row,
                        &mut self.sprite_layer,
                        out_x as usize,
                        local_x,
                        local_y,
                    );
                    out_x += 1;
                }
            }
        } else {
            // Regular sprite
            let mut out_x = x.max(start);
            let mut cond = x + width;
            if is_mosaic && cond % mosaic_h != 0 {
                cond += mosaic_h - (cond % mosaic_h);
            }
            if i32::from(sprite.a & 0xFF) + height - 256 >= 0 {
                in_y += 256;
            }
            if (sprite.b & 0x2000) != 0 {
                in_y = height - in_y - 1;
            }
            if end < cond {
                cond = end;
            }
            if out_x >= cond {
                return false;
            }
            self.sprite_layer_dirty = true;
            let mut in_x = out_x - x;
            let mut x_off = 1i32;
            if (sprite.b & 0x1000) != 0 {
                in_x = width - in_x - 1;
                x_off = -1;
            }
            if !is_objwin && !objwin_slow && mosaic_h == 1 {
                let vram = &self.vram[BASE_TILE..BASE_TILE + 0x8000];
                let pal = if use_variant {
                    &self.variant_palette[pal_base..]
                } else {
                    &self.normal_palette[pal_base..]
                };
                let sprite_layer = &mut self.sprite_layer;
                let mask_flags = flags & (FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1);
                let mut ox = out_x as usize;
                let end_x = cond as usize;
                let mut ix = in_x as usize;

                if !is_256 {
                    let y_base = ((in_y as u32 & !7) * stride) + ((in_y as u32 & 7) * 4) + mask_hi;
                    if x_off == 1 {
                        while ox < end_x {
                            let start_in_tile = ix & 7;
                            let count = (8 - start_in_tile).min(end_x - ox);
                            let tile_off = (y_base.wrapping_add(
                                (((ix as u32) & !7) * 4 + char_base as u32) & mask_lo,
                            ) & 0x7FFC) as usize;
                            let word = u32::from_le_bytes([
                                vram[tile_off],
                                vram[tile_off + 1],
                                vram[tile_off + 2],
                                vram[tile_off + 3],
                            ]);
                            let dst = &mut sprite_layer[ox..ox + count];
                            if word == 0 {
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    if cur != FLAG_UNWRITTEN && (cur & FLAG_ORDER_MASK) > flags {
                                        *slot = (cur
                                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                                            | mask_flags;
                                    }
                                }
                            } else {
                                let mut shift = start_in_tile * 4;
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    let pix = ((word >> shift) & 0xF) as usize;
                                    shift += 4;
                                    if (cur & FLAG_ORDER_MASK) > flags {
                                        if pix != 0 {
                                            *slot = pal[pix] | flags;
                                        } else if cur != FLAG_UNWRITTEN {
                                            *slot = (cur
                                                & !(FLAG_ORDER_MASK
                                                    | FLAG_REBLEND
                                                    | FLAG_TARGET_1))
                                                | mask_flags;
                                        }
                                    }
                                }
                            }
                            ox += count;
                            ix += count;
                        }
                    } else {
                        while ox < end_x {
                            let start_in_tile = ix & 7;
                            let count = (start_in_tile + 1).min(end_x - ox);
                            let tile_off = (y_base.wrapping_add(
                                (((ix as u32) & !7) * 4 + char_base as u32) & mask_lo,
                            ) & 0x7FFC) as usize;
                            let word = u32::from_le_bytes([
                                vram[tile_off],
                                vram[tile_off + 1],
                                vram[tile_off + 2],
                                vram[tile_off + 3],
                            ]);
                            let dst = &mut sprite_layer[ox..ox + count];
                            if word == 0 {
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    if cur != FLAG_UNWRITTEN && (cur & FLAG_ORDER_MASK) > flags {
                                        *slot = (cur
                                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                                            | mask_flags;
                                    }
                                }
                            } else {
                                let mut shift = start_in_tile * 4;
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    let pix = ((word >> shift) & 0xF) as usize;
                                    shift = shift.wrapping_sub(4);
                                    if (cur & FLAG_ORDER_MASK) > flags {
                                        if pix != 0 {
                                            *slot = pal[pix] | flags;
                                        } else if cur != FLAG_UNWRITTEN {
                                            *slot = (cur
                                                & !(FLAG_ORDER_MASK
                                                    | FLAG_REBLEND
                                                    | FLAG_TARGET_1))
                                                | mask_flags;
                                        }
                                    }
                                }
                            }
                            ox += count;
                            ix = ix.wrapping_sub(count);
                        }
                    }
                } else {
                    let y_base = ((in_y as u32 & !7) * stride) + ((in_y as u32 & 7) * 8) + mask_hi;
                    if x_off == 1 {
                        while ox < end_x {
                            let start_in_tile = ix & 7;
                            let count = (8 - start_in_tile).min(end_x - ox);
                            let tile_off = (y_base.wrapping_add(
                                (((ix as u32) & !7) * 8 + char_base as u32) & mask_lo,
                            ) & 0x7FF8) as usize;
                            let qword = u64::from_le_bytes([
                                vram[tile_off],
                                vram[tile_off + 1],
                                vram[tile_off + 2],
                                vram[tile_off + 3],
                                vram[tile_off + 4],
                                vram[tile_off + 5],
                                vram[tile_off + 6],
                                vram[tile_off + 7],
                            ]);
                            let dst = &mut sprite_layer[ox..ox + count];
                            if qword == 0 {
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    if cur != FLAG_UNWRITTEN && (cur & FLAG_ORDER_MASK) > flags {
                                        *slot = (cur
                                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                                            | mask_flags;
                                    }
                                }
                            } else {
                                let mut shift = start_in_tile * 8;
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    let pix = ((qword >> shift) & 0xFF) as usize;
                                    shift += 8;
                                    if (cur & FLAG_ORDER_MASK) > flags {
                                        if pix != 0 {
                                            *slot = pal[pix] | flags;
                                        } else if cur != FLAG_UNWRITTEN {
                                            *slot = (cur
                                                & !(FLAG_ORDER_MASK
                                                    | FLAG_REBLEND
                                                    | FLAG_TARGET_1))
                                                | mask_flags;
                                        }
                                    }
                                }
                            }
                            ox += count;
                            ix += count;
                        }
                    } else {
                        while ox < end_x {
                            let start_in_tile = ix & 7;
                            let count = (start_in_tile + 1).min(end_x - ox);
                            let tile_off = (y_base.wrapping_add(
                                (((ix as u32) & !7) * 8 + char_base as u32) & mask_lo,
                            ) & 0x7FF8) as usize;
                            let qword = u64::from_le_bytes([
                                vram[tile_off],
                                vram[tile_off + 1],
                                vram[tile_off + 2],
                                vram[tile_off + 3],
                                vram[tile_off + 4],
                                vram[tile_off + 5],
                                vram[tile_off + 6],
                                vram[tile_off + 7],
                            ]);
                            let dst = &mut sprite_layer[ox..ox + count];
                            if qword == 0 {
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    if cur != FLAG_UNWRITTEN && (cur & FLAG_ORDER_MASK) > flags {
                                        *slot = (cur
                                            & !(FLAG_ORDER_MASK | FLAG_REBLEND | FLAG_TARGET_1))
                                            | mask_flags;
                                    }
                                }
                            } else {
                                let mut shift = start_in_tile * 8;
                                for slot in dst.iter_mut() {
                                    let cur = *slot;
                                    let pix = ((qword >> shift) & 0xFF) as usize;
                                    shift = shift.wrapping_sub(8);
                                    if (cur & FLAG_ORDER_MASK) > flags {
                                        if pix != 0 {
                                            *slot = pal[pix] | flags;
                                        } else if cur != FLAG_UNWRITTEN {
                                            *slot = (cur
                                                & !(FLAG_ORDER_MASK
                                                    | FLAG_REBLEND
                                                    | FLAG_TARGET_1))
                                                | mask_flags;
                                        }
                                    }
                                }
                            }
                            ox += count;
                            ix = ix.wrapping_sub(count);
                        }
                    }
                }
            } else if mosaic_h > 1 && !is_objwin {
                while out_x < cond {
                    let local_x = (in_x - x_off * (out_x % mosaic_h)).clamp(0, width - 1);
                    draw_pixel(
                        &*self.vram,
                        &self.normal_palette,
                        &self.variant_palette,
                        &mut self.row,
                        &mut self.sprite_layer,
                        out_x as usize,
                        local_x,
                        in_y,
                    );
                    out_x += 1;
                    in_x += x_off;
                }
            } else {
                while out_x < cond {
                    draw_pixel(
                        &*self.vram,
                        &self.normal_palette,
                        &self.variant_palette,
                        &mut self.row,
                        &mut self.sprite_layer,
                        out_x as usize,
                        in_x,
                        in_y,
                    );
                    out_x += 1;
                    in_x += x_off;
                }
            }
        }
        if objwin_hit {
            self.objwin_drawn = true;
        }
        true
    }

    fn postprocess_sprite(&mut self, priority: u8) {
        let flags = if self.target2_obj { FLAG_TARGET_2 } else { 0 };
        let objwin_en = (self.dispcnt & 0x8000) != 0;
        let obj_in_cur = (self.current_window.packed & 0x10) != 0;
        let prio_bits = u32::from(priority) << OFFSET_PRIORITY;
        let sprite_slice = &self.sprite_layer[self.start..self.end];
        let row_slice = &mut self.row[self.start..self.end];

        if objwin_en {
            let objwin_disable = (self.objwin.packed & 0x10) == 0;
            let objwin_only = !objwin_disable && !obj_in_cur;
            if objwin_disable && !obj_in_cur {
                return;
            }
            for (dst, &raw_sprite) in row_slice.iter_mut().zip(sprite_slice.iter()) {
                let color = raw_sprite & !FLAG_OBJWIN;
                if (color & FLAG_UNWRITTEN) != FLAG_UNWRITTEN
                    && (color & FLAG_PRIORITY) == prio_bits
                {
                    let current = *dst;
                    let in_objwin = (current & FLAG_OBJWIN) != 0;
                    if (objwin_disable && in_objwin) || (objwin_only && !in_objwin) {
                        continue;
                    }
                    *dst = composite_blend_objwin(self.blda, self.bldb, color | flags, current);
                }
            }
        } else if obj_in_cur {
            for (dst, &raw_sprite) in row_slice.iter_mut().zip(sprite_slice.iter()) {
                let color = raw_sprite & !FLAG_OBJWIN;
                if (color & FLAG_UNWRITTEN) != FLAG_UNWRITTEN
                    && (color & FLAG_PRIORITY) == prio_bits
                {
                    *dst = composite_blend_no_objwin(self.blda, self.bldb, color | flags, *dst);
                }
            }
        }
    }

    fn draw_bg_mode0(&mut self, bg_idx: usize, mut y: i32) {
        let bg = self.bg[bg_idx];
        if bg.mosaic {
            let mv = i32::from((self.mosaic >> 4) & 0xF) + 1;
            y -= y % mv;
        }
        let in_y = y + i32::from(bg.y);
        let mut y_base = (in_y & 0xF8) as usize;
        if bg.size == 2 {
            y_base += (in_y & 0x100) as usize;
        } else if bg.size == 3 {
            y_base += ((in_y & 0x100) << 1) as usize;
        }
        let y_base = (bg.screen_base >> 1) + (y_base << 2);

        if self.bg[bg_idx].y_cache != (in_y >> 3) {
            let vram = &self.vram[..0x10000];
            let cache = &mut self.bg[bg_idx].map_cache;
            let wide = (bg.size & 1) != 0;
            for (tx, entry) in cache[..32].iter_mut().enumerate() {
                let sb = ((y_base + tx) << 1) & 0xFFFE;
                *entry = u16::from_le_bytes([vram[sb], vram[sb + 1]]);
            }
            if wide {
                let hi_base = y_base + 0x400;
                for (tx, entry) in cache[32..].iter_mut().enumerate() {
                    let sb = ((hi_base + tx) << 1) & 0xFFFE;
                    *entry = u16::from_le_bytes([vram[sb], vram[sb + 1]]);
                }
            } else {
                cache.copy_within(0..32, 32);
            }
            self.bg[bg_idx].y_cache = in_y >> 3;
        }

        let objwin_en = (self.dispcnt & 0x8000) != 0;
        if objwin_en && !self.objwin_drawn && !bg.objwin_force_enable && !bg.objwin_only {
            return;
        }
        let objwin_slow = objwin_en && self.objwin_drawn;
        let use_variant = bg.variant;
        let flags = bg.flags;
        let do_blend = (flags & FLAG_TARGET_2) != 0;
        let blda = self.blda;
        let bldb = self.bldb;
        let scroll_x = usize::from(bg.x);
        let start = self.start;
        let end = self.end;

        let h_mosaic = bg.mosaic && (self.mosaic & 0xF) != 0;
        // Fast tile-at-a-time path: no horizontal mosaic, no OBJWIN, and no sprite-reblend palette override.
        if !h_mosaic && !objwin_slow && !(use_variant && self.force_target1) {
            let vram = &self.vram[..0x10000];
            let map_cache = &self.bg[bg_idx].map_cache;
            let palette = if use_variant { &self.variant_palette } else { &self.normal_palette };
            let row = &mut self.row;
            let row_y = (in_y & 7) as usize;
            let mut out_x = start;

            if !bg.multipalette {
                // 4bpp (16 colors per palette bank): 1 tile row = 4 bytes = 1 u32.
                while out_x < end {
                    let lx = (out_x + scroll_x) & 0x1FF;
                    let map_data = map_cache[(lx >> 3) & 0x3F];
                    let start_in_tile = lx & 7;
                    let count = (8 - start_in_tile).min(end - out_x);
                    let local_y = if (map_data & 0x0800) != 0 { 7 - row_y } else { row_y };
                    let cb = bg.char_base + (usize::from(map_data & 0x3FF) << 5) + (local_y << 2);
                    if cb < 0x10000 {
                        let word = u32::from_le_bytes([
                            vram[cb],
                            vram[cb + 1],
                            vram[cb + 2],
                            vram[cb + 3],
                        ]);
                        if word != 0 {
                            let pal_bank = usize::from(map_data >> 12) << 4;
                            let pal = &palette[pal_bank..pal_bank + 16];
                            let hflip = (map_data & 0x0400) != 0;
                            let dst = &mut row[out_x..out_x + count];
                            if !do_blend {
                                if !hflip {
                                    if count == 8 {
                                        let d: &mut [u32; 8] = dst.try_into().unwrap();
                                        macro_rules! put4 {
                                            ($i:expr, $sh:expr) => {{
                                                let nib = ((word >> $sh) & 0xF) as usize;
                                                let cur = d[$i];
                                                if nib != 0 && is_writable(cur) {
                                                    d[$i] = composite_no_blend_no_objwin(
                                                        pal[nib] | flags,
                                                        cur,
                                                    );
                                                }
                                            }};
                                        }
                                        put4!(0, 0);
                                        put4!(1, 4);
                                        put4!(2, 8);
                                        put4!(3, 12);
                                        put4!(4, 16);
                                        put4!(5, 20);
                                        put4!(6, 24);
                                        put4!(7, 28);
                                    } else {
                                        let mut shift = start_in_tile * 4;
                                        for slot in dst.iter_mut() {
                                            let nib = ((word >> shift) & 0xF) as usize;
                                            shift += 4;
                                            let cur = *slot;
                                            if nib != 0 && is_writable(cur) {
                                                *slot = composite_no_blend_no_objwin(
                                                    pal[nib] | flags,
                                                    cur,
                                                );
                                            }
                                        }
                                    }
                                } else if count == 8 {
                                    let d: &mut [u32; 8] = dst.try_into().unwrap();
                                    macro_rules! put4 {
                                        ($i:expr, $sh:expr) => {{
                                            let nib = ((word >> $sh) & 0xF) as usize;
                                            let cur = d[$i];
                                            if nib != 0 && is_writable(cur) {
                                                d[$i] = composite_no_blend_no_objwin(
                                                    pal[nib] | flags,
                                                    cur,
                                                );
                                            }
                                        }};
                                    }
                                    put4!(0, 28);
                                    put4!(1, 24);
                                    put4!(2, 20);
                                    put4!(3, 16);
                                    put4!(4, 12);
                                    put4!(5, 8);
                                    put4!(6, 4);
                                    put4!(7, 0);
                                } else {
                                    let mut shift = (7 - start_in_tile) * 4;
                                    for slot in dst.iter_mut() {
                                        let nib = ((word >> shift) & 0xF) as usize;
                                        shift = shift.wrapping_sub(4);
                                        let cur = *slot;
                                        if nib != 0 && is_writable(cur) {
                                            *slot =
                                                composite_no_blend_no_objwin(pal[nib] | flags, cur);
                                        }
                                    }
                                }
                            } else if !hflip {
                                let mut shift = start_in_tile * 4;
                                for slot in dst.iter_mut() {
                                    let nib = ((word >> shift) & 0xF) as usize;
                                    shift += 4;
                                    let cur = *slot;
                                    if nib != 0 && is_writable(cur) {
                                        *slot = composite_blend_no_objwin(
                                            blda,
                                            bldb,
                                            pal[nib] | flags,
                                            cur,
                                        );
                                    }
                                }
                            } else {
                                let mut shift = (7 - start_in_tile) * 4;
                                for slot in dst.iter_mut() {
                                    let nib = ((word >> shift) & 0xF) as usize;
                                    shift = shift.wrapping_sub(4);
                                    let cur = *slot;
                                    if nib != 0 && is_writable(cur) {
                                        *slot = composite_blend_no_objwin(
                                            blda,
                                            bldb,
                                            pal[nib] | flags,
                                            cur,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    out_x += count;
                }
            } else {
                // 8bpp (256 colors): 1 tile row = 8 bytes = 1 u64.
                while out_x < end {
                    let lx = (out_x + scroll_x) & 0x1FF;
                    let map_data = map_cache[(lx >> 3) & 0x3F];
                    let start_in_tile = lx & 7;
                    let count = (8 - start_in_tile).min(end - out_x);
                    let local_y = if (map_data & 0x0800) != 0 { 7 - row_y } else { row_y };
                    let cb = bg.char_base + (usize::from(map_data & 0x3FF) << 6) + (local_y << 3);
                    if cb < 0x10000 {
                        let qword = u64::from_le_bytes([
                            vram[cb],
                            vram[cb + 1],
                            vram[cb + 2],
                            vram[cb + 3],
                            vram[cb + 4],
                            vram[cb + 5],
                            vram[cb + 6],
                            vram[cb + 7],
                        ]);
                        if qword != 0 {
                            let hflip = (map_data & 0x0400) != 0;
                            let dst = &mut row[out_x..out_x + count];
                            if !do_blend {
                                if !hflip {
                                    if count == 8 {
                                        let d: &mut [u32; 8] = dst.try_into().unwrap();
                                        let bytes = qword.to_le_bytes();
                                        macro_rules! put8 {
                                            ($i:expr, $b:expr) => {{
                                                let pix = usize::from($b);
                                                let cur = d[$i];
                                                if pix != 0 && is_writable(cur) {
                                                    d[$i] = composite_no_blend_no_objwin(
                                                        palette[pix] | flags,
                                                        cur,
                                                    );
                                                }
                                            }};
                                        }
                                        put8!(0, bytes[0]);
                                        put8!(1, bytes[1]);
                                        put8!(2, bytes[2]);
                                        put8!(3, bytes[3]);
                                        put8!(4, bytes[4]);
                                        put8!(5, bytes[5]);
                                        put8!(6, bytes[6]);
                                        put8!(7, bytes[7]);
                                    } else {
                                        let mut shift = start_in_tile * 8;
                                        for slot in dst.iter_mut() {
                                            let pix = ((qword >> shift) & 0xFF) as usize;
                                            shift += 8;
                                            let cur = *slot;
                                            if pix != 0 && is_writable(cur) {
                                                *slot = composite_no_blend_no_objwin(
                                                    palette[pix] | flags,
                                                    cur,
                                                );
                                            }
                                        }
                                    }
                                } else if count == 8 {
                                    let d: &mut [u32; 8] = dst.try_into().unwrap();
                                    let bytes = qword.to_le_bytes();
                                    macro_rules! put8 {
                                        ($i:expr, $b:expr) => {{
                                            let pix = usize::from($b);
                                            let cur = d[$i];
                                            if pix != 0 && is_writable(cur) {
                                                d[$i] = composite_no_blend_no_objwin(
                                                    palette[pix] | flags,
                                                    cur,
                                                );
                                            }
                                        }};
                                    }
                                    put8!(0, bytes[7]);
                                    put8!(1, bytes[6]);
                                    put8!(2, bytes[5]);
                                    put8!(3, bytes[4]);
                                    put8!(4, bytes[3]);
                                    put8!(5, bytes[2]);
                                    put8!(6, bytes[1]);
                                    put8!(7, bytes[0]);
                                } else {
                                    let mut shift = (7 - start_in_tile) * 8;
                                    for slot in dst.iter_mut() {
                                        let pix = ((qword >> shift) & 0xFF) as usize;
                                        shift = shift.wrapping_sub(8);
                                        let cur = *slot;
                                        if pix != 0 && is_writable(cur) {
                                            *slot = composite_no_blend_no_objwin(
                                                palette[pix] | flags,
                                                cur,
                                            );
                                        }
                                    }
                                }
                            } else if !hflip {
                                let mut shift = start_in_tile * 8;
                                for slot in dst.iter_mut() {
                                    let pix = ((qword >> shift) & 0xFF) as usize;
                                    shift += 8;
                                    let cur = *slot;
                                    if pix != 0 && is_writable(cur) {
                                        *slot = composite_blend_no_objwin(
                                            blda,
                                            bldb,
                                            palette[pix] | flags,
                                            cur,
                                        );
                                    }
                                }
                            } else {
                                let mut shift = (7 - start_in_tile) * 8;
                                for slot in dst.iter_mut() {
                                    let pix = ((qword >> shift) & 0xFF) as usize;
                                    shift = shift.wrapping_sub(8);
                                    let cur = *slot;
                                    if pix != 0 && is_writable(cur) {
                                        *slot = composite_blend_no_objwin(
                                            blda,
                                            bldb,
                                            palette[pix] | flags,
                                            cur,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    out_x += count;
                }
            }
            return;
        }

        let map_cache = &self.bg[bg_idx].map_cache;
        let use_objwin_variant = objwin_slow
            && bg.target1
            && (self.objwin.packed & 0x20) != 0
            && (self.blend_effect == BLEND_BRIGHTEN || self.blend_effect == BLEND_DARKEN);
        let objwin_flags = bg.objwin_flags;

        // Tile-at-a-time fallback for OBJWIN / sprite-reblend without horizontal mosaic.
        if !h_mosaic {
            let vram = &self.vram[..0x10000];
            let normal_pal = &self.normal_palette;
            let variant_pal = &self.variant_palette;
            let row = &mut self.row;
            let row_y = (in_y & 7) as usize;
            let mut out_x = start;

            if !bg.multipalette {
                while out_x < end {
                    let lx = (out_x + scroll_x) & 0x1FF;
                    let map_data = map_cache[(lx >> 3) & 0x3F];
                    let start_in_tile = lx & 7;
                    let count = (8 - start_in_tile).min(end - out_x);
                    let local_y = if (map_data & 0x0800) != 0 { 7 - row_y } else { row_y };
                    let cb = bg.char_base + (usize::from(map_data & 0x3FF) << 5) + (local_y << 2);
                    if cb < 0x10000 {
                        let word = u32::from_le_bytes([
                            vram[cb],
                            vram[cb + 1],
                            vram[cb + 2],
                            vram[cb + 3],
                        ]);
                        if word != 0 {
                            let pal_bank = usize::from(map_data >> 12) << 4;
                            let hflip = (map_data & 0x0400) != 0;
                            let dst = &mut row[out_x..out_x + count];
                            let mut shift =
                                if !hflip { start_in_tile * 4 } else { (7 - start_in_tile) * 4 };
                            let step = if !hflip { 4usize } else { (!3usize).wrapping_add(1) };
                            for slot in dst.iter_mut() {
                                let nib = ((word >> shift) & 0xF) as usize;
                                shift = shift.wrapping_add(step);
                                let current = *slot;
                                if nib != 0 && is_writable(current) {
                                    *slot = composite_bg_pixel(
                                        normal_pal,
                                        variant_pal,
                                        pal_bank | nib,
                                        current,
                                        flags,
                                        objwin_flags,
                                        use_variant,
                                        use_objwin_variant,
                                        objwin_slow,
                                        bg.objwin_force_enable,
                                        bg.objwin_only,
                                        do_blend,
                                        blda,
                                        bldb,
                                    );
                                }
                            }
                        }
                    }
                    out_x += count;
                }
            } else {
                while out_x < end {
                    let lx = (out_x + scroll_x) & 0x1FF;
                    let map_data = map_cache[(lx >> 3) & 0x3F];
                    let start_in_tile = lx & 7;
                    let count = (8 - start_in_tile).min(end - out_x);
                    let local_y = if (map_data & 0x0800) != 0 { 7 - row_y } else { row_y };
                    let cb = bg.char_base + (usize::from(map_data & 0x3FF) << 6) + (local_y << 3);
                    if cb < 0x10000 {
                        let qword = u64::from_le_bytes([
                            vram[cb],
                            vram[cb + 1],
                            vram[cb + 2],
                            vram[cb + 3],
                            vram[cb + 4],
                            vram[cb + 5],
                            vram[cb + 6],
                            vram[cb + 7],
                        ]);
                        if qword != 0 {
                            let hflip = (map_data & 0x0400) != 0;
                            let dst = &mut row[out_x..out_x + count];
                            let mut shift =
                                if !hflip { start_in_tile * 8 } else { (7 - start_in_tile) * 8 };
                            let step = if !hflip { 8usize } else { (!7usize).wrapping_add(1) };
                            for slot in dst.iter_mut() {
                                let pix = ((qword >> shift) & 0xFF) as usize;
                                shift = shift.wrapping_add(step);
                                let current = *slot;
                                if pix != 0 && is_writable(current) {
                                    *slot = composite_bg_pixel(
                                        normal_pal,
                                        variant_pal,
                                        pix,
                                        current,
                                        flags,
                                        objwin_flags,
                                        use_variant,
                                        use_objwin_variant,
                                        objwin_slow,
                                        bg.objwin_force_enable,
                                        bg.objwin_only,
                                        do_blend,
                                        blda,
                                        bldb,
                                    );
                                }
                            }
                        }
                    }
                    out_x += count;
                }
            }
            return;
        }

        let mosaic_h = usize::from(self.mosaic & 0xF) + 1;

        for out_x in start..end {
            let current = self.row[out_x];
            if !is_writable(current) {
                continue;
            }
            let sample_x = if mosaic_h > 1 { out_x - (out_x % mosaic_h) } else { out_x };
            let lx = (sample_x + scroll_x) & 0x1FF;
            let map_data = map_cache[(lx >> 3) & 0x3F];
            let mut local_y = (in_y & 7) as usize;
            if (map_data & 0x0800) != 0 {
                local_y = 7 - local_y;
            }
            let mut local_x = lx & 7;
            if (map_data & 0x0400) != 0 {
                local_x = 7 - local_x;
            }
            let tile = usize::from(map_data & 0x3FF);
            let pal_idx = if !bg.multipalette {
                let cb = bg.char_base + (tile << 5) + (local_y << 2);
                if cb >= 0x10000 {
                    continue;
                }
                let byte = self.vram[cb + (local_x >> 1)];
                let nib = usize::from((byte >> ((local_x & 1) << 2)) & 0xF);
                if nib == 0 {
                    continue;
                }
                (usize::from(map_data >> 12) << 4) | nib
            } else {
                let cb = bg.char_base + (tile << 6) + (local_y << 3);
                if cb >= 0x10000 {
                    continue;
                }
                let pix = usize::from(self.vram[cb + local_x]);
                if pix == 0 {
                    continue;
                }
                pix
            };

            self.row[out_x] = composite_bg_pixel(
                &self.normal_palette,
                &self.variant_palette,
                pal_idx,
                current,
                flags,
                objwin_flags,
                use_variant,
                use_objwin_variant,
                objwin_slow,
                bg.objwin_force_enable,
                bg.objwin_only,
                do_blend,
                blda,
                bldb,
            );
        }
    }

    fn draw_bg_mode2(&mut self, bg_idx: usize, in_y: i32) {
        let bg = self.bg[bg_idx];
        let size_adjusted = 0x8000i32 << bg.size;
        let size_mask = size_adjusted - 1;

        let mut x = bg.sx + ((self.start as i32) - 1) * i32::from(bg.dx);
        let mut y = bg.sy + ((self.start as i32) - 1) * i32::from(bg.dy);
        let dx = i32::from(bg.dx);
        let dy = i32::from(bg.dy);
        let objwin_en = (self.dispcnt & 0x8000) != 0;
        if objwin_en && !self.objwin_drawn && !bg.objwin_force_enable && !bg.objwin_only {
            return;
        }
        let objwin_slow = objwin_en && self.objwin_drawn;
        let use_variant = bg.variant;
        let do_blend = (bg.flags & FLAG_TARGET_2) != 0;

        let h_mosaic = bg.mosaic && (self.mosaic & 0xF) != 0;
        // Fast affine scanline path: no horizontal mosaic, no OBJWIN, and no sprite-reblend palette override.
        if !h_mosaic && !objwin_slow && !(use_variant && self.force_target1) {
            let vram = &self.vram[..0x10000];
            let palette = if use_variant { &self.variant_palette } else { &self.normal_palette };
            let row = &mut self.row[self.start..self.end];
            let screen_base = bg.screen_base;
            let char_base = bg.char_base;
            let bg_size = bg.size;
            let flags = bg.flags;
            let blda = self.blda;
            let bldb = self.bldb;

            if bg.overflow {
                if !do_blend {
                    for slot in row.iter_mut() {
                        x = x.wrapping_add(dx);
                        y = y.wrapping_add(dy);
                        let current = *slot;
                        if !is_writable(current) {
                            continue;
                        }
                        let lx = x & size_mask;
                        let ly = y & size_mask;
                        let map_off =
                            screen_base + ((lx >> 11) + (((ly >> 7) & 0x7F0) << bg_size)) as usize;
                        let map_data = usize::from(vram[map_off & 0xFFFF]);
                        let char_off = char_base
                            + (map_data << 6)
                            + (((ly & 0x700) >> 5) + ((lx & 0x700) >> 8)) as usize;
                        let pix = usize::from(vram[char_off & 0xFFFF]);
                        if pix != 0 {
                            *slot = composite_no_blend_no_objwin(palette[pix] | flags, current);
                        }
                    }
                } else {
                    for slot in row.iter_mut() {
                        x = x.wrapping_add(dx);
                        y = y.wrapping_add(dy);
                        let current = *slot;
                        if !is_writable(current) {
                            continue;
                        }
                        let lx = x & size_mask;
                        let ly = y & size_mask;
                        let map_off =
                            screen_base + ((lx >> 11) + (((ly >> 7) & 0x7F0) << bg_size)) as usize;
                        let map_data = usize::from(vram[map_off & 0xFFFF]);
                        let char_off = char_base
                            + (map_data << 6)
                            + (((ly & 0x700) >> 5) + ((lx & 0x700) >> 8)) as usize;
                        let pix = usize::from(vram[char_off & 0xFFFF]);
                        if pix != 0 {
                            *slot = composite_blend_no_objwin(
                                blda,
                                bldb,
                                palette[pix] | flags,
                                current,
                            );
                        }
                    }
                }
            } else if !do_blend {
                for slot in row.iter_mut() {
                    x = x.wrapping_add(dx);
                    y = y.wrapping_add(dy);
                    if ((x | y) & !size_mask) != 0 {
                        continue;
                    }
                    let current = *slot;
                    if !is_writable(current) {
                        continue;
                    }
                    let map_off =
                        screen_base + ((x >> 11) + (((y >> 7) & 0x7F0) << bg_size)) as usize;
                    let map_data = usize::from(vram[map_off & 0xFFFF]);
                    let char_off = char_base
                        + (map_data << 6)
                        + (((y & 0x700) >> 5) + ((x & 0x700) >> 8)) as usize;
                    let pix = usize::from(vram[char_off & 0xFFFF]);
                    if pix != 0 {
                        *slot = composite_no_blend_no_objwin(palette[pix] | flags, current);
                    }
                }
            } else {
                for slot in row.iter_mut() {
                    x = x.wrapping_add(dx);
                    y = y.wrapping_add(dy);
                    if ((x | y) & !size_mask) != 0 {
                        continue;
                    }
                    let current = *slot;
                    if !is_writable(current) {
                        continue;
                    }
                    let map_off =
                        screen_base + ((x >> 11) + (((y >> 7) & 0x7F0) << bg_size)) as usize;
                    let map_data = usize::from(vram[map_off & 0xFFFF]);
                    let char_off = char_base
                        + (map_data << 6)
                        + (((y & 0x700) >> 5) + ((x & 0x700) >> 8)) as usize;
                    let pix = usize::from(vram[char_off & 0xFFFF]);
                    if pix != 0 {
                        *slot =
                            composite_blend_no_objwin(blda, bldb, palette[pix] | flags, current);
                    }
                }
            }
            return;
        }

        let mut mosaic_h = 0i32;
        let mut mosaic_wait = 0i32;
        let mut local_x = 0i32;
        let mut local_y = 0i32;
        if bg.mosaic {
            let mv = i32::from((self.mosaic >> 4) & 0xF) + 1;
            mosaic_h = i32::from(self.mosaic & 0xF) + 1;
            mosaic_wait =
                (mosaic_h - (self.start as i32) + (SCREEN_WIDTH as i32) * mosaic_h) % mosaic_h;
            let start_x = (self.start as i32) - ((self.start as i32) % mosaic_h);
            mosaic_h -= 1;
            local_x = -(in_y % mv) * i32::from(bg.dmx);
            local_y = -(in_y % mv) * i32::from(bg.dmy);
            x += local_x;
            y += local_y;
            local_x += bg.sx + start_x * dx;
            local_y += bg.sy + start_x * dy;
        }

        let use_objwin_variant = objwin_slow
            && bg.target1
            && (self.objwin.packed & 0x20) != 0
            && (self.blend_effect == BLEND_BRIGHTEN || self.blend_effect == BLEND_DARKEN);

        let mut pixel_data = 0usize;
        if mosaic_h > 0 && (bg.overflow || ((x | y) & !size_mask) == 0) {
            let lx = local_x & size_mask;
            let ly = local_y & size_mask;
            let map_off = bg.screen_base + ((lx >> 11) + (((ly >> 7) & 0x7F0) << bg.size)) as usize;
            let map_data = usize::from(self.vram[map_off & 0xFFFF]);
            let char_off = bg.char_base
                + (map_data << 6)
                + (((ly & 0x700) >> 5) + ((lx & 0x700) >> 8)) as usize;
            pixel_data = usize::from(self.vram[char_off & 0xFFFF]);
        }

        for out_x in self.start..self.end {
            x += dx;
            y += dy;
            let current = self.row[out_x];
            if mosaic_h > 0 {
                if mosaic_wait == 0 {
                    if !bg.overflow && ((x | y) & !size_mask) != 0 {
                        pixel_data = 0;
                        continue;
                    }
                    let lx = if bg.overflow { x & size_mask } else { x };
                    let ly = if bg.overflow { y & size_mask } else { y };
                    let map_off =
                        bg.screen_base + ((lx >> 11) + (((ly >> 7) & 0x7F0) << bg.size)) as usize;
                    let map_data = usize::from(self.vram[map_off & 0xFFFF]);
                    let char_off = bg.char_base
                        + (map_data << 6)
                        + (((ly & 0x700) >> 5) + ((lx & 0x700) >> 8)) as usize;
                    pixel_data = usize::from(self.vram[char_off & 0xFFFF]);
                    mosaic_wait = mosaic_h;
                } else {
                    mosaic_wait -= 1;
                }
            } else {
                if !bg.overflow && ((x | y) & !size_mask) != 0 {
                    continue;
                }
                let lx = if bg.overflow { x & size_mask } else { x };
                let ly = if bg.overflow { y & size_mask } else { y };
                let map_off =
                    bg.screen_base + ((lx >> 11) + (((ly >> 7) & 0x7F0) << bg.size)) as usize;
                let map_data = usize::from(self.vram[map_off & 0xFFFF]);
                let char_off = bg.char_base
                    + (map_data << 6)
                    + (((ly & 0x700) >> 5) + ((lx & 0x700) >> 8)) as usize;
                pixel_data = usize::from(self.vram[char_off & 0xFFFF]);
            }

            if pixel_data != 0 && is_writable(current) {
                self.row[out_x] = composite_bg_pixel(
                    &self.normal_palette,
                    &self.variant_palette,
                    pixel_data,
                    current,
                    bg.flags,
                    bg.objwin_flags,
                    use_variant,
                    use_objwin_variant,
                    objwin_slow,
                    bg.objwin_force_enable,
                    bg.objwin_only,
                    do_blend,
                    self.blda,
                    self.bldb,
                );
            }
        }
    }

    fn draw_bg_mode3(&mut self, in_y: i32) {
        self.draw_bg_bitmap15(in_y, SCREEN_WIDTH as i32, SCREEN_HEIGHT as i32, 0);
    }

    fn draw_bg_mode5(&mut self, in_y: i32) {
        let offset = if (self.dispcnt & 0x10) != 0 { 0xA000 } else { 0 };
        self.draw_bg_bitmap15(in_y, 160, 128, offset);
    }

    fn draw_bg_bitmap15(&mut self, in_y: i32, w: i32, h: i32, vram_offset: usize) {
        let bg = self.bg[2];
        let objwin_en = (self.dispcnt & 0x8000) != 0;
        if objwin_en && !self.objwin_drawn && bg.objwin_only {
            return;
        }
        let objwin_slow = objwin_en && self.objwin_drawn;

        // Clean fast path: no mosaic and no active OBJWIN pixels on this scanline.
        if !bg.mosaic && !objwin_slow {
            let flags = bg.flags;
            let do_blend = (flags & FLAG_TARGET_2) != 0;
            let blda = self.blda;
            let bldb = self.bldb;
            let bldy = self.bldy;
            let effect = if bg.variant { self.blend_effect } else { BLEND_NONE };
            let start = self.start;
            let end = self.end;

            if bg.dx == 256 && bg.dy == 0 {
                let row_y = bg.sy >> 8;
                if bg.sy < 0 || row_y >= h {
                    return;
                }
                let base_sx = bg.sx >> 8;
                let clip_start = (start as i32).max(-base_sx);
                let clip_end = (end as i32).min(w - base_sx);
                if clip_start >= clip_end {
                    return;
                }
                let cs = clip_start as usize;
                let ce = clip_end as usize;
                let src_x = (base_sx + clip_start) as usize;
                let row_base = vram_offset + ((row_y * w) as usize + src_x) * 2;
                let src = &self.vram[row_base..row_base + (ce - cs) * 2];
                let dst = &mut self.row[cs..ce];

                if !do_blend {
                    match effect {
                        BLEND_BRIGHTEN => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = brighten(color_from_555(u16::from_le_bytes(px)), bldy);
                                *slot = composite_no_blend_no_objwin(c | flags, *slot);
                            }
                        }
                        BLEND_DARKEN => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = darken(color_from_555(u16::from_le_bytes(px)), bldy);
                                *slot = composite_no_blend_no_objwin(c | flags, *slot);
                            }
                        }
                        _ => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = color_from_555(u16::from_le_bytes(px));
                                *slot = composite_no_blend_no_objwin(c | flags, *slot);
                            }
                        }
                    }
                } else {
                    match effect {
                        BLEND_BRIGHTEN => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = brighten(color_from_555(u16::from_le_bytes(px)), bldy);
                                *slot = composite_blend_no_objwin(blda, bldb, c | flags, *slot);
                            }
                        }
                        BLEND_DARKEN => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = darken(color_from_555(u16::from_le_bytes(px)), bldy);
                                *slot = composite_blend_no_objwin(blda, bldb, c | flags, *slot);
                            }
                        }
                        _ => {
                            for (&px, slot) in src.as_chunks::<2>().0.iter().zip(dst.iter_mut()) {
                                let c = color_from_555(u16::from_le_bytes(px));
                                *slot = composite_blend_no_objwin(blda, bldb, c | flags, *slot);
                            }
                        }
                    }
                }
                return;
            }

            let dx = i32::from(bg.dx);
            let dy = i32::from(bg.dy);
            let mut x = bg.sx + ((start as i32) - 1) * dx;
            let mut y = bg.sy + ((start as i32) - 1) * dy;
            let wu = w as u32;
            let hu = h as u32;
            let vram = &*self.vram;
            let row = &mut self.row;

            for slot in &mut row[start..end] {
                x += dx;
                y += dy;
                let tx = (x >> 8) as u32;
                let ty = (y >> 8) as u32;
                if tx >= wu || ty >= hu {
                    continue;
                }
                let off = vram_offset + ((tx as usize) + (ty as usize) * (wu as usize)) * 2;
                let raw = color_from_555(u16::from_le_bytes([vram[off], vram[off + 1]]));
                let c = if effect == BLEND_BRIGHTEN {
                    brighten(raw, bldy)
                } else if effect == BLEND_DARKEN {
                    darken(raw, bldy)
                } else {
                    raw
                };
                *slot = if do_blend {
                    composite_blend_no_objwin(blda, bldb, c | flags, *slot)
                } else {
                    composite_no_blend_no_objwin(c | flags, *slot)
                };
            }
            return;
        }

        let mut x = bg.sx + ((self.start as i32) - 1) * i32::from(bg.dx);
        let mut y = bg.sy + ((self.start as i32) - 1) * i32::from(bg.dy);
        let mut mosaic_h = 0i32;
        let mut mosaic_wait = 0i32;
        let mut local_x = 0i32;
        let mut local_y = 0i32;
        if bg.mosaic {
            let mv = i32::from((self.mosaic >> 4) & 0xF) + 1;
            mosaic_h = i32::from(self.mosaic & 0xF) + 1;
            mosaic_wait =
                (mosaic_h - (self.start as i32) + (SCREEN_WIDTH as i32) * mosaic_h) % mosaic_h;
            let start_x = (self.start as i32) - ((self.start as i32) % mosaic_h);
            mosaic_h -= 1;
            local_x = -(in_y % mv) * i32::from(bg.dmx);
            local_y = -(in_y % mv) * i32::from(bg.dmy);
            x += local_x;
            y += local_y;
            local_x += bg.sx + start_x * i32::from(bg.dx);
            local_y += bg.sy + start_x * i32::from(bg.dy);
        }

        let mut color = self.normal_palette[0];
        if mosaic_wait != 0
            && local_x >= 0
            && local_y >= 0
            && (local_x >> 8) < w
            && (local_y >> 8) < h
        {
            let off = vram_offset + (((local_x >> 8) + (local_y >> 8) * w) as usize) * 2;
            color = color_from_555(u16::from_le_bytes([self.vram[off], self.vram[off + 1]]));
        }

        for out_x in self.start..self.end {
            x += i32::from(bg.dx);
            y += i32::from(bg.dy);
            if (x < 0 || y < 0 || (x >> 8) >= w || (y >> 8) >= h) && mosaic_wait == 0 {
                continue;
            }
            if mosaic_wait == 0 {
                let off = vram_offset + (((x >> 8) + (y >> 8) * w) as usize) * 2;
                color = color_from_555(u16::from_le_bytes([self.vram[off], self.vram[off + 1]]));
                mosaic_wait = mosaic_h;
            } else {
                mosaic_wait -= 1;
            }
            let current = self.row[out_x];
            if !objwin_slow || ((current & FLAG_OBJWIN) == 0) != bg.objwin_only {
                let merged_flags =
                    if (current & FLAG_OBJWIN) != 0 { bg.objwin_flags } else { bg.flags };
                let c = if !bg.variant {
                    color
                } else if self.blend_effect == BLEND_BRIGHTEN {
                    brighten(color, self.bldy)
                } else if self.blend_effect == BLEND_DARKEN {
                    darken(color, self.bldy)
                } else {
                    color
                };
                self.row[out_x] =
                    composite_blend_objwin(self.blda, self.bldb, c | merged_flags, current);
            }
        }
    }

    fn draw_bg_mode4(&mut self, in_y: i32) {
        let bg = self.bg[2];
        let objwin_en = (self.dispcnt & 0x8000) != 0;
        if objwin_en && !self.objwin_drawn && !bg.objwin_force_enable && !bg.objwin_only {
            return;
        }
        let objwin_slow = objwin_en && self.objwin_drawn;
        let use_variant = bg.variant;
        let offset = if (self.dispcnt & 0x10) != 0 { 0xA000usize } else { 0 };
        let flags = bg.flags;
        let do_blend = if objwin_slow {
            ((flags | bg.objwin_flags) & FLAG_TARGET_2) != 0
        } else {
            (flags & FLAG_TARGET_2) != 0
        };

        // Clean fast path: no mosaic, no OBJWIN pixels, and no sprite-reblend palette override.
        if !bg.mosaic && !objwin_slow && !(use_variant && self.force_target1) {
            let palette = if use_variant { &self.variant_palette } else { &self.normal_palette };
            let blda = self.blda;
            let bldb = self.bldb;
            let start = self.start;
            let end = self.end;

            if bg.dx == 256 && bg.dy == 0 {
                let row_y = bg.sy >> 8;
                if bg.sy < 0 || row_y >= SCREEN_HEIGHT as i32 {
                    return;
                }
                let base_sx = bg.sx >> 8;
                let clip_start = (start as i32).max(-base_sx);
                let clip_end = (end as i32).min(SCREEN_WIDTH as i32 - base_sx);
                if clip_start >= clip_end {
                    return;
                }
                let cs = clip_start as usize;
                let ce = clip_end as usize;
                let src_x = (base_sx + clip_start) as usize;
                let row_base = offset + (row_y as usize) * SCREEN_WIDTH + src_x;
                let src = &self.vram[row_base..row_base + (ce - cs)];
                let dst = &mut self.row[cs..ce];

                if !do_blend {
                    for (&pal_idx, slot) in src.iter().zip(dst.iter_mut()) {
                        let cur = *slot;
                        if pal_idx != 0 && is_writable(cur) {
                            *slot = composite_no_blend_no_objwin(
                                palette[usize::from(pal_idx)] | flags,
                                cur,
                            );
                        }
                    }
                } else {
                    for (&pal_idx, slot) in src.iter().zip(dst.iter_mut()) {
                        let cur = *slot;
                        if pal_idx != 0 && is_writable(cur) {
                            *slot = composite_blend_no_objwin(
                                blda,
                                bldb,
                                palette[usize::from(pal_idx)] | flags,
                                cur,
                            );
                        }
                    }
                }
                return;
            }

            let dx = i32::from(bg.dx);
            let dy = i32::from(bg.dy);
            let mut x = bg.sx + ((start as i32) - 1) * dx;
            let mut y = bg.sy + ((start as i32) - 1) * dy;
            let vram = &*self.vram;
            let row = &mut self.row;

            if !do_blend {
                for slot in &mut row[start..end] {
                    x += dx;
                    y += dy;
                    let tx = (x >> 8) as u32;
                    let ty = (y >> 8) as u32;
                    if tx >= SCREEN_WIDTH as u32 || ty >= SCREEN_HEIGHT as u32 {
                        continue;
                    }
                    let pal_idx =
                        usize::from(vram[offset + (tx as usize) + (ty as usize) * SCREEN_WIDTH]);
                    let cur = *slot;
                    if pal_idx != 0 && is_writable(cur) {
                        *slot = composite_no_blend_no_objwin(palette[pal_idx] | flags, cur);
                    }
                }
            } else {
                for slot in &mut row[start..end] {
                    x += dx;
                    y += dy;
                    let tx = (x >> 8) as u32;
                    let ty = (y >> 8) as u32;
                    if tx >= SCREEN_WIDTH as u32 || ty >= SCREEN_HEIGHT as u32 {
                        continue;
                    }
                    let pal_idx =
                        usize::from(vram[offset + (tx as usize) + (ty as usize) * SCREEN_WIDTH]);
                    let cur = *slot;
                    if pal_idx != 0 && is_writable(cur) {
                        *slot =
                            composite_blend_no_objwin(blda, bldb, palette[pal_idx] | flags, cur);
                    }
                }
            }
            return;
        }

        let mut x = bg.sx + ((self.start as i32) - 1) * i32::from(bg.dx);
        let mut y = bg.sy + ((self.start as i32) - 1) * i32::from(bg.dy);
        let mut mosaic_h = 0i32;
        let mut mosaic_wait = 0i32;
        let mut local_x = 0i32;
        let mut local_y = 0i32;
        if bg.mosaic {
            let mv = i32::from((self.mosaic >> 4) & 0xF) + 1;
            mosaic_h = i32::from(self.mosaic & 0xF) + 1;
            mosaic_wait =
                (mosaic_h - (self.start as i32) + (SCREEN_WIDTH as i32) * mosaic_h) % mosaic_h;
            let start_x = (self.start as i32) - ((self.start as i32) % mosaic_h);
            mosaic_h -= 1;
            local_x = -(in_y % mv) * i32::from(bg.dmx);
            local_y = -(in_y % mv) * i32::from(bg.dmy);
            x += local_x;
            y += local_y;
            local_x += bg.sx + start_x * i32::from(bg.dx);
            local_y += bg.sy + start_x * i32::from(bg.dy);
        }

        let mut pal_idx = 0usize;
        if mosaic_wait != 0
            && local_x >= 0
            && local_y >= 0
            && (local_x >> 8) < SCREEN_WIDTH as i32
            && (local_y >> 8) < SCREEN_HEIGHT as i32
        {
            pal_idx = usize::from(
                self.vram
                    [offset + ((local_x >> 8) + (local_y >> 8) * SCREEN_WIDTH as i32) as usize],
            );
        }

        let use_objwin_variant = objwin_slow
            && bg.target1
            && (self.objwin.packed & 0x20) != 0
            && (self.blend_effect == BLEND_BRIGHTEN || self.blend_effect == BLEND_DARKEN);

        for out_x in self.start..self.end {
            x += i32::from(bg.dx);
            y += i32::from(bg.dy);
            if (x < 0
                || y < 0
                || (x >> 8) >= SCREEN_WIDTH as i32
                || (y >> 8) >= SCREEN_HEIGHT as i32)
                && mosaic_wait == 0
            {
                continue;
            }
            if mosaic_wait == 0 {
                pal_idx = usize::from(
                    self.vram[offset + ((x >> 8) + (y >> 8) * SCREEN_WIDTH as i32) as usize],
                );
                mosaic_wait = mosaic_h;
            } else {
                mosaic_wait -= 1;
            }
            let current = self.row[out_x];
            if pal_idx != 0 && is_writable(current) {
                self.row[out_x] = composite_bg_pixel(
                    &self.normal_palette,
                    &self.variant_palette,
                    pal_idx,
                    current,
                    flags,
                    bg.objwin_flags,
                    use_variant,
                    use_objwin_variant,
                    objwin_slow,
                    bg.objwin_force_enable,
                    bg.objwin_only,
                    do_blend,
                    self.blda,
                    self.bldb,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn composite_bg_pixel(
    normal_palette: &[u32; 512],
    variant_palette: &[u32; 512],
    pal_idx: usize,
    current: u32,
    flags: u32,
    objwin_flags: u32,
    use_variant: bool,
    use_objwin_variant: bool,
    objwin_slow: bool,
    objwin_force_enable: bool,
    objwin_only: bool,
    do_blend: bool,
    blda: u32,
    bldb: u32,
) -> u32 {
    if objwin_slow {
        if !(objwin_force_enable || ((current & FLAG_OBJWIN) == 0) == objwin_only) {
            return current;
        }
        let (color, merged) = if (current & FLAG_OBJWIN) != 0 {
            let c =
                if use_objwin_variant { variant_palette[pal_idx] } else { normal_palette[pal_idx] };
            (c, objwin_flags)
        } else if (current & (FLAG_IS_BACKGROUND | FLAG_REBLEND)) == FLAG_REBLEND {
            (normal_palette[pal_idx], flags)
        } else {
            let c = if use_variant { variant_palette[pal_idx] } else { normal_palette[pal_idx] };
            (c, flags)
        };
        if do_blend {
            composite_blend_objwin(blda, bldb, color | merged, current)
        } else {
            composite_no_blend_objwin(color | merged, current)
        }
    } else {
        let color = if (current & (FLAG_IS_BACKGROUND | FLAG_REBLEND)) == FLAG_REBLEND {
            normal_palette[pal_idx]
        } else if use_variant {
            variant_palette[pal_idx]
        } else {
            normal_palette[pal_idx]
        };
        if do_blend {
            composite_blend_no_objwin(blda, bldb, color | flags, current)
        } else {
            composite_no_blend_no_objwin(color | flags, current)
        }
    }
}

#[inline(always)]
fn composite_blend_objwin(blda: u32, bldb: u32, color: u32, current: u32) -> u32 {
    if color >= current {
        if (current & FLAG_TARGET_1) != 0 && (color & FLAG_TARGET_2) != 0 {
            color_mix_5bit(blda, current, bldb, color)
        } else {
            current & (0x00FF_FFFF | FLAG_REBLEND | FLAG_OBJWIN)
        }
    } else {
        (color & !FLAG_TARGET_2) | (current & FLAG_OBJWIN)
    }
}

#[inline(always)]
fn composite_blend_no_objwin(blda: u32, bldb: u32, color: u32, current: u32) -> u32 {
    if color >= current {
        if (current & FLAG_TARGET_1) != 0 && (color & FLAG_TARGET_2) != 0 {
            color_mix_5bit(blda, current, bldb, color)
        } else {
            current & (0x00FF_FFFF | FLAG_REBLEND | FLAG_OBJWIN)
        }
    } else {
        color & !FLAG_TARGET_2
    }
}

#[inline(always)]
fn composite_no_blend_objwin(color: u32, current: u32) -> u32 {
    if color < current {
        color | (current & FLAG_OBJWIN)
    } else {
        current & (0x00FF_FFFF | FLAG_REBLEND | FLAG_OBJWIN)
    }
}

#[inline(always)]
fn composite_no_blend_no_objwin(color: u32, current: u32) -> u32 {
    if color >= current { current & (0x00FF_FFFF | FLAG_REBLEND | FLAG_OBJWIN) } else { color }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oam_line_mask_tracks_visibility_and_invalidates_on_oam_write() {
        let mut v = Video::new();
        // Enable Mode 0 + OBJ display (bit 12).
        v.write_video_register(REG_DISPCNT, 0x1000);
        // Hide all 128 sprites first (attr0 bit 9 = disable).
        for i in 0..128 {
            v.oam[i * 4] = 0x0200;
        }
        // Sprite 5: 8x8 at y=20..28, x=10.
        v.oam[5 * 4] = 20;
        v.oam[5 * 4 + 1] = 10;
        v.oam[5 * 4 + 2] = 0;
        // Sprite 40: 16x16 at y=250 (wraps to -6..10), x=20.
        v.oam[40 * 4] = 250;
        v.oam[40 * 4 + 1] = 0x4000 | 20;
        v.oam[40 * 4 + 2] = 0;
        v.write_oam_notify();
        v.clean_oam();

        assert_eq!(v.oam_max, 2);
        // Lines 0..10 have sprite index 1 (OAM 40); lines 20..28 have sprite index 0 (OAM 5).
        assert_eq!(v.oam_line_mask[0], 1u128 << 1);
        assert_eq!(v.oam_line_mask[9], 1u128 << 1);
        assert_eq!(v.oam_line_mask[10], 0);
        assert_eq!(v.oam_line_mask[19], 0);
        assert_eq!(v.oam_line_mask[20], 1u128 << 0);
        assert_eq!(v.oam_line_mask[27], 1u128 << 0);
        assert_eq!(v.oam_line_mask[28], 0);

        // Moving sprite 5 and notifying invalidates and rebuilds the mask.
        v.oam[5 * 4] = 50;
        v.write_oam_notify();
        assert!(v.oam_dirty);
        v.clean_oam();
        assert_eq!(v.oam_line_mask[20], 0);
        assert_eq!(v.oam_line_mask[50], 1u128 << 0);
    }

    #[test]
    fn mode4_and_mode5_1to1_fast_paths_match_affine_path() {
        let mut fast = Video::new();
        let mut slow = Video::new();
        for v in [&mut fast, &mut slow] {
            v.write_video_register(REG_DISPCNT, 0x0404); // Mode 4 + BG2
            v.bg[2].enabled = ENABLED_MAX;
            for i in 1..256usize {
                v.write_palette_entry(i, ((i as u16) * 37) & 0x7FFF);
            }
            for x in 0..SCREEN_WIDTH {
                v.vram[x] = ((x % 255) + 1) as u8;
            }
            v.bg[2].dx = 256;
            v.bg[2].dy = 0;
            v.bg[2].sx = 0;
            v.bg[2].sy = 0;
        }
        // Enable 1x1 mosaic on `slow` (mosaic=0 has width 1, same output, forces fallback loop).
        slow.bg[2].mosaic = true;
        fast.draw_scanline(0);
        slow.draw_scanline(0);
        assert_eq!(&fast.framebuffer[..SCREEN_WIDTH], &slow.framebuffer[..SCREEN_WIDTH]);

        // Mode 5 (160x128 15-bit bitmap) with brighten blend.
        let mut fast5 = Video::new();
        let mut slow5 = Video::new();
        for v in [&mut fast5, &mut slow5] {
            v.write_video_register(REG_DISPCNT, 0x0405); // Mode 5 + BG2
            v.bg[2].enabled = ENABLED_MAX;
            v.write_video_register(0x050, 0x0084); // BLDCNT: brighten BG2
            v.write_video_register(0x054, 8); // BLDY = 8
            for x in 0..160usize {
                let c = ((x as u16 * 13) & 0x7FFF).to_le_bytes();
                v.vram[x * 2] = c[0];
                v.vram[x * 2 + 1] = c[1];
            }
            v.bg[2].dx = 256;
            v.bg[2].dy = 0;
            v.bg[2].sx = 0;
            v.bg[2].sy = 0;
        }
        slow5.bg[2].mosaic = true;
        fast5.draw_scanline(0);
        slow5.draw_scanline(0);
        assert_eq!(&fast5.framebuffer[..SCREEN_WIDTH], &slow5.framebuffer[..SCREEN_WIDTH]);
    }

    #[test]
    fn mode0_8bpp_unrolled_tiles_match_partial_tiles() {
        let mut aligned = Video::new();
        let mut shifted = Video::new();
        for v in [&mut aligned, &mut shifted] {
            v.write_video_register(REG_DISPCNT, 0x0100); // Mode 0 + BG0
            v.write_video_register(0x008, 0x0080); // BG0CNT: 8bpp (bit 7), screen base 0, char base 0
            v.bg[0].enabled = ENABLED_MAX;
            for i in 1..256usize {
                v.write_palette_entry(i, ((i as u16) * 29) & 0x7FFF);
            }
            // Tile 1 at char_base + 64: 8 distinct non-zero pixels on row 0.
            for x in 0..8usize {
                v.vram[64 + x] = (x + 1) as u8;
            }
            // Screen map at 0x0000: alternate normal and h-flipped tile 1.
            for tx in 0..32usize {
                let entry: u16 = if (tx & 1) == 0 { 1 } else { 0x0401 };
                let b = entry.to_le_bytes();
                v.vram[tx * 2] = b[0];
                v.vram[tx * 2 + 1] = b[1];
            }
            v.write_vram_notify();
        }
        aligned.bg[0].x = 0; // hits count == 8 unrolled path for every tile
        shifted.bg[0].x = 1; // shifted by 1 pixel so every tile is offset by 1
        aligned.draw_scanline(0);
        shifted.draw_scanline(0);
        assert_eq!(
            &aligned.framebuffer[1..SCREEN_WIDTH],
            &shifted.framebuffer[0..SCREEN_WIDTH - 1]
        );
    }
}

//! gbaemu's standalone mode. The app is forge's: this says what the Game Boy Advance is, and joins
//! its core to it.
#![deny(unsafe_code)]

use forge_app::screen::Screen;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start, Values,
};
#[cfg(feature = "autofire")]
use forge_extra_autofire::{Autofire, TurboRate};
#[cfg(feature = "lcd")]
use forge_extra_lcd::{BLEND_CHOICES, BlendMode, ColorProfile, FrameBlender, LcdColorCorrector};
#[cfg(feature = "speed")]
use forge_extra_speed::{PERCENT_CHOICES, PercentOverclock};
use gbaemu_core::button as pad;
use gbaemu_core::{Gba, SCREEN_HEIGHT, SCREEN_WIDTH};

const fn button(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// The Game Boy Advance's buttons, mapped onto a standard gamepad.
static BUTTONS: [Button; 10] = [
    button("a", "east"),
    button("b", "south"),
    button("l", "l1"),
    button("r", "r1"),
    button("select", "select"),
    button("start", "start"),
    button("up", "up"),
    button("down", "down"),
    button("left", "left"),
    button("right", "right"),
];

/// Core button bits in the same order as [`BUTTONS`].
const BITS: [u16; 10] = [
    pad::A,
    pad::B,
    pad::L,
    pad::R,
    pad::SELECT,
    pad::START,
    pad::UP,
    pad::DOWN,
    pad::LEFT,
    pad::RIGHT,
];

/// App button mask for A and B (used by deterministic autofire when enabled).
#[cfg(feature = "autofire")]
const AUTOFIRE_AB_MASK: u32 = (1 << 0) | (1 << 1);

const fn setting(name: &'static str, label: &'static str, values: Values, default: i32) -> Setting {
    Setting {
        name,
        label,
        values,
        default,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: false,
    }
}

/// Flat player-first settings list (most-used at the top, debug options at the bottom).
const SETTINGS: &[Setting] = &[
    #[cfg(feature = "lcd")]
    setting(
        "color_correction",
        "LCD Color Correction",
        Values::Choice(ColorProfile::GBA_CHOICES),
        0,
    ),
    #[cfg(feature = "lcd")]
    setting("frame_blending", "Frame Blending", Values::Choice(BLEND_CHOICES), 0),
    #[cfg(feature = "audio_filter")]
    setting("audio_lowpass", "Audio Low-Pass Filter", Values::Toggle, 0),
    #[cfg(feature = "speed")]
    setting("cpu_speed", "CPU Speed", Values::Choice(&PERCENT_CHOICES), 0),
    #[cfg(feature = "autofire")]
    setting("turbo_rate", "Turbo A/B Rate", Values::Choice(&TurboRate::CHOICES), 0),
    setting("solar_sensor", "Solar Sensor", Values::Range(0, 10, 1, ""), 0),
    setting("gbp_rumble", "Game Boy Player Rumble", Values::Choice(&["Auto", "On", "Off"]), 0),
    setting("rtc", "Real-Time Clock", Values::Choice(&["Auto", "Force On", "Off"]), 0),
    #[cfg(feature = "debug_layers")]
    setting("no_sprite_limit", "Remove Sprite Limit", Values::Toggle, 0),
    #[cfg(feature = "debug_layers")]
    setting(
        "bg_layers",
        "Video Layers (Debug)",
        Values::Choice(&[
            "All Layers",
            "No Sprites",
            "Sprites Only",
            "No BG0",
            "No BG1",
            "No BG2",
            "No BG3",
        ]),
        0,
    ),
    #[cfg(feature = "debug_layers")]
    setting(
        "audio_channels",
        "Audio Channels (Debug)",
        Values::Choice(&[
            "All Channels",
            "Direct Sound Only",
            "PSG Only",
            "Mute Ch 1",
            "Mute Ch 2",
            "Mute Ch 3",
            "Mute Ch 4",
            "Mute FIFO A",
            "Mute FIFO B",
        ]),
        0,
    ),
];

fn setting_value(values: &[i32], name: &str) -> i32 {
    SETTINGS
        .iter()
        .position(|s| s.name == name)
        .and_then(|idx| values.get(idx).copied())
        .unwrap_or_else(|| SETTINGS.iter().find(|s| s.name == name).map_or(0, |s| s.default))
}

#[cfg(feature = "debug_layers")]
const fn layer_mask_from_setting(value: i32) -> u8 {
    match value {
        1 => 0x0F, // No Sprites
        2 => 0x10, // Sprites Only
        3 => 0x1E, // No BG0
        4 => 0x1D, // No BG1
        5 => 0x1B, // No BG2
        6 => 0x17, // No BG3
        _ => 0x1F, // All Layers
    }
}

#[cfg(feature = "debug_layers")]
const fn audio_channel_mask_from_setting(value: i32) -> u8 {
    match value {
        1 => 0x30, // Direct Sound Only (FIFO A + B)
        2 => 0x0F, // PSG Only (Ch 1..4)
        3 => 0x3E, // Mute Ch 1
        4 => 0x3D, // Mute Ch 2
        5 => 0x3B, // Mute Ch 3
        6 => 0x37, // Mute Ch 4
        7 => 0x2F, // Mute FIFO A
        8 => 0x1F, // Mute FIFO B
        _ => 0x3F, // All Channels
    }
}

#[cfg(feature = "audio_filter")]
fn apply_lowpass_i16(samples: &mut [i16], prev: &mut [i32; 2]) {
    for pair in samples.as_chunks_mut::<2>().0 {
        let l = i32::from(pair[0]);
        let r = i32::from(pair[1]);
        prev[0] += ((l - prev[0]) * 3) >> 3;
        prev[1] += ((r - prev[1]) * 3) >> 3;
        pair[0] = prev[0].clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        pair[1] = prev[1].clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    }
}

/// Host audio sample rate (Hz, stereo).
const SOUND_RATE: u32 = 48_000;

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "gbaemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["gba"],
    buttons: &BUTTONS,
    own_screen: true,
    settings: SETTINGS,
    help: "\
Keys: arrows or W A S D, X (A), Z (B), 1 (L), 2 (R), Enter (Start), Backspace (Select)
Gamepad: D-pad or left stick, right face button (A), bottom face button (B), L1 (L), R1 (R), start, select",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

fn held_buttons(held: u32) -> u16 {
    BITS.iter()
        .enumerate()
        .fold(0, |all, (at, bit)| if held & (1 << at) != 0 { all | bit } else { all })
}

struct Game {
    gba: Gba,
    data: Vec<u8>,
    #[cfg(feature = "audio_filter")]
    sound: Vec<i16>,
    #[cfg(feature = "audio_filter")]
    sound_filtered: bool,
    battery: Option<Vec<u8>>,
    #[cfg(feature = "lcd")]
    color_corrector: LcdColorCorrector,
    #[cfg(feature = "lcd")]
    blend_mode: BlendMode,
    #[cfg(feature = "lcd")]
    blender: FrameBlender,
    #[cfg(feature = "audio_filter")]
    audio_lowpass: bool,
    #[cfg(feature = "audio_filter")]
    lowpass_prev: [i32; 2],
    #[cfg(feature = "autofire")]
    turbo_rate: TurboRate,
    #[cfg(feature = "autofire")]
    autofire: Autofire,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        if game.len() < 0xC0 {
            return Err("file is too small to be a Game Boy Advance cartridge".into());
        }
        let values = start.settings();
        let mut gba = Gba::new();
        gba.set_sample_rate(SOUND_RATE);
        gba.load_rom(game);

        gba.set_solar_level(setting_value(values, "solar_sensor").clamp(0, 10) as u8);
        gba.set_rtc_mode(setting_value(values, "rtc").clamp(0, 2) as u8);
        gba.set_gbp_rumble_mode(setting_value(values, "gbp_rumble").clamp(0, 2) as u8);

        #[cfg(feature = "speed")]
        {
            let overclock =
                PercentOverclock::from_index(setting_value(values, "cpu_speed").max(0) as usize);
            gba.set_cpu_overclock_percent(overclock.percent());
        }

        #[cfg(feature = "debug_layers")]
        {
            gba.set_no_sprite_limit(setting_value(values, "no_sprite_limit") != 0);
            gba.set_layer_mask(layer_mask_from_setting(setting_value(values, "bg_layers")));
            gba.set_audio_channel_mask(audio_channel_mask_from_setting(setting_value(
                values,
                "audio_channels",
            )));
        }

        #[cfg(feature = "lcd")]
        let color_corrector = LcdColorCorrector::with_settings(
            ColorProfile::from_gba_index(setting_value(values, "color_correction").max(0) as usize),
            0,
        );
        #[cfg(feature = "lcd")]
        let blend_mode =
            BlendMode::from_blend_index(setting_value(values, "frame_blending").max(0) as usize);

        let battery = (gba.battery_size() > 0).then(|| gba.save_battery());
        Ok(Self {
            gba,
            data: game.to_vec(),
            #[cfg(feature = "audio_filter")]
            sound: Vec::new(),
            #[cfg(feature = "audio_filter")]
            sound_filtered: false,
            battery,
            #[cfg(feature = "lcd")]
            color_corrector,
            #[cfg(feature = "lcd")]
            blend_mode,
            #[cfg(feature = "lcd")]
            blender: FrameBlender::new(),
            #[cfg(feature = "audio_filter")]
            audio_lowpass: setting_value(values, "audio_lowpass") != 0,
            #[cfg(feature = "audio_filter")]
            lowpass_prev: [0; 2],
            #[cfg(feature = "autofire")]
            turbo_rate: TurboRate::from_index(setting_value(values, "turbo_rate").max(0) as usize),
            #[cfg(feature = "autofire")]
            autofire: Autofire::new(),
        })
    }
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        ("Save", format!("{:?}", self.gba.save_type()))
    }

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        #[cfg(feature = "autofire")]
        let buttons = if !self.turbo_rate.is_off() {
            self.autofire.apply(input[0].buttons, AUTOFIRE_AB_MASK, self.turbo_rate)
        } else {
            input[0].buttons
        };
        #[cfg(not(feature = "autofire"))]
        let buttons = input[0].buttons;
        self.gba.run_frame(held_buttons(buttons));
        #[cfg(feature = "audio_filter")]
        if self.audio_lowpass {
            self.sound.clear();
            self.sound.extend_from_slice(self.gba.samples());
            apply_lowpass_i16(&mut self.sound, &mut self.lowpass_prev);
            self.sound_filtered = true;
        } else {
            self.sound_filtered = false;
        }
        if self.gba.battery_dirty() {
            self.gba.clear_battery_dirty();
            self.battery = Some(self.gba.save_battery());
        }
        Ok(())
    }

    fn reset(&mut self) -> bool {
        self.gba.reset();
        #[cfg(feature = "lcd")]
        self.blender.reset();
        #[cfg(feature = "audio_filter")]
        {
            self.lowpass_prev = [0; 2];
            self.sound_filtered = false;
        }
        #[cfg(feature = "autofire")]
        self.autofire.reset();
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let into = screen.pixels(SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
        for (&pixel, out) in self.gba.frame().iter().zip(into.as_chunks_mut::<4>().0) {
            *out = pixel.to_le_bytes();
            out[3] = 0xFF;
        }
        #[cfg(feature = "lcd")]
        {
            self.blender.apply_rgba(into, self.blend_mode);
            self.color_corrector.apply_rgba(into);
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        SCREEN_WIDTH as f64 / SCREEN_HEIGHT as f64
    }

    fn sound(&self) -> &[i16] {
        #[cfg(feature = "audio_filter")]
        if self.sound_filtered {
            return &self.sound;
        }
        self.gba.samples()
    }

    fn sound_rate(&self) -> f64 {
        SOUND_RATE.into()
    }

    fn frame_rate(&self) -> f64 {
        Gba::frame_rate()
    }

    fn set(&mut self, setting: usize, value: i32) {
        let Some(def) = SETTINGS.get(setting) else {
            return;
        };
        match def.name {
            "solar_sensor" => self.gba.set_solar_level(value.clamp(0, 10) as u8),
            "rtc" => self.gba.set_rtc_mode(value.clamp(0, 2) as u8),
            "gbp_rumble" => self.gba.set_gbp_rumble_mode(value.clamp(0, 2) as u8),
            #[cfg(feature = "lcd")]
            "color_correction" => {
                self.color_corrector
                    .set_profile(ColorProfile::from_gba_index(value.max(0) as usize));
            }
            #[cfg(feature = "lcd")]
            "frame_blending" => {
                self.blend_mode = BlendMode::from_blend_index(value.max(0) as usize);
                if self.blend_mode.is_off() {
                    self.blender.reset();
                }
            }
            #[cfg(feature = "speed")]
            "cpu_speed" => {
                let overclock = PercentOverclock::from_index(value.max(0) as usize);
                self.gba.set_cpu_overclock_percent(overclock.percent());
            }
            #[cfg(feature = "audio_filter")]
            "audio_lowpass" => {
                self.audio_lowpass = value != 0;
                if !self.audio_lowpass {
                    self.lowpass_prev = [0; 2];
                }
            }
            #[cfg(feature = "autofire")]
            "turbo_rate" => {
                self.turbo_rate = TurboRate::from_index(value.max(0) as usize);
                if self.turbo_rate.is_off() {
                    self.autofire.reset();
                }
            }
            #[cfg(feature = "debug_layers")]
            "no_sprite_limit" => self.gba.set_no_sprite_limit(value != 0),
            #[cfg(feature = "debug_layers")]
            "bg_layers" => self.gba.set_layer_mask(layer_mask_from_setting(value)),
            #[cfg(feature = "debug_layers")]
            "audio_channels" => {
                self.gba.set_audio_channel_mask(audio_channel_mask_from_setting(value));
            }
            _ => {}
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.gba.save_state()
    }

    fn rumbles(&self) -> bool {
        self.gba.has_rumble()
    }

    fn set_rumble(&mut self, on: bool) {
        self.gba.set_rumble(on);
    }

    fn rumble(&self, _player: usize) -> f32 {
        self.gba.rumble()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.gba.load_state(state)?;
        self.gba.clear_battery_dirty();
        self.battery = (self.gba.battery_size() > 0).then(|| self.gba.save_battery());
        #[cfg(feature = "lcd")]
        self.blender.reset();
        #[cfg(feature = "audio_filter")]
        {
            self.lowpass_prev = [0; 2];
            self.sound_filtered = false;
        }
        #[cfg(feature = "autofire")]
        self.autofire.reset();
        Ok(())
    }

    fn battery(&self) -> Option<&[u8]> {
        self.battery.as_deref()
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        self.gba.load_battery(kept);
        if self.gba.battery_size() == 0 {
            return false;
        }
        self.battery = Some(self.gba.save_battery());
        true
    }

    fn system_ram(&mut self) -> Option<&mut [u8]> {
        Some(self.gba.ewram_mut())
    }
}

/// The core as a front end takes it.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Files };

/// Desktop integration (id, icon, `.desktop` entry).
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "gbaemu",
    icon: Some(include_bytes!("../../../packaging/linux/gbaemu.png")),
    entry: Some(include_str!("../../../packaging/linux/gbaemu.desktop")),
};

/// Desktop entry point.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main(&EMULATOR)
}

/// Android entry point (`NativeActivity`).
#[cfg(all(target_os = "android", feature = "activity"))]
#[allow(unsafe_code, reason = "the activity finds the app by this name")]
#[unsafe(no_mangle)]
fn android_main(app: forge_app::standalone::AndroidApp) {
    forge_app::standalone::android_main(&EMULATOR, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_mode3_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        let program: &[u32] = &[
            0xE3A0_0301, // mov r0, #0x04000000
            0xE3A0_1B01, // mov r1, #0x0400
            0xE381_1003, // orr r1, r1, #0x03 (DISPCNT = Mode 3 + BG2)
            0xE1C0_10B0, // strh r1, [r0]
            0xE3A0_2406, // mov r2, #0x06000000
            0xE3A0_301F, // mov r3, #0x001F (red)
            0xE1C2_30B0, // strh r3, [r2]
            0xEAFF_FFFE, // b .
        ];
        for (i, &insn) in program.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&insn.to_le_bytes());
        }
        rom
    }

    #[test]
    fn each_button_is_its_own_on_the_controller() {
        let all = (0..BUTTONS.len()).fold(0u16, |all, at| {
            let bit = held_buttons(1 << at);
            assert!(bit.is_power_of_two() && all & bit == 0, "{}", BUTTONS[at].name);
            all | bit
        });
        assert_eq!(all, 0x03FF);
    }

    #[test]
    fn settings_default_to_zero_and_extras_are_zero_cost_when_off() {
        for s in SETTINGS {
            assert_eq!(s.default, 0, "setting {} should default to 0", s.name);
        }
        let start = Start::for_tests(&[0; SETTINGS.len()]);
        let mut game = Game::load(&minimal_mode3_rom(), &start).unwrap();
        assert_eq!(game.system_ram().unwrap().len(), 256 * 1024);
        assert_eq!(game.gba.solar_level(), 0);
        assert!(!game.rumbles());

        let input = [Input::default(); PLAYERS];
        game.step(&input).unwrap();

        #[cfg(feature = "lcd")]
        {
            assert!(game.color_corrector.is_off());
            assert!(!game.color_corrector.has_lut());
            assert!(game.blend_mode.is_off());
            assert!(!game.blender.has_history());
        }
        #[cfg(feature = "autofire")]
        assert_eq!(game.autofire.frame(), 0);
        // Zero-copy audio when audio_lowpass is off: sound() borrows directly from core buffer.
        assert_eq!(game.sound().as_ptr(), game.gba.samples().as_ptr());
        assert_eq!(game.sound().len(), game.gba.samples().len());
    }

    #[test]
    fn settings_live_updates_and_transforms_work() {
        let start = Start::for_tests(&[0; SETTINGS.len()]);
        let mut game = Game::load(&minimal_mode3_rom(), &start).unwrap();

        let idx = |name: &str| SETTINGS.iter().position(|s| s.name == name).unwrap();
        game.set(idx("solar_sensor"), 7);
        assert_eq!(game.gba.solar_level(), 7);

        game.set(idx("gbp_rumble"), 1);
        assert!(game.rumbles());
        game.set(idx("gbp_rumble"), 2);
        assert!(!game.rumbles());

        #[cfg(feature = "audio_filter")]
        {
            let mut buf = [10_000i16, -10_000, 10_000, -10_000];
            let mut prev = [0i32; 2];
            apply_lowpass_i16(&mut buf, &mut prev);
            assert!(buf[0] > 0 && buf[0] < 10_000);
            assert!(buf[1] < 0 && buf[1] > -10_000);
        }

        #[cfg(feature = "debug_layers")]
        {
            assert_eq!(layer_mask_from_setting(0), 0x1F);
            assert_eq!(layer_mask_from_setting(1), 0x0F);
            assert_eq!(audio_channel_mask_from_setting(0), 0x3F);
            assert_eq!(audio_channel_mask_from_setting(2), 0x0F);
        }
    }
}

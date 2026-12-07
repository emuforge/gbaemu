//! gbaemu's standalone mode. The app is forge's: this says what the Game Boy Advance is, and joins
//! its core to it.
#![deny(unsafe_code)]

use forge_app::screen::Screen;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start,
};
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

static SETTINGS: [Setting; 0] = [];

/// Host audio sample rate (Hz, stereo).
const SOUND_RATE: u32 = 48_000;

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "gbaemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["gba", "zip"],
    buttons: &BUTTONS,
    own_screen: true,
    settings: &SETTINGS,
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
    sound: Vec<i16>,
    battery: Option<Vec<u8>>,
}

impl Game {
    fn load(game: &[u8], _start: &Start) -> Result<Self, String> {
        if game.len() < 0xC0 {
            return Err("file is too small to be a Game Boy Advance cartridge".into());
        }
        let mut gba = Gba::new();
        gba.set_sample_rate(SOUND_RATE);
        gba.load_rom(game);
        let battery = (gba.battery_size() > 0).then(|| gba.save_battery());
        Ok(Self { gba, data: game.to_vec(), sound: Vec::new(), battery })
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
        self.gba.run_frame(held_buttons(input[0].buttons));
        self.sound.clear();
        self.sound.extend_from_slice(self.gba.samples());
        if self.gba.battery_dirty() {
            self.gba.clear_battery_dirty();
            self.battery = Some(self.gba.save_battery());
        }
        Ok(())
    }

    fn reset(&mut self) -> bool {
        self.gba.reset();
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let into = screen.pixels(SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
        for (&pixel, out) in self.gba.frame().iter().zip(into.as_chunks_mut().0) {
            *out = pixel.to_le_bytes();
            out[3] = 0xFF;
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        SCREEN_WIDTH as f64 / SCREEN_HEIGHT as f64
    }

    fn sound(&self) -> &[i16] {
        &self.sound
    }

    fn sound_rate(&self) -> f64 {
        SOUND_RATE.into()
    }

    fn frame_rate(&self) -> f64 {
        Gba::frame_rate()
    }

    fn set(&mut self, _setting: usize, _value: i32) {}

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

    #[test]
    fn each_button_is_its_own_on_the_controller() {
        let all = (0..BUTTONS.len()).fold(0u16, |all, at| {
            let bit = held_buttons(1 << at);
            assert!(bit.is_power_of_two() && all & bit == 0, "{}", BUTTONS[at].name);
            all | bit
        });
        assert_eq!(all, 0x03FF);
    }
}

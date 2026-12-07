//! The gbaemu compatibility lab: forge's lab of stepped consoles wired to `gbaemu-core`.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use forge_app::files;
use forge_sweep::serde_json::json;
use forge_sweep::{Buttons, Lab, Machine, NotStarted, Notes, Picture, StartButton};
use gbaemu_core::{Gba, SCREEN_HEIGHT, SCREEN_WIDTH, button};

const GAMES: &[&str] = &["gba"];

static LAB: Lab = Lab {
    emulator: "gbaemu",
    system: "gba",
    commit: env!("LAB_COMMIT"),
    games: include_str!("../games.tsv"),
    kinds: GAMES,
    identify,
    start,
};

fn identify(path: &Path) -> Result<String, String> {
    Ok(files::game_id(&files::read_game(path, GAMES)?))
}

fn start(path: &Path) -> Result<Box<dyn Machine>, NotStarted> {
    let game = files::read_game(path, GAMES).map_err(|_| NotStarted::File)?;
    if game.len() < 0xC0 {
        return Err(NotStarted::Game("too small to be a GBA cartridge".into()));
    }
    let mut gba = Gba::new();
    gba.load_rom(&game);
    Ok(Box::new(Console { gba, header: Header::of(&game) }))
}

#[derive(Clone, Debug)]
struct Header {
    code: String,
    maker: String,
    fixed_96: bool,
    checksum: bool,
}

impl Header {
    fn of(game: &[u8]) -> Self {
        let byte = |at: usize| game.get(at).copied().unwrap_or(0);
        let code = String::from_utf8_lossy(&game[0xAC..0xB0]).into_owned();
        let maker = String::from_utf8_lossy(&game[0xB0..0xB2]).into_owned();
        let fixed_96 = byte(0xB2) == 0x96;
        let chk = (0xA0..=0xBC).fold(0u8, |acc, i| acc.wrapping_sub(byte(i))).wrapping_sub(0x19);
        let checksum = chk == byte(0xBD);
        Self { code, maker, fixed_96, checksum }
    }
}

struct Console {
    gba: Gba,
    header: Header,
}

fn held(held: Buttons) -> u16 {
    let Buttons { start, yes, no, right, left, up, down } = held;
    [
        (start, button::START),
        (yes, button::A),
        (no, button::B),
        (right, button::RIGHT),
        (left, button::LEFT),
        (up, button::UP),
        (down, button::DOWN),
    ]
    .into_iter()
    .fold(0, |all, (on, bit)| if on { all | bit } else { all })
}

impl Machine for Console {
    fn rate(&self) -> f64 {
        Gba::frame_rate()
    }

    fn run_frame(&mut self, buttons: Buttons) -> Result<(), String> {
        self.gba.run_frame(held(buttons));
        Ok(())
    }

    fn picture(&self) -> Picture {
        let rgb = self.gba.frame().iter().flat_map(|&pixel| {
            let [red, green, blue, _] = pixel.to_le_bytes();
            [red, green, blue]
        });
        Picture { width: SCREEN_WIDTH, height: SCREEN_HEIGHT, rgb: rgb.collect() }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.gba.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.gba.load_state(state)
    }

    fn notes(&self) -> Option<Notes> {
        let what = json!({
            "code": self.header.code,
            "maker": self.header.maker,
            "save": format!("{:?}", self.gba.save_type()),
            "checksum": self.header.checksum,
            "fixed_96": self.header.fixed_96,
        });
        Some(Notes { look: !self.header.checksum || !self.header.fixed_96, what })
    }

    fn start_button(&self) -> StartButton {
        StartButton::Start
    }
}

fn main() -> ExitCode {
    forge_sweep::main(&LAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_list_is_valid() {
        forge_sweep::games::check(LAB.games).unwrap();
    }

    #[test]
    fn each_button_is_its_own() {
        let press = |change: fn(&mut Buttons)| {
            let mut b = Buttons::default();
            change(&mut b);
            held(b)
        };
        let all = [
            press(|b| b.start = true),
            press(|b| b.yes = true),
            press(|b| b.no = true),
            press(|b| b.right = true),
            press(|b| b.left = true),
            press(|b| b.up = true),
            press(|b| b.down = true),
        ];
        assert_eq!(all.map(u16::count_ones), [1; 7]);
        assert_eq!(all.into_iter().fold(0, |a, b| a | b).count_ones(), 7);
        assert_eq!(held(Buttons::default()), 0);
    }
}

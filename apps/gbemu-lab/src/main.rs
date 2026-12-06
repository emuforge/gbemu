//! The gbemu compatibility lab: forge's lab of stepped consoles, with what it needs to know of the
//! Game Boy and the Game Boy Color. See `README.md`.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use forge_app::files;
use forge_sweep::serde_json::json;
use forge_sweep::{Buttons, Lab, Machine, NotStarted, Notes, Picture, StartButton};
use gbemu_core::{GameBoy, SCREEN_HEIGHT, SCREEN_WIDTH, boot, button};

/// The ends of the names of games' files, as the app opens them.
const GAMES: &[&str] = &["gb", "gbc", "sgb"];

static LAB: Lab = Lab {
    emulator: "gbemu",
    system: "gb",
    commit: env!("LAB_COMMIT"),
    games: include_str!("../games.tsv"),
    kinds: GAMES,
    identify,
    start,
};

/// What identifies a game: the SHA-1 of the whole file, in lower case. A Game Boy cartridge's
/// image has no header that a dumper added.
fn identify(path: &Path) -> Result<String, String> {
    Ok(files::game_id(&files::read_game(path, GAMES)?))
}

/// Starts a game as the app does with its settings as they are at first: on the model that Auto
/// chooses, with gbemu's own boot program for it, and the RAM as the seed 0 leaves it.
fn start(path: &Path) -> Result<Box<dyn Machine>, NotStarted> {
    let game = files::read_game(path, GAMES).map_err(|_| NotStarted::File)?;
    let model = gbemu::auto_model(&game);
    let mut gb = GameBoy::new(model, boot::for_model(model), 0)
        .map_err(|e| NotStarted::Game(e.to_string()))?;
    gb.load_rom(&game).map_err(|e| NotStarted::Game(e.to_string()))?;
    Ok(Box::new(Console { gb, header: Header::of(&game) }))
}

/// What the cartridge's header says, which the lab notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    /// The cartridge's type, at $0147: its mapper, and whether it has RAM, a battery, a clock or
    /// a rumble motor.
    kind: u8,
    /// Whether the checksum at $014D is that of $0134-$014C, which the console's own boot program
    /// checks before it starts a game. gbemu's does not.
    checksum: bool,
    /// Whether the file is as large as the byte at $0148 says that the ROM is.
    size: bool,
    /// The byte at $0143: bit 7 for a game made for the Color, $C0 for one that runs on nothing
    /// else.
    color: u8,
    /// Whether the byte at $0146 is $03, for a game that uses the Super Game Boy.
    sgb: bool,
}

impl Header {
    /// The header of a cartridge's image. An image too short to have one is all $FF there, as
    /// the core reads it.
    fn of(game: &[u8]) -> Self {
        let byte = |at: usize| game.get(at).copied().unwrap_or(0xFF);
        // Pan Docs, "The Cartridge Header": x = x - byte - 1 over $0134-$014C.
        let sum = (0x134..=0x14C).fold(0u8, |x, at| x.wrapping_sub(byte(at)).wrapping_sub(1));
        // Pan Docs, $0148: 32 KiB << n for 0 to 8.
        let size = match byte(0x148) {
            n @ 0..=8 => Some(0x8000usize << n),
            _ => None,
        };
        Header {
            kind: byte(0x147),
            checksum: sum == byte(0x14D),
            size: size == Some(game.len()),
            color: byte(0x143),
            sgb: byte(0x146) == 0x03,
        }
    }
}

struct Console {
    gb: GameBoy,
    header: Header,
}

/// Which buttons of the console those are: Start is its Start, button 1 is A and button 2 is B.
/// Select is never pressed.
fn held(held: Buttons) -> u8 {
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
        self.gb.frame_rate()
    }

    fn run_frame(&mut self, buttons: Buttons) -> Result<(), String> {
        self.gb.run_frame(held(buttons));
        Ok(())
    }

    fn picture(&self) -> Picture {
        // The core's pixels are red in the low byte, then green and blue.
        let rgb = self.gb.frame().iter().flat_map(|&pixel| {
            let [red, green, blue, _] = pixel.to_le_bytes();
            [red, green, blue]
        });
        Picture { width: SCREEN_WIDTH, height: SCREEN_HEIGHT, rgb: rgb.collect() }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.gb.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.gb.load_state(state)
    }

    /// The model, and what the header says of the cartridge. One whose header's checksum is wrong,
    /// or whose file is not as large as its header says, would not start or not be read the same
    /// on the console, and is worth a look.
    fn notes(&self) -> Option<Notes> {
        let Header { kind, checksum, size, color, sgb } = self.header;
        let what = json!({
            "model": if self.gb.model().is_color() { "Game Boy Color" } else { "Game Boy" },
            "cartridge": format!("{kind:02X}"),
            "color": format!("{color:02X}"),
            "sgb": sgb,
            "battery": self.gb.battery_size(),
            "checksum": checksum,
            "size": size,
        });
        Some(Notes { look: !checksum || !size, what })
    }

    /// The Game Boy's Start is a button that games read, and pauses only those that make it.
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
    use gbemu_core::Model;

    #[test]
    fn the_list_of_games_is_as_it_should_be() {
        forge_sweep::games::check(LAB.games).unwrap();
    }

    #[test]
    fn each_button_is_its_own() {
        let press = |change: fn(&mut Buttons)| {
            let mut buttons = Buttons::default();
            change(&mut buttons);
            held(buttons)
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
        assert_eq!(all.map(u8::count_ones), [1; 7]);
        assert_eq!(all.into_iter().fold(0, |all, bit| all | bit).count_ones(), 7);
        assert_eq!(held(Buttons::default()), 0);
        assert_eq!(all[0], button::START);
    }

    /// A folder of this test's own.
    fn folder(test: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("gbemu-lab-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A game of our own, 32 KiB without a mapper: at $0100 it jumps to $0150, which counts in
    /// work RAM (`ld hl,$C000; loop: inc (hl); jr loop`). Its header's checksum is right, and
    /// `color` is its byte at $0143.
    fn counts(color: u8) -> Vec<u8> {
        let mut rom = vec![0; 0x8000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
        rom[0x143] = color;
        rom[0x150..0x156].copy_from_slice(&[0x21, 0x00, 0xC0, 0x34, 0x18, 0xFD]);
        rom[0x14D] = (0x134..=0x14C).fold(0u8, |x, at| x.wrapping_sub(rom[at]).wrapping_sub(1));
        rom
    }

    #[test]
    fn a_game_is_known_by_the_sha1_of_its_whole_file() {
        let folder = folder("known");
        let game = folder.join("made.gb");
        let rom = counts(0);
        std::fs::write(&game, &rom).unwrap();
        assert_eq!(identify(&game), Ok(files::game_id(&rom)));
        assert!(
            identify(&game).unwrap().bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        );
        assert!(matches!(start(&folder.join("none.gb")), Err(NotStarted::File)));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_game_for_the_color_runs_on_the_color_and_others_on_the_game_boy() {
        let folder = folder("model");
        for (color, model) in [(0x00, Model::DmgB), (0x80, Model::CgbE), (0xC0, Model::CgbE)] {
            let game = folder.join("made.gbc");
            std::fs::write(&game, counts(color)).unwrap();
            let console = start(&game).unwrap_or_else(|_| panic!("it does not start"));
            let notes = console.notes().unwrap();
            let name = if model.is_color() { "Game Boy Color" } else { "Game Boy" };
            assert_eq!(notes.what["model"], name);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_game_runs_and_goes_on_the_same_from_its_state() {
        let folder = folder("runs");
        let game = folder.join("made.gb");
        std::fs::write(&game, counts(0)).unwrap();
        let mut console = start(&game).unwrap_or_else(|_| panic!("it does not start"));
        assert!((59.0..60.0).contains(&console.rate()));
        console.run_frame(Buttons { start: true, ..Buttons::default() }).unwrap();
        let picture = console.picture();
        assert_eq!((picture.width, picture.height), (160, 144));
        assert_eq!(picture.rgb.len(), 160 * 144 * 3);
        let state = console.save_state();
        console.run_frame(Buttons::default()).unwrap();
        let after = console.save_state();
        assert!(after != state);
        console.load_state(&state).unwrap();
        assert!(console.save_state() == state);
        console.run_frame(Buttons::default()).unwrap();
        assert!(console.save_state() == after);
        assert!(console.load_state(&state[..4]).is_err());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_header_that_the_console_would_refuse_is_worth_a_look() {
        let rom = counts(0);
        let header = Header::of(&rom);
        assert!(header.checksum && header.size && !header.sgb);
        assert_eq!(header.kind, 0);
        let mut wrong = rom.clone();
        wrong[0x14D] ^= 1;
        assert!(!Header::of(&wrong).checksum);
        assert!(!Header::of(&rom[..0x4000]).size);
        let mut console = Console {
            gb: GameBoy::new(Model::DmgB, boot::for_model(Model::DmgB), 0).unwrap(),
            header,
        };
        console.gb.load_rom(&rom).unwrap();
        assert!(!console.notes().unwrap().look);
        console.header = Header::of(&wrong);
        let notes = console.notes().unwrap();
        assert!(notes.look);
        assert_eq!(notes.what["cartridge"], "00");
        assert_eq!(notes.what["checksum"], false);
    }

    #[test]
    fn a_game_of_our_own_does_the_same_each_time_and_from_its_state() {
        let folder = folder("steady");
        let game = folder.join("made.gb");
        std::fs::write(&game, counts(0)).unwrap();
        let start = || start(&game).map_err(|why| format!("{why:?}"));
        let found = forge_sweep::steady(&start, 4).unwrap();
        assert!(found.is_steady(), "{found}");
        let _ = std::fs::remove_dir_all(folder);
    }
}

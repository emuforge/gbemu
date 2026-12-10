//! gbemu's standalone mode. The app is forge's: this says what the Game Boy is, and joins its
//! core to it.
//!
//! It is a library so that Android, and a front end with several cores in it, can load it: the
//! desktop's `main` (`main.rs`) and Android's `android_main` both start forge-app with
//! [`EMULATOR`], and a front end takes the core as [`CORE`].
#![deny(unsafe_code)]

use forge_app::screen::Screen;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start, Values,
};
use gbemu_core::button as pad;
use gbemu_core::{
    CHOICES, ColorCorrection, DmgPalette, GameBoy, Model, NAMES, SCREEN_HEIGHT, SCREEN_WIDTH, boot,
};

const fn button(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// The Game Boy's buttons, where they are on a standard gamepad: A on the right of the face
/// buttons and B below it, as on the console.
static BUTTONS: [Button; 8] = [
    button("a", "east"),
    button("b", "south"),
    button("select", "select"),
    button("start", "start"),
    button("up", "up"),
    button("down", "down"),
    button("left", "left"),
    button("right", "right"),
];

/// What each of them is for the core, in the same order.
const BITS: [u8; 8] =
    [pad::A, pad::B, pad::SELECT, pad::START, pad::UP, pad::DOWN, pad::LEFT, pad::RIGHT];

/// The settings, by their place in [`SETTINGS`].
const MODEL: usize = 0;
const SHADES: usize = 1;
const COLOURS: usize = 2;
const MONOCHROME: usize = 3;

/// The choices for a game for the monochrome models on the Color: as its header gives them, or one
/// of the 12 that the console offers for buttons held at power on, by their colours.
static MONOCHROME_COLOURS: [&str; NAMES.len() + 1] = {
    let mut all = ["Auto, by the game"; NAMES.len() + 1];
    let mut at = 0;
    while at < NAMES.len() {
        all[at + 1] = NAMES[at];
        at += 1;
    }
    all
};

static SETTINGS: [Setting; 4] = [
    Setting {
        name: "model",
        label: "Model",
        // Auto: the Color for a game whose header says that it is made for the Color, and the
        // Game Boy for the others.
        values: Values::Choice(&["Auto", "Game Boy", "Game Boy Color"]),
        default: 0,
        at_reset: true,
        on_controls: false,
        excludes: "",
        per_game: false,
    },
    Setting {
        name: "shades",
        label: "Game Boy screen",
        values: Values::Choice(&["Olive green", "Greyscale", "Game Boy Pocket", "Game Boy Light"]),
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: false,
    },
    Setting {
        name: "colour_correction",
        label: "Color screen",
        values: Values::Choice(&[
            "Modern, balanced",
            "Modern, more contrast",
            "Modern, accurate",
            "As the game wrote it",
            "The console's curves",
            "Less contrast",
            "Low contrast",
        ]),
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: false,
    },
    Setting {
        name: "monochrome_colours",
        label: "Game Boy games on the Color",
        values: Values::Choice(&MONOCHROME_COLOURS),
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: false,
    },
];

fn shades(value: i32) -> DmgPalette {
    match value {
        1 => DmgPalette::Grey,
        2 => DmgPalette::Mgb,
        3 => DmgPalette::Gbl,
        _ => DmgPalette::Dmg,
    }
}

/// The colours of the Monochrome setting's value: `None` for those of the boot program.
fn monochrome_colours(value: i32) -> Option<&'static gbemu_core::Colours> {
    usize::try_from(value).ok()?.checked_sub(1).and_then(|at| CHOICES.get(at))
}

fn colour_correction(value: i32) -> ColorCorrection {
    match value {
        1 => ColorCorrection::ModernBoostContrast,
        2 => ColorCorrection::ModernAccurate,
        3 => ColorCorrection::Disabled,
        4 => ColorCorrection::CorrectCurves,
        5 => ColorCorrection::ReduceContrast,
        6 => ColorCorrection::LowContrast,
        _ => ColorCorrection::ModernBalanced,
    }
}

/// The model a game is played on, for the Model setting.
fn model_for(setting: i32, rom: &[u8]) -> Model {
    match setting {
        1 => Model::DmgB,
        2 => Model::CgbE,
        _ => auto_model(rom),
    }
}

/// The model that Auto plays a game on, which the lab chooses too: the Color for a game whose
/// header's byte at $0143 has bit 7, as one made for the Color has, and the Game Boy for the others.
pub fn auto_model(rom: &[u8]) -> Model {
    if rom.get(0x143).is_some_and(|flag| flag & 0x80 != 0) { Model::CgbE } else { Model::DmgB }
}

/// The sound's rate, in samples a second for each side.
const SOUND_RATE: u32 = 48_000;

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "gbemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["gb", "gbc", "sgb"],
    buttons: &BUTTONS,
    // A handheld: its picture is in the shape of its own screen at first, not 4:3.
    own_screen: true,
    settings: &SETTINGS,
    help: "\
Keys: arrows or W A S D, X (A), Z (B), Enter (Start), Backspace (Select)
Gamepad: D-pad or left stick, right face button (A), bottom face button (B), start, select",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

/// The core's buttons for the app's bits.
fn held_buttons(held: u32) -> u8 {
    BITS.iter()
        .enumerate()
        .fold(0, |all, (at, bit)| if held & 1 << at != 0 { all | bit } else { all })
}

struct Game {
    gb: GameBoy,
    /// The game's file, which its id is made from.
    data: Vec<u8>,
    /// The last frame's sound, left and right in turn.
    sound: Vec<i16>,
    /// The cartridge's battery RAM as it was last written, when it has any.
    battery: Option<Vec<u8>>,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let settings = start.settings();
        let model = model_for(settings[MODEL], game);
        let mut gb = GameBoy::new(model, boot::for_model(model), 0).map_err(|e| e.to_string())?;
        gb.load_rom(game).map_err(|e| e.to_string())?;
        gb.set_sample_rate(SOUND_RATE);
        gb.set_dmg_palette(shades(settings[SHADES]));
        gb.set_color_correction(colour_correction(settings[COLOURS]));
        gb.set_monochrome_colours(monochrome_colours(settings[MONOCHROME]));
        let battery = (gb.battery_size() > 0).then(|| gb.save_battery());
        Ok(Self { gb, data: game.to_vec(), sound: Vec::new(), battery })
    }
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        let model = if self.gb.model().is_color() { "Game Boy Color" } else { "Game Boy" };
        ("Model", model.into())
    }

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        self.gb.run_frame(held_buttons(input[0].buttons));
        self.sound.clear();
        self.sound.extend(self.gb.samples().flatten());
        if self.gb.battery_dirty() {
            self.gb.clear_battery_dirty();
            self.battery = Some(self.gb.save_battery());
        }
        Ok(())
    }

    /// The console has no reset button: this turns it off and on.
    fn reset(&mut self) -> bool {
        self.gb.reset();
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        // Each dot is written once, where the screen wants it: the core's pixels are RGBA with
        // red in the low byte.
        let into = screen.pixels(SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
        for (&pixel, out) in self.gb.frame().iter().zip(into.as_chunks_mut().0) {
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
        self.gb.frame_rate()
    }

    fn set(&mut self, setting: usize, value: i32) {
        match setting {
            SHADES => self.gb.set_dmg_palette(shades(value)),
            COLOURS => self.gb.set_color_correction(colour_correction(value)),
            MONOCHROME => self.gb.set_monochrome_colours(monochrome_colours(value)),
            _ => {}
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.gb.save_state()
    }

    /// A cartridge with a rumble motor rumbles the gamepad.
    fn rumbles(&self) -> bool {
        self.gb.has_rumble()
    }

    fn set_rumble(&mut self, on: bool) {
        self.gb.set_rumble(on);
    }

    fn rumble(&self, _player: usize) -> f32 {
        self.gb.rumble()
    }

    /// The cartridge's battery RAM is the state's from now on, and is what the app keeps (it
    /// copied the one from before first).
    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.gb.load_state(state)?;
        self.gb.clear_battery_dirty();
        self.battery = (self.gb.battery_size() > 0).then(|| self.gb.save_battery());
        Ok(())
    }

    fn battery(&self) -> Option<&[u8]> {
        self.battery.as_deref()
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        if self.gb.battery_size() == 0 {
            return false;
        }
        self.gb.load_battery(kept);
        self.battery = Some(self.gb.save_battery());
        true
    }
}

/// The core as a front end takes it: a game is a file that is read whole.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Files };

/// What the desktop knows the app by: its id, its icon and its desktop entry (forge-app's
/// `desktop`). A front end can show the icon too.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "gbemu",
    icon: Some(include_bytes!("../../../packaging/linux/gbemu.png")),
    entry: Some(include_str!("../../../packaging/linux/gbemu.desktop")),
};

/// Does all that the desktop app does.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main(&EMULATOR)
}

/// Where Android starts the app (forge-app's NativeActivity). A front end with several cores in
/// one library has its own, and turns this one off (the `activity` feature).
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
        let all = (0..BUTTONS.len()).fold(0u8, |all, at| {
            let bit = held_buttons(1 << at);
            assert!(bit.is_power_of_two() && all & bit == 0, "{}", BUTTONS[at].name);
            all | bit
        });
        assert_eq!(all, 0xFF);
    }

    /// A cartridge with RAM and a battery, whose program counts in the first byte of its RAM.
    fn counting_cartridge() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp $0150
        rom[0x147] = 0x03; // MBC1, RAM and a battery
        rom[0x149] = 2; // 8 KiB
        rom[0x150..0x15C].copy_from_slice(&[
            0x3E, 0x0A, 0xEA, 0x00, 0x00, // ld a,$0A; ld ($0000),a: RAM on
            0x3C, 0xEA, 0x00, 0xA0, // inc a; ld ($A000),a
            0xC3, 0x55, 0x01, // jp $0155
        ]);
        rom
    }

    #[test]
    fn a_loaded_state_s_battery_ram_is_what_the_app_keeps() {
        let start = Start::for_tests(&[0; SETTINGS.len()]);
        let mut game = Game::load(&counting_cartridge(), &start).unwrap();
        let input = [Input::default(); PLAYERS];
        for _ in 0..60 {
            game.step(&input).unwrap();
        }
        let state = game.save_state();
        let then = game.gb.save_battery();
        for _ in 0..10 {
            game.step(&input).unwrap();
        }
        assert_ne!(game.battery(), Some(&then[..]));
        game.load_state(&state).unwrap();
        assert_eq!(game.battery(), Some(&then[..]));
        assert!(game.load_state(b"no state").is_err());
        assert_eq!(game.battery(), Some(&then[..]));
    }

    #[test]
    fn the_colours_of_monochrome_games_are_auto_then_each_choice_by_its_name() {
        assert_eq!(MONOCHROME_COLOURS.len(), 13);
        assert!(monochrome_colours(0).is_none());
        for (at, name) in MONOCHROME_COLOURS.iter().enumerate().skip(1) {
            assert_eq!(monochrome_colours(at as i32).map(|c| c.name), Some(*name));
        }
        assert!(monochrome_colours(13).is_none());
    }

    #[test]
    fn auto_plays_a_game_for_the_color_on_the_color() {
        let mut header = vec![0; 0x150];
        assert_eq!(model_for(0, &header), Model::DmgB);
        header[0x143] = 0x80;
        assert_eq!(model_for(0, &header), Model::CgbE);
        assert_eq!(model_for(1, &header), Model::DmgB);
    }
}

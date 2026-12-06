//! The colours in which the Game Boy Color shows a game made for the monochrome models.
//!
//! Such a game runs in the Color's compatibility mode, where its shades (BGP, OBP0 and OBP1) pick
//! colours out of the Color's palette memory: the background's palette 0 and the objects'
//! palettes 0 and 1. The boot program writes those before it hands over, and after that the game
//! cannot change them. The player can choose other colours, as on the console by buttons held at
//! power on: this keeps what the boot program left, and writes the choice in its place, at the
//! hand-off or at any time after it (`docs/hw/boot.md`). Not in SameBoy.

use crate::gb::Gb;

/// Palette memory as the boot program leaves it: the background's 64 bytes, then the objects'.
pub(crate) type PaletteMemory = ([u8; 0x40], [u8; 0x40]);

/// The colours of a choice: the background's palette 0, and the objects' palettes 0 and 1.
pub(crate) type Choice = [[u16; 4]; 3];

impl Gb {
    /// At the hand-off: keeps the palettes that the boot program left, when the game runs in the
    /// compatibility mode, and puts the player's choice in their place.
    pub(crate) fn keep_compatibility_palettes(&mut self) {
        self.compatibility_palettes = (self.is_cgb() && !self.cgb_mode)
            .then_some((self.background_palettes_data, self.object_palettes_data));
        self.show_compatibility_palettes();
    }

    /// The player's choice of colours for a game for the monochrome models, or `None` for the
    /// boot program's. It is seen at once when such a game runs, and from the hand-off otherwise.
    pub(crate) fn set_compatibility_choice(&mut self, choice: Option<Choice>) {
        self.compatibility_choice = choice;
        self.show_compatibility_palettes();
    }

    /// Writes the boot program's palettes, with the player's choice in their place, while a game
    /// for the monochrome models runs after the hand-off.
    pub(crate) fn show_compatibility_palettes(&mut self) {
        let Some((mut background, mut objects)) = self.compatibility_palettes else { return };
        if !self.boot_rom_finished || self.cgb_mode {
            return;
        }
        if let Some([bg, obj0, obj1]) = self.compatibility_choice {
            let colours = [bg, obj0, obj1].map(|palette| palette.map(u16::to_le_bytes));
            background[..8].copy_from_slice(colours[0].as_flattened());
            objects[..8].copy_from_slice(colours[1].as_flattened());
            objects[8..16].copy_from_slice(colours[2].as_flattened());
        }
        self.background_palettes_data = background;
        self.object_palettes_data = objects;
        for index in 0..32 {
            self.palette_changed(true, index * 2);
            self.palette_changed(false, index * 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{CHOICES, GameBoy, Model, boot};

    /// A game for the monochrome models, whose licensee is not Nintendo's, on the Color.
    fn color() -> GameBoy {
        let mut gb = GameBoy::new(Model::CgbE, &boot::CGB, 0).unwrap();
        gb.load_rom(&[0; 0x8000]).unwrap();
        gb
    }

    fn to_hand_off(gb: &mut GameBoy) {
        while gb.boot_rom_mapped() {
            gb.step(0);
        }
    }

    fn colours(bytes: &[u8]) -> Vec<u16> {
        bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    }

    #[test]
    fn a_choice_is_seen_at_once_and_auto_brings_back_the_boot_programs_colours() {
        let mut gb = color();
        to_hand_off(&mut gb);
        let auto = gb.snapshot();
        let grey = &CHOICES[5];
        assert_eq!(grey.name, "Grey");
        gb.set_monochrome_colours(Some(grey));
        let chosen = gb.snapshot();
        assert_eq!(colours(&chosen.background_palettes[..8]), grey.background);
        assert_eq!(colours(&chosen.object_palettes[..8]), grey.objects[0]);
        assert_eq!(colours(&chosen.object_palettes[8..16]), grey.objects[1]);
        assert_eq!(chosen.background_palettes[8..], auto.background_palettes[8..]);
        assert_eq!(chosen.object_palettes[16..], auto.object_palettes[16..]);
        gb.set_monochrome_colours(None);
        assert_eq!(gb.snapshot().background_palettes, auto.background_palettes);
        assert_eq!(gb.snapshot().object_palettes, auto.object_palettes);
    }

    #[test]
    fn a_console_that_loads_a_state_goes_back_to_the_boot_programs_colours_at_auto() {
        let mut gb = color();
        to_hand_off(&mut gb);
        let auto = gb.snapshot();
        gb.set_monochrome_colours(Some(&CHOICES[5]));
        let state = gb.save_state();
        // A console turned on with the same game, which has not run its boot program
        let mut other = color();
        other.load_state(&state).unwrap();
        other.set_monochrome_colours(None);
        assert_eq!(other.snapshot().background_palettes, auto.background_palettes);
        assert_eq!(other.snapshot().object_palettes, auto.object_palettes);
    }

    #[test]
    fn a_loaded_state_shows_the_choice_of_now_and_not_the_one_it_was_saved_with() {
        let mut gb = color();
        to_hand_off(&mut gb);
        gb.set_monochrome_colours(Some(&CHOICES[5]));
        let state = gb.save_state();
        let mut other = color();
        other.set_monochrome_colours(Some(&CHOICES[0]));
        other.load_state(&state).unwrap();
        assert_eq!(colours(&other.snapshot().background_palettes[..8]), CHOICES[0].background);
    }

    #[test]
    fn a_choice_made_before_the_hand_off_is_there_from_it() {
        let mut gb = color();
        gb.set_monochrome_colours(Some(&CHOICES[0]));
        to_hand_off(&mut gb);
        assert_eq!(colours(&gb.snapshot().background_palettes[..8]), CHOICES[0].background);
    }

    #[test]
    fn a_game_for_the_color_keeps_its_own_palettes() {
        let mut rom = vec![0; 0x8000];
        rom[0x143] = 0x80;
        let mut gb = GameBoy::new(Model::CgbE, &boot::CGB, 0).unwrap();
        gb.load_rom(&rom).unwrap();
        to_hand_off(&mut gb);
        let before = gb.snapshot();
        gb.set_monochrome_colours(Some(&CHOICES[5]));
        assert_eq!(gb.snapshot().background_palettes, before.background_palettes);
    }
}

//! gbemu's own boot programs, which the console runs before the game, in place of
//! Nintendo's boot ROMs (docs/hw/boot.md). They are assembled from `boot/*.asm` by
//! `tools/boot.sh`; the images are committed, so that building gbemu needs no
//! assembler.

use crate::Model;

/// The boot program of the monochrome models, 256 bytes at `$0000`.
pub static DMG: [u8; 0x100] = *include_bytes!("boot/dmg.bin");

/// The boot program of the Color, 2,304 bytes: `$0000-$00FF` and `$0200-$08FF`.
pub static CGB: [u8; 0x900] = *include_bytes!("boot/cgb.bin");

/// gbemu's boot program for a model.
pub fn for_model(model: Model) -> &'static [u8] {
    if model.is_color() { &CGB } else { &DMG }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_model_gets_a_boot_program_of_its_size() {
        for model in [Model::DmgB, Model::Mgb, Model::CgbE, Model::AgbA] {
            assert_eq!(for_model(model).len(), model.boot_rom_size());
        }
    }

    #[test]
    fn both_programs_hand_over_from_00fe() {
        // `ldh [$FF50], a` is the last instruction before the game's at $0100.
        assert_eq!(DMG[0xFE..0x100], [0xE0, 0x50]);
        assert_eq!(CGB[0xFE..0x100], [0xE0, 0x50]);
    }
}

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

    /// A cartridge with this title, licensee and checksum byte, run to the hand-off.
    fn handoff(model: Model, title: &[u8], licensee: u8, checksum: u8) -> crate::Snapshot {
        let mut rom = vec![0; 0x8000];
        rom[0x134..0x134 + title.len()].copy_from_slice(title);
        rom[0x14B] = licensee;
        rom[0x14D] = checksum;
        let mut gb = crate::GameBoy::new(model, for_model(model), 0).unwrap();
        gb.load_rom(&rom).unwrap();
        while gb.boot_rom_mapped() {
            gb.step(0);
        }
        gb.snapshot()
    }

    fn colours(bytes: &[u8]) -> Vec<u16> {
        bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    }

    #[test]
    fn the_color_gives_a_monochrome_game_of_another_licensee_the_colours_of_every_such_game() {
        // As the Color's own boot ROM does in each of the 1,570 such games watched (docs/hw/boot.md).
        let s = handoff(Model::CgbE, b"ANY GAME", 0x08, 0);
        assert_eq!(colours(&s.background_palettes[..8]), [0x7FFF, 0x1BEF, 0x6180, 0x0000]);
        assert!(colours(&s.background_palettes[8..]).iter().all(|&c| c == 0x7FFF));
        assert_eq!(colours(&s.object_palettes[..8]), [0x7FFF, 0x421F, 0x1CF2, 0x0000]);
        assert_eq!(colours(&s.object_palettes[8..16]), [0x7FFF, 0x421F, 0x1CF2, 0x0000]);
    }

    #[test]
    fn the_color_gives_nintendos_games_colours_by_the_title_and_its_fourth_byte() {
        // Tetris, and two titles of one sum ($18) that the fourth byte tells apart, as watched.
        let s = handoff(Model::CgbE, b"TETRIS", 0x01, 0);
        assert_eq!(colours(&s.background_palettes[..8]), [0x7FFF, 0x03FF, 0x001F, 0x0000]);
        assert_eq!(s.registers[2], 0xDB, "B is the title's sum");
        let s = handoff(Model::CgbE, b"DONKEYKONGLAND", 0x01, 0);
        assert_eq!(colours(&s.background_palettes[..8]), [0x7FFF, 0x6E31, 0x454A, 0x0000]);
        assert_eq!(
            colours(&s.object_palettes[..16]),
            [0x231F, 0x035F, 0x00F2, 0x0009, 0x7FFF, 0x7EEB, 0x001F, 0x7C00]
        );
        let s = handoff(Model::CgbE, b"WARIO BLAST", 0x01, 0);
        assert_eq!(colours(&s.background_palettes[..8]), [0x7FFF, 0x1BEF, 0x6180, 0x0000]);
    }

    #[test]
    fn the_color_leaves_wave_memory_00_and_ff_in_turn_and_object_memory_0() {
        let s = handoff(Model::CgbE, b"ANY GAME", 0x08, 0);
        assert_eq!(s.io_kept[0x30..0x40], [0x00, 0xFF].repeat(8));
        assert_eq!(s.oam, [0; 0xA0]);
    }

    #[test]
    fn the_game_boy_sets_h_only_when_the_checksums_low_four_bits_are_not_0() {
        assert_eq!(handoff(Model::DmgB, b"A", 0, 0x00).registers[1], 0x80);
        assert_eq!(handoff(Model::DmgB, b"A", 0, 0x20).registers[1], 0x90);
        assert_eq!(handoff(Model::DmgB, b"A", 0, 0x2A).registers[1], 0xB0);
    }

    #[test]
    fn both_programs_hand_over_from_00fe() {
        // `ldh [$FF50], a` is the last instruction before the game's at $0100.
        assert_eq!(DMG[0xFE..0x100], [0xE0, 0x50]);
        assert_eq!(CGB[0xFE..0x100], [0xE0, 0x50]);
    }
}

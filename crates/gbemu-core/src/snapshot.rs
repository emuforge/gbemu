//! What the console is at a moment, for developer tools: those that compare the state in which
//! two boot programs hand over to the game (`docs/hw/boot.md`). Reading it changes nothing.

use crate::gb::Gb;

/// What the console is at a moment: the CPU's registers, the I/O registers, the memories, and the
/// counters inside the chips that the CPU sees only in part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// A, F, B, C, D, E, H and L.
    pub registers: [u8; 8],
    /// The stack pointer.
    pub sp: u16,
    /// The program counter.
    pub pc: u16,
    /// Whether interrupts are enabled (IME).
    pub ime: bool,
    /// IE, at `$FFFF`.
    pub ie: u8,
    /// `$FF00-$FF7F` as the CPU reads them now.
    pub io: [u8; 0x80],
    /// `$FF00-$FF7F` as the console keeps them, where that is not what the CPU reads.
    pub io_kept: [u8; 0x80],
    /// Whether the Color runs in its own mode, and not in the one for monochrome games.
    pub cgb_mode: bool,
    /// Whether the Color runs at double speed.
    pub double_speed: bool,
    /// The Color's palette memory for the background, 8 palettes of 4 colours, little-endian
    /// RGB555.
    pub background_palettes: [u8; 0x40],
    /// The same for objects.
    pub object_palettes: [u8; 0x40],
    /// Video memory, bank 0 then (on the Color) bank 1.
    pub vram: Vec<u8>,
    /// Object memory, `$FE00-$FE9F`.
    pub oam: [u8; 0xA0],
    /// Work memory, bank 0 then the others (on the Color, 8 banks of 4 KiB).
    pub wram: Vec<u8>,
    /// High memory, `$FF80-$FFFE`.
    pub hram: [u8; 0x7F],
    /// The divider's 16-bit counter: DIV is its high byte.
    pub div_counter: u16,
    /// The line that the screen is on (LY as the screen counts it).
    pub line: u8,
    /// Where the screen is in its line, in its cycles.
    pub line_cycles: u16,
    /// The state of the screen's state machine (SameBoy's).
    pub display_state: i32,
    /// The cycles that the screen's state machine has yet to wait in its state (SameBoy's).
    pub display_cycles: i32,
    /// The sound's frame sequencer: its step, counted by the divider.
    pub sound_sequencer: u8,
    /// Which of the four sound channels play.
    pub sound_active: [bool; 4],
    /// The volume of the two square channels, 0 to 15, as their envelopes have left it.
    pub square_volume: [u8; 2],
    /// The time since power on, in units of 1/8,388,608 s: two to a cycle of the CPU at its
    /// normal speed.
    pub clock: u64,
}

impl Snapshot {
    pub(crate) fn of(gb: &Gb) -> Snapshot {
        let mut copy = gb.clone();
        let mut io = [0; 0x80];
        for (at, value) in io.iter_mut().enumerate() {
            *value = copy.safe_read_memory(0xFF00 + at as u16);
        }
        let mut registers = [0; 8];
        for (at, word) in [gb.af(), gb.bc(), gb.de(), gb.hl()].into_iter().enumerate() {
            registers[at * 2] = (word >> 8) as u8;
            registers[at * 2 + 1] = word as u8;
        }
        Snapshot {
            registers,
            sp: gb.sp(),
            pc: gb.pc(),
            ime: gb.ime,
            ie: gb.interrupt_enable,
            io,
            io_kept: gb.io_registers,
            cgb_mode: gb.cgb_mode,
            double_speed: gb.cgb_double_speed,
            background_palettes: gb.background_palettes_data,
            object_palettes: gb.object_palettes_data,
            vram: gb.vram[..gb.vram_size as usize].to_vec(),
            oam: gb.oam,
            wram: gb.ram[..gb.ram_size as usize].to_vec(),
            hram: gb.hram,
            div_counter: gb.div_counter,
            // From the copy, whose screen has caught up with the CPU in the reads above.
            line: copy.current_line,
            line_cycles: copy.cycles_for_line,
            display_state: copy.display_state,
            display_cycles: copy.display_cycles,
            sound_sequencer: gb.apu.div_divider,
            sound_active: gb.apu.is_active,
            square_volume: gb.apu.square_channels.each_ref().map(|channel| channel.current_volume),
            clock: gb.step_clock,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GameBoy, Model, boot};

    #[test]
    fn a_snapshot_reads_the_registers_as_the_cpu_does_and_changes_nothing() {
        let mut gb = GameBoy::new(Model::CgbE, &boot::CGB, 0).unwrap();
        gb.load_rom(&[0; 0x8000]).unwrap();
        while gb.boot_rom_mapped() {
            gb.step(0);
        }
        let hash = gb.state_hash();
        let snapshot = gb.snapshot();
        assert_eq!(gb.state_hash(), hash);
        assert_eq!(snapshot.pc, 0x100);
        // KEY0 of a game for the monochrome models, and IF with VBlank's flag (docs/hw/boot.md).
        assert_eq!(snapshot.io_kept[0x4C], 0x04);
        assert_eq!(snapshot.io[0x0F], 0xE1);
        assert_eq!(snapshot.io[0x50], 0xFF);
    }
}

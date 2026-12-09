//! The console's state, and the parts of SameBoy's `gb.c` that run it: power on,
//! reset, loading a game and a boot ROM, battery saves and the main loop.
//!
//! Ported from SameBoy's `Core/gb.h` and `Core/gb.c` (MIT). Read
//! `crates/gbemu-core/PORTING.md` before changing anything here; it holds the
//! conventions every module of the port follows. The two that matter most:
//!
//! - **Fields.** [`Gb`] has every field of SameBoy's `GB_gameboy_t` that the
//!   ported parts use, under the same names, in the same `GB_SECTION`s and order.
//!   A field is added inside the `gb_struct!` invocation below with the value that
//!   SameBoy's `memset(gb, 0, ...)` gives it, so that `clear_section` and
//!   `zeroed` stay right.
//! - **State machines.** `GB_STATE_MACHINE`, `GB_STATE`, `GB_SLEEP`,
//!   `GB_BATCHPOINT` and `GB_BATCHED_CYCLES` (SameBoy's `timing.h`; used by
//!   `display_run` and `timers_run`) are coroutines built from `switch` and
//!   `goto`. In Rust each such function is one `loop { match label { .. } }`
//!   over a local `label: u16`, which starts from `<unit>_state`. Every C label
//!   N is the arm `N`, holding the code from that label to the next one. Loops
//!   and `if`s that contain a label are taken apart into arms of their own,
//!   numbered from 100 up, that exist only in Rust. `GB_SLEEP` is
//!   [`gb_sleep!`](crate::timing::gb_sleep) and `GB_BATCHPOINT` is
//!   [`gb_batchpoint!`](crate::timing::gb_batchpoint): they subtract the
//!   cycles, store the C label in `<unit>_state` and return when the unit runs
//!   out of cycles, and otherwise go on with `label = N; continue`. Only C labels
//!   are ever stored, so `<unit>_state` means what it means in SameBoy. Values
//!   that C code keeps in locals across a `GB_SLEEP` are declared before the
//!   loop. PORTING.md has a worked example.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/gb.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use core::fmt;

use crate::apu::{Apu, ApuOutput};
use crate::display::{
    ColorCorrectionMode, Fifo, LINES, OBJECT_PRIORITY_INDEX, OBJECT_PRIORITY_X, Palette,
    VblankType, WIDTH,
};
use crate::joypad::{FauxAnalog, KEY_MAX};
use crate::mbc::{
    CART_DEFS, Cartridge, Huc1, Huc3, Mbc1, Mbc1Wiring, Mbc2, Mbc3, Mbc5, Mbc7, MbcType, Mmm01,
    Tpp1,
};
use crate::model::Model;
use crate::rumble::RumbleMode;

// Registers (gb.h)

/// `GB_REGISTER_AF`, an index into [`Gb::registers`].
pub(crate) const REGISTER_AF: usize = 0;
/// `GB_REGISTER_BC`.
pub(crate) const REGISTER_BC: usize = 1;
/// `GB_REGISTER_DE`.
pub(crate) const REGISTER_DE: usize = 2;
/// `GB_REGISTER_HL`.
pub(crate) const REGISTER_HL: usize = 3;
/// `GB_REGISTER_SP`.
pub(crate) const REGISTER_SP: usize = 4;
/// `GB_REGISTER_PC`.
pub(crate) const REGISTER_PC: usize = 5;
/// `GB_REGISTERS_16_BIT`, the number of 16-bit registers.
pub(crate) const REGISTERS_16_BIT: usize = 6;

// Flags in F

/// `GB_CARRY_FLAG`.
pub(crate) const CARRY_FLAG: u8 = 0x10;
/// `GB_HALF_CARRY_FLAG`.
pub(crate) const HALF_CARRY_FLAG: u8 = 0x20;
/// `GB_SUBTRACT_FLAG`.
pub(crate) const SUBTRACT_FLAG: u8 = 0x40;
/// `GB_ZERO_FLAG`.
pub(crate) const ZERO_FLAG: u8 = 0x80;

// LCDC bits

/// `GB_LCDC_BG_EN`.
pub(crate) const LCDC_BG_EN: u8 = 1;
/// `GB_LCDC_OBJ_EN`.
pub(crate) const LCDC_OBJ_EN: u8 = 2;
/// `GB_LCDC_OBJ_SIZE`.
pub(crate) const LCDC_OBJ_SIZE: u8 = 4;
/// `GB_LCDC_BG_MAP`.
pub(crate) const LCDC_BG_MAP: u8 = 8;
/// `GB_LCDC_TILE_SEL`.
pub(crate) const LCDC_TILE_SEL: u8 = 0x10;
/// `GB_LCDC_WIN_ENABLE`.
pub(crate) const LCDC_WIN_ENABLE: u8 = 0x20;
/// `GB_LCDC_WIN_MAP`.
pub(crate) const LCDC_WIN_MAP: u8 = 0x40;
/// `GB_LCDC_ENABLE`.
pub(crate) const LCDC_ENABLE: u8 = 0x80;

// I/O registers: indexes into `io_registers`, and the low byte of 0xFF00 + n.

/// Joypad (R/W).
pub(crate) const IO_JOYP: u8 = 0x00;
/// Serial transfer data (R/W).
pub(crate) const IO_SB: u8 = 0x01;
/// Serial transfer control (R/W).
pub(crate) const IO_SC: u8 = 0x02;
/// Divider register (R/W).
pub(crate) const IO_DIV: u8 = 0x04;
/// Timer counter (R/W).
pub(crate) const IO_TIMA: u8 = 0x05;
/// Timer modulo (R/W).
pub(crate) const IO_TMA: u8 = 0x06;
/// Timer control (R/W).
pub(crate) const IO_TAC: u8 = 0x07;
/// Interrupt flag (R/W).
pub(crate) const IO_IF: u8 = 0x0F;
/// Channel 1 sweep (R/W).
pub(crate) const IO_NR10: u8 = 0x10;
/// Channel 1 length and duty (R/W).
pub(crate) const IO_NR11: u8 = 0x11;
/// Channel 1 envelope (R/W).
pub(crate) const IO_NR12: u8 = 0x12;
/// Channel 1 frequency, low (W).
pub(crate) const IO_NR13: u8 = 0x13;
/// Channel 1 frequency, high (R/W).
pub(crate) const IO_NR14: u8 = 0x14;
/// Channel 2 length and duty (R/W).
pub(crate) const IO_NR21: u8 = 0x16;
/// Channel 2 envelope (R/W).
pub(crate) const IO_NR22: u8 = 0x17;
/// Channel 2 frequency, low (W).
pub(crate) const IO_NR23: u8 = 0x18;
/// Channel 2 frequency, high (R/W).
pub(crate) const IO_NR24: u8 = 0x19;
/// Channel 3 on/off (R/W).
pub(crate) const IO_NR30: u8 = 0x1A;
/// Channel 3 length.
pub(crate) const IO_NR31: u8 = 0x1B;
/// Channel 3 output level (R/W).
pub(crate) const IO_NR32: u8 = 0x1C;
/// Channel 3 frequency, low (W).
pub(crate) const IO_NR33: u8 = 0x1D;
/// Channel 3 frequency, high (R/W).
pub(crate) const IO_NR34: u8 = 0x1E;
/// Channel 4 length (R/W).
pub(crate) const IO_NR41: u8 = 0x20;
/// Channel 4 envelope (R/W).
pub(crate) const IO_NR42: u8 = 0x21;
/// Channel 4 polynomial counter (R/W).
pub(crate) const IO_NR43: u8 = 0x22;
/// Channel 4 counter and trigger (R/W).
pub(crate) const IO_NR44: u8 = 0x23;
/// Master volume and VIN (R/W).
pub(crate) const IO_NR50: u8 = 0x24;
/// Panning (R/W).
pub(crate) const IO_NR51: u8 = 0x25;
/// Sound on/off.
pub(crate) const IO_NR52: u8 = 0x26;
/// Wave pattern RAM, first byte.
pub(crate) const IO_WAV_START: u8 = 0x30;
/// Wave pattern RAM, last byte.
pub(crate) const IO_WAV_END: u8 = 0x3F;
/// LCD control (R/W).
pub(crate) const IO_LCDC: u8 = 0x40;
/// LCD status (R/W).
pub(crate) const IO_STAT: u8 = 0x41;
/// Scroll Y (R/W).
pub(crate) const IO_SCY: u8 = 0x42;
/// Scroll X (R/W).
pub(crate) const IO_SCX: u8 = 0x43;
/// LCD Y coordinate (R).
pub(crate) const IO_LY: u8 = 0x44;
/// LY compare (R/W).
pub(crate) const IO_LYC: u8 = 0x45;
/// OAM DMA source and start (W).
pub(crate) const IO_DMA: u8 = 0x46;
/// Background palette (R/W), non-CGB mode only.
pub(crate) const IO_BGP: u8 = 0x47;
/// Object palette 0 (R/W), non-CGB mode only.
pub(crate) const IO_OBP0: u8 = 0x48;
/// Object palette 1 (R/W), non-CGB mode only.
pub(crate) const IO_OBP1: u8 = 0x49;
/// Window Y (R/W).
pub(crate) const IO_WY: u8 = 0x4A;
/// Window X minus 7 (R/W).
pub(crate) const IO_WX: u8 = 0x4B;
/// Controls DMG mode and PGB mode.
pub(crate) const IO_KEY0: u8 = 0x4C;
/// CGB mode only: prepare speed switch.
pub(crate) const IO_KEY1: u8 = 0x4D;
/// CGB mode only: VRAM bank.
pub(crate) const IO_VBK: u8 = 0x4F;
/// Write to unmap the boot ROM.
pub(crate) const IO_BANK: u8 = 0x50;
/// CGB mode only: HDMA source, high.
pub(crate) const IO_HDMA1: u8 = 0x51;
/// CGB mode only: HDMA source, low.
pub(crate) const IO_HDMA2: u8 = 0x52;
/// CGB mode only: HDMA destination, high.
pub(crate) const IO_HDMA3: u8 = 0x53;
/// CGB mode only: HDMA destination, low.
pub(crate) const IO_HDMA4: u8 = 0x54;
/// CGB mode only: HDMA length, mode and start.
pub(crate) const IO_HDMA5: u8 = 0x55;
/// CGB mode only: infrared port.
pub(crate) const IO_RP: u8 = 0x56;
/// CGB mode only: background palette index.
pub(crate) const IO_BGPI: u8 = 0x68;
/// CGB mode only: background palette data.
pub(crate) const IO_BGPD: u8 = 0x69;
/// CGB mode only: object palette index.
pub(crate) const IO_OBPI: u8 = 0x6A;
/// CGB mode only: object palette data.
pub(crate) const IO_OBPD: u8 = 0x6B;
/// Object priority (X based or index based).
pub(crate) const IO_OPRI: u8 = 0x6C;
/// CGB mode only: WRAM bank.
pub(crate) const IO_SVBK: u8 = 0x70;
/// Palette selection mode: the PSW and its key combination.
pub(crate) const IO_PSM: u8 = 0x71;
/// X of the palette switching window.
pub(crate) const IO_PSWX: u8 = 0x72;
/// Y of the palette switching window.
pub(crate) const IO_PSWY: u8 = 0x73;
/// Key combination that opens the palette switching window.
pub(crate) const IO_PSW: u8 = 0x74;
/// Bits 0-2 control PHI, A15 and not-CS; bits 4-6 their directions.
pub(crate) const IO_PGB: u8 = 0x75;
/// Channels 1 and 2 amplitudes.
pub(crate) const IO_PCM12: u8 = 0x76;
/// Channels 3 and 4 amplitudes.
pub(crate) const IO_PCM34: u8 = 0x77;

// Timing constants (gb.h, GB_INTERNAL)

/// `LCDC_PERIOD`: one frame, in 4 MiHz cycles.
pub(crate) const LCDC_PERIOD: u32 = 70224;
/// `CPU_FREQUENCY`.
pub(crate) const CPU_FREQUENCY: u32 = 0x40_0000;
/// `DIV_CYCLES`.
pub(crate) const DIV_CYCLES: u32 = 0x100;

/// `GB_log_attributes_t`: a set of the `LOG_*` bits.
pub(crate) type LogAttributes = u8;
/// `GB_LOG_BOLD`.
pub(crate) const LOG_BOLD: LogAttributes = 1;
/// `GB_LOG_DASHED_UNDERLINE`.
pub(crate) const LOG_DASHED_UNDERLINE: LogAttributes = 2;
/// `GB_LOG_UNDERLINE`.
pub(crate) const LOG_UNDERLINE: LogAttributes = 4;
/// `GB_LOG_UNDERLINE_MASK`.
pub(crate) const LOG_UNDERLINE_MASK: LogAttributes = LOG_DASHED_UNDERLINE | LOG_UNDERLINE;
/// `GB_LOG_ERROR`.
pub(crate) const LOG_ERROR: LogAttributes = 8;
/// `GB_LOG_WARNING`.
pub(crate) const LOG_WARNING: LogAttributes = 0x10;

/// The most log messages that are kept until the front end takes them.
pub(crate) const LOG_MESSAGES_MAX: usize = 256;

/// One message that SameBoy would have passed to its log callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogMessage {
    /// The `LOG_*` bits.
    pub(crate) attributes: LogAttributes,
    /// The text, as SameBoy formats it.
    pub(crate) text: String,
}

/// `GB_boot_rom_t` without the Super Game Boy kinds: which boot ROM a model needs.
/// It replaces SameBoy's boot ROM load callback: `request_boot_rom` stores it in
/// [`Gb::boot_rom_type`] for the core's user, who gives the image with
/// `load_boot_rom_from_buffer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BootRomType {
    /// `GB_BOOT_ROM_DMG_0`.
    #[default]
    Dmg0,
    /// `GB_BOOT_ROM_DMG`.
    Dmg,
    /// `GB_BOOT_ROM_MGB`.
    Mgb,
    /// `GB_BOOT_ROM_CGB_0`.
    Cgb0,
    /// `GB_BOOT_ROM_CGB`.
    Cgb,
    /// `GB_BOOT_ROM_CGB_E`.
    CgbE,
    /// `GB_BOOT_ROM_AGB_0`.
    Agb0,
    /// `GB_BOOT_ROM_AGB`.
    Agb,
}

/// `GB_direct_access_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirectAccess {
    /// `GB_DIRECT_ACCESS_ROM`.
    Rom,
    /// `GB_DIRECT_ACCESS_RAM`.
    Ram,
    /// `GB_DIRECT_ACCESS_CART_RAM`.
    CartRam,
    /// `GB_DIRECT_ACCESS_VRAM`.
    Vram,
    /// `GB_DIRECT_ACCESS_HRAM`.
    Hram,
    /// `GB_DIRECT_ACCESS_IO`.
    Io,
    /// `GB_DIRECT_ACCESS_BOOTROM`.
    BootRom,
    /// `GB_DIRECT_ACCESS_OAM`.
    Oam,
    /// `GB_DIRECT_ACCESS_BGP`.
    Bgp,
    /// `GB_DIRECT_ACCESS_OBP`.
    Obp,
    /// `GB_DIRECT_ACCESS_IE`.
    Ie,
    /// `GB_DIRECT_ACCESS_ROM0`.
    Rom0,
}

// GB_rtc_time_t: a union of `data[5]`, the MBC3 view and the TPP1 view.

/// `seconds`, an index into [`RtcTime::data`].
pub(crate) const RTC_SECONDS: usize = 0;
/// `minutes`.
pub(crate) const RTC_MINUTES: usize = 1;
/// `hours` (MBC3); `hours:5` and `weekday:3` (TPP1).
pub(crate) const RTC_HOURS: usize = 2;
/// `days` (MBC3); `weeks` (TPP1).
pub(crate) const RTC_DAYS: usize = 3;
/// `high` (MBC3).
pub(crate) const RTC_HIGH: usize = 4;

/// `GB_rtc_time_t`. SameBoy reaches it as `data[i]` and by name, so it is kept
/// as the bytes, with the `RTC_*` indexes for the names. In the TPP1 view, byte
/// `RTC_HOURS` holds `hours` in bits 0-4 and `weekday` in bits 5-7 (GCC's bit
/// field order on the little-endian machines SameBoy's state is laid out for),
/// and byte `RTC_DAYS` is `weeks`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RtcTime {
    /// The five bytes of the union.
    pub(crate) data: [u8; 5],
}

impl RtcTime {
    /// `tpp1.hours` (5 bits).
    pub(crate) const fn tpp1_hours(&self) -> u8 {
        self.data[RTC_HOURS] & 0x1F
    }

    /// Sets `tpp1.hours`, truncated to its 5 bits as the C bit field is.
    pub(crate) fn set_tpp1_hours(&mut self, value: u8) {
        self.data[RTC_HOURS] = (self.data[RTC_HOURS] & !0x1F) | (value & 0x1F);
    }

    /// `tpp1.weekday` (3 bits).
    pub(crate) const fn tpp1_weekday(&self) -> u8 {
        self.data[RTC_HOURS] >> 5
    }

    /// Sets `tpp1.weekday`, truncated to its 3 bits as the C bit field is.
    pub(crate) fn set_tpp1_weekday(&mut self, value: u8) {
        self.data[RTC_HOURS] = (self.data[RTC_HOURS] & 0x1F) | ((value & 7) << 5);
    }
}

/// `tpp1_rtc_save_t` (gb.c): the RTC block after the RAM in a TPP1 battery save.
/// Its byte layout (packed; `magic` and `version` big-endian, `last_rtc_second`
/// little-endian) is SameBoy's; reading and writing the bytes is part of the
/// port of `fill_tpp1_save_data` and `load_tpp1_save_data`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tpp1RtcSave {
    /// `BE32('TPP1')`.
    pub(crate) magic: u32,
    /// `BE16(0x100)`.
    pub(crate) version: u16,
    /// MR4.
    pub(crate) mr4: u8,
    /// Zero.
    pub(crate) reserved: u8,
    /// The second the save was made at.
    pub(crate) last_rtc_second: u64,
    /// The RTC bytes, in TPP1 order.
    pub(crate) rtc_data: [u8; 4],
}

/// The first second that SameBoy's battery loader takes as real RTC data
/// (1997-01-01, `852076800` in `GB_load_battery_from_buffer`). The core reads no
/// clock, so its RTC counts emulated seconds from here: see PORTING.md, "Time".
pub(crate) const RTC_EPOCH: u64 = 852_076_800;

/// Declares [`Gb`] from its sections, and with it `Gb::zeroed` (SameBoy's
/// `memset(gb, 0, sizeof(*gb))`), the [`Section`] names, `Gb::clear_section`
/// (`memset(GB_GET_SECTION(gb, name), 0, GB_SECTION_SIZE(name))`),
/// [`SAVED_SECTIONS`] (every `section`; the `unsaved` one is last),
/// `Gb::section_state`, which saves or loads the fields of a saved section in
/// their order, and `Gb::UNSAVED_FIELDS`, the names of the others. Every field is
/// written `name: Type = value it has after memset`.
macro_rules! gb_struct {
    (
        $(#[$struct_meta:meta])*
        pub struct $name:ident {
            $(
                section $section:ident {
                    $( $(#[$field_meta:meta])* $field:ident : $ty:ty = $zero:expr ),* $(,)?
                }
            )*
            unsaved {
                $( $(#[$ufield_meta:meta])* $ufield:ident : $uty:ty = $uzero:expr ),* $(,)?
            }
        }
    ) => {
        $(#[$struct_meta])*
        pub struct $name {
            $( $( $(#[$field_meta])* pub(crate) $field: $ty, )* )*
            $( $(#[$ufield_meta])* pub(crate) $ufield: $uty, )*
        }

        /// SameBoy's `GB_SECTION`s, by their C names.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Section {
            $(
                #[doc = concat!("`GB_SECTION(", stringify!($section), ", ...)`.")]
                $section,
            )*
            /// `GB_SECTION(unsaved, ...)`: kept across resets, and not in SameBoy's
            /// save states.
            unsaved,
        }

        /// The sections that a reset clears (`memset(gb, 0, GB_SECTION_OFFSET(unsaved))`)
        /// and that SameBoy's save states keep, in their order. `reset_internal`
        /// keeps `rtc` across a reset, as SameBoy does.
        pub(crate) const SAVED_SECTIONS: &[Section] = &[$(Section::$section),*];

        impl $name {
            /// Every field as SameBoy's `memset(gb, 0, sizeof(*gb))` leaves it:
            /// zero, false, empty, or the enum's zero value.
            pub(crate) fn zeroed() -> Self {
                Self { $( $( $field: $zero, )* )* $( $ufield: $uzero, )* }
            }

            /// Sets every field of one section as `zeroed` has it.
            pub(crate) fn clear_section(&mut self, section: Section) {
                match section {
                    $( Section::$section => { $( self.$field = $zero; )* } )*
                    Section::unsaved => { $( self.$ufield = $uzero; )* }
                }
            }

            /// Writes every field of the sections that a savestate keeps
            /// ([`SAVED_SECTIONS`]) as text, for a fingerprint that tells two
            /// builds apart. Slow, and only for tools that compare builds.
            pub(crate) fn write_saved_fields(&self, out: &mut String) {
                use core::fmt::Write as _;
                $( $( let _ = write!(out, "{:?};", self.$field); )* )*
            }

            /// Saves or loads every field of a section of [`SAVED_SECTIONS`], in
            /// its order (`state.rs`). The `unsaved` section has none.
            pub(crate) fn section_state(&mut self, section: Section, io: &mut forge_state::StateIo) {
                match section {
                    $( Section::$section => { $( forge_state::Stateful::state(&mut self.$field, io); )* } )*
                    Section::unsaved => {}
                }
            }

            /// The fields of a section of [`SAVED_SECTIONS`] as a state has them:
            /// each one's name and how many bytes it takes. For tests that say
            /// which field a byte of a state is.
            #[cfg(test)]
            pub(crate) fn section_fields(&mut self, section: Section) -> Vec<(&'static str, usize)> {
                let mut fields = Vec::new();
                match section {
                    $( Section::$section => { $(
                        let mut io = forge_state::StateIo::save();
                        forge_state::Stateful::state(&mut self.$field, &mut io);
                        fields.push((stringify!($field), io.into_bytes().len()));
                    )* } )*
                    Section::unsaved => {}
                }
                fields
            }

            /// The fields of the `unsaved` section, in order: `state.rs` says of
            /// each whether a savestate keeps it, and why.
            pub(crate) const UNSAVED_FIELDS: &[&str] = &[$(stringify!($ufield)),*];
        }
    };
}

gb_struct! {
    /// A Game Boy or Game Boy Color: SameBoy's `GB_gameboy_t`.
    ///
    /// The fields are SameBoy's, under the same names, in its sections and order.
    /// Left out: the `header` section (magic and version, which are for SameBoy's
    /// own save states), `accessory` (printer, Workboy), and from `unsaved` the
    /// debugger, rewind, Super Game Boy, cheats, borders, GBS, turbo and host-clock
    /// timing, thread checks and every callback. The callbacks that carry
    /// something a front end needs are fields instead, marked "Was a callback".
    #[derive(Clone)]
    pub struct Gb {
        section core_state {
            /// The union of `registers[GB_REGISTERS_16_BIT]`, `af`..`pc` and the
            /// 8-bit registers: indexed by `REGISTER_*`, and read and written by
            /// name with `af()`, `set_af()`, `a()`, `set_a()` and so on.
            registers: [u16; REGISTERS_16_BIT] = [0; REGISTERS_16_BIT],
            /// `uint8_t` in SameBoy, used only as a flag.
            ime: bool = false,
            interrupt_enable: u8 = 0,
            cgb_ram_bank: u8 = 0,

            // CPU and General Hardware Flags
            model: Model = Model::DmgB,
            cgb_mode: bool = false,
            cgb_double_speed: bool = false,
            halted: bool = false,
            stopped: bool = false,
            boot_rom_finished: bool = false,
            /// ei has a delayed effect.
            ime_toggle: bool = false,
            halt_bug: bool = false,
            just_halted: bool = false,

            // Misc state
            infrared_input: bool = false,
            extra_oam: [u8; 0xFF00 - 0xFEA0] = [0; 0xFF00 - 0xFEA0],
            /// Different between CGB and DMG.
            ram_size: u32 = 0,

            ir_warmup: i32 = 0,
            effective_ir_input: bool = false,
            address_bus: u16 = 0,
            /// Cart data bus (MAIN).
            data_bus: u8 = 0,
            data_bus_decay_countdown: u32 = 0,

            ir_decay: i32 = 0,
        }

        // DMA and HDMA
        section dma {
            hdma_on: bool = false,
            hdma_on_hblank: bool = false,
            hdma_steps_left: u8 = 0,
            hdma_current_src: u16 = 0,
            hdma_current_dest: u16 = 0,

            dma_current_dest: u8 = 0,
            last_dma_read: u8 = 0,
            dma_current_src: u16 = 0,
            dma_cycles: u16 = 0,
            dma_cycles_modulo: i8 = 0,
            dma_ppu_vram_conflict: bool = false,
            dma_ppu_vram_conflict_addr: u16 = 0,
            allow_hdma_on_wake: bool = false,
            dma_restarting: bool = false,
        }

        // MBC
        section mbc {
            mbc_rom_bank: u16 = 0,
            /// For multicart mappings.
            mbc_rom0_bank: u16 = 0,
            mbc_ram_bank: u8 = 0,
            mbc_ram_size: u32 = 0,
            mbc_ram_enable: bool = false,
            // The union of the mappers' registers: one field per member. Only the
            // cartridge's own mapper uses its member, and configure_cart clears
            // the section, so they need not overlap.
            mbc1: Mbc1 = Mbc1::default(),
            mbc2: Mbc2 = Mbc2::default(),
            mbc3: Mbc3 = Mbc3::default(),
            /// Also used for GB_CAMERA.
            mbc5: Mbc5 = Mbc5::default(),
            mbc7: Mbc7 = Mbc7::default(),
            mmm01: Mmm01 = Mmm01::default(),
            huc1: Huc1 = Huc1::default(),
            huc3: Huc3 = Huc3::default(),
            tpp1: Tpp1 = Tpp1::default(),
            rumble_strength: u8 = 0,
            cart_ir: bool = false,

            camera_registers_mapped: bool = false,
            camera_registers: [u8; 0x36] = [0; 0x36],
            camera_alignment: u8 = 0,
            camera_countdown: i32 = 0,
        }

        // HRAM and HW Registers
        section hram {
            hram: [u8; 0xFFFF - 0xFF80] = [0; 0xFFFF - 0xFF80],
            io_registers: [u8; 0x80] = [0; 0x80],
        }

        // Timing
        section timing {
            /// `GB_UNIT(display)`: cycles left to the display state machine.
            display_cycles: i32 = 0,
            /// `GB_UNIT(display)`: the C label it resumes at.
            display_state: i32 = 0,
            /// `GB_UNIT(div)`.
            div_cycles: i32 = 0,
            /// `GB_UNIT(div)`.
            div_state: i32 = 0,
            div_counter: u16 = 0,
            /// One of `TIMA_RUNNING`, `TIMA_RELOADING`, `TIMA_RELOADED` (timing.rs).
            /// After TIMA overflows, it becomes 0 for 4 cycles before actually reloading.
            tima_reload_state: u8 = 0,
            serial_master_clock: bool = false,
            serial_mask: u8 = 0,
            double_speed_alignment: u8 = 0,
            serial_count: u8 = 0,
            speed_switch_halt_countdown: i32 = 0,
            /// To compensate for the lack of pipeline emulation.
            speed_switch_countdown: u8 = 0,
            /// Solely for realigning the PPU.
            speed_switch_freeze: u8 = 0,
            /// For timing of the vblank callback.
            cycles_since_vblank_callback: u32 = 0,
            lcd_disabled_outside_of_vblank: bool = false,
            allowed_pending_cycles: i32 = 0,
            mode3_batching_length: u16 = 0,
            joyp_switching_delay: u8 = 0,
            joyp_switch_value: u8 = 0,
            key_bounce_timing: [u16; KEY_MAX] = [0; KEY_MAX],
        }

        // APU
        section apu {
            apu: Apu = Apu::default(),
        }

        // RTC
        section rtc {
            rtc_real: RtcTime = RtcTime { data: [0; 5] },
            rtc_latched: RtcTime = RtcTime { data: [0; 5] },
            /// Emulated seconds (see PORTING.md, "Time"); SameBoy's is host time.
            last_rtc_second: u64 = 0,
            rtc_cycles: u32 = 0,
            tpp1_mr4: u8 = 0,
        }

        // Video Display
        section video {
            /// Different between CGB and DMG.
            vram_size: u32 = 0,
            cgb_vram_bank: bool = false,
            oam: [u8; 0xA0] = [0; 0xA0],
            background_palettes_data: [u8; 0x40] = [0; 0x40],
            object_palettes_data: [u8; 0x40] = [0; 0x40],
            position_in_line: u8 = 0,
            stat_interrupt_line: bool = false,
            window_y: u8 = 0,
            /// One of `FRAMESKIP_LCD_TURNED_ON`, `FRAMESKIP_FIRST_FRAME_RENDERED`
            /// (display.rs). The LCDC skips the first frame it renders after it is
            /// turned on.
            frame_skip_state: u8 = 0,
            oam_read_blocked: bool = false,
            vram_read_blocked: bool = false,
            oam_write_blocked: bool = false,
            vram_write_blocked: bool = false,
            current_line: u8 = 0,
            ly_for_comparison: u16 = 0,
            bg_fifo: Fifo = Fifo::default(),
            oam_fifo: Fifo = Fifo::default(),
            fetcher_y: u8 = 0,
            cycles_for_line: u16 = 0,
            current_tile: u8 = 0,
            current_tile_attributes: u8 = 0,
            current_tile_data: [u8; 2] = [0; 2],
            fetcher_state: u8 = 0,
            window_is_being_fetched: bool = false,
            // GB_PADDING(bool, wx166_glitch) is unused padding, left out.
            wx_triggered: bool = false,
            visible_objs: [u8; 10] = [0; 10],
            objects_x: [u8; 10] = [0; 10],
            objects_y: [u8; 10] = [0; 10],
            object_tile_data: [u8; 2] = [0; 2],
            mode2_y_bus: u8 = 0,
            /// The union of `mode2_x_bus` and `object_flags` (they're the same
            /// bus): SameBoy's `gb->object_flags` is this field too.
            mode2_x_bus: u8 = 0,
            n_visible_objs: u8 = 0,
            orig_n_visible_objs: u8 = 0,
            oam_search_index: u8 = 0,
            accessed_oam_row: u8 = 0,
            mode_for_interrupt: u8 = 0,
            lyc_interrupt_line: bool = false,
            cgb_palettes_blocked: bool = false,
            /// The LCD can go out of sync since the vsync signal is skipped in some cases.
            current_lcd_line: u8 = 0,
            object_priority: u8 = 0,
            oam_ppu_blocked: bool = false,
            vram_ppu_blocked: bool = false,
            cgb_palettes_ppu_blocked: bool = false,
            object_fetch_aborted: bool = false,
            during_object_fetch: bool = false,
            object_low_line_address: u16 = 0,
            wy_triggered: bool = false,
            window_tile_x: u8 = 0,
            /// The LCD can go out of sync since the push signal is skipped in some cases.
            lcd_x: u8 = 0,
            is_odd_frame: bool = false,
            last_tile_data_address: u16 = 0,
            last_tile_index_address: u16 = 0,
            data_for_sel_glitch: u8 = 0,
            delayed_glitch_hblank_interrupt: bool = false,
            frame_repeat_countdown: u32 = 0,
            disable_window_pixel_insertion_glitch: bool = false,
            insert_bg_pixel: bool = false,
            cpu_vram_bus: u8 = 0,
            frame_parity_ticks: u32 = 0,
            last_tileset: bool = false,
            cgb_wx_glitch: bool = false,
            line_has_fractional_scrolling: bool = false,
            wy_check_modulo: u8 = 0,
            wy_check_scheduled: bool = false,
            wy_just_checked: bool = false,
            wx_166_interrupt_glitch: bool = false,
        }

        // Unsaved data: kept across resets. SameBoy's pointers are owned buffers.
        unsaved {
            // ROM
            /// The game, padded with 0xFF to `rom_size`.
            rom: Vec<u8> = Vec::new(),
            /// `rom.len()`, kept as SameBoy's `uint32_t` for its arithmetic.
            rom_size: u32 = 0,
            /// A copy of the table entry that SameBoy points to (`&GB_cart_defs[n]`).
            cartridge_type: Cartridge = Cartridge::NONE,
            mbc1_wiring: Mbc1Wiring = Mbc1Wiring::Standard,
            is_mbc30: bool = false,

            /// `unsigned`.
            pending_cycles: u32 = 0,

            // Various RAMs
            ram: Vec<u8> = Vec::new(),
            vram: Vec<u8> = Vec::new(),
            mbc_ram: Vec<u8> = Vec::new(),

            // I/O
            /// The picture, `WIDTH` x `LINES` pixels made by `rgb_encode`. SameBoy
            /// draws into a buffer that its user may leave out (`gb->screen` may be
            /// NULL); here it is always there, so `gb->screen` tests are true.
            screen: Vec<u32> = Vec::new(),
            background_palettes_rgb: [u32; 0x20] = [0; 0x20],
            object_palettes_rgb: [u32; 0x20] = [0; 0x20],
            /// SameBoy's `const GB_palette_t *`; `None` is NULL (grey is used).
            dmg_palette: Option<Palette> = None,
            color_correction_mode: ColorCorrectionMode = ColorCorrectionMode::Disabled,
            light_temperature: f64 = 0.0,
            keys: [[bool; KEY_MAX]; 4] = [[false; KEY_MAX]; 4],
            use_faux_analog: [bool; 4] = [false; 4],
            faux_analog_inputs: [FauxAnalog; 4] = [FauxAnalog { x: 0, y: 0 }; 4],
            faux_analog_ticks: u8 = 0,
            accelerometer_x: f64 = 0.0,
            accelerometer_y: f64 = 0.0,
            objects_disabled: bool = false,
            background_disabled: bool = false,
            joyp_accessed: bool = false,
            illegal_inputs_allowed: bool = false,
            no_bouncing_emulation: bool = false,
            joypad_is_stable: bool = false,
            inputs_changed: bool = false,

            // Timing
            /// In 8 MHz units.
            cycles_since_last_sync: u64 = 0,
            rtc_second_length: u32 = 0,
            clock_rate: u32 = 0,
            unmultiplied_clock_rate: u32 = 0,
            data_bus_decay: u32 = 0,

            // Audio
            apu_output: ApuOutput = ApuOutput::default(),

            // Callbacks that became fields
            /// Was the log callback: messages that `log` and `attributed_log`
            /// made, at most `LOG_MESSAGES_MAX`, until the front end takes them.
            log_messages: Vec<LogMessage> = Vec::new(),
            /// Was the vblank callback's argument: the kind of the last frame
            /// that `display_vblank` finished. `vblank_just_occured` says that it did.
            vblank_type: VblankType = VblankType::NormalFrame,
            /// Was the infrared callback: whether this console's infrared LED is on.
            infrared_output: bool = false,
            /// Was the camera's get-pixel callback: the camera sensor's
            /// `CAMERA_WIDTH` x `CAMERA_HEIGHT` picture (camera.rs), given by the
            /// front end. `None` is no callback: the camera sees SameBoy's noise.
            camera_image: Option<Vec<u8>> = None,
            /// Was the rumble callback: the last amplitude, 0.0 to 1.0, that
            /// `handle_rumble` gave.
            rumble_amplitude: f64 = 0.0,
            /// Was the boot ROM load callback: the boot ROM that this model needs.
            boot_rom_type: BootRomType = BootRomType::Dmg0,

            // Misc
            disable_rendering: bool = false,
            /// The boot ROM image, given by the core's user and mapped from reset
            /// until the write to FF50.
            boot_rom: [u8; 0x900] = [0; 0x900],
            /// For slow operations involving syscalls; these should only run once per vblank.
            vblank_just_occured: bool = false,
            /// How many cycles have passed since the last call to run(), in 8MHz units.
            cycles_since_run: u32 = 0,
            clock_multiplier: f64 = 0.0,
            rumble_mode: RumbleMode = RumbleMode::Disabled,
            rumble_on_cycles: u32 = 0,
            rumble_off_cycles: u32 = 0,
            battery_dirty: bool = false,

            // Temporary state
            wx_just_changed: bool = false,
            tile_sel_glitch: bool = false,
            /// For safe memory reads.
            disable_oam_corruption: bool = false,
            in_dma_read: bool = false,
            hdma_in_progress: bool = false,
            returned_open_bus: bool = false,
            addr_for_hdma_conflict: u16 = 0,
            during_div_write: bool = false,
            /// Not in SameBoy: the CPU's last pass of a loop, for passing a loop
            /// that waits at once (timing.rs).
            wait_pass: crate::timing::WaitPass = crate::timing::WaitPass::NEW,
            /// Not in SameBoy: deferred 4-cycle M-cycles during active CPU quiet
            /// stretches (timing.rs).
            active_batch: crate::timing::ActiveBatch = crate::timing::ActiveBatch::NEW,

            // Statics of SameBoy's C files, which are per console here.
            /// `seed` in random.c.
            random_seed: u64 = 0,
            /// `enabled` in random.c (true in SameBoy before anything sets it).
            random_enabled: bool = false,
            /// `noise_seed` in camera.c.
            camera_noise_seed: u32 = 0,

            // Not in SameBoy: what the Color shows a game for the monochrome models in.
            /// The palettes that the boot program left at the hand-off, background then objects,
            /// when the game runs in the Color's monochrome mode: what "auto" goes back to.
            compatibility_palettes: Option<([u8; 0x40], [u8; 0x40])> = None,
            /// The player's choice of colours for such a game, in place of the boot program's: the
            /// background's palette 0 and the objects' palettes 0 and 1.
            compatibility_choice: Option<[[u16; 4]; 3]> = None,

            // Not in SameBoy: for developer tools (`GameBoy::note_boot_writes`).
            /// Each write of the CPU while the boot ROM is mapped, when noted: its time in
            /// 8 MHz units since power on, its address and its value.
            boot_writes: Option<Vec<(u64, u16, u8)>> = None,
            /// The time since power on, in 8 MHz units, up to the start of the step that runs.
            step_clock: u64 = 0,
        }
    }
}

// The registers union (GB_REGISTER_ORDER on a little-endian machine: f, a, c, b,
// e, d, l, h, so A is the high byte of AF).
macro_rules! register_accessors {
    ($($index:ident: $get16:ident, $set16:ident, $high:ident, $set_high:ident, $low:ident, $set_low:ident;)*) => {
        impl Gb {
            $(
                #[doc = concat!("`gb->", stringify!($get16), "`.")]
                pub(crate) const fn $get16(&self) -> u16 {
                    self.registers[$index]
                }

                #[doc = concat!("`gb->", stringify!($get16), " = value`.")]
                pub(crate) fn $set16(&mut self, value: u16) {
                    self.registers[$index] = value;
                }

                #[doc = concat!("`gb->", stringify!($high), "`, the high byte.")]
                pub(crate) const fn $high(&self) -> u8 {
                    (self.registers[$index] >> 8) as u8
                }

                #[doc = concat!("`gb->", stringify!($high), " = value`.")]
                pub(crate) fn $set_high(&mut self, value: u8) {
                    self.registers[$index] = (self.registers[$index] & 0x00FF) | ((value as u16) << 8);
                }

                #[doc = concat!("`gb->", stringify!($low), "`, the low byte.")]
                pub(crate) const fn $low(&self) -> u8 {
                    self.registers[$index] as u8
                }

                #[doc = concat!("`gb->", stringify!($low), " = value`.")]
                pub(crate) fn $set_low(&mut self, value: u8) {
                    self.registers[$index] = (self.registers[$index] & 0xFF00) | value as u16;
                }
            )*
        }
    };
}

register_accessors! {
    REGISTER_AF: af, set_af, a, set_a, f, set_f;
    REGISTER_BC: bc, set_bc, b, set_b, c, set_c;
    REGISTER_DE: de, set_de, d, set_d, e, set_e;
    REGISTER_HL: hl, set_hl, h, set_h, l, set_l;
}

impl Gb {
    /// `gb->sp`.
    pub(crate) const fn sp(&self) -> u16 {
        self.registers[REGISTER_SP]
    }

    /// `gb->sp = value`.
    pub(crate) fn set_sp(&mut self, value: u16) {
        self.registers[REGISTER_SP] = value;
    }

    /// `gb->pc`.
    pub(crate) const fn pc(&self) -> u16 {
        self.registers[REGISTER_PC]
    }

    /// `gb->pc = value`.
    pub(crate) fn set_pc(&mut self, value: u16) {
        self.registers[REGISTER_PC] = value;
    }
}

// Logging. SameBoy formats with printf and calls the log callback or prints;
// the core keeps the messages for the front end instead, and prints nothing.
impl Gb {
    /// `GB_attributed_logv`: keeps the message, unless `LOG_MESSAGES_MAX` are
    /// already waiting. Use it as `self.attributed_logv(LOG_WARNING, format_args!(..))`.
    pub(crate) fn attributed_logv(&mut self, attributes: LogAttributes, args: fmt::Arguments<'_>) {
        if self.log_messages.len() < LOG_MESSAGES_MAX {
            self.log_messages.push(LogMessage { attributes, text: args.to_string() });
        }
    }

    /// `GB_attributed_log`.
    pub(crate) fn attributed_log(&mut self, attributes: LogAttributes, args: fmt::Arguments<'_>) {
        self.attributed_logv(attributes, args);
    }

    /// `GB_log`: a message without attributes.
    pub(crate) fn log(&mut self, args: fmt::Arguments<'_>) {
        self.attributed_logv(0, args);
    }
}

// Battery saves (gb.c). SameBoy copies packed structs to and from the save; their
// bytes are laid out here as SameBoy lays them out on the little-endian, 64-bit
// machines whose saves it reads and writes.

/// `EIO`, which `GB_save_battery_to_buffer` returns when the buffer is too small.
const EIO: i32 = 5;

/// `sizeof(tpp1_rtc_save_t)` (packed).
const TPP1_RTC_SAVE_SIZE: usize = 20;

/// `sizeof(GB_huc3_rtc_time_t)` (packed): `last_rtc_second` (8 bytes), `minutes`,
/// `days`, `alarm_minutes`, `alarm_days` (2 bytes each), `alarm_enabled` (1),
/// all little-endian.
const HUC3_RTC_SAVE_SIZE: usize = 17;

/// `sizeof(rtc_save.sameboy_legacy)` (packed): the 5 bytes of `GB_rtc_time_t`, then
/// a `time_t`, 8 bytes in the host's order, read as little-endian.
const RTC_SAVE_SAMEBOY_LEGACY_SIZE: usize = 13;

/// `sizeof(vba_rtc_time_t)`: `seconds`, `minutes`, `hours`, `days` and `high`, each
/// followed by 3 bytes of padding.
const VBA_RTC_TIME_SIZE: usize = 20;

/// `sizeof(rtc_save.vba32)`: two `vba_rtc_time_t`, then a little-endian `uint32_t`.
const RTC_SAVE_VBA32_SIZE: usize = 2 * VBA_RTC_TIME_SIZE + 4;

/// `sizeof(rtc_save.vba64)`: two `vba_rtc_time_t`, then a little-endian `uint64_t`.
const RTC_SAVE_VBA64_SIZE: usize = 2 * VBA_RTC_TIME_SIZE + 8;

/// `sizeof(rtc_save_t)`, the largest member of the union.
const RTC_SAVE_SIZE: usize = RTC_SAVE_VBA64_SIZE;

impl Tpp1RtcSave {
    /// The bytes of the packed struct, as SameBoy writes them to a save.
    fn to_bytes(self) -> [u8; TPP1_RTC_SAVE_SIZE] {
        let mut bytes = [0; TPP1_RTC_SAVE_SIZE];
        bytes[0..4].copy_from_slice(&self.magic.to_be_bytes());
        bytes[4..6].copy_from_slice(&self.version.to_be_bytes());
        bytes[6] = self.mr4;
        bytes[7] = self.reserved;
        bytes[8..16].copy_from_slice(&self.last_rtc_second.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.rtc_data);
        bytes
    }

    /// The packed struct from the bytes of a save.
    fn from_bytes(bytes: &[u8; TPP1_RTC_SAVE_SIZE]) -> Tpp1RtcSave {
        Tpp1RtcSave {
            magic: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            version: u16::from_be_bytes([bytes[4], bytes[5]]),
            mr4: bytes[6],
            reserved: bytes[7],
            last_rtc_second: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            rtc_data: [bytes[16], bytes[17], bytes[18], bytes[19]],
        }
    }
}

/// Writes a `vba_rtc_time_t` (its padding stays as it is: zero).
fn write_vba_rtc_time(out: &mut [u8], time: &RtcTime) {
    for (i, byte) in time.data.iter().enumerate() {
        out[i * 4] = *byte;
    }
}

/// Reads a `vba_rtc_time_t`.
fn read_vba_rtc_time(bytes: &[u8], time: &mut RtcTime) {
    for (i, byte) in time.data.iter_mut().enumerate() {
        *byte = bytes[i * 4];
    }
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn le64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

// gb.c
impl Gb {
    /// `GB_init`: a console of this model, turned on and reset. SameBoy fills a
    /// `GB_gameboy_t` that its caller allocated; here the console is returned.
    /// Besides SameBoy's settings it allocates `screen` and sets
    /// `random_enabled = true` and `last_rtc_second = RTC_EPOCH`.
    pub(crate) fn init(model: Model) -> Gb {
        let mut gb = Gb::zeroed();
        gb.model = model;
        if gb.is_cgb() {
            gb.ram_size = 0x1000 * 8;
            gb.vram_size = 0x2000 * 2;
        } else {
            gb.ram_size = 0x2000;
            gb.vram_size = 0x2000;
        }
        gb.ram = vec![0; gb.ram_size as usize];
        gb.vram = vec![0; gb.vram_size as usize];

        // Left out: the debugger's input callbacks.
        gb.cartridge_type = CART_DEFS[0]; // Default cartridge type
        gb.clock_multiplier = 1.0;
        gb.apu_output.max_cycles_per_sample = 0x400;

        // Left out: the Super Game Boy without an SFC (GB_MODEL_NO_SFC_BIT).

        gb.data_bus_decay = 12;

        // What SameBoy's user would allocate or set up, and its statics.
        gb.screen = vec![0; (WIDTH * LINES) as usize];
        gb.random_enabled = true;
        gb.last_rtc_second = RTC_EPOCH;

        gb.reset();
        // Left out: load_default_border.
        gb
    }

    /// `GB_get_model`.
    pub(crate) fn get_model(&self) -> Model {
        self.model
    }

    /// `GB_load_boot_rom_from_buffer`: at most `0x900` bytes, the rest 0xFF.
    pub(crate) fn load_boot_rom_from_buffer(&mut self, buffer: &[u8]) {
        let size = buffer.len().min(self.boot_rom.len());
        self.boot_rom.fill(0xFF);
        self.boot_rom[..size].copy_from_slice(&buffer[..size]);
    }

    /// `GB_load_rom_from_buffer`. The caller keeps `buffer.len()` small enough
    /// that the rounded size fits SameBoy's `uint32_t rom_size`.
    pub(crate) fn load_rom_from_buffer(&mut self, buffer: &[u8]) {
        let size = buffer.len();
        self.rom_size = rounded_rom_size(size) as u32;
        self.rom = vec![0xFF; self.rom_size as usize];
        self.rom[..size].copy_from_slice(buffer);
        self.configure_cart();
        // Left out: the Super Game Boy border (tried_loading_sgb_border,
        // has_sgb_border, load_default_border).
    }

    /// `fill_tpp1_save_data`. `last_rtc_second` is the console's own clock where
    /// SameBoy writes `time(NULL)` (PORTING.md, "Time").
    fn fill_tpp1_save_data(&self, data: &mut Tpp1RtcSave) {
        data.magic = u32::from_be_bytes(*b"TPP1");
        data.version = 0x100;
        data.mr4 = self.tpp1_mr4;
        data.reserved = 0;
        data.last_rtc_second = self.last_rtc_second;
        for i in (0..4).rev() {
            data.rtc_data[i] = self.rtc_real.data[i ^ 3];
        }
    }

    /// `GB_save_battery_size`.
    pub(crate) fn save_battery_size(&self) -> i32 {
        if !self.cartridge_type.has_battery {
            return 0; // Nothing to save.
        }
        if self.cartridge_type.mbc_type == MbcType::Tpp1 && self.rom[0x153] & 8 == 0 {
            return 0; // Nothing to save.
        }

        if self.mbc_ram_size == 0 && !self.cartridge_type.has_rtc {
            return 0; /* Claims to have battery, but has no RAM or RTC */
        }

        if self.cartridge_type.mbc_type == MbcType::Huc3 {
            return (self.mbc_ram_size as usize + HUC3_RTC_SAVE_SIZE) as i32;
        }

        if self.cartridge_type.mbc_type == MbcType::Tpp1 {
            return (self.mbc_ram_size as usize + TPP1_RTC_SAVE_SIZE) as i32;
        }

        (self.mbc_ram_size as usize
            + if self.cartridge_type.has_rtc { RTC_SAVE_VBA64_SIZE } else { 0 }) as i32
    }

    /// `GB_save_battery_to_buffer`: 0, or `EIO` if the buffer is smaller than
    /// `save_battery_size`. The RTC's second is the console's own clock where
    /// SameBoy writes `time(NULL)` (PORTING.md, "Time").
    pub(crate) fn save_battery_to_buffer(&self, buffer: &mut [u8]) -> i32 {
        if !self.cartridge_type.has_battery {
            return 0; // Nothing to save.
        }
        if self.cartridge_type.mbc_type == MbcType::Tpp1 && self.rom[0x153] & 8 == 0 {
            return 0; // Nothing to save.
        }
        if self.mbc_ram_size == 0 && !self.cartridge_type.has_rtc {
            return 0; /* Claims to have battery, but has no RAM or RTC */
        }

        if buffer.len() < self.save_battery_size() as usize {
            return EIO;
        }

        let mbc_ram_size = self.mbc_ram_size as usize;
        buffer[..mbc_ram_size].copy_from_slice(&self.mbc_ram[..mbc_ram_size]);
        let buffer = &mut buffer[mbc_ram_size..];

        if self.cartridge_type.mbc_type == MbcType::Tpp1 {
            let mut rtc_save = Tpp1RtcSave::default();
            self.fill_tpp1_save_data(&mut rtc_save);
            buffer[..TPP1_RTC_SAVE_SIZE].copy_from_slice(&rtc_save.to_bytes());
        } else if self.cartridge_type.mbc_type == MbcType::Huc3 {
            let mut rtc_save = [0u8; HUC3_RTC_SAVE_SIZE];
            rtc_save[0..8].copy_from_slice(&self.last_rtc_second.to_le_bytes());
            rtc_save[8..10].copy_from_slice(&self.huc3.minutes.to_le_bytes());
            rtc_save[10..12].copy_from_slice(&self.huc3.days.to_le_bytes());
            rtc_save[12..14].copy_from_slice(&self.huc3.alarm_minutes.to_le_bytes());
            rtc_save[14..16].copy_from_slice(&self.huc3.alarm_days.to_le_bytes());
            rtc_save[16] = self.huc3.alarm_enabled as u8;
            buffer[..HUC3_RTC_SAVE_SIZE].copy_from_slice(&rtc_save);
        } else if self.cartridge_type.has_rtc {
            let mut rtc_save = [0u8; RTC_SAVE_VBA64_SIZE];
            write_vba_rtc_time(&mut rtc_save[0..VBA_RTC_TIME_SIZE], &self.rtc_real);
            write_vba_rtc_time(
                &mut rtc_save[VBA_RTC_TIME_SIZE..2 * VBA_RTC_TIME_SIZE],
                &self.rtc_latched,
            );
            rtc_save[2 * VBA_RTC_TIME_SIZE..].copy_from_slice(&self.last_rtc_second.to_le_bytes());
            buffer[..RTC_SAVE_VBA64_SIZE].copy_from_slice(&rtc_save);
        }

        0
    }

    /// `load_tpp1_save_data`.
    fn load_tpp1_save_data(&mut self, data: &Tpp1RtcSave) {
        self.tpp1_mr4 = data.mr4;
        self.last_rtc_second = data.last_rtc_second;
        for i in (0..4).rev() {
            self.rtc_real.data[i ^ 3] = data.rtc_data[i];
        }
    }

    /// `GB_load_battery_from_buffer`. Loading will silently stop if the format is
    /// incomplete. The core has no clock: `last_rtc_second > time(NULL)` is false,
    /// the RTC does not catch up with the time the console was off, and a reset
    /// RTC starts at `RTC_EPOCH` (PORTING.md, "Time").
    pub(crate) fn load_battery_from_buffer(&mut self, buffer: &[u8]) {
        let size = buffer.len();
        let mbc_ram_size = self.mbc_ram_size as usize;
        let copied = mbc_ram_size.min(size);
        self.mbc_ram[..copied].copy_from_slice(&buffer[..copied]);

        'reset_rtc: {
            if size <= mbc_ram_size {
                break 'reset_rtc;
            }
            let rest = &buffer[mbc_ram_size..];

            if self.cartridge_type.mbc_type == MbcType::Tpp1 {
                let Some(bytes) = rest.first_chunk::<TPP1_RTC_SAVE_SIZE>() else {
                    break 'reset_rtc;
                };
                let rtc_save = Tpp1RtcSave::from_bytes(bytes);

                self.load_tpp1_save_data(&rtc_save);

                // `last_rtc_second > time(NULL)` is false here.
                return;
            }

            if self.cartridge_type.mbc_type == MbcType::Huc3 {
                if rest.len() < HUC3_RTC_SAVE_SIZE {
                    break 'reset_rtc;
                }
                self.last_rtc_second = le64(&rest[0..8]);
                self.huc3.minutes = le16(&rest[8..10]);
                self.huc3.days = le16(&rest[10..12]);
                self.huc3.alarm_minutes = le16(&rest[12..14]);
                self.huc3.alarm_days = le16(&rest[14..16]);
                self.huc3.alarm_enabled = rest[16] != 0;
                // `last_rtc_second > time(NULL)` is false here.
                return;
            }

            let mut rtc_save = [0u8; RTC_SAVE_SIZE];
            let copied = RTC_SAVE_SIZE.min(rest.len());
            rtc_save[..copied].copy_from_slice(&rest[..copied]);
            match rest.len() {
                RTC_SAVE_SAMEBOY_LEGACY_SIZE => {
                    self.rtc_real.data.copy_from_slice(&rtc_save[0..5]);
                    self.rtc_latched.data.copy_from_slice(&rtc_save[0..5]);
                    self.last_rtc_second = le64(&rtc_save[5..13]);
                }

                RTC_SAVE_VBA32_SIZE => {
                    read_vba_rtc_time(&rtc_save[0..VBA_RTC_TIME_SIZE], &mut self.rtc_real);
                    read_vba_rtc_time(
                        &rtc_save[VBA_RTC_TIME_SIZE..2 * VBA_RTC_TIME_SIZE],
                        &mut self.rtc_latched,
                    );
                    self.last_rtc_second = le32(&rtc_save[2 * VBA_RTC_TIME_SIZE..]) as u64;
                }

                RTC_SAVE_VBA64_SIZE => {
                    read_vba_rtc_time(&rtc_save[0..VBA_RTC_TIME_SIZE], &mut self.rtc_real);
                    read_vba_rtc_time(
                        &rtc_save[VBA_RTC_TIME_SIZE..2 * VBA_RTC_TIME_SIZE],
                        &mut self.rtc_latched,
                    );
                    self.last_rtc_second = le64(&rtc_save[2 * VBA_RTC_TIME_SIZE..]);
                }

                _ => break 'reset_rtc,
            }
            // `last_rtc_second > time(NULL)` is false here.

            if self.last_rtc_second < RTC_EPOCH {
                /* 1/1/97. There weren't any RTC games that time,
                so if the value we read is lower it means it wasn't
                really RTC data. */
                break 'reset_rtc;
            }
            // GB_rtc_set_time(gb, time(NULL)) is dropped: no time passes while
            // the console is off.
            return;
        }

        // reset_rtc:
        self.last_rtc_second = RTC_EPOCH;
        self.rtc_real.data[RTC_HIGH] |= 0x80; /* This gives the game a hint that the clock should be reset. */
        if self.cartridge_type.mbc_type == MbcType::Huc3 {
            self.huc3.days = 0xFFFF;
            self.huc3.minutes = 0xFFF;
            self.huc3.alarm_enabled = false;
        }
    }

    /// `GB_run`: runs one CPU step (an instruction, or an interrupt, halt or stop
    /// step) and returns the cycles it took, in 8 MHz units. Unlike SameBoy's, a
    /// halt step can first run the halted steps before it in which nothing can
    /// happen (`halt_quiet_steps`), and an instruction that ends a pass of a loop
    /// that waits can then run the passes after it that would repeat it
    /// (`wait_quiet_passes`); their cycles count with the step.
    pub(crate) fn run(&mut self) -> u32 {
        self.vblank_just_occured = false;

        // Left out: the Super Game Boy's intro animation, and the debugger.
        self.cycles_since_run = 0;
        self.cpu_run();
        // Not in SameBoy: the time since power on, for developer tools.
        self.step_clock += u64::from(self.cycles_since_run);
        if self.vblank_just_occured {
            self.update_faux_analog();
            // Left out: the debugger's async commands and rewind.
        }
        if self.io_registers[IO_IF as usize] & 0x10 == 0
            && (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30
        {
            self.joyp_accessed = true;
        }
        self.cycles_since_run
    }

    /// `GB_run_frame`: runs until the next vblank and returns how long that took
    /// on the console, in nanoseconds. SameBoy sets turbo mode for the call so
    /// that it does not wait; the core never waits.
    pub(crate) fn run_frame(&mut self) -> u64 {
        self.cycles_since_last_sync = 0;
        self.active_batch.enabled = true;
        self.refill_active_quiet_budget();
        loop {
            self.vblank_just_occured = false;
            self.cycles_since_run = 0;
            self.cpu_run_burst();
            if self.vblank_just_occured {
                self.invalidate_or_flush_quiet();
                self.step_clock += u64::from(self.cycles_since_run);
                self.update_faux_analog();
                if self.io_registers[IO_IF as usize] & 0x10 == 0
                    && (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30
                {
                    self.joyp_accessed = true;
                }
                break;
            }
            self.step_clock += u64::from(self.cycles_since_run);
            if self.io_registers[IO_IF as usize] & 0x10 == 0
                && (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30
            {
                self.joyp_accessed = true;
            }
        }
        self.active_batch.enabled = false;
        self.active_batch.quiet_budget = 0;
        /* The state and the samples of the frame are seen now. */
        self.apu_catch_up_wave();
        /* / 2 because we use 8MHz units */
        self.cycles_since_last_sync.wrapping_mul(1_000_000_000) / 2 / self.get_clock_rate() as u64
    }

    /// `GB_get_pixels_output`.
    pub(crate) fn get_pixels_output(&self) -> &[u32] {
        &self.screen
    }

    /// `GB_set_infrared_input`.
    pub(crate) fn set_infrared_input(&mut self, state: bool) {
        self.infrared_input = state;
    }

    /// `GB_serial_get_data_bit`.
    pub(crate) fn serial_get_data_bit(&mut self) -> bool {
        if self.io_registers[IO_SC as usize] & 0x80 == 0 {
            /* Disabled serial returns 0 bits */
            return false;
        }

        if self.io_registers[IO_SC as usize] & 1 != 0 {
            /* Internal Clock */
            self.log(format_args!("Serial read request while using internal clock. \n"));
            return true;
        }
        self.io_registers[IO_SB as usize] & 0x80 != 0
    }

    /// `GB_serial_set_data_bit`.
    pub(crate) fn serial_set_data_bit(&mut self, data: bool) {
        if self.io_registers[IO_SC as usize] & 0x80 == 0 {
            /* Serial disabled */
            return;
        }

        if self.io_registers[IO_SC as usize] & 1 != 0 {
            /* Internal Clock */
            self.log(format_args!("Serial write request while using internal clock. \n"));
            return;
        }

        self.io_registers[IO_SB as usize] <<= 1;
        self.io_registers[IO_SB as usize] |= data as u8;
        self.serial_count = self.serial_count.wrapping_add(1);
        if self.serial_count == 8 {
            self.io_registers[IO_SC as usize] &= !0x80;
            self.io_registers[IO_IF as usize] |= 8;
            self.serial_count = 0;
        }
    }

    /// `GB_is_cgb`.
    pub(crate) fn is_cgb(&self) -> bool {
        self.model >= Model::Cgb0
    }

    /// `GB_is_cgb_in_cgb_mode`.
    pub(crate) fn is_cgb_in_cgb_mode(&self) -> bool {
        self.cgb_mode
    }

    /// `GB_set_rendering_disabled`.
    pub(crate) fn set_rendering_disabled(&mut self, disabled: bool) {
        self.disable_rendering = disabled;
    }

    /// `reset_ram`: what RAM, HRAM, OAM, wave RAM and the CGB's palettes hold at
    /// power on, from the console's random numbers. C leaves the order in which
    /// the operands of `GB_random() | GB_random()` are evaluated open; the
    /// operators are commutative, so the result is the same.
    fn reset_ram(&mut self) {
        match self.model {
            Model::Mgb | Model::CgbE | Model::AgbA /* Unverified */ | Model::GbpA => {
                for i in 0..self.ram_size as usize {
                    self.ram[i] = self.random();
                }
            }

            Model::DmgB => {
                // Left out: the Super Game Boy models (Unverified).
                for i in 0..self.ram_size as usize {
                    self.ram[i] = self.random();
                    if i & 0x100 != 0 {
                        self.ram[i] &= self.random();
                    } else {
                        self.ram[i] |= self.random();
                    }
                }
            }

            // Left out: the Super Game Boy 2.
            Model::Cgb0 | Model::CgbA | Model::CgbB | Model::CgbC => {
                for i in 0..self.ram_size as usize {
                    if (i & 0x808) == 0x800 || (i & 0x808) == 0x008 {
                        self.ram[i] = 0;
                    } else {
                        self.ram[i] = self.random()
                            | self.random()
                            | self.random()
                            | self.random()
                            | self.random();
                    }
                }
            }
            Model::CgbD => {
                for i in 0..self.ram_size as usize {
                    self.ram[i] = self.random();
                    if i & 0x800 != 0 {
                        self.ram[i] &= self.random();
                    } else {
                        self.ram[i] |= self.random();
                    }
                }
            }
        }

        /* HRAM */
        match self.model {
            Model::Cgb0
            | Model::CgbA
            | Model::CgbB
            | Model::CgbC
            | Model::CgbD
            | Model::CgbE
            | Model::AgbA
            | Model::GbpA => {
                for i in 0..self.hram.len() {
                    self.hram[i] = self.random();
                }
            }

            Model::DmgB | Model::Mgb => {
                // Left out: the Super Game Boy models (Unverified).
                for i in 0..self.hram.len() {
                    if i & 1 != 0 {
                        self.hram[i] = self.random() | self.random() | self.random();
                    } else {
                        self.hram[i] = self.random() & self.random() & self.random();
                    }
                }
            }
        }

        /* OAM */
        match self.model {
            Model::Cgb0
            | Model::CgbA
            | Model::CgbB
            | Model::CgbC
            | Model::CgbD
            | Model::CgbE
            | Model::AgbA
            | Model::GbpA => { /* Zero'd out by boot ROM anyway */ }

            Model::DmgB | Model::Mgb => {
                // Left out: the Super Game Boy models (Unverified).
                for i in 0..self.oam.len() {
                    if i & 2 != 0 {
                        self.oam[i] = self.random() & self.random() & self.random();
                    } else {
                        self.oam[i] = self.random() | self.random() | self.random();
                    }
                }
            }
        }

        /* Wave RAM */
        match self.model {
            Model::Cgb0
            | Model::CgbA
            | Model::CgbB
            | Model::CgbC
            | Model::CgbD
            | Model::CgbE
            | Model::AgbA
            | Model::GbpA => { /* Initialized by CGB-A and newer, 0s in CGB-0 */ }
            Model::Mgb => {
                for i in 0..(IO_WAV_END - IO_WAV_START) as usize {
                    if i & 1 != 0 {
                        self.io_registers[IO_WAV_START as usize + i] =
                            self.random() & self.random();
                    } else {
                        self.io_registers[IO_WAV_START as usize + i] =
                            self.random() | self.random();
                    }
                }
            }
            Model::DmgB => {
                // Left out: the Super Game Boy models (Unverified).
                for i in 0..(IO_WAV_END - IO_WAV_START) as usize {
                    if i & 1 != 0 {
                        self.io_registers[IO_WAV_START as usize + i] =
                            self.random() & self.random() & self.random();
                    } else {
                        self.io_registers[IO_WAV_START as usize + i] =
                            self.random() | self.random() | self.random();
                    }
                }
            }
        }

        for i in 0..self.extra_oam.len() {
            self.extra_oam[i] = self.random();
        }

        if self.is_cgb() {
            for i in 0..64 {
                self.background_palettes_data[i] = self.random(); /* Doesn't really matter as the boot ROM overrides it anyway*/
                self.object_palettes_data[i] = self.random();
            }
            for i in 0..32u8 {
                self.palette_changed(true, i * 2);
                self.palette_changed(false, i * 2);
            }
        }

        if !self.cartridge_type.has_battery {
            let mbc_ram_size = self.mbc_ram_size as usize;
            self.mbc_ram[..mbc_ram_size].fill(0xFF);
        }
    }

    /// `request_boot_rom`: stores the boot ROM that the model needs in
    /// `boot_rom_type`, where SameBoy calls its boot ROM load callback.
    fn request_boot_rom(&mut self) {
        self.boot_rom_type = match self.model {
            Model::DmgB => BootRomType::Dmg,
            Model::Mgb => BootRomType::Mgb,
            // Left out: the Super Game Boy models.
            Model::Cgb0 => BootRomType::Cgb0,
            Model::CgbA | Model::CgbB | Model::CgbC | Model::CgbD => BootRomType::Cgb,
            Model::CgbE => BootRomType::CgbE,
            Model::AgbA | Model::GbpA => BootRomType::Agb,
        };
    }

    /// `GB_reset_internal`. A quick reset keeps HRAM, OAM, the palettes and DMA,
    /// OBP0 and OBP1 instead of making them anew.
    fn reset_internal(&mut self, quick: bool) {
        struct PreservedState {
            hram: [u8; 0xFFFF - 0xFF80],
            background_palettes_data: [u8; 0x40],
            object_palettes_data: [u8; 0x40],
            oam: [u8; 0xA0],
            extra_oam: [u8; 0xFF00 - 0xFEA0],
            dma: u8,
            obp0: u8,
            obp1: u8,
        }

        let preserved_state = if quick {
            Some(PreservedState {
                hram: self.hram,
                background_palettes_data: self.background_palettes_data,
                object_palettes_data: self.object_palettes_data,
                oam: self.oam,
                extra_oam: self.extra_oam,
                dma: self.io_registers[IO_DMA as usize],
                obp0: self.io_registers[IO_OBP0 as usize],
                obp1: self.io_registers[IO_OBP1 as usize],
            })
        } else {
            None
        };

        let mbc_ram_size = self.mbc_ram_size;
        let model = self.model;
        // Left out: the accessory.
        self.update_clock_rate();
        // memset(gb, 0, GB_SECTION_OFFSET(unsaved)), keeping the rtc section.
        for &section in SAVED_SECTIONS {
            if section != Section::rtc {
                self.clear_section(section);
            }
        }
        self.model = model;
        // Left out: the accessory, and the state's version (SameBoy's own save
        // states).
        // Not in SameBoy: no pass of a loop has been seen.
        self.wait_pass = crate::timing::WaitPass::NEW;
        self.active_batch = crate::timing::ActiveBatch::NEW;
        // Not in SameBoy: the clock of developer tools starts again at power on.
        self.step_clock = 0;

        self.reset_mbc();

        // `last_rtc_second = time(NULL)` is dropped: the RTC keeps the console's
        // own clock (PORTING.md, "Time").
        self.cgb_ram_bank = 1;
        self.io_registers[IO_JOYP as usize] = 0xCF;
        self.mbc_ram_size = mbc_ram_size;
        if self.is_cgb() {
            self.ram_size = 0x1000 * 8;
            self.vram_size = 0x2000 * 2;
            let vram_size = self.vram_size as usize;
            self.vram[..vram_size].fill(0);
            self.cgb_mode = true;
            self.object_priority = OBJECT_PRIORITY_INDEX;
        } else {
            self.ram_size = 0x2000;
            self.vram_size = 0x2000;
            let vram_size = self.vram_size as usize;
            self.vram[..vram_size].fill(0);
            self.object_priority = OBJECT_PRIORITY_X;
            self.update_dmg_palette();
        }

        self.serial_mask = 0x80;
        self.io_registers[IO_SC as usize] = 0x7E;
        self.accessed_oam_row = -1i8 as u8;
        self.dma_current_dest = 0xA1;

        // Left out: the Super Game Boy (GB_is_hle_sgb is false, gb->sgb is NULL).

        self.set_internal_div_counter(8);
        /* TODO: AGS-101 is inverted in comparison to AGS-001 and AGB */
        self.is_odd_frame = self.model > Model::CgbE;

        // Left out: the debugger's nontrivial_jump_state.

        if let Some(preserved_state) = preserved_state {
            self.hram = preserved_state.hram;
            self.background_palettes_data = preserved_state.background_palettes_data;
            self.object_palettes_data = preserved_state.object_palettes_data;
            self.oam = preserved_state.oam;
            self.extra_oam = preserved_state.extra_oam;
            self.io_registers[IO_DMA as usize] = preserved_state.dma;
            self.io_registers[IO_OBP0 as usize] = preserved_state.obp0;
            self.io_registers[IO_OBP1 as usize] = preserved_state.obp1;
        } else {
            self.reset_ram();
            /* These are not deterministic, but 00 (CGB) and FF (DMG) are the most common initial values by far.
            The retain their previous values on quick resets */
            let value = if self.is_cgb() { 0x00 } else { 0xFF };
            self.io_registers[IO_DMA as usize] = value;
            self.io_registers[IO_OBP0 as usize] = value;
            self.io_registers[IO_OBP1 as usize] = value;
        }
        // Left out: `apu.apu_cycles_in_2mhz = true` (the field is only for
        // SameBoy's old save states) and the state's magic.

        self.request_boot_rom();
        // Left out: rewind.
    }

    /// `GB_reset`.
    pub(crate) fn reset(&mut self) {
        self.reset_internal(false);
    }

    /// `GB_quick_reset`.
    pub(crate) fn quick_reset(&mut self) {
        self.reset_internal(true);
    }

    /// `GB_switch_model_and_reset`. `realloc` keeps what fits, and new bytes are 0
    /// until `reset_ram` fills them.
    pub(crate) fn switch_model_and_reset(&mut self, model: Model) {
        // Left out: the cheat search.

        self.model = model;
        if self.is_cgb() {
            self.ram_size = 0x1000 * 8;
            self.vram_size = 0x2000 * 2;
        } else {
            self.ram_size = 0x2000;
            self.vram_size = 0x2000;
        }
        self.ram.resize(self.ram_size as usize, 0);
        self.vram.resize(self.vram_size as usize, 0);
        // Left out: the debugger's undo state, and rewind.
        self.reset();
        // Left out: load_default_border.
    }

    /// `GB_get_direct_access`: the memory and its current bank. The size is the
    /// slice's length.
    pub(crate) fn get_direct_access(&mut self, access: DirectAccess) -> (&mut [u8], u16) {
        match access {
            DirectAccess::Rom => {
                let bank =
                    (self.mbc_rom_bank as u32 & (self.rom_size / 0x4000).wrapping_sub(1)) as u16;
                let size = self.rom_size as usize;
                (&mut self.rom[..size], bank)
            }
            DirectAccess::Rom0 => {
                let bank =
                    (self.mbc_rom0_bank as u32 & (self.rom_size / 0x4000).wrapping_sub(1)) as u16;
                let size = self.rom_size as usize;
                (&mut self.rom[..size], bank)
            }
            DirectAccess::Ram => {
                let bank = self.cgb_ram_bank as u16;
                let size = self.ram_size as usize;
                (&mut self.ram[..size], bank)
            }
            DirectAccess::CartRam => {
                let bank = (self.mbc_ram_bank as u32 & (self.mbc_ram_size / 0x2000).wrapping_sub(1))
                    as u16;
                let size = self.mbc_ram_size as usize;
                (&mut self.mbc_ram[..size], bank)
            }
            DirectAccess::Vram => {
                let bank = self.cgb_vram_bank as u16;
                let size = self.vram_size as usize;
                (&mut self.vram[..size], bank)
            }
            DirectAccess::Hram => (&mut self.hram[..], 0),
            DirectAccess::Io => (&mut self.io_registers[..], 0),
            DirectAccess::BootRom => {
                let size = if self.is_cgb() { self.boot_rom.len() } else { 0x100 };
                (&mut self.boot_rom[..size], 0)
            }
            DirectAccess::Oam => (&mut self.oam[..], 0),
            DirectAccess::Bgp => (&mut self.background_palettes_data[..], 0),
            DirectAccess::Obp => (&mut self.object_palettes_data[..], 0),
            DirectAccess::Ie => (core::slice::from_mut(&mut self.interrupt_enable), 0),
        }
    }

    /// `GB_get_registers`.
    pub(crate) fn get_registers(&mut self) -> &mut [u16; REGISTERS_16_BIT] {
        &mut self.registers
    }

    /// `GB_set_clock_multiplier`.
    pub(crate) fn set_clock_multiplier(&mut self, multiplier: f64) {
        if multiplier != self.clock_multiplier {
            self.clock_multiplier = multiplier;
            self.update_clock_rate();
        }
    }

    /// `GB_get_clock_rate`.
    pub(crate) fn get_clock_rate(&self) -> u32 {
        self.clock_rate
    }

    /// `GB_get_unmultiplied_clock_rate`.
    pub(crate) fn get_unmultiplied_clock_rate(&self) -> u32 {
        self.unmultiplied_clock_rate
    }

    /// `GB_update_clock_rate`.
    pub(crate) fn update_clock_rate(&mut self) {
        // Left out: the Super Game Boy's PAL and NTSC frequencies.
        self.unmultiplied_clock_rate = CPU_FREQUENCY;

        self.clock_rate = (self.unmultiplied_clock_rate as f64 * self.clock_multiplier) as u32;
        self.set_sample_rate(self.apu_output.sample_rate);
    }

    /// `GB_time_to_alarm`. `time(NULL) % 60` is the console's own clock
    /// (PORTING.md, "Time").
    pub(crate) fn time_to_alarm(&self) -> u32 {
        if self.cartridge_type.mbc_type != MbcType::Huc3 {
            return 0;
        }
        if !self.huc3.alarm_enabled {
            return 0;
        }
        if self.huc3.alarm_days & 0x2000 == 0 {
            return 0;
        }
        let current_time = ((self.huc3.days & 0x1FFF) as u64 * 24 * 60 * 60
            + self.huc3.minutes as u64 * 60
            + (self.last_rtc_second % 60)) as u32;
        let alarm_time = ((self.huc3.alarm_days & 0x1FFF) as u32 * 24 * 60 * 60)
            .wrapping_add((self.huc3.alarm_minutes as u32).wrapping_mul(60));
        if current_time > alarm_time {
            return 0;
        }
        alarm_time - current_time
    }

    /// `GB_rom_supports_alarms`.
    pub(crate) fn rom_supports_alarms(&self) -> bool {
        self.cartridge_type.mbc_type == MbcType::Huc3
    }

    /// `GB_has_accelerometer`.
    pub(crate) fn has_accelerometer(&self) -> bool {
        self.cartridge_type.mbc_type == MbcType::Mbc7
    }

    /// `GB_set_accelerometer_values`.
    pub(crate) fn set_accelerometer_values(&mut self, x: f64, y: f64) {
        self.accelerometer_x = x;
        self.accelerometer_y = y;
    }

    /// `GB_set_open_bus_decay_time`.
    pub(crate) fn set_open_bus_decay_time(&mut self, decay: u32) {
        self.data_bus_decay = decay;
    }

    /// `GB_get_rom_title`: the header's title, up to its first byte that is not
    /// printable ASCII, padded with zeros.
    pub(crate) fn get_rom_title(&self, title: &mut [u8; 17]) {
        title.fill(0);
        if self.rom_size >= 0x4000 {
            for i in 0..0x10 {
                if self.rom[0x134 + i] < 0x20 || self.rom[0x134 + i] >= 0x80 {
                    break;
                }
                title[i] = self.rom[0x134 + i];
            }
        }
    }

    /// `GB_get_battery_dirty`.
    pub(crate) fn get_battery_dirty(&self) -> bool {
        if self.save_battery_size() == 0 {
            return false;
        }
        self.battery_dirty
    }

    /// `GB_clear_battery_dirty`.
    pub(crate) fn clear_battery_dirty(&mut self) {
        self.battery_dirty = false;
    }

    /// `GB_get_rom_crc32`: the CRC-32 (IEEE 802.3) of the ROM as loaded, padding
    /// included.
    pub(crate) fn get_rom_crc32(&self) -> u32 {
        let mut ret: u32 = 0xFFFF_FFFF;
        for byte in &self.rom[..self.rom_size as usize] {
            ret = CRC32_TABLE[((ret ^ *byte as u32) & 0xFF) as usize] ^ (ret >> 8);
        }
        !ret
    }
}

/// The `table` of `GB_get_rom_crc32`: the reflected CRC-32 table of polynomial
/// 0xEDB88320, the same 256 values that SameBoy lists.
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// `rounded_rom_size`: rounded up to a bank, then to a power of two, at least 0x8000.
fn rounded_rom_size(size: usize) -> usize {
    let mut size = size.wrapping_add(0x3FFF) & !0x3FFF; /* Round to bank */
    /* And then round to a power of two */
    while size & size.wrapping_sub(1) != 0 {
        /* I promise this works. */
        size |= size >> 1;
        size = size.wrapping_add(1);
    }
    if size < 0x8000 {
        size = 0x8000;
    }
    size
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mbc::{CART_DEFS, TPP1_CART};

    /// A console as `memset` leaves it, with a cartridge of this header type and
    /// RAM size, and no ROM beyond the header.
    fn with_cartridge(cartridge: Cartridge, mbc_ram_size: u32) -> Gb {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = cartridge;
        gb.rom_size = 0x8000;
        gb.rom = vec![0xFF; 0x8000];
        gb.mbc_ram_size = mbc_ram_size;
        gb.mbc_ram = vec![0; mbc_ram_size as usize];
        gb
    }

    #[test]
    fn a_rom_is_rounded_up_to_a_power_of_two_banks_and_at_least_32_kib() {
        assert_eq!(rounded_rom_size(0), 0x8000);
        assert_eq!(rounded_rom_size(1), 0x8000);
        assert_eq!(rounded_rom_size(0x8000), 0x8000);
        assert_eq!(rounded_rom_size(0x8001), 0x10000);
        assert_eq!(rounded_rom_size(0x14000), 0x20000);
        assert_eq!(rounded_rom_size(0x100000), 0x100000);
    }

    #[test]
    fn the_crc32_table_is_the_one_sameboy_lists() {
        assert_eq!(CRC32_TABLE[0], 0x0000_0000);
        assert_eq!(CRC32_TABLE[1], 0x7707_3096);
        assert_eq!(CRC32_TABLE[128], 0xEDB8_8320);
        assert_eq!(CRC32_TABLE[255], 0x2D02_EF8D);
    }

    #[test]
    fn the_rom_crc32_is_the_standard_crc32() {
        let mut gb = Gb::zeroed();
        gb.rom = b"123456789".to_vec();
        gb.rom_size = 9;
        assert_eq!(gb.get_rom_crc32(), 0xCBF4_3926);
    }

    #[test]
    fn the_title_stops_at_the_first_byte_that_is_not_printable() {
        let mut gb = with_cartridge(CART_DEFS[0], 0);
        gb.rom[0x134..0x144].copy_from_slice(b"MADE UP TITLE\0XY");
        let mut title = [0xAA; 17];
        gb.get_rom_title(&mut title);
        assert_eq!(&title, b"MADE UP TITLE\0\0\0\0");
    }

    #[test]
    fn a_cartridge_without_a_battery_saves_nothing() {
        let gb = with_cartridge(CART_DEFS[0x02], 0x2000);
        assert_eq!(gb.save_battery_size(), 0);
        let mut buffer = [0u8; 4];
        assert_eq!(gb.save_battery_to_buffer(&mut buffer), 0);
    }

    #[test]
    fn a_battery_buffer_that_is_too_small_is_refused() {
        let gb = with_cartridge(CART_DEFS[0x03], 0x2000);
        let mut buffer = vec![0u8; 0x1FFF];
        assert_eq!(gb.save_battery_to_buffer(&mut buffer), EIO);
    }

    #[test]
    fn an_mbc3_save_is_its_ram_then_the_rtc_in_the_48_byte_vba_layout() {
        let mut gb = with_cartridge(CART_DEFS[0x10], 0x2000);
        gb.mbc_ram[0] = 0x12;
        gb.mbc_ram[0x1FFF] = 0x34;
        gb.rtc_real.data = [1, 2, 3, 4, 5];
        gb.rtc_latched.data = [6, 7, 8, 9, 10];
        gb.last_rtc_second = 900_000_000;
        assert_eq!(gb.save_battery_size(), 0x2000 + 48);

        let mut save = vec![0xEEu8; 0x2000 + 48];
        assert_eq!(gb.save_battery_to_buffer(&mut save), 0);
        assert_eq!((save[0], save[0x1FFF]), (0x12, 0x34));
        let rtc = &save[0x2000..];
        assert_eq!(&rtc[0..8], &[1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(rtc[16], 5);
        assert_eq!(rtc[20], 6);
        assert_eq!(rtc[36], 10);
        assert_eq!(&rtc[40..48], &900_000_000u64.to_le_bytes());

        let mut loaded = with_cartridge(CART_DEFS[0x10], 0x2000);
        loaded.load_battery_from_buffer(&save);
        assert_eq!(loaded.mbc_ram, gb.mbc_ram);
        assert_eq!(loaded.rtc_real, gb.rtc_real);
        assert_eq!(loaded.rtc_latched, gb.rtc_latched);
        assert_eq!(loaded.last_rtc_second, 900_000_000);
    }

    #[test]
    fn a_save_without_rtc_data_resets_the_rtc_and_hints_the_game() {
        let mut gb = with_cartridge(CART_DEFS[0x10], 0x2000);
        gb.last_rtc_second = 900_000_000;
        gb.load_battery_from_buffer(&[0x42; 0x2000]);
        assert_eq!(gb.mbc_ram, vec![0x42; 0x2000]);
        assert_eq!(gb.last_rtc_second, RTC_EPOCH);
        assert_eq!(gb.rtc_real.data[RTC_HIGH] & 0x80, 0x80);
    }

    #[test]
    fn rtc_data_from_before_1997_is_not_taken_as_rtc_data() {
        let mut gb = with_cartridge(CART_DEFS[0x10], 0);
        let mut save = [0u8; 44];
        save[40..44].copy_from_slice(&1000u32.to_le_bytes());
        gb.load_battery_from_buffer(&save);
        assert_eq!(gb.last_rtc_second, RTC_EPOCH);
    }

    #[test]
    fn a_tpp1_save_ends_with_its_magic_version_and_swapped_rtc_bytes() {
        let mut gb = with_cartridge(TPP1_CART, 0x2000);
        gb.rom[0x153] = 8;
        gb.tpp1_mr4 = 4;
        gb.rtc_real.data = [10, 20, 30, 40, 0];
        gb.last_rtc_second = 0x0102_0304_0506_0708;
        let mut save = vec![0u8; gb.save_battery_size() as usize];
        assert_eq!(save.len(), 0x2000 + 20);
        assert_eq!(gb.save_battery_to_buffer(&mut save), 0);
        let rtc = &save[0x2000..];
        assert_eq!(&rtc[0..8], b"TPP1\x01\x00\x04\x00");
        assert_eq!(&rtc[8..16], &0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(&rtc[16..20], &[40, 30, 20, 10]);

        let mut loaded = with_cartridge(TPP1_CART, 0x2000);
        loaded.load_battery_from_buffer(&save);
        assert_eq!(loaded.tpp1_mr4, 4);
        assert_eq!(&loaded.rtc_real.data[0..4], &[10, 20, 30, 40]);
        assert_eq!(loaded.last_rtc_second, 0x0102_0304_0506_0708);
    }

    #[test]
    fn a_huc3_save_keeps_its_clock_and_alarm() {
        let mut gb = with_cartridge(CART_DEFS[0xFE], 0x2000);
        gb.huc3.minutes = 0x123;
        gb.huc3.days = 1;
        gb.huc3.alarm_minutes = 0x78;
        gb.huc3.alarm_days = 0x2009;
        gb.huc3.alarm_enabled = true;
        gb.last_rtc_second = RTC_EPOCH + 61;
        let mut save = vec![0u8; gb.save_battery_size() as usize];
        assert_eq!(save.len(), 0x2000 + 17);
        assert_eq!(gb.save_battery_to_buffer(&mut save), 0);

        let mut loaded = with_cartridge(CART_DEFS[0xFE], 0x2000);
        loaded.load_battery_from_buffer(&save);
        assert_eq!(loaded.huc3, gb.huc3);
        assert_eq!(loaded.last_rtc_second, RTC_EPOCH + 61);
        assert!(loaded.time_to_alarm() > 0);
    }

    #[test]
    fn the_serial_port_shifts_in_eight_external_bits_then_interrupts() {
        let mut gb = Gb::zeroed();
        gb.io_registers[IO_SC as usize] = 0x80;
        for _ in 0..7 {
            gb.serial_set_data_bit(true);
        }
        assert_eq!(gb.io_registers[IO_IF as usize] & 8, 0);
        gb.serial_set_data_bit(false);
        assert_eq!(gb.io_registers[IO_SB as usize], 0xFE);
        assert_eq!(gb.io_registers[IO_SC as usize], 0);
        assert_eq!(gb.io_registers[IO_IF as usize] & 8, 8);
    }

    #[test]
    fn a_boot_rom_shorter_than_the_space_is_padded_with_ff() {
        let mut gb = Gb::zeroed();
        gb.load_boot_rom_from_buffer(&[1, 2, 3]);
        assert_eq!(&gb.boot_rom[0..4], &[1, 2, 3, 0xFF]);
        assert_eq!(gb.boot_rom[0x8FF], 0xFF);
    }
}

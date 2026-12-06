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
use crate::display::{ColorCorrectionMode, Fifo, Palette, VblankType};
use crate::joypad::{FauxAnalog, KEY_MAX};
use crate::mbc::{Cartridge, Huc1, Huc3, Mbc1, Mbc1Wiring, Mbc2, Mbc3, Mbc5, Mbc7, Mmm01, Tpp1};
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
/// `memset(gb, 0, sizeof(*gb))`), the [`Section`] names and `Gb::clear_section`
/// (`memset(GB_GET_SECTION(gb, name), 0, GB_SECTION_SIZE(name))`). Every field is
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
        }
    ) => {
        $(#[$struct_meta])*
        pub struct $name {
            $( $( $(#[$field_meta])* pub(crate) $field: $ty, )* )*
        }

        /// SameBoy's `GB_SECTION`s, by their C names.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Section {
            $(
                #[doc = concat!("`GB_SECTION(", stringify!($section), ", ...)`.")]
                $section,
            )*
        }

        impl $name {
            /// Every field as SameBoy's `memset(gb, 0, sizeof(*gb))` leaves it:
            /// zero, false, empty, or the enum's zero value.
            pub(crate) fn zeroed() -> Self {
                Self { $( $( $field: $zero, )* )* }
            }

            /// Sets every field of one section as `zeroed` has it.
            pub(crate) fn clear_section(&mut self, section: Section) {
                match section {
                    $( Section::$section => { $( self.$field = $zero; )* } )*
                }
            }
        }
    };
}

/// The sections that a reset clears (`memset(gb, 0, GB_SECTION_OFFSET(unsaved))`),
/// in their order. `reset_internal` keeps `rtc` across it, as SameBoy does.
pub(crate) const SAVED_SECTIONS: [Section; 8] = [
    Section::core_state,
    Section::dma,
    Section::mbc,
    Section::hram,
    Section::timing,
    Section::apu,
    Section::rtc,
    Section::video,
];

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
        section unsaved {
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

            // Statics of SameBoy's C files, which are per console here.
            /// `seed` in random.c.
            random_seed: u64 = 0,
            /// `enabled` in random.c (true in SameBoy before anything sets it).
            random_enabled: bool = false,
            /// `noise_seed` in camera.c.
            camera_noise_seed: u32 = 0,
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

// gb.c
impl Gb {
    /// `GB_init`: a console of this model, turned on and reset. SameBoy fills a
    /// `GB_gameboy_t` that its caller allocated; here the console is returned.
    /// Besides SameBoy's settings it allocates `screen` and sets
    /// `random_enabled = true` and `last_rtc_second = RTC_EPOCH`.
    pub(crate) fn init(model: Model) -> Gb {
        todo!("port gb.c: GB_init")
    }

    /// `GB_get_model`.
    pub(crate) fn get_model(&self) -> Model {
        self.model
    }

    pub(crate) fn load_boot_rom_from_buffer(&mut self, buffer: &[u8]) {
        todo!("port gb.c: GB_load_boot_rom_from_buffer")
    }

    pub(crate) fn load_rom_from_buffer(&mut self, buffer: &[u8]) {
        todo!("port gb.c: GB_load_rom_from_buffer")
    }

    fn fill_tpp1_save_data(&self, data: &mut Tpp1RtcSave) {
        todo!("port gb.c: fill_tpp1_save_data")
    }

    pub(crate) fn save_battery_size(&mut self) -> i32 {
        todo!("port gb.c: GB_save_battery_size")
    }

    pub(crate) fn save_battery_to_buffer(&mut self, buffer: &mut [u8]) -> i32 {
        todo!("port gb.c: GB_save_battery_to_buffer")
    }

    fn load_tpp1_save_data(&mut self, data: &Tpp1RtcSave) {
        todo!("port gb.c: load_tpp1_save_data")
    }

    pub(crate) fn load_battery_from_buffer(&mut self, buffer: &[u8]) {
        todo!("port gb.c: GB_load_battery_from_buffer")
    }

    pub(crate) fn run(&mut self) -> u32 {
        todo!("port gb.c: GB_run")
    }

    pub(crate) fn run_frame(&mut self) -> u64 {
        todo!("port gb.c: GB_run_frame")
    }

    pub(crate) fn get_pixels_output(&self) -> &[u32] {
        todo!("port gb.c: GB_get_pixels_output")
    }

    pub(crate) fn set_infrared_input(&mut self, state: bool) {
        todo!("port gb.c: GB_set_infrared_input")
    }

    pub(crate) fn serial_get_data_bit(&mut self) -> bool {
        todo!("port gb.c: GB_serial_get_data_bit")
    }

    pub(crate) fn serial_set_data_bit(&mut self, data: bool) {
        todo!("port gb.c: GB_serial_set_data_bit")
    }

    /// `GB_is_cgb`.
    pub(crate) fn is_cgb(&self) -> bool {
        self.model >= Model::Cgb0
    }

    /// `GB_is_cgb_in_cgb_mode`.
    pub(crate) fn is_cgb_in_cgb_mode(&self) -> bool {
        self.cgb_mode
    }

    pub(crate) fn set_rendering_disabled(&mut self, disabled: bool) {
        todo!("port gb.c: GB_set_rendering_disabled")
    }

    fn reset_ram(&mut self) {
        todo!("port gb.c: reset_ram")
    }

    fn request_boot_rom(&mut self) {
        todo!(
            "port gb.c: request_boot_rom (stores the type in self.boot_rom_type instead of calling back)"
        )
    }

    fn reset_internal(&mut self, quick: bool) {
        todo!("port gb.c: GB_reset_internal")
    }

    pub(crate) fn reset(&mut self) {
        todo!("port gb.c: GB_reset")
    }

    pub(crate) fn quick_reset(&mut self) {
        todo!("port gb.c: GB_quick_reset")
    }

    pub(crate) fn switch_model_and_reset(&mut self, model: Model) {
        todo!("port gb.c: GB_switch_model_and_reset")
    }

    /// `GB_get_direct_access`: the memory and its current bank. The size is the
    /// slice's length.
    pub(crate) fn get_direct_access(&mut self, access: DirectAccess) -> (&mut [u8], u16) {
        todo!("port gb.c: GB_get_direct_access")
    }

    pub(crate) fn get_registers(&mut self) -> &mut [u16; REGISTERS_16_BIT] {
        todo!("port gb.c: GB_get_registers")
    }

    pub(crate) fn set_clock_multiplier(&mut self, multiplier: f64) {
        todo!("port gb.c: GB_set_clock_multiplier")
    }

    /// `GB_get_clock_rate`.
    pub(crate) fn get_clock_rate(&self) -> u32 {
        self.clock_rate
    }

    /// `GB_get_unmultiplied_clock_rate`.
    pub(crate) fn get_unmultiplied_clock_rate(&self) -> u32 {
        self.unmultiplied_clock_rate
    }

    pub(crate) fn update_clock_rate(&mut self) {
        todo!("port gb.c: GB_update_clock_rate")
    }

    pub(crate) fn time_to_alarm(&mut self) -> u32 {
        todo!("port gb.c: GB_time_to_alarm (time(NULL) is self.last_rtc_second, see PORTING.md)")
    }

    pub(crate) fn rom_supports_alarms(&mut self) -> bool {
        todo!("port gb.c: GB_rom_supports_alarms")
    }

    pub(crate) fn has_accelerometer(&mut self) -> bool {
        todo!("port gb.c: GB_has_accelerometer")
    }

    pub(crate) fn set_accelerometer_values(&mut self, x: f64, y: f64) {
        todo!("port gb.c: GB_set_accelerometer_values")
    }

    pub(crate) fn set_open_bus_decay_time(&mut self, decay: u32) {
        todo!("port gb.c: GB_set_open_bus_decay_time")
    }

    pub(crate) fn get_rom_title(&self, title: &mut [u8; 17]) {
        todo!("port gb.c: GB_get_rom_title")
    }

    pub(crate) fn get_battery_dirty(&mut self) -> bool {
        todo!("port gb.c: GB_get_battery_dirty")
    }

    pub(crate) fn clear_battery_dirty(&mut self) {
        todo!("port gb.c: GB_clear_battery_dirty")
    }

    pub(crate) fn get_rom_crc32(&mut self) -> u32 {
        todo!("port gb.c: GB_get_rom_crc32")
    }
}

/// `rounded_rom_size`: rounded up to a bank, then to a power of two, at least 0x8000.
fn rounded_rom_size(size: usize) -> usize {
    todo!("port gb.c: rounded_rom_size")
}

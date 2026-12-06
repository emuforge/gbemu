//! Cartridges: the table of cartridge types from the header, choosing the
//! mapper and its RAM, and mapping ROM and RAM banks from the mapper's registers.
//!
//! Ported from SameBoy's `Core/mbc.c` and `Core/mbc.h` (MIT). The mappers'
//! registers are written in `memory.rs` (`write_mbc`), as in SameBoy.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/mbc.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;

/// The mapper of a `GB_cartridge_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MbcType {
    /// `GB_NO_MBC`.
    #[default]
    NoMbc,
    /// `GB_MBC1`.
    Mbc1,
    /// `GB_MBC2`.
    Mbc2,
    /// `GB_MBC3`.
    Mbc3,
    /// `GB_MBC5`.
    Mbc5,
    /// `GB_MBC7`.
    Mbc7,
    /// `GB_MMM01`.
    Mmm01,
    /// `GB_HUC1`.
    Huc1,
    /// `GB_HUC3`.
    Huc3,
    /// `GB_TPP1`.
    Tpp1,
    /// `GB_CAMERA`.
    Camera,
}

/// `GB_cartridge_t`. SameBoy points `gb->cartridge_type` into `GB_cart_defs`;
/// [`Gb::cartridge_type`] is a copy of the entry. Where SameBoy steps the pointer
/// to the next entry (`gb->cartridge_type++` in `GB_configure_cart`), the port
/// keeps the entry's index and copies `CART_DEFS[index + 1]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cartridge {
    /// `mbc_type`.
    pub(crate) mbc_type: MbcType,
    /// `has_ram`.
    pub(crate) has_ram: bool,
    /// `has_battery`.
    pub(crate) has_battery: bool,
    /// `has_rtc`.
    pub(crate) has_rtc: bool,
    /// `has_rumble`.
    pub(crate) has_rumble: bool,
}

impl Cartridge {
    /// An entry that `GB_cart_defs` leaves zero: no mapper, nothing on the cartridge.
    pub(crate) const NONE: Cartridge = cart(MbcType::NoMbc, false, false, false, false);
}

const fn cart(
    mbc_type: MbcType,
    has_ram: bool,
    has_battery: bool,
    has_rtc: bool,
    has_rumble: bool,
) -> Cartridge {
    Cartridge { mbc_type, has_ram, has_battery, has_rtc, has_rumble }
}

/// `GB_cart_defs`: the cartridge type byte of the header (0x147) to its parts.
/// From http://gbdev.gg8.se/wiki/articles/The_Cartridge_Header#0147_-_Cartridge_Type
pub(crate) const CART_DEFS: [Cartridge; 256] = {
    use MbcType::*;
    let mut defs = [Cartridge::NONE; 256];
    //                    MBC     RAM    BAT.   RTC    RUMB.
    defs[0x00] = cart(NoMbc, false, false, false, false); // 00h  ROM ONLY
    defs[0x01] = cart(Mbc1, false, false, false, false); // 01h  MBC1
    defs[0x02] = cart(Mbc1, true, false, false, false); // 02h  MBC1+RAM
    defs[0x03] = cart(Mbc1, true, true, false, false); // 03h  MBC1+RAM+BATTERY
    defs[0x05] = cart(Mbc2, true, false, false, false); // 05h  MBC2
    defs[0x06] = cart(Mbc2, true, true, false, false); // 06h  MBC2+BATTERY
    defs[0x08] = cart(NoMbc, true, false, false, false); // 08h  ROM+RAM
    defs[0x09] = cart(NoMbc, true, true, false, false); // 09h  ROM+RAM+BATTERY
    defs[0x0B] = cart(Mmm01, false, false, false, false); // 0Bh  MMM01
    defs[0x0C] = cart(Mmm01, true, false, false, false); // 0Ch  MMM01+RAM
    defs[0x0D] = cart(Mmm01, true, true, false, false); // 0Dh  MMM01+RAM+BATTERY
    defs[0x0F] = cart(Mbc3, false, true, true, false); // 0Fh  MBC3+TIMER+BATTERY
    defs[0x10] = cart(Mbc3, true, true, true, false); // 10h  MBC3+TIMER+RAM+BATTERY
    defs[0x11] = cart(Mbc3, false, false, false, false); // 11h  MBC3
    defs[0x12] = cart(Mbc3, true, false, false, false); // 12h  MBC3+RAM
    defs[0x13] = cart(Mbc3, true, true, false, false); // 13h  MBC3+RAM+BATTERY
    defs[0x19] = cart(Mbc5, false, false, false, false); // 19h  MBC5
    defs[0x1A] = cart(Mbc5, true, false, false, false); // 1Ah  MBC5+RAM
    defs[0x1B] = cart(Mbc5, true, true, false, false); // 1Bh  MBC5+RAM+BATTERY
    defs[0x1C] = cart(Mbc5, false, false, false, true); // 1Ch  MBC5+RUMBLE
    defs[0x1D] = cart(Mbc5, true, false, false, true); // 1Dh  MBC5+RUMBLE+RAM
    defs[0x1E] = cart(Mbc5, true, true, false, true); // 1Eh  MBC5+RUMBLE+RAM+BATTERY
    defs[0x22] = cart(Mbc7, true, true, false, false); // 22h  MBC7+ACCEL+EEPROM
    defs[0xFC] = cart(Camera, true, true, false, false); // FCh  POCKET CAMERA
    defs[0xFD] = cart(NoMbc, false, false, false, false); // FDh  BANDAI TAMA5 (Todo: Not supported)
    defs[0xFE] = cart(Huc3, true, true, true, false); // FEh  HuC3
    defs[0xFF] = cart(Huc1, true, true, false, false); // FFh  HuC1+RAM+BATTERY
    defs
};

/// The `static const GB_cartridge_t tpp1` of `GB_configure_cart`.
pub(crate) const TPP1_CART: Cartridge = cart(MbcType::Tpp1, true, true, true, true);

/// `mbc1_wiring`. MBC1 has at least 3 types of wiring; two are supported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mbc1Wiring {
    /// `GB_STANDARD_MBC1_WIRING`.
    #[default]
    Standard,
    /// `GB_MBC1M_WIRING`.
    Mbc1m,
}

// The members of the mappers' union in GB_gameboy_t. C bit fields are plain
// fields here, with their width in the comment: a write to one MUST be masked to
// that width (`self.mbc1.bank_low = value & 0x1F`), as C truncates it, and a bool
// of width 1 takes `value & 1 != 0`.

/// `mbc1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mbc1 {
    /// 5 bits.
    pub(crate) bank_low: u8,
    /// 2 bits.
    pub(crate) bank_high: u8,
    /// 1 bit (`uint8_t mode:1`).
    pub(crate) mode: u8,
}

/// `mbc2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mbc2 {
    /// 4 bits.
    pub(crate) rom_bank: u8,
}

/// `mbc3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mbc3 {
    /// 8 bits.
    pub(crate) rom_bank: u8,
    /// 3 bits.
    pub(crate) ram_bank: u8,
    /// 1 bit.
    pub(crate) rtc_mapped: bool,
}

/// `mbc5`, also used for GB_CAMERA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mbc5 {
    /// 8 bits.
    pub(crate) rom_bank_low: u8,
    /// 1 bit.
    pub(crate) rom_bank_high: u8,
    /// 4 bits.
    pub(crate) ram_bank: u8,
}

/// `mbc7`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mbc7 {
    /// `x_latch`.
    pub(crate) x_latch: u16,
    /// `y_latch`.
    pub(crate) y_latch: u16,
    /// `rom_bank`.
    pub(crate) rom_bank: u8,
    /// 1 bit.
    pub(crate) latch_ready: bool,
    /// 1 bit.
    pub(crate) eeprom_do: bool,
    /// 1 bit.
    pub(crate) eeprom_di: bool,
    /// 1 bit.
    pub(crate) eeprom_clk: bool,
    /// 1 bit.
    pub(crate) eeprom_cs: bool,
    /// 11 bits.
    pub(crate) eeprom_command: u16,
    /// `read_bits`.
    pub(crate) read_bits: u16,
    /// 5 bits.
    pub(crate) argument_bits_left: u8,
    /// 1 bit.
    pub(crate) secondary_ram_enable: bool,
    /// 1 bit.
    pub(crate) eeprom_write_enabled: bool,
}

/// `mmm01`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mmm01 {
    /// 5 bits.
    pub(crate) rom_bank_low: u8,
    /// 2 bits.
    pub(crate) rom_bank_mid: u8,
    /// 1 bit.
    pub(crate) mbc1_mode: bool,
    /// 4 bits.
    pub(crate) rom_bank_mask: u8,
    /// 2 bits.
    pub(crate) rom_bank_high: u8,
    /// 2 bits.
    pub(crate) ram_bank_low: u8,
    /// 2 bits.
    pub(crate) ram_bank_high: u8,
    /// 2 bits.
    pub(crate) ram_bank_mask: u8,
    /// 1 bit.
    pub(crate) locked: bool,
    /// 1 bit.
    pub(crate) mbc1_mode_disable: bool,
    /// 1 bit.
    pub(crate) multiplex_mode: bool,
}

/// `huc1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Huc1 {
    /// 6 bits.
    pub(crate) bank_low: u8,
    /// 3 bits.
    pub(crate) bank_high: u8,
    /// 1 bit.
    pub(crate) ir_mode: bool,
}

/// `huc3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Huc3 {
    /// 7 bits (then 1 bit of padding).
    pub(crate) rom_bank: u8,
    /// 4 bits.
    pub(crate) ram_bank: u8,
    /// 4 bits.
    pub(crate) mode: u8,
    /// `minutes`.
    pub(crate) minutes: u16,
    /// `days`.
    pub(crate) days: u16,
    /// `alarm_minutes`.
    pub(crate) alarm_minutes: u16,
    /// `alarm_days`.
    pub(crate) alarm_days: u16,
    /// `access_index`.
    pub(crate) access_index: u8,
    /// `alarm_enabled`.
    pub(crate) alarm_enabled: bool,
    /// `read`.
    pub(crate) read: u8,
    /// `access_flags`.
    pub(crate) access_flags: u8,
}

/// `tpp1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tpp1 {
    /// `rom_bank`.
    pub(crate) rom_bank: u16,
    /// `ram_bank`.
    pub(crate) ram_bank: u8,
    /// `mode`.
    pub(crate) mode: u8,
}

// mbc.c
impl Gb {
    pub(crate) fn update_mbc_mappings(&mut self) {
        todo!("port mbc.c: GB_update_mbc_mappings")
    }

    pub(crate) fn configure_cart(&mut self) {
        todo!(
            "port mbc.c: GB_configure_cart (memset of the mbc section is self.clear_section(Section::mbc))"
        )
    }

    pub(crate) fn reset_mbc(&mut self) {
        todo!("port mbc.c: GB_reset_mbc")
    }
}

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
        match self.cartridge_type.mbc_type {
            MbcType::NoMbc => {}
            MbcType::Mbc1 => match self.mbc1_wiring {
                Mbc1Wiring::Standard => {
                    self.mbc_rom_bank =
                        self.mbc1.bank_low as u16 | ((self.mbc1.bank_high as u16) << 5);
                    if self.mbc1.mode == 0 {
                        self.mbc_ram_bank = 0;
                        self.mbc_rom0_bank = 0;
                    } else {
                        self.mbc_ram_bank = self.mbc1.bank_high;
                        self.mbc_rom0_bank = (self.mbc1.bank_high as u16) << 5;
                    }
                    if (self.mbc_rom_bank & 0x1F) == 0 {
                        self.mbc_rom_bank += 1;
                    }
                }
                Mbc1Wiring::Mbc1m => {
                    self.mbc_rom_bank =
                        (self.mbc1.bank_low as u16 & 0xF) | ((self.mbc1.bank_high as u16) << 4);
                    if self.mbc1.mode == 0 {
                        self.mbc_ram_bank = 0;
                        self.mbc_rom0_bank = 0;
                    } else {
                        self.mbc_rom0_bank = (self.mbc1.bank_high as u16) << 4;
                        self.mbc_ram_bank = 0;
                    }
                    if (self.mbc1.bank_low & 0x1F) == 0 {
                        self.mbc_rom_bank += 1;
                    }
                }
            },
            MbcType::Mbc2 => {
                self.mbc_rom_bank = self.mbc2.rom_bank as u16;
                if (self.mbc_rom_bank & 0xF) == 0 {
                    self.mbc_rom_bank = 1;
                }
            }
            MbcType::Mbc3 => {
                self.mbc_rom_bank = self.mbc3.rom_bank as u16;
                self.mbc_ram_bank = self.mbc3.ram_bank;
                if !self.is_mbc30 {
                    self.mbc_rom_bank &= 0x7F;
                }
                if self.mbc_rom_bank == 0 {
                    self.mbc_rom_bank = 1;
                }
            }
            MbcType::Mbc5 | MbcType::Camera => {
                self.mbc_rom_bank =
                    self.mbc5.rom_bank_low as u16 | ((self.mbc5.rom_bank_high as u16) << 8);
                self.mbc_ram_bank = self.mbc5.ram_bank;
            }
            MbcType::Mbc7 => {
                self.mbc_rom_bank = self.mbc7.rom_bank as u16;
            }
            MbcType::Mmm01 => {
                if self.mmm01.locked {
                    let mmm01 = self.mmm01;
                    if mmm01.multiplex_mode {
                        self.mbc_rom0_bank = (mmm01.rom_bank_low as u16
                            & ((mmm01.rom_bank_mask as u16) << 1))
                            | ((if mmm01.mbc1_mode { 0 } else { mmm01.ram_bank_low as u16 }) << 5)
                            | ((mmm01.rom_bank_high as u16) << 7);
                        self.mbc_rom_bank = mmm01.rom_bank_low as u16
                            | ((mmm01.ram_bank_low as u16) << 5)
                            | ((mmm01.rom_bank_high as u16) << 7);
                        self.mbc_ram_bank = mmm01.rom_bank_mid | (mmm01.ram_bank_high << 2);
                    } else {
                        self.mbc_rom0_bank = (mmm01.rom_bank_low as u16
                            & ((mmm01.rom_bank_mask as u16) << 1))
                            | ((mmm01.rom_bank_mid as u16) << 5)
                            | ((mmm01.rom_bank_high as u16) << 7);
                        self.mbc_rom_bank = mmm01.rom_bank_low as u16
                            | ((mmm01.rom_bank_mid as u16) << 5)
                            | ((mmm01.rom_bank_high as u16) << 7);
                        // SameBoy's two branches on mbc1_mode are the same.
                        self.mbc_ram_bank = mmm01.ram_bank_low | (mmm01.ram_bank_high << 2);
                    }
                    if self.mbc_rom_bank == self.mbc_rom0_bank {
                        self.mbc_rom_bank = self.mbc_rom_bank.wrapping_add(1);
                    }
                } else {
                    self.mbc_rom_bank = 0xFFFF; // -1
                    self.mbc_rom0_bank = 0xFFFE; // -2
                }
            }
            MbcType::Huc1 => {
                self.mbc_rom_bank = self.huc1.bank_low as u16;
                self.mbc_ram_bank = self.huc1.bank_high;
            }
            MbcType::Huc3 => {
                self.mbc_rom_bank = self.huc3.rom_bank as u16;
                self.mbc_ram_bank = self.huc3.ram_bank;
            }
            MbcType::Tpp1 => {
                self.mbc_rom_bank = self.tpp1.rom_bank;
                self.mbc_ram_bank = self.tpp1.ram_bank;
                self.mbc_ram_enable = (self.tpp1.mode == 2) || (self.tpp1.mode == 3);
            }
        }
    }

    /// `GB_configure_cart`: chooses the mapper and its RAM from the header of
    /// `rom`, which is `rom_size` bytes long (a power of two, at least 0x8000).
    pub(crate) fn configure_cart(&mut self) {
        self.clear_section(Section::mbc);
        // SameBoy points cartridge_type into GB_cart_defs and may step it to the
        // next entry below; `index` is where it points.
        let mut index = self.rom[0x147] as usize;
        self.cartridge_type = CART_DEFS[index];
        let rom_size = self.rom_size as usize;
        if self.cartridge_type.mbc_type == MbcType::Mmm01 {
            // The last 0x8000 bytes are the menu, which the MMM01 maps first.
            self.rom.rotate_left(0x8000);
        } else if rom_size > 0x8000 {
            let maybe_mmm01_index = self.rom[rom_size - 0x8000 + 0x147] as usize;
            if self.rom[0x104..0x134]
                == self.rom[rom_size - 0x8000 + 0x104..rom_size - 0x8000 + 0x134]
            {
                if CART_DEFS[maybe_mmm01_index].mbc_type == MbcType::Mmm01 {
                    index = maybe_mmm01_index;
                    self.cartridge_type = CART_DEFS[index];
                } else if self.rom[rom_size - 0x8000 + 0x147] == 0x11 {
                    self.attributed_log(
                        LOG_WARNING,
                        format_args!(
                            "ROM header reports MBC3, but it appears to be an MMM01 ROM. Assuming cartridge uses MMM01."
                        ),
                    );
                    index = 0xB;
                    self.cartridge_type = CART_DEFS[index];
                }
            }
        }

        if self.rom[0x147] == 0xBC && self.rom[0x149] == 0xC1 && self.rom[0x14A] == 0x65 {
            // Not in CART_DEFS; `index` is not used again for a TPP1.
            self.cartridge_type = TPP1_CART;
            self.tpp1.rom_bank = 1;
        }

        if self.cartridge_type.mbc_type != MbcType::Mmm01 {
            if self.rom[0x147] == 0 && rom_size > 0x8000 {
                self.attributed_log(
                    LOG_WARNING,
                    format_args!(
                        "ROM header reports no MBC, but file size is over 32Kb. Assuming cartridge uses MBC3.\n"
                    ),
                );
                index = 0x11;
                self.cartridge_type = CART_DEFS[index];
            } else if self.rom[0x147] != 0 && self.cartridge_type == CART_DEFS[0] {
                let cartridge_type = self.rom[0x147];
                self.attributed_log(
                    LOG_WARNING,
                    format_args!("Cartridge type {cartridge_type:02x} is not yet supported.\n"),
                );
            }
        }

        if !self.cartridge_type.has_ram
            && self.cartridge_type.mbc_type != MbcType::NoMbc
            && self.cartridge_type.mbc_type != MbcType::Tpp1
            && self.rom[0x149] != 0
        {
            self.attributed_log(
                LOG_WARNING,
                format_args!(
                    "ROM header reports no RAM, but also reports a non-zero RAM size. Assuming cartridge has RAM.\n"
                ),
            );
            index += 1;
            self.cartridge_type = CART_DEFS[index];
        }

        // Always 0: the section was cleared above, as in SameBoy.
        let old_mbc_ram_size = self.mbc_ram_size;
        self.mbc_ram_size = 0;

        if self.cartridge_type.has_ram {
            if self.cartridge_type.mbc_type == MbcType::Mbc2 {
                self.mbc_ram_size = 0x200;
            } else if self.cartridge_type.mbc_type == MbcType::Mbc7 {
                self.mbc_ram_size = 0x100;
            } else if self.cartridge_type.mbc_type == MbcType::Tpp1 {
                if (1..=9).contains(&self.rom[0x152]) {
                    self.mbc_ram_size = 0x2000 << (self.rom[0x152] - 1);
                }
            } else {
                const RAM_SIZES: [u32; 256] = {
                    let mut sizes = [0; 256];
                    sizes[1] = 0x800;
                    sizes[2] = 0x2000;
                    sizes[3] = 0x8000;
                    sizes[4] = 0x20000;
                    sizes[5] = 0x10000;
                    sizes
                };
                if self.cartridge_type.mbc_type == MbcType::Mmm01 {
                    self.mbc_ram_size = RAM_SIZES[self.rom[rom_size - 0x8000 + 0x149] as usize];
                } else {
                    self.mbc_ram_size = RAM_SIZES[self.rom[0x149] as usize];
                }
            }

            if self.mbc_ram_size != 0
                && self.mbc_ram_size < 0x2000
                && self.cartridge_type.mbc_type != MbcType::Mbc2
                && self.cartridge_type.mbc_type != MbcType::Mbc7
            {
                self.attributed_log(
                    LOG_WARNING,
                    format_args!(
                        "This ROM requests a RAM size smaller than a bank, it may misbehave if this was not done intentionally.\n"
                    ),
                );
            }

            if !self.mbc_ram.is_empty() && old_mbc_ram_size != self.mbc_ram_size {
                self.mbc_ram = Vec::new();
            }

            if self.mbc_ram_size != 0 && self.mbc_ram.is_empty() {
                /* Todo: Some games assume unintialized MBC RAM is 0xFF. It this true for all cartridge types? */
                self.mbc_ram = vec![0xFF; self.mbc_ram_size as usize];
            }
        }

        /* MBC1 has at least 3 types of wiring (We currently support two (Standard and 4bit-MBC1M) of these).
        See http://forums.nesdev.com/viewtopic.php?f=20&t=14099 */

        /* Attempt to "guess" wiring */
        if self.cartridge_type.mbc_type == MbcType::Mbc1
            && rom_size >= 0x44000
            && self.rom[0x104..0x134] == self.rom[0x40104..0x40134]
        {
            self.mbc1_wiring = Mbc1Wiring::Mbc1m;
        }

        /* Detect MBC30 */
        if self.cartridge_type.mbc_type == MbcType::Mbc3
            && (rom_size > 0x200000 || self.mbc_ram_size > 0x8000)
        {
            self.is_mbc30 = true;
        }

        self.reset_mbc();
    }

    pub(crate) fn reset_mbc(&mut self) {
        self.mbc_rom0_bank = 0;
        if self.cartridge_type.mbc_type == MbcType::Mmm01 {
            self.mbc_rom_bank = 0xFFFF; // -1
            self.mbc_rom0_bank = 0xFFFE; // -2
            self.mmm01.ram_bank_mask = 0x3; // -1, in 2 bits
        } else if self.cartridge_type.mbc_type == MbcType::Mbc5
            || self.cartridge_type.mbc_type == MbcType::Camera
        {
            self.mbc5.rom_bank_low = 1;
            self.mbc_rom_bank = 1;
        } else if self.cartridge_type.mbc_type == MbcType::Mbc7 {
            self.mbc7.x_latch = 0x8000;
            self.mbc7.y_latch = 0x8000;
            self.mbc7.latch_ready = true;
            self.mbc7.read_bits = 0xFFFF; // -1
            self.mbc7.eeprom_do = true;
        } else {
            self.mbc_rom_bank = 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rumble::RumbleMode;

    /// A console with a made-up cartridge: `rom_size` bytes, the first two bytes of
    /// each 16 KiB bank holding the bank's number, and a header with this
    /// cartridge type and RAM size code. Only bank 0 has a title area, so the
    /// image is not taken for a multicart.
    fn console_with_cartridge(cartridge_type: u8, ram_size_code: u8, rom_size: usize) -> Gb {
        let mut gb = Gb::zeroed();
        gb.boot_rom_finished = true;
        gb.dma_current_dest = 0xA1; // No OAM DMA, as after a reset.
        let mut rom = vec![0u8; rom_size];
        for bank in 0..rom_size / 0x4000 {
            rom[bank * 0x4000] = bank as u8;
            rom[bank * 0x4000 + 1] = (bank >> 8) as u8;
        }
        for (i, byte) in rom[0x104..0x134].iter_mut().enumerate() {
            *byte = 0x40 + i as u8;
        }
        rom[0x147] = cartridge_type;
        rom[0x149] = ram_size_code;
        gb.rom = rom;
        gb.rom_size = rom_size as u32;
        gb.configure_cart();
        gb
    }

    fn bank_at_4000(gb: &mut Gb) -> u16 {
        gb.read_memory(0x4000) as u16 | ((gb.read_memory(0x4001) as u16) << 8)
    }

    #[test]
    fn an_mbc1_maps_the_bank_written_and_bank_1_for_bank_0() {
        let mut gb = console_with_cartridge(0x01, 0, 0x80000);
        assert_eq!(gb.cartridge_type.mbc_type, MbcType::Mbc1);
        assert_eq!(bank_at_4000(&mut gb), 1);
        gb.write_memory(0x2000, 5);
        assert_eq!(bank_at_4000(&mut gb), 5);
        gb.write_memory(0x2000, 0);
        assert_eq!(bank_at_4000(&mut gb), 1);
        // Only five bits are wired: 0x25 is bank 5.
        gb.write_memory(0x2000, 0x25);
        assert_eq!(bank_at_4000(&mut gb), 5);
    }

    #[test]
    fn an_mbc1_maps_bank_0x21_when_bank_0x20_is_asked_for() {
        let mut gb = console_with_cartridge(0x01, 0, 0x100000);
        gb.write_memory(0x4000, 1);
        gb.write_memory(0x2000, 0);
        assert_eq!(bank_at_4000(&mut gb), 0x21);
        // In mode 1 the upper bits also select the bank at 0x0000.
        gb.write_memory(0x6000, 1);
        assert_eq!(gb.read_memory(0x0000), 0x20);
    }

    #[test]
    fn an_mbc5_can_map_bank_0_and_banks_past_0xff() {
        let mut gb = console_with_cartridge(0x19, 0, 0x800000);
        assert_eq!(bank_at_4000(&mut gb), 1);
        gb.write_memory(0x2000, 0);
        assert_eq!(bank_at_4000(&mut gb), 0);
        gb.write_memory(0x2000, 0x23);
        gb.write_memory(0x3000, 1);
        assert_eq!(bank_at_4000(&mut gb), 0x123);
    }

    #[test]
    fn a_bank_past_the_end_of_the_rom_wraps_around() {
        let mut gb = console_with_cartridge(0x19, 0, 0x20000);
        gb.write_memory(0x2000, 9);
        assert_eq!(bank_at_4000(&mut gb), 1);
    }

    #[test]
    fn cartridge_ram_is_open_bus_until_it_is_enabled() {
        let mut gb = console_with_cartridge(0x03, 3, 0x80000);
        assert_eq!(gb.mbc_ram_size, 0x8000);
        assert!(gb.mbc_ram.iter().all(|&byte| byte == 0xFF));
        // Reads the last byte on the bus: bank 2's number, from the ROM read before.
        gb.write_memory(0x2000, 2);
        assert_eq!(gb.read_memory(0x4000), 2);
        assert_eq!(gb.read_memory(0xA000), 2);
        gb.write_memory(0x0000, 0x0A);
        gb.write_memory(0xA123, 0x5A);
        assert_eq!(gb.read_memory(0xA123), 0x5A);
        assert!(gb.battery_dirty);
    }

    #[test]
    fn an_mbc1_in_mode_1_switches_ram_banks() {
        let mut gb = console_with_cartridge(0x03, 3, 0x80000);
        gb.write_memory(0x0000, 0x0A);
        gb.write_memory(0x6000, 1);
        gb.write_memory(0x4000, 2);
        gb.write_memory(0xA000, 0x22);
        gb.write_memory(0x4000, 0);
        assert_eq!(gb.read_memory(0xA000), 0xFF);
        assert_eq!(gb.mbc_ram[2 * 0x2000], 0x22);
    }

    #[test]
    fn mbc2_ram_is_512_half_bytes_that_read_with_the_upper_bits_set() {
        let mut gb = console_with_cartridge(0x06, 0, 0x40000);
        assert_eq!(gb.mbc_ram_size, 0x200);
        gb.write_memory(0x0000, 0x0A);
        gb.write_memory(0xA001, 0x03);
        assert_eq!(gb.read_memory(0xA001), 0xF3);
        // The 512 bytes repeat through 0xA000-0xBFFF.
        assert_eq!(gb.read_memory(0xA201), 0xF3);
    }

    #[test]
    fn a_header_with_a_ram_size_but_a_type_without_ram_gets_the_type_with_ram() {
        let gb = console_with_cartridge(0x19, 2, 0x40000);
        assert_eq!(gb.cartridge_type, CART_DEFS[0x1A]);
        assert_eq!(gb.mbc_ram_size, 0x2000);
        assert!(gb.log_messages.iter().any(|m| m.text.contains("Assuming cartridge has RAM")));
    }

    #[test]
    fn a_rom_bigger_than_32_kib_without_a_mapper_is_taken_for_an_mbc3() {
        let gb = console_with_cartridge(0x00, 0, 0x10000);
        assert_eq!(gb.cartridge_type, CART_DEFS[0x11]);
    }

    #[test]
    fn an_mbc3_reads_the_latched_clock_in_banks_8_to_0xc() {
        let mut gb = console_with_cartridge(0x10, 3, 0x40000);
        gb.write_memory(0x0000, 0x0A);
        gb.rtc_real.data[RTC_SECONDS] = 42;
        gb.rtc_real.data[RTC_HOURS] = 0xFF;
        gb.write_memory(0x6000, 0);
        gb.write_memory(0x6000, 1);
        gb.rtc_real.data[RTC_SECONDS] = 43;
        gb.write_memory(0x4000, 0x08);
        assert_eq!(gb.read_memory(0xA000), 42);
        gb.write_memory(0x4000, 0x0A);
        assert_eq!(gb.read_memory(0xA000), 0x1F);
        // Writing a clock register writes the running clock.
        gb.write_memory(0x4000, 0x09);
        gb.write_memory(0xA000, 17);
        assert_eq!(gb.rtc_real.data[RTC_MINUTES], 17);
    }

    #[test]
    fn a_tpp1_with_bit_11_of_its_rom_bank_set_reads_the_clock_as_sameboy_does() {
        let mut gb = Gb::zeroed();
        gb.boot_rom_finished = true;
        gb.dma_current_dest = 0xA1;
        let mut rom = vec![0u8; 0x8000];
        rom[0x147] = 0xBC;
        rom[0x149] = 0xC1;
        rom[0x14A] = 0x65;
        rom[0x152] = 1;
        gb.rom = rom;
        gb.rom_size = 0x8000;
        gb.configure_cart();
        assert_eq!(gb.cartridge_type, TPP1_CART);
        assert_eq!(gb.mbc_ram_size, 0x2000);
        gb.rtc_latched.data[0] = 0x2A;
        gb.write_memory(0x0003, 3); // RAM, read and write
        gb.write_memory(0xA000, 0x11);
        assert_eq!(gb.read_memory(0xA000), 0x11);
        // In SameBoy's union of the mappers' registers, mbc3.rtc_mapped is bit
        // 11 of tpp1.rom_bank.
        gb.write_memory(0x0001, 0x08);
        assert_eq!(gb.read_memory(0xA000), 0x2A);
    }

    #[test]
    fn an_mbc7_eeprom_keeps_a_word_written_and_reads_it_back() {
        let mut gb = console_with_cartridge(0x22, 0, 0x40000);
        assert_eq!(gb.mbc_ram_size, 0x100);
        gb.write_memory(0x0000, 0x0A);
        gb.write_memory(0x4000, 0x40);

        fn clock(gb: &mut Gb, bit: bool) -> bool {
            let di = (bit as u8) << 1;
            gb.write_memory(0xA080, 0x80 | di);
            gb.write_memory(0xA080, 0x80 | 0x40 | di);
            gb.read_memory(0xA080) & 1 != 0
        }
        fn send(gb: &mut Gb, bits: u32, count: u32) {
            for i in (0..count).rev() {
                clock(gb, bits >> i & 1 != 0);
            }
        }

        // A start bit, a 2-bit opcode and an 8-bit address.
        send(&mut gb, 0b100_1100_0000, 11); // EWEN
        send(&mut gb, 0b101_0000_0101, 11); // WRITE word 5
        send(&mut gb, 0xBEEF, 16);
        assert_eq!(&gb.mbc_ram[10..12], &[0xEF, 0xBE]);
        send(&mut gb, 0b110_0000_0101, 11); // READ word 5
        let mut word = 0u16;
        for _ in 0..16 {
            word = (word << 1) | clock(&mut gb, false) as u16;
        }
        assert_eq!(word, 0xBEEF);
    }

    #[test]
    fn mbc5_rumble_is_the_share_of_cycles_the_motor_was_on() {
        let mut gb = console_with_cartridge(0x1C, 0, 0x40000);
        gb.set_rumble_mode(RumbleMode::CartridgeOnly);
        gb.write_memory(0x4000, 0x08);
        assert_eq!(gb.rumble_strength, 3);
        gb.rumble_on_cycles = 3;
        gb.rumble_off_cycles = 1;
        gb.handle_rumble();
        assert_eq!(gb.rumble_amplitude, 0.75);
        // The motor bit does not select a RAM bank.
        assert_eq!(gb.mbc5.ram_bank, 0);
    }
}

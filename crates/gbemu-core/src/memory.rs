//! The memory map: reads and writes from the CPU, cartridge mappers' registers,
//! the I/O registers, OAM DMA and HDMA, and the OAM corruption bug.
//!
//! Ported from SameBoy's `Core/memory.c` (MIT). Left out: the read and write
//! memory callbacks (the debugger's), watchpoints, cheats, the Super Game Boy's
//! JOYP packets and the VGM recording of APU writes.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/memory.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::apu::{NOISE, SQUARE_1, SQUARE_2, WAVE};
use crate::camera::CAMERA_SHOOT_AND_1D_FLAGS;
use crate::display::{
    FRAMESKIP_LCD_TURNED_ON, OBJECT_PRIORITY_INDEX, OBJECT_PRIORITY_X, VblankType,
};
use crate::gb::*;
use crate::mbc::MbcType;
use crate::model::*;
use crate::timing::{TIMA_RELOADED, TIMA_RELOADING, TIMA_RUNNING};

/// `read_function_t`: one entry of `read_map`, the table of readers by
/// `addr >> 12` (a `match` or a `static [ReadFunction; 16]`).
pub(crate) type ReadFunction = fn(&mut Gb, u16) -> u8;
/// `write_function_t`: one entry of `write_map`.
pub(crate) type WriteFunction = fn(&mut Gb, u16, u8);

/// `typeof(bitwise_glitch_tertiary_read_1) *`.
pub(crate) type TertiaryGlitch = fn(u16, u16, u16, u16, u16) -> u16;
/// `typeof(bitwise_glitch_quaternary_read_dmg) *`. Its Super Game Boy 2
/// variant (`bitwise_glitch_quaternary_read_sgb2`) is left out.
pub(crate) type QuaternaryGlitch = fn(u16, u16, u16, u16, u16, u16, u16, u16) -> u16;

/// `bus_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bus {
    /// In DMG: Cart and RAM. In CGB: Cart only.
    Main,
    /// In CGB only.
    Ram,
    /// `GB_BUS_VRAM`.
    Vram,
}

// SameBoy reads and writes OAM as `uint16_t` through `(uint16_t *)(gb->oam +
// row)`, and when `accessed_oam_row` is 0xA0 (the last two cycles of mode 2 on a
// DMG) its OAM bug reaches past the end of `oam` into `background_palettes_data`,
// the next field of its struct. These helpers address that same memory: offsets
// from 0xA0 on are `background_palettes_data`, and words are little-endian, as
// SameBoy's struct is laid out on the machines it runs on.
impl Gb {
    fn oam_byte(&self, offset: usize) -> u8 {
        if offset < 0xA0 {
            self.oam[offset]
        } else {
            // Past the end of oam: SameBoy reads background_palettes_data.
            self.background_palettes_data[offset - 0xA0]
        }
    }

    fn set_oam_byte(&mut self, offset: usize, value: u8) {
        if offset < 0xA0 {
            self.oam[offset] = value;
        } else {
            // Past the end of oam: SameBoy writes background_palettes_data.
            self.background_palettes_data[offset - 0xA0] = value;
        }
    }

    fn oam_word(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.oam_byte(offset), self.oam_byte(offset + 1)])
    }

    fn set_oam_word(&mut self, offset: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.set_oam_byte(offset, low);
        self.set_oam_byte(offset + 1, high);
    }

    /// `gb->mbc3.rtc_mapped`, read as SameBoy reads it: through its union of the
    /// mappers' registers, which every cartridge with an RTC reaches, not only
    /// the MBC3. With GCC's little-endian bit field layout, the bit is bit 3 of
    /// the union's second byte: bit 3 of `huc3.ram_bank` on a HuC-3, and bit 11 of
    /// `tpp1.rom_bank` on a TPP1.
    fn mbc3_rtc_mapped(&self) -> bool {
        match self.cartridge_type.mbc_type {
            MbcType::Huc3 => self.huc3.ram_bank & 8 != 0,
            MbcType::Tpp1 => self.tpp1.rom_bank & 0x800 != 0,
            _ => self.mbc3.rtc_mapped,
        }
    }

    /// The cartridge's MBC7 EEPROM word `index` (`((uint16_t *)gb->mbc_ram)[index]`).
    fn mbc7_eeprom_word(&self, index: usize) -> u16 {
        u16::from_le_bytes([self.mbc_ram[index * 2], self.mbc_ram[index * 2 + 1]])
    }

    fn set_mbc7_eeprom_word(&mut self, index: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.mbc_ram[index * 2] = low;
        self.mbc_ram[index * 2 + 1] = high;
    }
}

// memory.c
impl Gb {
    fn bus_for_addr(&mut self, addr: u16) -> Bus {
        if addr < 0x8000 {
            return Bus::Main;
        }
        if addr < 0xA000 {
            return Bus::Vram;
        }
        if addr < 0xC000 {
            return Bus::Main;
        }
        if self.is_cgb() { Bus::Ram } else { Bus::Main }
    }

    pub(crate) fn trigger_oam_bug(&mut self, address: u16) {
        if self.is_cgb() {
            return;
        }

        if (0xFE00..0xFF00).contains(&address) {
            self.invalidate_or_flush_quiet();
            self.display_sync();
            if self.accessed_oam_row != 0xFF && self.accessed_oam_row >= 8 {
                let base = self.accessed_oam_row as usize;
                let glitched = bitwise_glitch(
                    self.oam_word(base),
                    self.oam_word(base - 8),
                    self.oam_word(base - 4),
                );
                self.set_oam_word(base, glitched);
                for i in 2..8 {
                    let value = self.oam_byte(base - 8 + i);
                    self.set_oam_byte(base + i, value);
                }
            }
        }
    }

    fn oam_bug_secondary_read_corruption(&mut self) {
        if self.accessed_oam_row < 0x98 {
            let base = self.accessed_oam_row as usize;
            let glitched = bitwise_glitch_read_secondary(
                self.oam_word(base - 16),
                self.oam_word(base - 8),
                self.oam_word(base),
                self.oam_word(base - 4),
            );
            self.set_oam_word(base - 8, glitched);
            for i in 0..8 {
                self.oam[base - 0x10 + i] = self.oam[base - 0x08 + i];
            }
        }
    }

    fn oam_bug_quaternary_read_corruption(&mut self, bitwise_op: QuaternaryGlitch) {
        if self.accessed_oam_row < 0x98 {
            let base = self.accessed_oam_row as usize;

            let glitched = bitwise_op(
                self.oam_word(0),
                self.oam_word(base),
                self.oam_word(base - 4),
                self.oam_word(base - 6),
                self.oam_word(base - 8),
                self.oam_word(base - 14),
                self.oam_word(base - 16),
                self.oam_word(base - 32),
            );
            self.set_oam_word(base - 8, glitched);
            for i in 0..8 {
                let value = self.oam[base - 0x08 + i];
                self.oam[base - 0x20 + i] = value;
                self.oam[base - 0x10 + i] = value;
            }
        }
    }

    fn oam_bug_tertiary_read_corruption(&mut self, bitwise_op: TertiaryGlitch) {
        if self.accessed_oam_row < 0x98 {
            let base = self.accessed_oam_row as usize;

            /* On some instances, the corruption row is copied to the first row for some accessed row. On my DMG it happens
            for row 80, and on my MGB it happens on row 60. Some instances only copy odd or even bytes. Additionally,
            for some instances on accessed rows that do not affect the first row, the last two bytes of the preceeding
            row are also corrupted in a non-deterministic probability. */

            let glitched = bitwise_op(
                self.oam_word(base),
                self.oam_word(base - 4),
                self.oam_word(base - 8),
                self.oam_word(base - 16),
                self.oam_word(base - 32),
            );
            self.set_oam_word(base - 8, glitched);
            for i in 0..8 {
                let value = self.oam[base - 0x08 + i];
                self.oam[base - 0x20 + i] = value;
                self.oam[base - 0x10 + i] = value;
            }
        }
    }

    pub(crate) fn trigger_oam_bug_read(&mut self, address: u16) {
        if self.is_cgb() {
            return;
        }

        if (0xFE00..0xFF00).contains(&address)
            && self.accessed_oam_row != 0xFF
            && self.accessed_oam_row >= 8
        {
            if (self.accessed_oam_row & 0x18) == 0x10 {
                self.oam_bug_secondary_read_corruption();
            } else if (self.accessed_oam_row & 0x18) == 0x00 {
                /* Everything in this specific case is *extremely* revision and instance specific. */
                if self.model == Model::Mgb {
                    /* TODO: This is rather simplified, research further */
                    self.oam_bug_tertiary_read_corruption(bitwise_glitch_tertiary_read_3);
                } else if self.accessed_oam_row == 0x40 {
                    // Left out: the Super Game Boy 2's bitwise_glitch_quaternary_read_sgb2.
                    self.oam_bug_quaternary_read_corruption(bitwise_glitch_quaternary_read_dmg);
                } else {
                    // The model is never a Super Game Boy 2.
                    if self.accessed_oam_row == 0x20 {
                        self.oam_bug_tertiary_read_corruption(bitwise_glitch_tertiary_read_2);
                    } else if self.accessed_oam_row == 0x60 {
                        self.oam_bug_tertiary_read_corruption(bitwise_glitch_tertiary_read_3);
                    } else {
                        self.oam_bug_tertiary_read_corruption(bitwise_glitch_tertiary_read_1);
                    }
                }
            } else {
                let base = self.accessed_oam_row as usize;
                let glitched = bitwise_glitch_read(
                    self.oam_word(base),
                    self.oam_word(base - 8),
                    self.oam_word(base - 4),
                );
                self.set_oam_word(base, glitched);
                self.set_oam_word(base - 8, glitched);
            }
            let base = self.accessed_oam_row as usize;
            for i in 0..8 {
                let value = self.oam_byte(base - 8 + i);
                self.set_oam_byte(base + i, value);
            }
            if self.accessed_oam_row == 0x80
                || (self.model == Model::Mgb && self.accessed_oam_row == 0x40)
            {
                self.oam.copy_within(base..base + 8, 0);
            }
        }
    }

    fn is_addr_in_dma_use(&mut self, addr: u16) -> bool {
        if !self.is_dma_active() || addr >= 0xFE00 || self.hdma_in_progress {
            return false;
        }
        if self.dma_current_dest == 0xFF || self.dma_current_dest == 0x0 {
            return false; // Warm up
        }
        if addr >= 0xFE00 {
            return false;
        }
        if self.dma_current_src == addr {
            return false; // Shortcut for DMA access flow
        }
        if self.dma_current_src >= 0xE000 && (self.dma_current_src & !0x2000) == addr {
            return false;
        }
        if self.is_cgb() {
            if addr >= 0xC000 {
                return self.bus_for_addr(self.dma_current_src) != Bus::Vram;
            }
            if self.dma_current_src >= 0xE000 {
                return self.bus_for_addr(addr) != Bus::Vram;
            }
        }
        self.bus_for_addr(addr) == self.bus_for_addr(self.dma_current_src)
    }

    fn read_rom(&mut self, addr: u16) -> u8 {
        if addr < 0x100 && !self.boot_rom_finished {
            return self.boot_rom[addr as usize];
        }

        if (0x200..0x900).contains(&addr) && self.is_cgb() && !self.boot_rom_finished {
            return self.boot_rom[addr as usize];
        }

        if self.rom_size == 0 {
            return 0xFF;
        }
        let effective_address = (addr as u32 & 0x3FFF) + self.mbc_rom0_bank as u32 * 0x4000;
        self.rom[(effective_address & (self.rom_size - 1)) as usize]
    }

    fn read_mbc_rom(&mut self, addr: u16) -> u8 {
        if self.rom_size == 0 {
            // SameBoy reads a NULL `rom` here; no ROM reads as 0xFF, as in read_rom.
            return 0xFF;
        }
        let effective_address = (addr as u32 & 0x3FFF) + self.mbc_rom_bank as u32 * 0x4000;
        self.rom[(effective_address & (self.rom_size - 1)) as usize]
    }

    fn read_vram(&mut self, mut addr: u16) -> u8 {
        // Not in SameBoy: a loop that reads VRAM, cartridge RAM, OAM or most I/O
        // registers is not passed at once (`wait_quiet_passes`).
        self.wait_pass.clean = false;
        let bank_offset = if self.cgb_vram_bank { 0x2000 } else { 0 };
        if !self.is_dma_active() {
            /* Prevent syncing from a DMA read. Batching doesn't happen during DMA anyway. */
            self.display_sync();
        } else if (self.dma_current_dest as u16 & 0xE000) == 0x8000 {
            // TODO: verify conflict behavior
            self.cpu_vram_bus = self.vram[(addr as usize & 0x1FFF) + bank_offset];
            return self.cpu_vram_bus;
        }

        if self.vram_read_blocked && !self.in_dma_read {
            return 0xFF;
        }
        if self.display_state == 22 {
            if !self.is_cgb() {
                if addr & 0x1000 != 0 && self.last_tile_data_address & 0x1000 == 0 {
                    addr &= !0x1000; // TODO: verify
                }
            } else if !self.cgb_double_speed {
                if addr & 0x1000 != 0 {
                    if self.model <= Model::CgbC && self.last_tile_data_address & 0x1000 == 0 {
                        return 0;
                    }
                    addr = self.last_tile_index_address;
                } else if self.last_tile_data_address & 0x1000 != 0 {
                    if self.model >= Model::CgbE {
                        let ret = self.cpu_vram_bus;
                        self.cpu_vram_bus = self.vram[(addr as usize & 0x1FFF) + bank_offset];
                        return ret;
                    }
                    return self.cpu_vram_bus;
                } else {
                    addr = self.last_tile_data_address;
                }
            }
        }
        self.cpu_vram_bus = self.vram[(addr as usize & 0x1FFF) + bank_offset];
        self.cpu_vram_bus
    }

    fn read_mbc7_ram(&mut self, addr: u16) -> u8 {
        if !self.mbc_ram_enable || !self.mbc7.secondary_ram_enable {
            return 0xFF;
        }
        if addr >= 0xB000 {
            return 0xFF;
        }
        match (addr >> 4) & 0xF {
            2 => self.mbc7.x_latch as u8,
            3 => (self.mbc7.x_latch >> 8) as u8,
            4 => self.mbc7.y_latch as u8,
            5 => (self.mbc7.y_latch >> 8) as u8,
            6 => 0,
            8 => {
                self.mbc7.eeprom_do as u8
                    | ((self.mbc7.eeprom_di as u8) << 1)
                    | ((self.mbc7.eeprom_clk as u8) << 6)
                    | ((self.mbc7.eeprom_cs as u8) << 7)
            }
            _ => 0xFF,
        }
    }

    fn read_mbc_ram(&mut self, addr: u16) -> u8 {
        // Not in SameBoy, as in read_vram.
        self.wait_pass.clean = false;
        if self.cartridge_type.mbc_type == MbcType::Mbc7 {
            return self.read_mbc7_ram(addr);
        }

        if self.cartridge_type.mbc_type == MbcType::Huc3 {
            match self.huc3.mode {
                // RTC read
                0xC => {
                    if self.huc3.access_flags == 0x2 {
                        return 1;
                    }
                    return self.huc3.read;
                }
                // RTC status
                0xD => return 1,
                // IR mode
                0xE => return self.effective_ir_input as u8, // TODO: What are the other bits?
                // 0: TODO: R/O RAM? (or is it disabled?); 0xA: RAM
                0 | 0xA => {}
                mode => {
                    self.attributed_log(
                        LOG_WARNING,
                        format_args!("Unsupported HuC-3 mode {mode:x} read: {addr:04x}\n"),
                    );
                    return 1; // TODO: What happens in this case?
                }
            }
        }

        if self.cartridge_type.mbc_type == MbcType::Tpp1 {
            match self.tpp1.mode {
                0 => {
                    return match addr & 3 {
                        0 => self.tpp1.rom_bank as u8,
                        1 => (self.tpp1.rom_bank >> 8) as u8,
                        2 => self.tpp1.ram_bank,
                        3 => self.rumble_strength | self.tpp1_mr4,
                        _ => unreachable!(),
                    };
                }
                2 | 3 => {} // Read RAM
                5 => return self.rtc_latched.data[((addr & 3) ^ 3) as usize],
                _ => {
                    self.returned_open_bus = true;
                    return self.data_bus;
                }
            }
        } else if !self.mbc_ram_enable
            && self.cartridge_type.mbc_type != MbcType::Camera
            && self.cartridge_type.mbc_type != MbcType::Huc1
            && self.cartridge_type.mbc_type != MbcType::Huc3
        {
            self.returned_open_bus = true;
            return self.data_bus;
        }

        if self.cartridge_type.mbc_type == MbcType::Huc1 && self.huc1.ir_mode {
            return 0xC0 | self.effective_ir_input as u8;
        }

        if self.cartridge_type.has_rtc
            && self.cartridge_type.mbc_type != MbcType::Huc3
            && self.mbc3_rtc_mapped()
        {
            /* RTC read */
            if self.mbc_ram_bank <= 4 {
                self.rtc_latched.data[RTC_SECONDS] &= 0x3F;
                self.rtc_latched.data[RTC_MINUTES] &= 0x3F;
                self.rtc_latched.data[RTC_HOURS] &= 0x1F;
                self.rtc_latched.data[RTC_HIGH] &= 0xC1;
                return self.rtc_latched.data[self.mbc_ram_bank as usize];
            }
            self.returned_open_bus = true;
            return self.data_bus;
        }

        if self.camera_registers_mapped {
            return self.camera_read_register(addr);
        }

        if self.mbc_ram.is_empty() || self.mbc_ram_size == 0 {
            self.returned_open_bus = true;
            return self.data_bus;
        }

        if self.cartridge_type.mbc_type == MbcType::Camera {
            /* Forbid reading RAM while the camera is busy. */
            if self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] & 1 != 0 {
                return 0;
            }

            if self.mbc_ram_bank == 0 && (0xA100..0xAF00).contains(&addr) {
                return self.camera_read_image(addr - 0xA100);
            }
        }

        let mut effective_bank = self.mbc_ram_bank;
        if self.cartridge_type.mbc_type == MbcType::Mbc3 && !self.is_mbc30 {
            if self.cartridge_type.has_rtc && effective_bank > 3 {
                return 0xFF;
            }
            effective_bank &= 0x3;
        }
        let index =
            ((addr as u32 & 0x1FFF) + effective_bank as u32 * 0x2000) & (self.mbc_ram_size - 1);
        let mut ret = self.mbc_ram[index as usize];
        if self.cartridge_type.mbc_type == MbcType::Mbc2 {
            ret |= 0xF0;
        }
        ret
    }

    fn read_ram(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize & 0x0FFF]
    }

    fn read_banked_ram(&mut self, addr: u16) -> u8 {
        self.ram[(addr as usize & 0x0FFF) + self.cgb_ram_bank as usize * 0x1000]
    }

    /// Not in SameBoy: a loop that waits can only be passed at once
    /// (`wait_quiet_passes`) when its reads of I/O registers do nothing but sync
    /// the display, and give a value that only a write or the display's states
    /// and interrupt flags change: IF, STAT, LY and the registers that only the
    /// CPU writes.
    #[inline(always)]
    fn passable_io_read(&mut self, reg: u8) {
        match reg {
            IO_IF | IO_LCDC | IO_STAT | IO_SCY | IO_SCX | IO_LY | IO_LYC | IO_DMA | IO_BGP
            | IO_OBP0 | IO_OBP1 | IO_WY | IO_WX => {
                let pass = &mut self.wait_pass;
                if (pass.io_reads_len as usize) < crate::timing::WAIT_IO_READS_MAX {
                    pass.io_reads[pass.io_reads_len as usize] =
                        (reg, self.io_registers[reg as usize]);
                    pass.io_reads_len += 1;
                    pass.synced = true;
                } else {
                    pass.clean = false;
                }
            }
            _ => self.wait_pass.clean = false,
        }
    }

    fn sync_ppu_if_needed(&mut self, register_accessed: u8) {
        match register_accessed {
            IO_IF | IO_LCDC | IO_STAT | IO_SCY | IO_SCX | IO_LY | IO_LYC | IO_DMA | IO_BGP
            | IO_OBP0 | IO_OBP1 | IO_WY | IO_WX | IO_HDMA1 | IO_HDMA2 | IO_HDMA3 | IO_HDMA4
            | IO_HDMA5 | IO_BGPI | IO_BGPD | IO_OBPI | IO_OBPD | IO_OPRI => self.display_sync(),
            _ => {}
        }
    }

    pub(crate) fn read_oam(&mut self, mut addr: u8) -> u8 {
        if addr < 0xA0 {
            return self.oam[addr as usize];
        }

        match self.model {
            Model::CgbE | Model::AgbA | Model::GbpA => (addr & 0xF0) | (addr >> 4),

            Model::CgbD => {
                if addr >= 0xC0 {
                    addr |= 0xF0;
                }
                self.extra_oam[(addr - 0xA0) as usize]
            }

            Model::CgbC | Model::CgbB | Model::CgbA | Model::Cgb0 => {
                addr &= !0x18;
                self.extra_oam[(addr - 0xA0) as usize]
            }

            Model::DmgB | Model::Mgb => 0,
        }
    }

    fn read_high_memory(&mut self, addr: u16) -> u8 {
        if addr < 0xFE00 {
            return self.read_banked_ram(addr);
        }
        if addr < 0xFF00 {
            // Not in SameBoy, as in read_vram: OAM.
            self.wait_pass.clean = false;
            self.display_sync();
            if self.oam_write_blocked && !self.is_cgb() {
                if !self.disable_oam_corruption {
                    self.trigger_oam_bug_read(addr);
                }
                return 0xFF;
            }

            if self.is_dma_active() && (self.dma_current_dest != 0 || self.dma_restarting) {
                /* Todo: Does reading from OAM during DMA causes the OAM bug? */
                return 0xFF;
            }

            if self.oam_read_blocked {
                if !self.is_cgb() && !self.disable_oam_corruption && addr < 0xFEA0 {
                    // SameBoy reads OAM as uint16_t here: word n is the bytes at 2n.
                    let row = (addr & 0xF8) as usize;
                    if self.accessed_oam_row == 0 {
                        let glitched = bitwise_glitch_read(
                            self.oam_word(0),
                            self.oam_word(row),
                            self.oam_word((addr & 0xFE) as usize),
                        );
                        self.set_oam_word(0, glitched);
                        self.set_oam_word(row, glitched);

                        for i in 2..8 {
                            self.oam[i] = self.oam[row + i];
                        }
                    } else if self.accessed_oam_row == 0xA0 {
                        let target = ((addr & 7) | 0x98) as usize;
                        let a = self.oam_word(0x9C);
                        let b = self.oam_word(target & !1);
                        let mut c = self.oam_word(row);
                        match addr & 7 {
                            0 | 1 => {
                                /* Probably instance specific */
                                if (self.model.bits() & MODEL_FAMILY_MASK) == MODEL_DMG_FAMILY {
                                    self.set_oam_word(target & !1, (a & b) | (a & c) | (b & c));
                                } else {
                                    self.set_oam_word(target & !1, bitwise_glitch_read(a, b, c));
                                }
                            }
                            2 | 3 => {
                                /* Probably instance specific */
                                c = self.oam_word((addr & 0xFE) as usize);

                                // MGB only: oam[target >> 1] = bitwise_glitch_read(a, b, c);
                                self.set_oam_word(target & !1, (a & b) | (a & c) | (b & c));
                            }
                            4 | 5 => {} // No additional corruption
                            6 | 7 => {
                                self.set_oam_word(target & !1, bitwise_glitch_read(a, b, c));
                            }
                            _ => unreachable!(),
                        }

                        for i in 0..8 {
                            self.oam[row + i] = self.oam[0x98 + i];
                        }
                    }
                }
                return 0xFF;
            }

            return self.read_oam(addr as u8);
        }

        if addr < 0xFF80 {
            self.sync_ppu_if_needed(addr as u8);
            let reg = addr as u8;
            // Not in SameBoy: which reads a loop that waits may make.
            self.passable_io_read(reg);
            return match reg {
                IO_IF => self.io_registers[IO_IF as usize] | 0xE0,
                IO_TAC => self.io_registers[IO_TAC as usize] | 0xF8,
                IO_STAT => self.io_registers[IO_STAT as usize] | 0x80,
                IO_OPRI => {
                    if !self.is_cgb() {
                        return 0xFF;
                    }
                    self.io_registers[IO_OPRI as usize] | 0xFE
                }

                IO_PCM12 => {
                    if !self.is_cgb() {
                        return 0xFF;
                    }
                    self.apu_run(true);
                    let square_2 = if self.apu.is_active[SQUARE_2] {
                        self.apu.samples[SQUARE_2] << 4
                    } else {
                        0
                    };
                    let square_1 =
                        if self.apu.is_active[SQUARE_1] { self.apu.samples[SQUARE_1] } else { 0 };
                    let mask = if self.model <= Model::CgbC { self.apu.pcm_mask[0] } else { 0xFF };
                    (square_2 | square_1) & mask
                }
                IO_PCM34 => {
                    if !self.is_cgb() {
                        return 0xFF;
                    }
                    self.apu_run(true);
                    let noise =
                        if self.apu.is_active[NOISE] { self.apu.samples[NOISE] << 4 } else { 0 };
                    let wave = if self.apu.is_active[WAVE] { self.apu.samples[WAVE] } else { 0 };
                    let mask = if self.model <= Model::CgbC { self.apu.pcm_mask[1] } else { 0xFF };
                    (noise | wave) & mask
                }
                IO_JOYP => {
                    self.joyp_accessed = true;
                    self.timing_sync();
                    if self.joyp_switching_delay != 0 {
                        return (self.io_registers[reg as usize] & !0x30)
                            | (self.joyp_switch_value & 0x30);
                    }
                    self.io_registers[reg as usize]
                }
                IO_TMA | IO_LCDC | IO_SCY | IO_SCX | IO_LY | IO_LYC | IO_BGP | IO_OBP0
                | IO_OBP1 | IO_WY | IO_WX | IO_SC | IO_SB | IO_DMA => {
                    self.io_registers[reg as usize]
                }
                IO_TIMA => {
                    if self.tima_reload_state == TIMA_RELOADING {
                        return 0;
                    }
                    self.io_registers[IO_TIMA as usize]
                }
                IO_DIV => (self.div_counter >> 8) as u8,
                IO_HDMA5 => {
                    if !self.cgb_mode {
                        return 0xFF;
                    }
                    (if self.hdma_on || self.hdma_on_hblank { 0 } else { 0x80 })
                        | (self.hdma_steps_left.wrapping_sub(1) & 0x7F)
                }
                IO_SVBK => {
                    if !self.cgb_mode {
                        return 0xFF;
                    }

                    self.io_registers[IO_SVBK as usize]
                }
                IO_VBK => {
                    if !self.is_cgb() {
                        return 0xFF;
                    }
                    self.cgb_vram_bank as u8 | !0x1
                }

                /* Todo: It seems that a CGB in DMG mode can access BGPI and OBPI, but not BGPD and OBPD? */
                IO_BGPI | IO_OBPI => {
                    if !self.is_cgb() {
                        return 0xFF;
                    }
                    self.io_registers[reg as usize] | 0x40
                }

                IO_BGPD | IO_OBPD => {
                    if !self.cgb_mode && self.boot_rom_finished {
                        return 0xFF;
                    }
                    if self.cgb_palettes_blocked {
                        return 0xFF;
                    }
                    let index_reg = reg - 1;
                    let index = (self.io_registers[index_reg as usize] & 0x3F) as usize;
                    if reg == IO_BGPD {
                        self.background_palettes_data[index]
                    } else {
                        self.object_palettes_data[index]
                    }
                }

                IO_KEY1 => {
                    if !self.cgb_mode {
                        return 0xFF;
                    }
                    (self.io_registers[IO_KEY1 as usize] & 0x7F)
                        | if self.cgb_double_speed { 0xFE } else { 0x7E }
                }
                IO_BANK => 0xFE | self.boot_rom_finished as u8,
                IO_RP => {
                    if !self.cgb_mode {
                        return 0xFF;
                    }
                    /* You will read your own IR LED if it's on. */
                    let mut ret = (self.io_registers[IO_RP as usize] & 0xC1) | 0x2E;
                    if self.model != Model::CgbE {
                        ret |= 0x10;
                    }
                    if ((self.io_registers[IO_RP as usize] & 0xC0) == 0xC0
                        && self.effective_ir_input)
                        && self.model <= Model::CgbE
                    {
                        ret &= !2;
                    }
                    ret
                }
                IO_PSWX | IO_PSWY => {
                    if self.is_cgb() {
                        self.io_registers[reg as usize]
                    } else {
                        0xFF
                    }
                }
                IO_PSW => {
                    if self.cgb_mode {
                        self.io_registers[reg as usize]
                    } else {
                        0xFF
                    }
                }
                IO_PGB => {
                    if self.is_cgb() {
                        self.io_registers[reg as usize] | 0x8F
                    } else {
                        0xFF
                    }
                }
                _ => {
                    if (IO_NR10..=IO_WAV_END).contains(&reg) {
                        return self.apu_read(reg);
                    }
                    0xFF
                }
            };
        }

        if addr == 0xFFFF {
            /* Interrupt Mask */
            return self.interrupt_enable;
        }

        /* HRAM */
        self.hram[(addr - 0xFF80) as usize]
    }

    #[inline(always)]
    pub(crate) fn read_memory(&mut self, addr: u16) -> u8 {
        if self.dma_current_dest == 0xA1 && !self.returned_open_bus {
            if addr < 0x8000 {
                if self.rom_size != 0 && (addr >= 0x4000 || self.boot_rom_finished) {
                    let bank = if addr < 0x4000 { self.mbc_rom0_bank } else { self.mbc_rom_bank };
                    let effective = (addr as u32 & 0x3FFF) + bank as u32 * 0x4000;
                    let data = self.rom[(effective & (self.rom_size - 1)) as usize];
                    self.data_bus = data;
                    self.data_bus_decay_countdown = self.data_bus_decay;
                    self.active_batch.data_bus_decay_step = self.active_batch.deferred_steps;
                    return data;
                }
            } else if (0xC000..0xE000).contains(&addr) {
                let idx = if addr < 0xD000 {
                    addr as usize & 0x0FFF
                } else {
                    (addr as usize & 0x0FFF) + self.cgb_ram_bank as usize * 0x1000
                };
                let data = self.ram[idx];
                if !self.is_cgb() {
                    self.data_bus = data;
                    self.data_bus_decay_countdown = self.data_bus_decay;
                    self.active_batch.data_bus_decay_step = self.active_batch.deferred_steps;
                }
                return data;
            } else if (0xFF80..0xFFFF).contains(&addr) {
                return self.hram[(addr - 0xFF80) as usize];
            }
        }
        self.read_memory_slow(addr)
    }

    #[cold]
    #[inline(never)]
    fn read_memory_slow(&mut self, mut addr: u16) -> u8 {
        self.invalidate_or_flush_quiet_slow_mem();
        // Left out: watchpoints.
        if self.is_addr_in_dma_use(addr) {
            if self.is_cgb()
                && self.bus_for_addr(addr) == Bus::Main
                && self.dma_current_src >= 0xE000
            {
                /* This is cart specific! Everdrive 7X on a CGB-A or 0 behaves differently. */
                return 0xFF;
            }

            // SameBoy has these two conditions as two branches with the same body.
            if (self.is_cgb()
                && self.bus_for_addr(self.dma_current_src) != Bus::Ram
                && addr >= 0xC000)
                || (self.is_cgb() && self.dma_current_src >= 0xE000 && addr >= 0xC000)
            {
                // TODO: this should probably affect the DMA dest as well
                addr = (self.dma_current_src.wrapping_sub(1) & 0x1000) | (addr & 0xFFF) | 0xC000;
            } else {
                addr = self.dma_current_src.wrapping_sub(1);
            }
        }
        let data = READ_MAP[(addr >> 12) as usize](self, addr);
        // Left out: cheats and the read memory callback.

        /* TODO: this is very naïve due to my lack of a cart that properly handles open-bus scnenarios,
        but should be good enough */
        if self.bus_for_addr(addr) == Bus::Main && addr < 0xFF00 {
            if self.returned_open_bus {
                self.returned_open_bus = false;
            } else {
                self.data_bus = data;
                self.data_bus_decay_countdown = self.data_bus_decay;
            }
        }
        data
    }

    pub(crate) fn safe_read_memory(&mut self, addr: u16) -> u8 {
        if addr == 0xFF00 + IO_JOYP as u16 {
            return self.io_registers[IO_JOYP as usize];
        }
        self.disable_oam_corruption = true;
        let data = READ_MAP[(addr >> 12) as usize](self, addr);
        self.disable_oam_corruption = false;
        // Left out: cheats and the read memory callback.
        data
    }

    fn write_mbc(&mut self, addr: u16, mut value: u8) {
        match self.cartridge_type.mbc_type {
            MbcType::NoMbc => return,
            MbcType::Mbc1 => match addr & 0xF000 {
                0x0000 | 0x1000 => self.mbc_ram_enable = (value & 0xF) == 0xA,
                0x2000 | 0x3000 => self.mbc1.bank_low = value & 0x1F,
                0x4000 | 0x5000 => self.mbc1.bank_high = value & 0x3,
                0x6000 | 0x7000 => self.mbc1.mode = value & 0x1,
                _ => {}
            },
            MbcType::Mbc2 => match addr & 0x4100 {
                0x0000 => self.mbc_ram_enable = (value & 0xF) == 0xA,
                0x0100 => self.mbc2.rom_bank = value & 0xF,
                _ => {}
            },
            MbcType::Mbc3 => match addr & 0xF000 {
                0x0000 | 0x1000 => self.mbc_ram_enable = (value & 0xF) == 0xA,
                0x2000 | 0x3000 => self.mbc3.rom_bank = value,
                0x4000 | 0x5000 => {
                    self.mbc3.ram_bank = value & 0x7;
                    self.mbc3.rtc_mapped = value & 8 != 0;
                }
                0x6000 | 0x7000 => {
                    self.rtc_latched = self.rtc_real;
                    self.battery_dirty = true;
                }
                _ => {}
            },
            MbcType::Mbc5 => match addr & 0xF000 {
                0x0000 | 0x1000 => self.mbc_ram_enable = value == 0x0A,
                0x2000 => self.mbc5.rom_bank_low = value,
                0x3000 => self.mbc5.rom_bank_high = value & 0x1,
                0x4000 | 0x5000 => {
                    if self.cartridge_type.has_rumble {
                        if (value & 8 != 0) != (self.rumble_strength != 0) {
                            self.rumble_strength = if self.rumble_strength != 0 { 0 } else { 3 };
                        }
                        value &= 7;
                    }
                    self.mbc5.ram_bank = value & 0xF;
                }
                _ => {}
            },
            MbcType::Camera => match addr & 0xF000 {
                0x0000 | 0x1000 => self.mbc_ram_enable = (value & 0xF) == 0xA,
                0x2000 | 0x3000 => self.mbc5.rom_bank_low = value,
                0x4000 | 0x5000 => {
                    self.mbc5.ram_bank = value & 0xF;
                    self.camera_registers_mapped = value & 0x10 != 0;
                }
                _ => {}
            },
            MbcType::Mbc7 => match addr & 0xF000 {
                0x0000 | 0x1000 => self.mbc_ram_enable = value == 0x0A,
                0x2000 | 0x3000 => self.mbc7.rom_bank = value,
                0x4000 | 0x5000 => self.mbc7.secondary_ram_enable = value == 0x40,
                _ => {}
            },
            MbcType::Mmm01 => match addr & 0xF000 {
                0x0000 | 0x1000 => {
                    self.mbc_ram_enable = (value & 0xF) == 0xA;
                    if !self.mmm01.locked {
                        self.mmm01.ram_bank_mask = (value >> 4) & 0x3;
                        self.mmm01.locked = value & 0x40 != 0;
                    }
                }
                0x2000 | 0x3000 => {
                    if !self.mmm01.locked {
                        self.mmm01.rom_bank_mid = (value >> 5) & 0x3;
                    }
                    self.mmm01.rom_bank_low &= self.mmm01.rom_bank_mask << 1;
                    self.mmm01.rom_bank_low |= !(self.mmm01.rom_bank_mask << 1) & value;
                    self.mmm01.rom_bank_low &= 0x1F;
                }
                0x4000 | 0x5000 => {
                    self.mmm01.ram_bank_low = (value | !self.mmm01.ram_bank_mask) & 0x3;
                    if !self.mmm01.locked {
                        self.mmm01.ram_bank_high = (value >> 2) & 0x3;
                        self.mmm01.rom_bank_high = (value >> 4) & 0x3;
                        self.mmm01.mbc1_mode_disable = value & 0x40 != 0;
                    }
                }
                0x6000 | 0x7000 => {
                    if !self.mmm01.mbc1_mode_disable {
                        self.mmm01.mbc1_mode = value & 1 != 0;
                    }
                    if !self.mmm01.locked {
                        self.mmm01.rom_bank_mask = (value >> 2) & 0xF;
                        self.mmm01.multiplex_mode = value & 0x40 != 0;
                    }
                }
                _ => {}
            },
            MbcType::Huc1 => match addr & 0xF000 {
                0x0000 | 0x1000 => self.huc1.ir_mode = (value & 0xF) == 0xE,
                0x2000 | 0x3000 => self.huc1.bank_low = value & 0x3F,
                0x4000 | 0x5000 => self.huc1.bank_high = value & 0x7,
                _ => {}
            },
            MbcType::Huc3 => match addr & 0xF000 {
                0x0000 | 0x1000 => {
                    self.huc3.mode = value & 0xF;
                    self.mbc_ram_enable = self.huc3.mode == 0xA;
                }
                0x2000 | 0x3000 => self.huc3.rom_bank = value & 0x7F,
                0x4000 | 0x5000 => self.huc3.ram_bank = value & 0xF,
                _ => {}
            },
            MbcType::Tpp1 => match addr & 3 {
                0 => {
                    self.tpp1.rom_bank &= 0xFF00;
                    self.tpp1.rom_bank |= value as u16;
                }
                1 => {
                    self.tpp1.rom_bank &= 0xFF;
                    self.tpp1.rom_bank |= (value as u16) << 8;
                }
                2 => self.tpp1.ram_bank = value,
                3 => match value {
                    0 | 2 | 3 | 5 => self.tpp1.mode = value,
                    0x10 => {
                        self.rtc_latched = self.rtc_real;
                        self.battery_dirty = true;
                    }
                    0x11 => {
                        self.rtc_real = self.rtc_latched;
                        self.battery_dirty = true;
                    }
                    0x14 => self.tpp1_mr4 &= !0x8,
                    // The RTC mode is always accurate: no sync to the host's clock.
                    0x18 => self.tpp1_mr4 &= !0x4,
                    0x19 => self.tpp1_mr4 |= 0x4,

                    0x20..=0x23 => self.rumble_strength = value & 3,
                    _ => {}
                },
                _ => unreachable!(),
            },
        }
        self.update_mbc_mappings();
    }

    fn write_vram(&mut self, addr: u16, value: u8) {
        self.display_sync();
        if self.vram_write_blocked {
            //GB_log(gb, "Wrote %02x to %04x (VRAM) during mode 3\n", value, addr);
            return;
        }
        let bank_offset = if self.cgb_vram_bank { 0x2000 } else { 0 };
        self.vram[(addr as usize & 0x1FFF) + bank_offset] = value;
    }

    fn huc3_write(&mut self, value: u8) -> bool {
        match self.huc3.mode {
            // RTC Write
            0xB => {
                let access_index = self.huc3.access_index;
                match value >> 4 {
                    1 => {
                        if access_index < 3 {
                            self.huc3.read =
                                ((self.huc3.minutes >> (access_index * 4)) & 0xF) as u8;
                        } else if access_index < 7 {
                            self.huc3.read =
                                ((self.huc3.days >> ((access_index - 3) * 4)) & 0xF) as u8;
                        } else {
                            // GB_log(gb, "Attempting to read from unsupported HuC-3 register: %03x\n", gb->huc3.access_index);
                        }
                        self.huc3.access_index = self.huc3.access_index.wrapping_add(1);
                    }
                    2 | 3 => {
                        let nibble = (value & 0xF) as u16;
                        if access_index < 3 {
                            let shift = access_index * 4;
                            self.huc3.minutes &= !(0xF << shift);
                            self.huc3.minutes |= nibble << shift;
                        } else if access_index < 7 {
                            let shift = (access_index - 3) * 4;
                            self.huc3.days &= !(0xF << shift);
                            self.huc3.days |= nibble << shift;
                        } else if (0x58..=0x5A).contains(&access_index) {
                            let shift = (access_index - 0x58) * 4;
                            self.huc3.alarm_minutes &= !(0xF << shift);
                            self.huc3.alarm_minutes |= nibble << shift;
                            self.battery_dirty = true;
                        } else if (0x5B..=0x5E).contains(&access_index) {
                            let shift = (access_index - 0x5B) * 4;
                            self.huc3.alarm_days &= !(0xF << shift);
                            self.huc3.alarm_days |= nibble << shift;
                            self.battery_dirty = true;
                        } else if access_index == 0x5F {
                            self.huc3.alarm_enabled = value & 1 != 0;
                            self.battery_dirty = true;
                        } else {
                            // GB_log(gb, "Attempting to write %x to unsupported HuC-3 register: %03x\n", value & 0xF, gb->huc3.access_index);
                        }
                        if (value >> 4) == 3 {
                            self.huc3.access_index = self.huc3.access_index.wrapping_add(1);
                        }
                    }
                    4 => {
                        self.huc3.access_index &= 0xF0;
                        self.huc3.access_index |= value & 0xF;
                    }
                    5 => {
                        self.huc3.access_index &= 0x0F;
                        self.huc3.access_index |= (value & 0xF) << 4;
                    }
                    6 => self.huc3.access_flags = value & 0xF,

                    _ => {}
                }

                true
            }
            // RTC status
            0xD => {
                // Not sure what writes here mean, they're always 0xFE
                true
            }
            // IR mode
            0xE => {
                if self.cart_ir != (value & 1 != 0) {
                    self.cart_ir = value & 1 != 0;
                    // Was the infrared callback.
                    self.infrared_output = value & 1 != 0;
                }
                true
            }
            0xC => true,
            // 0: Disabled; 0xA: RAM
            _ => false,
        }
    }

    fn write_mbc7_ram(&mut self, addr: u16, value: u8) {
        if !self.mbc_ram_enable || !self.mbc7.secondary_ram_enable {
            return;
        }
        if addr >= 0xB000 {
            return;
        }
        match (addr >> 4) & 0xF {
            0 => {
                if value == 0x55 {
                    self.mbc7.latch_ready = true;
                    self.mbc7.x_latch = 0x8000;
                    self.mbc7.y_latch = 0x8000;
                }
            }
            1 => {
                if value == 0xAA {
                    self.mbc7.latch_ready = false;
                    self.mbc7.x_latch = (0x81D0 as f64 + 0x70 as f64 * self.accelerometer_x) as u16;
                    self.mbc7.y_latch = (0x81D0 as f64 + 0x70 as f64 * self.accelerometer_y) as u16;
                }
            }
            8 => {
                self.mbc7.eeprom_cs = value & 0x80 != 0;
                self.mbc7.eeprom_di = value & 2 != 0;
                if self.mbc7.eeprom_cs && !self.mbc7.eeprom_clk && (value & 0x40 != 0) {
                    // Clocked
                    self.mbc7.eeprom_do = self.mbc7.read_bits >> 15 != 0;
                    self.mbc7.read_bits <<= 1;
                    self.mbc7.read_bits |= 1;
                    if self.mbc7.argument_bits_left == 0 {
                        /* Not transferring extra bits for a command*/
                        self.mbc7.eeprom_command <<= 1;
                        self.mbc7.eeprom_command |= self.mbc7.eeprom_di as u16;
                        self.mbc7.eeprom_command &= 0x7FF;
                        if self.mbc7.eeprom_command & 0x400 != 0 {
                            // Got full command
                            let word = (self.mbc7.eeprom_command & 0x7F) as usize;
                            match (self.mbc7.eeprom_command >> 6) & 0xF {
                                0x8..=0xB => {
                                    // READ
                                    self.mbc7.read_bits = self.mbc7_eeprom_word(word);
                                    self.mbc7.eeprom_command = 0;
                                }
                                0x3 => {
                                    // EWEN (Eeprom Write ENable)
                                    self.mbc7.eeprom_write_enabled = true;
                                    self.mbc7.eeprom_command = 0;
                                }
                                0x0 => {
                                    // EWDS (Eeprom Write DiSable)
                                    self.mbc7.eeprom_write_enabled = false;
                                    self.mbc7.eeprom_command = 0;
                                }
                                0x4..=0x7 => {
                                    // WRITE
                                    if self.mbc7.eeprom_write_enabled {
                                        self.set_mbc7_eeprom_word(word, 0);
                                        self.battery_dirty = true;
                                    }
                                    self.mbc7.argument_bits_left = 16;
                                    // We still need to process this command, don't erase eeprom_command
                                }
                                0xC..=0xF => {
                                    // ERASE
                                    if self.mbc7.eeprom_write_enabled {
                                        self.set_mbc7_eeprom_word(word, 0xFFFF);
                                        self.battery_dirty = true;
                                        self.mbc7.read_bits = 0x3FFF; // Emulate some time to settle
                                    }
                                    self.mbc7.eeprom_command = 0;
                                }
                                0x2 => {
                                    // ERAL (ERase ALl)
                                    if self.mbc7.eeprom_write_enabled {
                                        let size = self.mbc_ram_size as usize;
                                        self.mbc_ram[..size].fill(0xFF);
                                        self.set_mbc7_eeprom_word(word, 0xFFFF);
                                        self.battery_dirty = true;
                                        self.mbc7.read_bits = 0xFF; // Emulate some time to settle
                                    }
                                    self.mbc7.eeprom_command = 0;
                                }
                                0x1 => {
                                    // WRAL (WRite ALl)
                                    if self.mbc7.eeprom_write_enabled {
                                        let size = self.mbc_ram_size as usize;
                                        self.mbc_ram[..size].fill(0);
                                        self.battery_dirty = true;
                                    }
                                    self.mbc7.argument_bits_left = 16;
                                    // We still need to process this command, don't erase eeprom_command
                                }
                                _ => unreachable!(),
                            }
                        }
                    } else {
                        // We're shifting in extra bits for a WRITE/WRAL command
                        self.mbc7.argument_bits_left -= 1;
                        self.mbc7.eeprom_do = true;
                        if self.mbc7.eeprom_di {
                            let bit: u16 = 1 << self.mbc7.argument_bits_left;
                            if self.mbc7.eeprom_command & 0x100 != 0 {
                                // WRITE
                                let word = (self.mbc7.eeprom_command & 0x7F) as usize;
                                let value = self.mbc7_eeprom_word(word) | bit;
                                self.set_mbc7_eeprom_word(word, value);
                                self.battery_dirty = true;
                            } else {
                                // WRAL
                                for i in 0..0x7F {
                                    let value = self.mbc7_eeprom_word(i) | bit;
                                    self.set_mbc7_eeprom_word(i, value);
                                    self.battery_dirty = true;
                                }
                            }
                        }
                        if self.mbc7.argument_bits_left == 0 {
                            // We're done
                            self.mbc7.eeprom_command = 0;
                            // Emulate some time to settle
                            self.mbc7.read_bits =
                                if self.mbc7.eeprom_command & 0x100 != 0 { 0xFF } else { 0x3FFF };
                        }
                    }
                }
                self.mbc7.eeprom_clk = value & 0x40 != 0;
            }
            _ => {}
        }
    }

    fn write_mbc_ram(&mut self, addr: u16, value: u8) {
        if self.cartridge_type.mbc_type == MbcType::Mbc7 {
            self.write_mbc7_ram(addr, value);
            return;
        }

        if self.cartridge_type.mbc_type == MbcType::Huc3 && self.huc3_write(value) {
            return;
        }

        if self.camera_registers_mapped {
            self.camera_write_register(addr, value);
            return;
        }

        if self.cartridge_type.mbc_type == MbcType::Tpp1 {
            match self.tpp1.mode {
                3 => {}
                5 => {
                    self.rtc_latched.data[((addr & 3) ^ 3) as usize] = value;
                    return;
                }
                _ => return,
            }
        }

        if !self.mbc_ram_enable && self.cartridge_type.mbc_type != MbcType::Huc1 {
            return;
        }

        if self.cartridge_type.mbc_type == MbcType::Huc1 && self.huc1.ir_mode {
            if self.cart_ir != (value & 1 != 0) {
                self.cart_ir = value & 1 != 0;
                // Was the infrared callback.
                self.infrared_output = value & 1 != 0;
            }
            return;
        }

        if self.cartridge_type.has_rtc && self.mbc3_rtc_mapped() {
            if self.mbc_ram_bank <= 4 {
                // The RTC mode is always accurate: no sync to the host's clock on a write to bit 6 of the high byte.
                if self.mbc_ram_bank == 0 {
                    self.rtc_cycles = 0;
                }
                self.rtc_real.data[self.mbc_ram_bank as usize] = value;
            }
            return;
        }

        if self.mbc_ram.is_empty() || self.mbc_ram_size == 0 {
            return;
        }

        if self.cartridge_type.mbc_type == MbcType::Camera
            && (self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] & 1 != 0)
        {
            /* Forbid writing to RAM while the camera is busy. */
            return;
        }

        let mut effective_bank = self.mbc_ram_bank;
        if self.cartridge_type.mbc_type == MbcType::Mbc3 && !self.is_mbc30 {
            if self.cartridge_type.has_rtc && effective_bank > 3 {
                return;
            }
            effective_bank &= 0x3;
        }

        let index =
            ((addr as u32 & 0x1FFF) + effective_bank as u32 * 0x2000) & (self.mbc_ram_size - 1);
        self.mbc_ram[index as usize] = value;
        self.battery_dirty = true;
    }

    fn write_ram(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize & 0x0FFF] = value;
    }

    fn write_banked_ram(&mut self, addr: u16, value: u8) {
        self.ram[(addr as usize & 0x0FFF) + self.cgb_ram_bank as usize * 0x1000] = value;
    }

    fn write_oam(&mut self, mut addr: u8, value: u8) {
        if addr < 0xA0 {
            self.oam[addr as usize] = value;
            return;
        }
        match self.model {
            Model::CgbD => {
                if addr >= 0xC0 {
                    addr |= 0xF0;
                }
                self.extra_oam[(addr - 0xA0) as usize] = value;
            }
            Model::CgbC | Model::CgbB | Model::CgbA | Model::Cgb0 => {
                addr &= !0x18;
                self.extra_oam[(addr - 0xA0) as usize] = value;
            }
            Model::CgbE | Model::AgbA | Model::GbpA | Model::DmgB | Model::Mgb => {}
        }
    }

    fn write_high_memory(&mut self, addr: u16, mut value: u8) {
        if addr < 0xFE00 {
            self.log(format_args!("Wrote {value:02x} to {addr:04x} (RAM Mirror)\n"));
            self.write_banked_ram(addr, value);
            return;
        }

        if addr < 0xFF00 {
            self.display_sync();
            if self.oam_write_blocked {
                self.trigger_oam_bug(addr);
                return;
            }

            if self.is_dma_active() {
                /* Todo: Does writing to OAM during DMA causes the OAM bug? */
                return;
            }

            if self.is_cgb() {
                self.write_oam(addr as u8, value);
                return;
            }

            if addr < 0xFEA0 {
                let row = (addr & 0xF8) as usize;
                if self.accessed_oam_row == 0xA0 {
                    for i in 0..8 {
                        if (i & 6) != (addr as usize & 6) {
                            self.oam[row + i] = self.oam[0x98 + i];
                        } else {
                            self.oam[row + i] = bitwise_glitch(
                                self.oam[row + i] as u16,
                                self.oam[0x9C] as u16,
                                self.oam[0x98 + i] as u16,
                            ) as u8;
                        }
                    }
                }

                self.oam[(addr & 0xFF) as usize] = value;

                if self.accessed_oam_row == 0 {
                    self.oam[0] = bitwise_glitch(
                        self.oam[0] as u16,
                        self.oam[row] as u16,
                        self.oam[(addr & 0xFE) as usize] as u16,
                    ) as u8;
                    self.oam[1] = bitwise_glitch(
                        self.oam[1] as u16,
                        self.oam[row + 1] as u16,
                        self.oam[((addr & 0xFE) | 1) as usize] as u16,
                    ) as u8;
                    for i in 2..8 {
                        self.oam[i] = self.oam[row + i];
                    }
                }
            } else if self.accessed_oam_row == 0 {
                self.oam[(addr & 0x7) as usize] = value;
            }
            return;
        }

        /* Todo: Clean this code up: use a function table and move relevant code to display.c and timing.c
        (APU read and writes are already at apu.c) */
        if addr < 0xFF80 {
            self.sync_ppu_if_needed(addr as u8);
            let reg = addr as u8;

            /* Hardware registers */
            match reg {
                IO_WX => {
                    self.io_registers[reg as usize] = value;
                    self.update_wx_glitch();
                }

                IO_IF | IO_SCX | IO_SCY | IO_BGP | IO_OBP0 | IO_OBP1 | IO_SB | IO_PSWX
                | IO_PSWY | IO_PSW | IO_PGB => {
                    self.io_registers[reg as usize] = value;
                }
                IO_OPRI => {
                    if (!self.boot_rom_finished || (self.io_registers[IO_KEY0 as usize] & 8 != 0))
                        && self.is_cgb()
                    {
                        self.io_registers[reg as usize] = value;
                        self.object_priority =
                            if value & 1 != 0 { OBJECT_PRIORITY_X } else { OBJECT_PRIORITY_INDEX };
                    } else if self.cgb_mode {
                        self.io_registers[reg as usize] = value;
                    }
                }
                IO_WY => {
                    self.io_registers[reg as usize] = value;
                    self.wy_check_scheduled = true;
                }

                IO_LYC => {
                    /* TODO: Probably completely wrong in double speed mode */

                    /* TODO: This hack is disgusting */
                    if self.display_state == 29 && self.is_cgb() {
                        self.ly_for_comparison = 153;
                        self.stat_update();
                        self.ly_for_comparison = 0;
                    }

                    self.io_registers[reg as usize] = value;

                    /* These are the states when LY changes, let the display routine call GB_STAT_update for use
                    so it correctly handles T-cycle accurate LYC writes */
                    if !self.is_cgb()
                        || (self.display_state != 35
                            && self.display_state != 26
                            && self.display_state != 15
                            && self.display_state != 16)
                    {
                        /* More hacks to make LYC write conflicts work */
                        if self.display_state == 14 && self.is_cgb() {
                            self.ly_for_comparison = 153;
                            self.stat_update();
                            self.ly_for_comparison = 0xFFFF; // -1
                        } else {
                            self.stat_update();
                        }
                    }
                }

                IO_TIMA => {
                    if self.tima_reload_state != TIMA_RELOADED {
                        self.io_registers[IO_TIMA as usize] = value;
                    }
                }

                IO_TMA => {
                    self.io_registers[IO_TMA as usize] = value;
                    if self.tima_reload_state != TIMA_RUNNING {
                        self.io_registers[IO_TIMA as usize] = value;
                    }
                }

                IO_TAC => {
                    self.emulate_timer_glitch(self.io_registers[IO_TAC as usize], value);
                    self.io_registers[IO_TAC as usize] = value;
                }

                IO_LCDC => {
                    if (value & LCDC_ENABLE != 0)
                        && (self.io_registers[IO_LCDC as usize] & LCDC_ENABLE == 0)
                    {
                        // LCD turned on
                        // Left out: the LCD status callback.
                        if !self.lcd_disabled_outside_of_vblank
                            && (self.cycles_since_vblank_callback > 10 * 456)
                        {
                            // Trigger a vblank here so we don't exceed LCDC_PERIOD
                            self.display_vblank(VblankType::Artificial);
                        }

                        self.display_cycles = 0;
                        self.display_state = 0;
                        self.double_speed_alignment = 0;
                        self.cycles_for_line = 0;
                        // Not a Super Game Boy: the first frame is skipped.
                        self.frame_skip_state = FRAMESKIP_LCD_TURNED_ON;
                        self.timing_sync();
                    } else if (value & LCDC_ENABLE == 0)
                        && (self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0)
                    {
                        /* Sync after turning off LCD */
                        // Left out: the LCD status callback.
                        self.double_speed_alignment = 0;
                        if self.model <= Model::CgbE {
                            /* TODO: Verify this, it's a bit... odd */
                            self.is_odd_frame ^= true;
                        }
                        self.timing_sync();
                        self.lcd_off();
                    }
                    /* Handle disabling objects while already fetching an object */
                    if !self.is_cgb()
                        && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN != 0)
                        && (value & LCDC_OBJ_EN == 0)
                        && self.during_object_fetch
                    {
                        self.cycles_for_line = (self.cycles_for_line as i32)
                            .wrapping_add(self.display_cycles / 2)
                            as u16;
                        self.display_cycles = 0;
                        self.object_fetch_aborted = true;
                    }
                    self.io_registers[IO_LCDC as usize] = value;
                    self.wy_check_scheduled = true;
                }

                IO_STAT => {
                    self.io_registers[IO_STAT as usize] &= 7;
                    self.io_registers[IO_STAT as usize] |= value & !7;
                    self.io_registers[IO_STAT as usize] |= 0x80;

                    /* Annoying edge timing case */
                    if self.cgb_double_speed
                        && self.display_state == 8
                        && self.oam_search_index == 0
                        && self.display_cycles == 0
                        && (value & 0x20 != 0)
                    {
                        self.mode_for_interrupt = 2;
                        self.stat_update();
                        self.mode_for_interrupt = 0xFF; // -1
                    } else {
                        self.stat_update();
                    }
                }

                IO_DIV => {
                    self.during_div_write = true;
                    self.set_internal_div_counter(0);
                    self.during_div_write = false;
                    /* Reset the div state machine */
                    self.div_state = 0;
                    self.div_cycles = 0;
                }

                IO_JOYP => {
                    // Left out: the JOYP write callback (it is never set).
                    if (self.io_registers[IO_JOYP as usize] & 0x30) != (value & 0x30) {
                        // Never a Super Game Boy.
                        if !self.is_cgb() {
                            if self.joyp_switching_delay != 0 {
                                self.io_registers[IO_JOYP as usize] = (self.joyp_switch_value
                                    & 0xF0)
                                    | (self.io_registers[IO_JOYP as usize] & 0x0F);
                            }
                            self.joyp_switch_value = value;
                            let mut delay: u8 = match ((self.io_registers[IO_JOYP as usize] & 0x30)
                                >> 4)
                                | ((value & 0x30) >> 2)
                            {
                                0x4 => 48,
                                0x6 => {
                                    if self.model == Model::Mgb {
                                        56
                                    } else {
                                        48
                                    }
                                }
                                0x8 => 24,
                                0x9 => 24,
                                0xC => 48,
                                0xD => 24,
                                0xE => 48,
                                _ => 0,
                            };
                            if delay != 0 && self.model == Model::Mgb {
                                delay -= 16;
                            }
                            self.joyp_switching_delay = if self.joyp_switching_delay < delay {
                                delay
                            } else {
                                self.joyp_switching_delay
                            };
                            if self.joyp_switching_delay != 0 {
                                value &= self.io_registers[IO_JOYP as usize];
                                self.joypad_is_stable = false;
                            }
                        }
                        // Left out: GB_sgb_write.
                        self.io_registers[IO_JOYP as usize] =
                            (value & 0xF0) | (self.io_registers[IO_JOYP as usize] & 0x0F);
                        self.update_joyp();
                    }
                }

                IO_BANK => {
                    let mapped = !self.boot_rom_finished;
                    self.boot_rom_finished |= value & 1 != 0;
                    // Not in SameBoy: the colours of a game for the monochrome models.
                    if mapped && self.boot_rom_finished {
                        self.keep_compatibility_palettes();
                    }
                }

                IO_KEY0 => {
                    if self.is_cgb() && !self.boot_rom_finished {
                        self.cgb_mode = (value & 0xC) == 0; /* The real "contents" of this register aren't quite known yet. */
                        self.io_registers[IO_KEY0 as usize] = value;
                    }
                }

                IO_DMA => {
                    self.dma_restarting =
                        self.dma_current_dest != 0xA1 && self.dma_current_dest != 0xA0;
                    self.dma_cycles = 0;
                    self.dma_cycles_modulo = 2;
                    self.dma_current_dest = 0xFF;
                    self.dma_current_src = (value as u16) << 8;
                    self.io_registers[IO_DMA as usize] = value;
                    self.stat_update();
                }
                IO_SVBK => {
                    if self.cgb_mode || (self.is_cgb() && !self.boot_rom_finished) {
                        self.cgb_ram_bank = value & 0x7;
                        if self.cgb_ram_bank == 0 {
                            self.cgb_ram_bank += 1;
                        }
                        self.io_registers[IO_SVBK as usize] = value | !0x7;
                    }
                }
                IO_VBK => {
                    if !self.cgb_mode {
                        return;
                    }
                    self.cgb_vram_bank = value & 0x1 != 0;
                }

                IO_BGPI | IO_OBPI => {
                    if !self.is_cgb() {
                        return;
                    }
                    self.io_registers[reg as usize] = value;
                }
                IO_BGPD | IO_OBPD => {
                    if !self.cgb_mode && self.boot_rom_finished {
                        /* Todo: Due to the behavior of a broken Game & Watch Gallery 2 ROM on a real CGB. A proper test ROM
                        is required. */
                        return;
                    }

                    let index_reg = (reg - 1) as usize;
                    if self.cgb_palettes_blocked {
                        if self.io_registers[index_reg] & 0x80 != 0 {
                            self.io_registers[index_reg] =
                                self.io_registers[index_reg].wrapping_add(1);
                            self.io_registers[index_reg] |= 0x80;
                        }
                        return;
                    }
                    let index = self.io_registers[index_reg] & 0x3F;
                    if reg == IO_BGPD {
                        self.background_palettes_data[index as usize] = value;
                    } else {
                        self.object_palettes_data[index as usize] = value;
                    }
                    self.palette_changed(reg == IO_BGPD, index);
                    if self.io_registers[index_reg] & 0x80 != 0 {
                        self.io_registers[index_reg] = self.io_registers[index_reg].wrapping_add(1);
                        self.io_registers[index_reg] |= 0x80;
                    }
                }
                IO_KEY1 => {
                    if !self.cgb_mode {
                        return;
                    }
                    self.io_registers[IO_KEY1 as usize] = value;
                }
                IO_HDMA1 => {
                    if self.cgb_mode {
                        self.hdma_current_src &= 0xF0;
                        self.hdma_current_src |= (value as u16) << 8;
                    }
                    /* Range 0xE*** like 0xF***  and can't overflow (with 0x800 bytes) to anything meaningful */
                    if self.hdma_current_src >= 0xE000 {
                        self.hdma_current_src |= 0xF000;
                    }
                }
                IO_HDMA2 => {
                    if self.cgb_mode {
                        self.hdma_current_src &= 0xFF00;
                        self.hdma_current_src |= (value & 0xF0) as u16;
                    }
                }
                IO_HDMA3 => {
                    if self.cgb_mode {
                        self.hdma_current_dest &= 0xF0;
                        self.hdma_current_dest |= (value as u16) << 8;
                    }
                }
                IO_HDMA4 => {
                    if self.cgb_mode {
                        self.hdma_current_dest &= 0xFF00;
                        self.hdma_current_dest |= (value & 0xF0) as u16;
                    }
                }
                IO_HDMA5 => {
                    if !self.cgb_mode {
                        return;
                    }
                    self.hdma_steps_left = (value & 0x7F) + 1;
                    if (value & 0x80) == 0 && self.hdma_on_hblank {
                        self.hdma_on_hblank = false;
                        return;
                    }
                    self.hdma_on = (value & 0x80) == 0;
                    self.hdma_on_hblank = (value & 0x80) != 0;
                    if self.hdma_on_hblank
                        && (self.io_registers[IO_STAT as usize] & 3) == 0
                        && self.display_state != 7
                    {
                        self.hdma_on = true;
                    }
                }

                /*  TODO: What happens when starting a transfer during external clock?
                TODO: When a cable is connected, the clock of the other side affects "zombie" serial clocking */
                IO_SC => {
                    self.serial_count = 0;
                    if !self.cgb_mode {
                        value |= 2;
                    }
                    if self.serial_master_clock {
                        self.serial_master_edge();
                    }
                    self.io_registers[IO_SC as usize] = value | !0x83;
                    self.serial_mask = if self.cgb_mode && (value & 2 != 0) { 4 } else { 0x80 };
                    // Left out: the serial transfer bit start callback (no link partner).
                }

                IO_RP => {
                    if !self.is_cgb() {
                        return;
                    }
                    if (self.io_registers[IO_RP as usize] ^ value) & 1 != 0 {
                        // Was the infrared callback.
                        self.infrared_output = value & 1 != 0;
                    }
                    self.io_registers[IO_RP as usize] = value;
                }

                _ => {
                    if (IO_NR10..=IO_WAV_END).contains(&reg) {
                        // Left out: GB_apu_vgm_write.
                        self.apu_write(reg, value);
                        return;
                    }
                    self.log(format_args!("Wrote {value:02x} to {addr:04x} (HW Register)\n"));
                }
            }
            return;
        }

        if addr == 0xFFFF {
            self.display_sync();
            /* Interrupt mask */
            self.interrupt_enable = value;
            return;
        }

        /* HRAM */
        self.hram[(addr - 0xFF80) as usize] = value;
    }

    #[inline(always)]
    pub(crate) fn write_memory(&mut self, addr: u16, value: u8) {
        if self.dma_current_dest == 0xA1 && self.boot_rom_finished {
            if (0xC000..0xE000).contains(&addr) {
                let idx = if addr < 0xD000 {
                    addr as usize & 0x0FFF
                } else {
                    (addr as usize & 0x0FFF) + self.cgb_ram_bank as usize * 0x1000
                };
                self.ram[idx] = value;
                if !self.is_cgb() {
                    self.data_bus = value;
                    self.data_bus_decay_countdown = self.data_bus_decay;
                    self.active_batch.data_bus_decay_step = self.active_batch.deferred_steps;
                }
                return;
            } else if (0xFF80..0xFFFF).contains(&addr) {
                self.hram[(addr - 0xFF80) as usize] = value;
                return;
            }
        }
        self.write_memory_slow(addr, value);
    }

    #[cold]
    #[inline(never)]
    fn write_memory_slow(&mut self, mut addr: u16, value: u8) {
        self.invalidate_or_flush_quiet_slow_mem();
        // Left out: watchpoints.
        if self.bus_for_addr(addr) == Bus::Main && addr < 0xFF00 {
            self.data_bus = value;
            self.data_bus_decay_countdown = self.data_bus_decay;
        }

        // Left out: the write memory callback. In its place, for developer tools, the writes of the
        // boot ROM (`GameBoy::note_boot_writes`).
        if !self.boot_rom_finished
            && let Some(writes) = &mut self.boot_writes
        {
            writes.push((self.step_clock + u64::from(self.cycles_since_run), addr, value));
        }

        if self.is_addr_in_dma_use(addr) {
            let oam_write = addr >= 0xFE00;
            if self.is_cgb()
                && self.bus_for_addr(addr) == Bus::Main
                && self.dma_current_src >= 0xE000
            {
                /* This is cart specific! Everdrive 7X on a CGB-A or 0 behaves differently. */
                return;
            }

            if self.is_cgb()
                && (self.dma_current_src < 0xC000 || self.dma_current_src >= 0xE000)
                && addr >= 0xC000
            {
                // TODO: this should probably affect the DMA dest as well
                addr = (self.dma_current_src.wrapping_sub(1) & 0x1000) | (addr & 0xFFF) | 0xC000;
                // SameBoy's goto write: straight to the write below.
            } else {
                if self.is_cgb() && self.dma_current_src >= 0xE000 && addr >= 0xC000 {
                    // TODO: this should probably affect the DMA dest as well
                    addr =
                        (self.dma_current_src.wrapping_sub(1) & 0x1000) | (addr & 0xFFF) | 0xC000;
                } else {
                    addr = self.dma_current_src.wrapping_sub(1);
                }
                if self.is_cgb() || addr >= 0xA000 {
                    let dest = (self.dma_current_dest - 1) as usize;
                    if addr < 0xA000 {
                        self.oam[dest] = 0;
                    } else if self.model < Model::Cgb0 || self.model == Model::CgbB {
                        self.oam[dest] &= value;
                    } else if (self.model < Model::CgbC || self.model > Model::CgbE) && !oam_write {
                        self.oam[dest] = value;
                    }
                    if self.model < Model::CgbE || addr >= 0xA000 {
                        return;
                    }
                }
            }
        }
        WRITE_MAP[(addr >> 12) as usize](self, addr, value);
    }

    pub(crate) fn is_dma_active(&mut self) -> bool {
        self.dma_current_dest != 0xA1
    }

    pub(crate) fn dma_run(&mut self) {
        if self.dma_current_dest == 0xA1 {
            return;
        }
        if self.halted || self.stopped {
            return;
        }
        let mut cycles: i32 = self.dma_cycles as i32 + self.dma_cycles_modulo as i32;
        self.in_dma_read = true;
        while cycles >= 4 {
            cycles -= 4;
            if self.dma_current_dest >= 0xA0 {
                self.dma_current_dest = self.dma_current_dest.wrapping_add(1);
                if self.display_state == 8 {
                    self.io_registers[IO_STAT as usize] |= 2;
                    self.stat_update();
                }
                break;
            }
            if self.hdma_in_progress
                && (self.hdma_steps_left > 1 || (self.hdma_current_dest & 0xF) != 0xF)
            {
                self.dma_current_dest = self.dma_current_dest.wrapping_add(1);
            } else if self.dma_current_src < 0xE000 {
                let byte = self.read_memory(self.dma_current_src);
                self.oam[self.dma_current_dest as usize] = byte;
                self.dma_current_dest = self.dma_current_dest.wrapping_add(1);
            } else {
                let byte = if self.is_cgb() {
                    0xFF
                } else {
                    self.read_memory(self.dma_current_src & !0x2000)
                };
                self.oam[self.dma_current_dest as usize] = byte;
                self.dma_current_dest = self.dma_current_dest.wrapping_add(1);
            }

            /* dma_current_src must be the correct value during GB_read_memory */
            self.dma_current_src = self.dma_current_src.wrapping_add(1);
            self.dma_ppu_vram_conflict = false;
        }
        self.in_dma_read = false;
        self.dma_cycles_modulo = cycles as i8;
        self.dma_cycles = 0;
    }

    pub(crate) fn hdma_run(&mut self) {
        let cycles: u8 = if self.cgb_double_speed { 4 } else { 2 };
        /* TODO: This portion of code is probably inaccurate because it probably depends on my specific GB-Live32 */
        // SameBoy has the following under #if 0:
        // /* This is a bit cart, revision and unit specific. TODO: what if PC is in cart RAM? */
        // if (gb->model < GB_MODEL_CGB_D || gb->pc > 0x8000) {
        //     gb->data_bus = 0xFF;
        // }
        self.addr_for_hdma_conflict = 0xFFFF;
        let vram_base: usize = if self.cgb_vram_bank { 0x2000 } else { 0 };
        self.hdma_in_progress = true;
        self.advance_cycles(cycles);
        while self.hdma_on {
            let mut byte = self.data_bus;
            self.addr_for_hdma_conflict = 0xFFFF;

            if self.hdma_current_src < 0x8000
                || (self.hdma_current_src & 0xE000) == 0xC000
                || (self.hdma_current_src & 0xE000) == 0xA000
            {
                byte = self.read_memory(self.hdma_current_src);
            }
            if self.is_dma_active() && (self.dma_cycles_modulo == 2 || self.cgb_double_speed) {
                self.write_oam(self.hdma_current_src as u8, byte);
            }
            self.hdma_current_src = self.hdma_current_src.wrapping_add(1);
            self.advance_cycles(cycles);
            if self.addr_for_hdma_conflict == 0xFFFF
            /* || ((gb->model & ~GB_MODEL_GBP_BIT) >= GB_MODEL_AGB_B && gb->cgb_double_speed) */
            {
                let addr = (self.hdma_current_dest & 0x1FFF) as usize;
                self.hdma_current_dest = self.hdma_current_dest.wrapping_add(1);
                self.vram[vram_base + addr] = byte;
                // TODO: vram_write_blocked might not be the correct timing
                if self.vram_write_blocked
                /* && (gb->model & ~GB_MODEL_GBP_BIT) < GB_MODEL_AGB_B */
                {
                    self.vram[(vram_base ^ 0x2000) + addr] = byte;
                }
            } else {
                if self.model == Model::CgbE || self.cgb_double_speed {
                    /*
                        These corruptions revision (unit?) specific in single speed. They happen only on my CGB-E.
                    */
                    self.addr_for_hdma_conflict &= 0x1FFF;
                    // TODO: there are *some* scenarions in single speed mode where this write doesn't happen. What's the logic?
                    let addr =
                        (self.hdma_current_dest & self.addr_for_hdma_conflict & 0x1FFF) as usize;
                    self.vram[vram_base + addr] = byte;
                    // TODO: vram_write_blocked might not be the correct timing
                    if self.vram_write_blocked
                    /* && (gb->model & ~GB_MODEL_GBP_BIT) < GB_MODEL_AGB_B */
                    {
                        self.vram[(vram_base ^ 0x2000) + addr] = byte;
                    }
                }
                self.hdma_current_dest = self.hdma_current_dest.wrapping_add(1);
            }

            if (self.hdma_current_dest & 0xF) == 0 {
                self.hdma_steps_left = self.hdma_steps_left.wrapping_sub(1);
                if self.hdma_steps_left == 0 || self.hdma_current_dest == 0 {
                    self.hdma_on = false;
                    self.hdma_on_hblank = false;
                } else if self.hdma_on_hblank {
                    self.hdma_on = false;
                }
            }
        }
        self.hdma_in_progress = false; // TODO: timing? (affects VRAM reads)
        if !self.cgb_double_speed {
            self.advance_cycles(2);
        }
    }
}

#[rustfmt::skip]
/// `read_map`: the reader of each 4 KiB of the address space, by `addr >> 12`.
static READ_MAP: [ReadFunction; 16] = [
    Gb::read_rom,         Gb::read_rom,         Gb::read_rom,     Gb::read_rom,     /* 0XXX, 1XXX, 2XXX, 3XXX */
    Gb::read_mbc_rom,     Gb::read_mbc_rom,     Gb::read_mbc_rom, Gb::read_mbc_rom, /* 4XXX, 5XXX, 6XXX, 7XXX */
    Gb::read_vram,        Gb::read_vram,                                            /* 8XXX, 9XXX */
    Gb::read_mbc_ram,     Gb::read_mbc_ram,                                         /* AXXX, BXXX */
    Gb::read_ram,         Gb::read_banked_ram,                                      /* CXXX, DXXX */
    Gb::read_ram,         Gb::read_high_memory,                                     /* EXXX FXXX */
];

#[rustfmt::skip]
/// `write_map`: the writer of each 4 KiB of the address space, by `addr >> 12`.
static WRITE_MAP: [WriteFunction; 16] = [
    Gb::write_mbc,     Gb::write_mbc,    Gb::write_mbc, Gb::write_mbc, /* 0XXX, 1XXX, 2XXX, 3XXX */
    Gb::write_mbc,     Gb::write_mbc,    Gb::write_mbc, Gb::write_mbc, /* 4XXX, 5XXX, 6XXX, 7XXX */
    Gb::write_vram,    Gb::write_vram,                                 /* 8XXX, 9XXX */
    Gb::write_mbc_ram, Gb::write_mbc_ram,                              /* AXXX, BXXX */
    Gb::write_ram,     Gb::write_banked_ram,                           /* CXXX, DXXX */
    Gb::write_ram,     Gb::write_high_memory,                          /* EXXX FXXX */
];

fn bitwise_glitch(a: u16, b: u16, c: u16) -> u16 {
    ((a ^ c) & (b ^ c)) ^ c
}

fn bitwise_glitch_read(a: u16, b: u16, c: u16) -> u16 {
    b | (a & c)
}

fn bitwise_glitch_read_secondary(a: u16, b: u16, c: u16, d: u16) -> u16 {
    (b & (a | c | d)) | (a & c & d)
}

/*
 Used on the MGB in some scenarios
static uint16_t bitwise_glitch_mgb(uint16_t a, uint16_t b, uint16_t c, uint16_t d, uint16_t e, bool variant)
{
    return (c & (e | d | b | (variant? 0 : a))) | (b & d & (a | e));
}
*/

fn bitwise_glitch_tertiary_read_1(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    c | (a & b & d & e)
}

fn bitwise_glitch_tertiary_read_2(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    (c & (a | b | d | e)) | (a & b & d & e)
}

fn bitwise_glitch_tertiary_read_3(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    (c & (a | b | d | e)) | (b & d & e)
}

fn bitwise_glitch_quaternary_read_dmg(
    a: u16,
    b: u16,
    c: u16,
    d: u16,
    e: u16,
    f: u16,
    g: u16,
    h: u16,
) -> u16 {
    /* On my DMG, some cases are non-deterministic, while on some other DMGs they yield constant zeros.
    The non deterministic cases are affected by (on the row 40 case) 34, 36, 3e and 28, and potentially
    others. For my own sanity I'm going to emulate the DMGs that output zeros. */
    let _ = a;
    (e & (h | g | (!d & f) | c | b)) | (c & g & h)
}

/*

// Oh my.
static uint16_t bitwise_glitch_quaternary_read_mgb(uint16_t a, uint16_t b, uint16_t c, uint16_t d,
                                                   uint16_t e, uint16_t f, uint16_t g, uint16_t h)
{
    return (e & (h | g | c | (a & b))) | ((c & h) & (g & (~f | b | a | ~d) | (a & b & f)));
}
*/

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unused_oam_area_reads_as_each_model_has_it() {
        let mut gb = Gb::zeroed();
        gb.model = Model::DmgB;
        assert_eq!(gb.read_oam(0xB3), 0);
        gb.model = Model::CgbE;
        assert_eq!(gb.read_oam(0xB3), 0xBB);
        gb.model = Model::CgbC;
        gb.write_oam(0xA5, 0x77);
        // 0xBD has bits 3 and 4 cleared: it is 0xA5.
        assert_eq!(gb.read_oam(0xBD), 0x77);
        gb.model = Model::CgbD;
        gb.write_oam(0xC1, 0x66);
        assert_eq!(gb.read_oam(0xF1), 0x66);
    }

    #[test]
    fn the_oam_bug_at_row_0xa0_reaches_the_bytes_after_oam() {
        // SameBoy's OAM is followed by background_palettes_data, which the OAM bug
        // writes when the PPU's row is 0xA0.
        let mut gb = Gb::zeroed();
        for (i, byte) in gb.oam.iter_mut().enumerate() {
            *byte = i as u8;
        }
        gb.set_oam_word(0xA0, 0x1234);
        assert_eq!(gb.background_palettes_data[..2], [0x34, 0x12]);
        assert_eq!(gb.oam_word(0x9E), 0x9F9E);
    }

    #[test]
    fn the_bitwise_glitches_are_sameboys_formulas() {
        assert_eq!(bitwise_glitch(0xF0F0, 0xFF00, 0x0FF0), 0xFFF0);
        assert_eq!(bitwise_glitch_read(0x00FF, 0x0F00, 0x0F0F), 0x0F0F);
        assert_eq!(bitwise_glitch_read_secondary(0x00FF, 0xFF00, 0x0FF0, 0xF00F), 0xFF00);
    }
}

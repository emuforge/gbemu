//! The memory map: reads and writes from the CPU, cartridge mappers' registers,
//! the I/O registers, OAM DMA and HDMA, and the OAM corruption bug.
//!
//! Ported from SameBoy's `Core/memory.c` (MIT). Left out: the read and write
//! memory callbacks (the debugger's), watchpoints, cheats, the Super Game Boy's
//! JOYP packets and the VGM recording of APU writes.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/memory.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::model::Model;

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

// memory.c
impl Gb {
    fn bus_for_addr(&mut self, addr: u16) -> Bus {
        todo!("port memory.c: bus_for_addr")
    }

    pub(crate) fn trigger_oam_bug(&mut self, address: u16) {
        todo!("port memory.c: GB_trigger_oam_bug")
    }

    fn oam_bug_secondary_read_corruption(&mut self) {
        todo!("port memory.c: oam_bug_secondary_read_corruption")
    }

    fn oam_bug_quaternary_read_corruption(&mut self, bitwise_op: QuaternaryGlitch) {
        todo!("port memory.c: oam_bug_quaternary_read_corruption")
    }

    fn oam_bug_tertiary_read_corruption(&mut self, bitwise_op: TertiaryGlitch) {
        todo!("port memory.c: oam_bug_tertiary_read_corruption")
    }

    pub(crate) fn trigger_oam_bug_read(&mut self, address: u16) {
        todo!("port memory.c: GB_trigger_oam_bug_read")
    }

    fn is_addr_in_dma_use(&mut self, addr: u16) -> bool {
        todo!("port memory.c: is_addr_in_dma_use")
    }

    fn read_rom(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_rom")
    }

    fn read_mbc_rom(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_mbc_rom")
    }

    fn read_vram(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_vram")
    }

    fn read_mbc7_ram(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_mbc7_ram")
    }

    fn read_mbc_ram(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_mbc_ram")
    }

    fn read_ram(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_ram")
    }

    fn read_banked_ram(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_banked_ram")
    }

    fn sync_ppu_if_needed(&mut self, register_accessed: u8) {
        todo!("port memory.c: sync_ppu_if_needed")
    }

    pub(crate) fn read_oam(&mut self, addr: u8) -> u8 {
        todo!("port memory.c: GB_read_oam")
    }

    fn read_high_memory(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: read_high_memory")
    }

    pub(crate) fn read_memory(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: GB_read_memory (Left out: watchpoints, cheats, read_memory_callback)")
    }

    pub(crate) fn safe_read_memory(&mut self, addr: u16) -> u8 {
        todo!("port memory.c: GB_safe_read_memory (Left out: cheats, read_memory_callback)")
    }

    fn write_mbc(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_mbc")
    }

    fn write_vram(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_vram")
    }

    fn huc3_write(&mut self, value: u8) -> bool {
        todo!("port memory.c: huc3_write")
    }

    fn write_mbc7_ram(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_mbc7_ram")
    }

    fn write_mbc_ram(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_mbc_ram")
    }

    fn write_ram(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_ram")
    }

    fn write_banked_ram(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_banked_ram")
    }

    fn write_oam(&mut self, addr: u8, value: u8) {
        todo!("port memory.c: write_oam")
    }

    fn write_high_memory(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: write_high_memory")
    }

    pub(crate) fn write_memory(&mut self, addr: u16, value: u8) {
        todo!("port memory.c: GB_write_memory (Left out: watchpoints, write_memory_callback)")
    }

    pub(crate) fn is_dma_active(&mut self) -> bool {
        todo!("port memory.c: GB_is_dma_active")
    }

    pub(crate) fn dma_run(&mut self) {
        todo!("port memory.c: GB_dma_run")
    }

    pub(crate) fn hdma_run(&mut self) {
        todo!("port memory.c: GB_hdma_run")
    }
}

fn bitwise_glitch(a: u16, b: u16, c: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch")
}

fn bitwise_glitch_read(a: u16, b: u16, c: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch_read")
}

fn bitwise_glitch_read_secondary(a: u16, b: u16, c: u16, d: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch_read_secondary")
}

fn bitwise_glitch_tertiary_read_1(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch_tertiary_read_1")
}

fn bitwise_glitch_tertiary_read_2(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch_tertiary_read_2")
}

fn bitwise_glitch_tertiary_read_3(a: u16, b: u16, c: u16, d: u16, e: u16) -> u16 {
    todo!("port memory.c: bitwise_glitch_tertiary_read_3")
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
    todo!("port memory.c: bitwise_glitch_quaternary_read_dmg")
}

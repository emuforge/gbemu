//! The SM83 processor: its instructions, interrupts, HALT and STOP, and the
//! timing of each memory access within an instruction.
//!
//! Ported from SameBoy's `Core/sm83_cpu.c` (MIT). The disassembler
//! (`sm83_disassembler.c`) and the debugger hooks are left out.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/sm83_cpu.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::mbc::MbcType;
use crate::model::Model;

// The flags as bits of AF. They shadow the `u8` flags of `gb.rs` in this module,
// so that `self.registers[REGISTER_AF] &= !(ZERO_FLAG | CARRY_FLAG)` is C's
// `gb->af &= ~(GB_ZERO_FLAG | GB_CARRY_FLAG)` (C promotes the flags to `int`).
/// `GB_CARRY_FLAG` in AF.
const CARRY_FLAG: u16 = crate::gb::CARRY_FLAG as u16;
/// `GB_HALF_CARRY_FLAG` in AF.
const HALF_CARRY_FLAG: u16 = crate::gb::HALF_CARRY_FLAG as u16;
/// `GB_SUBTRACT_FLAG` in AF.
const SUBTRACT_FLAG: u16 = crate::gb::SUBTRACT_FLAG as u16;
/// `GB_ZERO_FLAG` in AF.
const ZERO_FLAG: u16 = crate::gb::ZERO_FLAG as u16;

/// `conflict_t`: what happens when the CPU writes a register in the same cycle
/// as another part of the console uses it. The maps from register to conflict
/// (`cgb_conflict_map` and the others) are static tables of `cycle_write`; the
/// Super Game Boy's map is left out with the Super Game Boy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Conflict {
    /// Default behavior. If the CPU writes while another component reads, it reads the old value.
    #[default]
    ReadOld,
    /// If the CPU writes while another component reads, it reads the new value.
    ReadNew,
    /// If the CPU and another component write at the same time, the CPU's value "wins".
    WriteCpu,
    /// `GB_CONFLICT_STAT_CGB`.
    StatCgb,
    /// `GB_CONFLICT_STAT_DMG`.
    StatDmg,
    /// `GB_CONFLICT_PALETTE_DMG`.
    PaletteDmg,
    /// `GB_CONFLICT_PALETTE_CGB`.
    PaletteCgb,
    /// `GB_CONFLICT_DMG_LCDC`.
    DmgLcdc,
    /// `GB_CONFLICT_SGB_LCDC`: only in the Super Game Boy's map, which is left out.
    SgbLcdc,
    /// `GB_CONFLICT_WX_DMG`.
    WxDmg,
    /// `GB_CONFLICT_LCDC_CGB`.
    LcdcCgb,
    /// `GB_CONFLICT_LCDC_CGB_DOUBLE`.
    LcdcCgbDouble,
    /// `GB_CONFLICT_STAT_CGB_DOUBLE`.
    StatCgbDouble,
    /// `GB_CONFLICT_NR10_CGB_DOUBLE`.
    Nr10CgbDouble,
    /// `GB_CONFLICT_SCX_DMG_AND_CGB_DOUBLE`.
    ScxDmgAndCgbDouble,
}

/// A map of the I/O registers to their conflicts, from C's designated
/// initializers: every register not listed is `Conflict::ReadOld` (zero).
const fn conflict_map(entries: &[(u8, Conflict)]) -> [Conflict; 0x80] {
    let mut map = [Conflict::ReadOld; 0x80];
    let mut i = 0;
    while i < entries.len() {
        map[entries[i].0 as usize] = entries[i].1;
        i += 1;
    }
    map
}

/// `cgb_conflict_map`.
static CGB_CONFLICT_MAP: [Conflict; 0x80] = conflict_map(&[
    (IO_LCDC, Conflict::LcdcCgb),
    (IO_IF, Conflict::WriteCpu),
    (IO_LYC, Conflict::WriteCpu),
    (IO_WY, Conflict::ReadOld),
    (IO_STAT, Conflict::StatCgb),
    (IO_BGP, Conflict::PaletteCgb),
    (IO_OBP0, Conflict::PaletteCgb),
    (IO_OBP1, Conflict::PaletteCgb),
    (IO_SCX, Conflict::ReadOld),
    (IO_WX, Conflict::WriteCpu),
]);

/// `cgb_double_conflict_map`.
static CGB_DOUBLE_CONFLICT_MAP: [Conflict; 0x80] = conflict_map(&[
    (IO_LCDC, Conflict::LcdcCgbDouble),
    (IO_IF, Conflict::WriteCpu),
    (IO_LYC, Conflict::ReadOld),
    (IO_WY, Conflict::ReadOld),
    (IO_STAT, Conflict::StatCgbDouble),
    (IO_NR10, Conflict::Nr10CgbDouble),
    (IO_SCX, Conflict::ScxDmgAndCgbDouble),
    (IO_WX, Conflict::ReadOld),
]);

/// `dmg_conflict_map`.
/* Todo: verify on an MGB */
static DMG_CONFLICT_MAP: [Conflict; 0x80] = conflict_map(&[
    (IO_IF, Conflict::WriteCpu),
    (IO_LYC, Conflict::ReadOld),
    (IO_LCDC, Conflict::DmgLcdc),
    (IO_SCY, Conflict::ReadNew),
    (IO_STAT, Conflict::StatDmg),
    (IO_BGP, Conflict::PaletteDmg),
    (IO_OBP0, Conflict::PaletteDmg),
    (IO_OBP1, Conflict::PaletteDmg),
    (IO_WY, Conflict::ReadOld),
    (IO_WX, Conflict::WxDmg),
    (IO_SCX, Conflict::ScxDmgAndCgbDouble),
]);

// Left out: sgb_conflict_map, with the Super Game Boy.

// SameBoy generates ld_x_y, ld_x_dhl and ld_dhl_y with the macros LD_X_Y, LD_X_DHL
// and LD_DHL_Y; these are the same macros in Rust. Their bodies are SameBoy's.
macro_rules! ld_x_y {
    ($name:ident, $set:ident, $get:ident) => {
        fn $name(&mut self, opcode: u8) {
            self.$set(self.$get());
        }
    };
}

macro_rules! ld_x_dhl {
    ($name:ident, $set:ident) => {
        fn $name(&mut self, opcode: u8) {
            let value = self.cycle_read(self.hl());
            self.$set(value);
        }
    };
}

macro_rules! ld_dhl_y {
    ($name:ident, $get:ident) => {
        fn $name(&mut self, opcode: u8) {
            self.cycle_write(self.hl(), self.$get());
        }
    };
}

/* The LD r,r instruction is extremely common and extremely simple. Decoding this opcode at runtime is a significent
performance hit, so we generate functions for every ld x,y couple (including [hl]) at compile time using macros. */
impl Gb {
    ld_x_y!(ld_b_c, set_b, c);
    ld_x_y!(ld_b_d, set_b, d);
    ld_x_y!(ld_b_e, set_b, e);
    ld_x_y!(ld_b_h, set_b, h);
    ld_x_y!(ld_b_l, set_b, l);
    ld_x_dhl!(ld_b_dhl, set_b);
    ld_x_y!(ld_b_a, set_b, a);
    ld_x_y!(ld_c_b, set_c, b);
    ld_x_y!(ld_c_d, set_c, d);
    ld_x_y!(ld_c_e, set_c, e);
    ld_x_y!(ld_c_h, set_c, h);
    ld_x_y!(ld_c_l, set_c, l);
    ld_x_dhl!(ld_c_dhl, set_c);
    ld_x_y!(ld_c_a, set_c, a);
    ld_x_y!(ld_d_b, set_d, b);
    ld_x_y!(ld_d_c, set_d, c);
    ld_x_y!(ld_d_e, set_d, e);
    ld_x_y!(ld_d_h, set_d, h);
    ld_x_y!(ld_d_l, set_d, l);
    ld_x_dhl!(ld_d_dhl, set_d);
    ld_x_y!(ld_d_a, set_d, a);
    ld_x_y!(ld_e_b, set_e, b);
    ld_x_y!(ld_e_c, set_e, c);
    ld_x_y!(ld_e_d, set_e, d);
    ld_x_y!(ld_e_h, set_e, h);
    ld_x_y!(ld_e_l, set_e, l);
    ld_x_dhl!(ld_e_dhl, set_e);
    ld_x_y!(ld_e_a, set_e, a);
    ld_x_y!(ld_h_b, set_h, b);
    ld_x_y!(ld_h_c, set_h, c);
    ld_x_y!(ld_h_d, set_h, d);
    ld_x_y!(ld_h_e, set_h, e);
    ld_x_y!(ld_h_l, set_h, l);
    ld_x_dhl!(ld_h_dhl, set_h);
    ld_x_y!(ld_h_a, set_h, a);
    ld_x_y!(ld_l_b, set_l, b);
    ld_x_y!(ld_l_c, set_l, c);
    ld_x_y!(ld_l_d, set_l, d);
    ld_x_y!(ld_l_e, set_l, e);
    ld_x_y!(ld_l_h, set_l, h);
    ld_x_dhl!(ld_l_dhl, set_l);
    ld_x_y!(ld_l_a, set_l, a);
    ld_dhl_y!(ld_dhl_b, b);
    ld_dhl_y!(ld_dhl_c, c);
    ld_dhl_y!(ld_dhl_d, d);
    ld_dhl_y!(ld_dhl_e, e);
    ld_dhl_y!(ld_dhl_h, h);
    ld_dhl_y!(ld_dhl_l, l);
    ld_dhl_y!(ld_dhl_a, a);
    ld_x_y!(ld_a_b, set_a, b);
    ld_x_y!(ld_a_c, set_a, c);
    ld_x_y!(ld_a_d, set_a, d);
    ld_x_y!(ld_a_e, set_a, e);
    ld_x_y!(ld_a_h, set_a, h);
    ld_x_y!(ld_a_l, set_a, l);
    ld_x_dhl!(ld_a_dhl, set_a);
}

// C's `gb->pc++`, `--gb->sp` and the like, as expressions.
impl Gb {
    /// `gb->pc++`.
    fn pc_post_inc(&mut self) -> u16 {
        let pc = self.pc();
        self.set_pc(pc.wrapping_add(1));
        pc
    }

    /// `gb->pc--` as a statement.
    fn pc_dec(&mut self) {
        self.set_pc(self.pc().wrapping_sub(1));
    }

    /// `gb->sp++`.
    fn sp_post_inc(&mut self) -> u16 {
        let sp = self.sp();
        self.set_sp(sp.wrapping_add(1));
        sp
    }

    /// `--gb->sp`.
    fn sp_pre_dec(&mut self) -> u16 {
        let sp = self.sp().wrapping_sub(1);
        self.set_sp(sp);
        sp
    }

    /// `gb->hl++`.
    fn hl_post_inc(&mut self) -> u16 {
        let hl = self.hl();
        self.set_hl(hl.wrapping_add(1));
        hl
    }

    /// `gb->hl--`.
    fn hl_post_dec(&mut self) -> u16 {
        let hl = self.hl();
        self.set_hl(hl.wrapping_sub(1));
        hl
    }
}

// The CPU reaches the rest of the console only through these: each is the call of
// the same name in SameBoy (`GB_read_memory`, `GB_advance_cycles` and so on). In
// the CPU's own tests a flat 64 KiB memory can stand in for the console (see
// `tests`); outside tests each is exactly the call it names.
impl Gb {
    /// `GB_read_memory`.
    #[inline(always)]
    fn bus_read_memory(&mut self, addr: u16) -> u8 {
        #[cfg(test)]
        {
            if let Some(value) = tests::flat_read(addr) {
                return value;
            }
        }
        self.read_memory(addr)
    }

    /// `GB_write_memory`.
    #[inline(always)]
    fn bus_write_memory(&mut self, addr: u16, value: u8) {
        #[cfg(test)]
        {
            if tests::flat_write(addr, value) {
                return;
            }
        }
        self.write_memory(addr, value)
    }

    /// `GB_advance_cycles`.
    #[inline(always)]
    fn bus_advance_cycles(&mut self, cycles: u8) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                tests::flat_advance(cycles);
                return;
            }
        }
        self.wait_pass.record(cycles);
        let step_count = (cycles >> 2) as u32;
        if (cycles & 3) == 0 && cycles != 0 && step_count <= self.active_batch.quiet_budget {
            self.active_batch.quiet_budget -= step_count;
            self.active_batch.deferred_steps += step_count;
            self.active_batch.deferred_calls += 1;
            self.active_batch.last_dma_cycles = cycles;
            return;
        }
        self.invalidate_or_flush_quiet();
        self.advance_cycles(cycles)
    }

    /// `GB_trigger_oam_bug`.
    fn bus_trigger_oam_bug(&mut self, address: u16) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                return;
            }
        }
        self.trigger_oam_bug(address)
    }

    /// `GB_display_sync`.
    fn bus_display_sync(&mut self) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                return;
            }
        }
        self.invalidate_or_flush_quiet();
        self.display_sync()
    }

    /// `GB_dma_run`.
    fn bus_dma_run(&mut self) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                return;
            }
        }
        self.invalidate_or_flush_quiet();
        self.dma_run()
    }

    /// `GB_hdma_run`.
    fn bus_hdma_run(&mut self) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                return;
            }
        }
        self.invalidate_or_flush_quiet();
        self.hdma_run()
    }

    /// `halt_quiet_steps` (not in SameBoy); none with the flat memory, nor in a
    /// test that steps exactly.
    fn bus_halt_quiet_steps(&self) -> u32 {
        #[cfg(test)]
        {
            if tests::flat_active() || crate::timing::EXACT_HALT.get() {
                return 0;
            }
        }
        self.halt_quiet_steps()
    }

    /// Whether `wait_pass_end` may pass a loop that waits at once (not in
    /// SameBoy): not with the flat memory, nor in a test that steps exactly.
    pub(crate) fn bus_wait_skipping_allowed(&self) -> bool {
        #[cfg(test)]
        {
            if tests::flat_active() || crate::timing::EXACT_WAIT.get() {
                return false;
            }
        }
        true
    }

    /// `GB_timing_sync`.
    fn bus_timing_sync(&mut self) {
        #[cfg(test)]
        {
            if tests::flat_active() {
                return;
            }
        }
        self.invalidate_or_flush_quiet();
        self.timing_sync()
    }
}

// sm83_cpu.c
impl Gb {
    #[inline(always)]
    fn cycle_read(&mut self, addr: u16) -> u8 {
        if self.pending_cycles != 0 {
            self.bus_advance_cycles(self.pending_cycles as u8);
        }
        self.address_bus = addr;
        let ret = self.bus_read_memory(addr);
        self.pending_cycles = 4;
        ret
    }

    /* A special case for IF during ISR, returns the old value of IF. */
    /* TODO: Verify the timing, it might be wrong in cases where, in the same M cycle, IF
    is both read be the CPU, modified by the ISR, and modified by an actual interrupt.
    If this timing proves incorrect, the ISR emulation must be updated so IF reads are
    timed correctly. */
    /* TODO: Does this affect the address bus? Verify. */
    fn cycle_write_if(&mut self, value: u8) -> u8 {
        debug_assert!(self.pending_cycles != 0);
        self.wait_pass.clean = false;
        self.bus_advance_cycles(self.pending_cycles as u8);
        self.address_bus = 0xFF00 + IO_IF as u16;
        let old = (self.io_registers[IO_IF as usize]) & 0x1F;
        self.bus_write_memory(0xFF00 + IO_IF as u16, value);
        self.pending_cycles = 4;
        old
    }

    #[inline(always)]
    fn cycle_write(&mut self, addr: u16, value: u8) {
        debug_assert!(self.pending_cycles != 0);
        self.wait_pass.clean = false;
        if (addr & 0xFF80) != 0xFF00 {
            self.bus_advance_cycles(self.pending_cycles as u8);
            self.bus_write_memory(addr, value);
            self.pending_cycles = 4;
            self.address_bus = addr;
            return;
        }
        self.cycle_write_io(addr, value);
    }

    #[cold]
    #[inline(never)]
    fn cycle_write_io(&mut self, addr: u16, value: u8) {
        let map: &[Conflict; 0x80] = if self.is_cgb() {
            if self.cgb_double_speed { &CGB_DOUBLE_CONFLICT_MAP } else { &CGB_CONFLICT_MAP }
        }
        // Left out: GB_is_sgb is false (sgb_conflict_map).
        else {
            &DMG_CONFLICT_MAP
        };
        let conflict = map[(addr & 0x7F) as usize];
        if conflict != Conflict::ReadOld {
            self.invalidate_or_flush_quiet();
        }
        match conflict {
            Conflict::ReadOld => {
                self.bus_advance_cycles(self.pending_cycles as u8);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 4;
            }

            Conflict::ReadNew => {
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(1) as u8);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 5;
            }

            Conflict::WriteCpu => {
                self.bus_advance_cycles(self.pending_cycles.wrapping_add(1) as u8);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 3;
            }

            /* The DMG STAT-write bug is basically the STAT register being read as FF for a single T-cycle */
            Conflict::StatDmg => {
                self.bus_advance_cycles(self.pending_cycles as u8);
                self.bus_display_sync();
                /* State 7 is the edge between HBlank and OAM mode, and it behaves a bit weird.
                The OAM interrupt seems to be blocked by HBlank interrupts in that case, despite
                the timing not making much sense for that.
                This is a hack to simulate this effect */
                if self.display_state == 7 && (self.io_registers[IO_STAT as usize] & 0x28) == 0x08 {
                    self.bus_write_memory(addr, !0x20);
                } else {
                    self.bus_write_memory(addr, 0xFF);
                }
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 3;
            }

            Conflict::StatCgb => {
                /* Todo: Verify this with SCX adjustments */
                /* The LYC bit behaves differently */
                let old_value = self.io_registers[IO_STAT as usize];
                self.bus_advance_cycles(self.pending_cycles as u8);
                self.bus_write_memory(addr, (old_value & 0x40) | (value & !0x40));
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 3;
            }

            Conflict::StatCgbDouble => {
                let old_value = self.io_registers[IO_STAT as usize];
                self.bus_advance_cycles(self.pending_cycles as u8);
                self.bus_write_memory(addr, (value & !8) | (old_value & 8));
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 3;
            }

            /* There is some "time travel" going on with these two values, as it appears
            that there's some off-by-1-T-cycle timing issue in the PPU implementation.

            This is should be accurate for every measureable scenario, though. */
            Conflict::PaletteDmg => {
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                let old_value = self.bus_read_memory(addr);
                self.bus_write_memory(addr, value | old_value);
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 5;
            }

            Conflict::PaletteCgb => {
                if self.model >= Model::CgbD {
                    self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                    self.bus_write_memory(addr, value);
                    self.pending_cycles = 6;
                } else {
                    self.bus_advance_cycles(self.pending_cycles.wrapping_sub(1) as u8);
                    self.bus_write_memory(addr, value);
                    self.pending_cycles = 5;
                }
            }

            Conflict::DmgLcdc => {
                /* Similar to the palette registers, these interact directly with the LCD, so they appear to be affected by
                it. Both my DMG (B, blob) and Game Boy Light behave this way though.

                Additionally, LCDC.1 is very nasty because it is read both by the FIFO when popping pixels, and the
                object-fetching state machine, and both behave differently when it comes to access conflicts. Hacks ahead.
                */

                let mut old_value = self.bus_read_memory(addr);
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                self.bus_display_sync();
                // SameBoy's two cases, kept apart although they do the same.
                #[allow(clippy::if_same_then_else)]
                if self.model != Model::Mgb
                    && self.position_in_line == 0
                    && (value & LCDC_OBJ_EN) == 0
                {
                    old_value &= !LCDC_OBJ_EN;
                } else if self.during_object_fetch && (value & LCDC_OBJ_EN) == 0 {
                    old_value &= !LCDC_OBJ_EN;
                }

                self.bus_write_memory(addr, old_value | (value & LCDC_BG_EN));
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);

                if (old_value & LCDC_WIN_ENABLE) != 0
                    && (value & LCDC_WIN_ENABLE) == 0
                    && self.window_is_being_fetched
                {
                    self.disable_window_pixel_insertion_glitch = true;
                }
                self.pending_cycles = 5;
            }

            Conflict::SgbLcdc => {
                /* Simplified version of the above */

                let old_value = self.bus_read_memory(addr);
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                /* Hack to force aborting object fetch */
                self.bus_write_memory(addr, value);
                self.bus_write_memory(addr, old_value);
                self.bus_advance_cycles(1);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 5;
            }

            Conflict::WxDmg => {
                self.bus_advance_cycles(self.pending_cycles as u8);
                self.bus_write_memory(addr, value);
                self.wx_just_changed = true;
                self.bus_advance_cycles(1);
                self.wx_just_changed = false;
                self.pending_cycles = 3;
            }

            Conflict::LcdcCgb => {
                let old = self.io_registers[IO_LCDC as usize];
                if ((!value & old) & LCDC_TILE_SEL) != 0 {
                    self.bus_advance_cycles(self.pending_cycles as u8);
                    self.bus_write_memory(addr, value);
                    self.tile_sel_glitch = true;
                    self.bus_advance_cycles(1);
                    self.tile_sel_glitch = false;
                    self.pending_cycles = 3;
                } else {
                    self.bus_advance_cycles(self.pending_cycles as u8);
                    self.bus_write_memory(addr, value);
                    self.pending_cycles = 4;
                }
            }
            Conflict::LcdcCgbDouble => {
                let old = self.io_registers[IO_LCDC as usize];
                // TODO: Verify for CGB ≤ C for BG_EN and OBJ_EN.
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                self.bus_write_memory(
                    addr,
                    (value & !(LCDC_BG_EN | LCDC_ENABLE)) | (old & (LCDC_BG_EN | LCDC_ENABLE)),
                );
                // TODO: This condition is different from single speed mode. Why? What about odd modes?
                self.tile_sel_glitch = ((value ^ old) & LCDC_TILE_SEL) != 0;
                self.bus_advance_cycles(2);
                self.tile_sel_glitch = false;
                self.bus_write_memory(addr, value);
                self.pending_cycles = 4;
            }

            Conflict::ScxDmgAndCgbDouble => {
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(2) as u8);
                self.bus_write_memory(addr, value);
                self.pending_cycles = 6;
            }

            Conflict::Nr10CgbDouble => {
                self.bus_advance_cycles(self.pending_cycles.wrapping_sub(1) as u8);
                self.apu_output.square_sweep_disable_stepping =
                    self.model <= Model::CgbC && (value & 7) == 0;
                self.bus_advance_cycles(1);
                self.apu_output.square_sweep_disable_stepping = false;
                self.bus_write_memory(addr, value);
                self.pending_cycles = 4;
            }
        }
        self.address_bus = addr;
    }

    #[inline(always)]
    fn cycle_no_access(&mut self) {
        self.pending_cycles = self.pending_cycles.wrapping_add(4);
    }

    fn cycle_oam_bug(&mut self, register_id: u8) {
        if self.pending_cycles != 0 {
            self.bus_advance_cycles(self.pending_cycles as u8);
        }
        self.address_bus = self.registers[register_id as usize];
        // Not in SameBoy: the OAM bug can change OAM.
        if (0xFE00..0xFF00).contains(&self.address_bus) {
            self.wait_pass.clean = false;
        }
        self.bus_trigger_oam_bug(self.registers[register_id as usize]); /* Todo: test T-cycle timing */
        self.pending_cycles = 4;
    }

    #[inline(always)]
    fn flush_pending_cycles(&mut self) {
        if self.pending_cycles != 0 {
            self.bus_advance_cycles(self.pending_cycles as u8);
            self.pending_cycles = 0;
            if self.active_batch.enabled && self.active_batch.quiet_budget == 0 {
                if self.active_batch.cooldown != 0 {
                    self.active_batch.cooldown -= 1;
                } else {
                    self.refill_active_quiet_budget();
                }
            }
        }
    }

    /* Todo: test if multi-byte opcodes trigger the OAM bug correctly */

    fn ill(&mut self, opcode: u8) {
        self.wait_pass.clean = false;
        self.attributed_log(LOG_ERROR, format_args!("Illegal Opcode. Halting.\n"));
        self.interrupt_enable = 0;
        self.halted = true;
    }

    pub(crate) fn enter_stop_mode(&mut self) {
        /* The cycles that wait run before STOP, as a DMG's APU does not step its
        channels while stopped. */
        self.apu_catch_up_wave();
        self.bus_write_memory(0xFF00 + IO_DIV as u16, 0);
        if !self.ime {
            // TODO: I don't trust this if,
            self.div_cycles = -4; // Emulate the CPU-side DIV-reset signal being held
        }
        self.stopped = true;
        self.allow_hdma_on_wake = (self.io_registers[IO_STAT as usize] & 3) != 0;
        self.oam_ppu_blocked = !self.oam_read_blocked;
        self.vram_ppu_blocked = !self.vram_read_blocked;
        self.cgb_palettes_ppu_blocked = !self.cgb_palettes_blocked;
    }

    fn leave_stop_mode(&mut self) {
        self.stopped = false;
        if self.hdma_on_hblank
            && (self.io_registers[IO_STAT as usize] & 3) == 0
            && self.allow_hdma_on_wake
        {
            self.hdma_on = true;
        }
        // TODO: verify this
        self.dma_cycles = 4;
        self.bus_dma_run();
        self.oam_ppu_blocked = false;
        self.vram_ppu_blocked = false;
        self.cgb_palettes_ppu_blocked = false;
    }

    /* TODO: Speed switch timing needs far more tests. Double to single is wrong to avoid odd mode. */
    fn stop(&mut self, opcode: u8) {
        self.wait_pass.clean = false;
        self.invalidate_or_flush_quiet();
        self.flush_pending_cycles();
        self.bus_read_memory(self.pc()); // Timing is completely unverified, and only affects STOP triggering the OAM bug
        if (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30 {
            self.joyp_accessed = true;
        }
        let exit_by_joyp = (self.io_registers[IO_JOYP as usize] & 0xF) != 0xF;
        let speed_switch = (self.io_registers[IO_KEY1 as usize] & 0x1) != 0 && !exit_by_joyp;
        let immediate_exit = speed_switch || exit_by_joyp;
        let interrupt_pending =
            (self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F) != 0;
        // When entering with IF&IE, the 2nd byte of STOP is actually executed
        if !exit_by_joyp {
            if !immediate_exit {
                self.bus_dma_run();
            }
            self.enter_stop_mode();
        }

        if !interrupt_pending {
            let pc = self.pc_post_inc();
            self.cycle_read(pc);
        }

        /* Todo: speed switching takes 2 extra T-cycles (so 2 PPU ticks in single->double and 1 PPU tick in double->single) */
        if speed_switch {
            self.flush_pending_cycles();

            if (self.io_registers[IO_LCDC as usize] & LCDC_ENABLE) != 0 && self.cgb_double_speed {
                self.attributed_log(
                    LOG_WARNING,
                    format_args!(
                        "ROM triggered a PPU odd mode, which is currently not supported. Reverting to even-mode.\n"
                    ),
                );
                if (self.double_speed_alignment & 7) != 0 {
                    self.speed_switch_freeze = 2;
                }
            }
            if self.apu.global_enable && self.cgb_double_speed {
                self.log(format_args!(
                    "ROM triggered an APU odd mode, which is currently not tested.\n"
                ));
            }
            if self.cartridge_type.mbc_type == MbcType::Camera
                && (self.camera_registers[crate::camera::CAMERA_SHOOT_AND_1D_FLAGS] & 1) != 0
                && !self.cgb_double_speed
            {
                self.attributed_log(
                    LOG_WARNING,
                    format_args!(
                        "ROM entered double speed mode with a camera cartridge, this could damage a real cartridge's camera.\n"
                    ),
                );
            }

            if self.cgb_double_speed {
                self.cgb_double_speed = false;
            } else {
                self.speed_switch_countdown = 6;
                self.speed_switch_freeze = 1;
            }

            if !interrupt_pending {
                self.speed_switch_halt_countdown = 0x20008;
                self.speed_switch_freeze = 5;
            }

            self.io_registers[IO_KEY1 as usize] = 0;
        }

        if immediate_exit {
            self.leave_stop_mode();
            if !interrupt_pending {
                self.bus_dma_run();
                self.halted = true;
                self.just_halted = true;
                self.allow_hdma_on_wake = (self.io_registers[IO_STAT as usize] & 3) != 0;
            } else {
                self.speed_switch_halt_countdown = 0;
            }
        }
    }

    /* Operand naming conventions for functions:
    r = 8-bit register
    lr = low 8-bit register
    hr = high 8-bit register
    rr = 16-bit register
    d8 = 8-bit imm
    d16 = 16-bit imm
    d.. = [..]
    cc = condition code (z, nz, c, nc)
    */

    fn ld_rr_d16(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;
        let pc = self.pc_post_inc();
        let mut value = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        value |= (self.cycle_read(pc) as u16) << 8;
        self.registers[register_id] = value;
    }

    fn ld_drr_a(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;
        self.cycle_write(self.registers[register_id], self.a());
    }

    fn inc_rr(&mut self, opcode: u8) {
        let register_id = (opcode >> 4) + 1;
        self.cycle_oam_bug(register_id);
        let register_id = register_id as usize;
        self.registers[register_id] = self.registers[register_id].wrapping_add(1);
    }

    #[inline(always)]
    fn inc_hr(&mut self, opcode: u8) {
        let register_id = (((opcode >> 4) + 1) & 0x03) as usize;
        self.registers[register_id] = self.registers[register_id].wrapping_add(0x100);
        self.registers[REGISTER_AF] &= !(SUBTRACT_FLAG | ZERO_FLAG | HALF_CARRY_FLAG);

        if (self.registers[register_id] & 0x0F00) == 0 {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (self.registers[register_id] & 0xFF00) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    #[inline(always)]
    fn dec_hr(&mut self, opcode: u8) {
        let register_id = (((opcode >> 4) + 1) & 0x03) as usize;
        self.registers[register_id] = self.registers[register_id].wrapping_sub(0x100);
        self.registers[REGISTER_AF] &= !(ZERO_FLAG | HALF_CARRY_FLAG);
        self.registers[REGISTER_AF] |= SUBTRACT_FLAG;

        if (self.registers[register_id] & 0x0F00) == 0xF00 {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (self.registers[register_id] & 0xFF00) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    #[inline(always)]
    fn ld_hr_d8(&mut self, opcode: u8) {
        let register_id = (((opcode >> 4) + 1) & 0x03) as usize;
        self.registers[register_id] &= 0xFF;
        let pc = self.pc_post_inc();
        self.registers[register_id] |= (self.cycle_read(pc) as u16) << 8;
    }

    fn rlca(&mut self, opcode: u8) {
        let carry = (self.registers[REGISTER_AF] & 0x8000) != 0;

        self.registers[REGISTER_AF] = (self.registers[REGISTER_AF] & 0xFF00) << 1;
        if carry {
            self.registers[REGISTER_AF] |= CARRY_FLAG | 0x0100;
        }
    }

    fn rla(&mut self, opcode: u8) {
        let bit7 = (self.registers[REGISTER_AF] & 0x8000) != 0;
        let carry = (self.registers[REGISTER_AF] & CARRY_FLAG) != 0;

        self.registers[REGISTER_AF] = (self.registers[REGISTER_AF] & 0xFF00) << 1;
        if carry {
            self.registers[REGISTER_AF] |= 0x0100;
        }
        if bit7 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn ld_da16_sp(&mut self, opcode: u8) {
        /* Todo: Verify order is correct */
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        self.cycle_write(addr, (self.sp() & 0xFF) as u8);
        self.cycle_write(addr.wrapping_add(1), (self.sp() >> 8) as u8);
    }

    fn add_hl_rr(&mut self, opcode: u8) {
        let hl = self.hl();
        self.cycle_no_access();
        let register_id = ((opcode >> 4) + 1) as usize;
        let rr = self.registers[register_id];
        self.set_hl(hl.wrapping_add(rr));
        self.registers[REGISTER_AF] &= !(SUBTRACT_FLAG | CARRY_FLAG | HALF_CARRY_FLAG);

        /* The meaning of the Half Carry flag is really hard to track -_- */
        if (((hl & 0xFFF) + (rr & 0xFFF)) & 0x1000) != 0 {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if ((hl as u32 + rr as u32) & 0x10000) != 0 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn ld_a_drr(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;
        self.registers[REGISTER_AF] &= 0xFF;
        self.registers[REGISTER_AF] |= (self.cycle_read(self.registers[register_id]) as u16) << 8;
    }

    fn dec_rr(&mut self, opcode: u8) {
        let register_id = (opcode >> 4) + 1;
        self.cycle_oam_bug(register_id);
        let register_id = register_id as usize;
        self.registers[register_id] = self.registers[register_id].wrapping_sub(1);
    }

    #[inline(always)]
    fn inc_lr(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;

        let value = ((self.registers[register_id] & 0xFF) as u8).wrapping_add(1);
        self.registers[register_id] = (self.registers[register_id] & 0xFF00) | value as u16;

        self.registers[REGISTER_AF] &= !(SUBTRACT_FLAG | ZERO_FLAG | HALF_CARRY_FLAG);

        if (self.registers[register_id] & 0x0F) == 0 {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (self.registers[register_id] & 0xFF) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    #[inline(always)]
    fn dec_lr(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;

        let value = ((self.registers[register_id] & 0xFF) as u8).wrapping_sub(1);
        self.registers[register_id] = (self.registers[register_id] & 0xFF00) | value as u16;

        self.registers[REGISTER_AF] &= !(ZERO_FLAG | HALF_CARRY_FLAG);
        self.registers[REGISTER_AF] |= SUBTRACT_FLAG;

        if (self.registers[register_id] & 0x0F) == 0xF {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (self.registers[register_id] & 0xFF) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    #[inline(always)]
    fn ld_lr_d8(&mut self, opcode: u8) {
        let register_id = ((opcode >> 4) + 1) as usize;
        self.registers[register_id] &= 0xFF00;
        let pc = self.pc_post_inc();
        self.registers[register_id] |= self.cycle_read(pc) as u16;
    }

    fn rrca(&mut self, opcode: u8) {
        let carry = (self.registers[REGISTER_AF] & 0x100) != 0;

        self.registers[REGISTER_AF] = (self.registers[REGISTER_AF] >> 1) & 0xFF00;
        if carry {
            self.registers[REGISTER_AF] |= CARRY_FLAG | 0x8000;
        }
    }

    fn rra(&mut self, opcode: u8) {
        let bit1 = (self.registers[REGISTER_AF] & 0x0100) != 0;
        let carry = (self.registers[REGISTER_AF] & CARRY_FLAG) != 0;

        self.registers[REGISTER_AF] = (self.registers[REGISTER_AF] >> 1) & 0xFF00;
        if carry {
            self.registers[REGISTER_AF] |= 0x8000;
        }
        if bit1 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    #[inline(always)]
    fn jr_r8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let offset = self.cycle_read(pc) as i8;
        self.cycle_oam_bug(REGISTER_PC as u8);
        self.set_pc(self.pc().wrapping_add_signed(offset.into()));
    }

    fn condition_code(&mut self, opcode: u8) -> bool {
        match (opcode >> 3) & 0x3 {
            0 => (self.registers[REGISTER_AF] & ZERO_FLAG) == 0,
            1 => (self.registers[REGISTER_AF] & ZERO_FLAG) != 0,
            2 => (self.registers[REGISTER_AF] & CARRY_FLAG) == 0,
            3 => (self.registers[REGISTER_AF] & CARRY_FLAG) != 0,
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    fn jr_cc_r8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let offset = self.cycle_read(pc) as i8;
        if self.condition_code(opcode) {
            self.set_pc(self.pc().wrapping_add_signed(offset.into()));
            self.cycle_oam_bug(REGISTER_PC as u8);
        }
    }

    fn daa(&mut self, opcode: u8) {
        let mut result: i16 = (self.registers[REGISTER_AF] >> 8) as i16;

        self.registers[REGISTER_AF] &= !(0xFF00 | ZERO_FLAG);

        if (self.registers[REGISTER_AF] & SUBTRACT_FLAG) != 0 {
            if (self.registers[REGISTER_AF] & HALF_CARRY_FLAG) != 0 {
                result = (result - 0x06) & 0xFF;
            }

            if (self.registers[REGISTER_AF] & CARRY_FLAG) != 0 {
                result -= 0x60;
            }
        } else {
            if (self.registers[REGISTER_AF] & HALF_CARRY_FLAG) != 0 || (result & 0x0F) > 0x09 {
                result += 0x06;
            }

            if (self.registers[REGISTER_AF] & CARRY_FLAG) != 0 || result > 0x9F {
                result += 0x60;
            }
        }

        if (result & 0xFF) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }

        if (result & 0x100) == 0x100 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }

        self.registers[REGISTER_AF] &= !HALF_CARRY_FLAG;
        // C shifts in `int` and keeps the low 16 bits; so does a shift of `i16`.
        self.registers[REGISTER_AF] |= (result << 8) as u16;
    }

    fn cpl(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] ^= 0xFF00;
        self.registers[REGISTER_AF] |= HALF_CARRY_FLAG | SUBTRACT_FLAG;
    }

    fn scf(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] |= CARRY_FLAG;
        self.registers[REGISTER_AF] &= !(HALF_CARRY_FLAG | SUBTRACT_FLAG);
    }

    fn ccf(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] ^= CARRY_FLAG;
        self.registers[REGISTER_AF] &= !(HALF_CARRY_FLAG | SUBTRACT_FLAG);
    }

    fn ld_dhli_a(&mut self, opcode: u8) {
        let hl = self.hl_post_inc();
        self.cycle_write(hl, self.a());
    }

    fn ld_dhld_a(&mut self, opcode: u8) {
        let hl = self.hl_post_dec();
        self.cycle_write(hl, self.a());
    }

    fn ld_a_dhli(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF;
        let hl = self.hl_post_inc();
        self.registers[REGISTER_AF] |= (self.cycle_read(hl) as u16) << 8;
    }

    fn ld_a_dhld(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF;
        let hl = self.hl_post_dec();
        self.registers[REGISTER_AF] |= (self.cycle_read(hl) as u16) << 8;
    }

    fn inc_dhl(&mut self, opcode: u8) {
        let value = self.cycle_read(self.hl()).wrapping_add(1);
        self.cycle_write(self.hl(), value);

        self.registers[REGISTER_AF] &= !(SUBTRACT_FLAG | ZERO_FLAG | HALF_CARRY_FLAG);
        if (value & 0x0F) == 0 {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn dec_dhl(&mut self, opcode: u8) {
        let value = self.cycle_read(self.hl()).wrapping_sub(1);
        self.cycle_write(self.hl(), value);

        self.registers[REGISTER_AF] &= !(ZERO_FLAG | HALF_CARRY_FLAG);
        self.registers[REGISTER_AF] |= SUBTRACT_FLAG;
        if (value & 0x0F) == 0x0F {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn ld_dhl_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let data = self.cycle_read(pc);
        self.cycle_write(self.hl(), data);
    }

    fn get_src_value(&mut self, opcode: u8) -> u8 {
        let src_register_id = (((opcode >> 1) + 1) & 3) as usize;
        let src_low = (opcode & 1) != 0;
        if src_register_id == REGISTER_AF {
            if src_low {
                return (self.registers[REGISTER_AF] >> 8) as u8;
            }
            return self.cycle_read(self.hl());
        }
        if src_low {
            return (self.registers[src_register_id] & 0xFF) as u8;
        }
        (self.registers[src_register_id] >> 8) as u8
    }

    fn set_src_value(&mut self, opcode: u8, value: u8) {
        let src_register_id = (((opcode >> 1) + 1) & 3) as usize;
        let src_low = (opcode & 1) != 0;

        if src_register_id == REGISTER_AF {
            if src_low {
                self.registers[REGISTER_AF] &= 0xFF;
                self.registers[REGISTER_AF] |= (value as u16) << 8;
            } else {
                self.cycle_write(self.hl(), value);
            }
        } else if src_low {
            self.registers[src_register_id] &= 0xFF00;
            self.registers[src_register_id] |= value as u16;
        } else {
            self.registers[src_register_id] &= 0xFF;
            self.registers[src_register_id] |= (value as u16) << 8;
        }
    }

    // fire the debugger if software breakpoints are enabled
    fn ld_b_b(&mut self, opcode: u8) {
        // Left out: the debugger's software breakpoint. Without it, LD B,B does nothing.
    }

    fn add_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = (a.wrapping_add(value) as u16) << 8;
        if a.wrapping_add(value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) + (value & 0xF) > 0x0F {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32) + (value as u32) > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn adc_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        let carry = ((self.registers[REGISTER_AF] & CARRY_FLAG) != 0) as u8;
        self.registers[REGISTER_AF] = (a.wrapping_add(value).wrapping_add(carry) as u16) << 8;

        if a.wrapping_add(value).wrapping_add(carry) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) + (value & 0xF) + carry > 0x0F {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32) + (value as u32) + carry as u32 > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn sub_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a.wrapping_sub(value) as u16) << 8) | SUBTRACT_FLAG;
        if a == value {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if a < value {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn sbc_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        let carry = ((self.registers[REGISTER_AF] & CARRY_FLAG) != 0) as u8;
        self.registers[REGISTER_AF] =
            ((a.wrapping_sub(value).wrapping_sub(carry) as u16) << 8) | SUBTRACT_FLAG;

        if a.wrapping_sub(value).wrapping_sub(carry) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) + carry {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32).wrapping_sub(value as u32).wrapping_sub(carry as u32) > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn and_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = (((a & value) as u16) << 8) | HALF_CARRY_FLAG;
        if (a & value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn xor_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a ^ value) as u16) << 8;
        if (a ^ value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn or_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a | value) as u16) << 8;
        if (a | value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn cp_a_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] &= 0xFF00;
        self.registers[REGISTER_AF] |= SUBTRACT_FLAG;
        if a == value {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if a < value {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn halt(&mut self, opcode: u8) {
        self.wait_pass.clean = false;
        self.invalidate_or_flush_quiet();
        self.cycle_read(self.pc());
        debug_assert_eq!(self.pending_cycles, 4);
        self.pending_cycles = 0;

        /* Despite what some online documentations say, the HALT bug also happens on a CGB, in both CGB and DMG modes. */
        if (self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F) != 0 {
            if self.ime {
                self.halted = false;
                self.pc_dec();
            } else {
                self.halted = false;
                self.halt_bug = true;
            }
        } else {
            self.halted = true;
            self.allow_hdma_on_wake = (self.io_registers[IO_STAT as usize] & 3) != 0;
        }
        self.just_halted = true;
    }

    fn pop_rr(&mut self, opcode: u8) {
        let register_id = (((opcode >> 4) + 1) & 3) as usize;
        let sp = self.sp_post_inc();
        self.registers[register_id] = self.cycle_read(sp) as u16;
        let sp = self.sp_post_inc();
        self.registers[register_id] |= (self.cycle_read(sp) as u16) << 8;
        self.registers[REGISTER_AF] &= 0xFFF0; // Make sure we don't set impossible flags on F! See Blargg's PUSH AF test.
    }

    #[inline(always)]
    fn jp_cc_a16(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        if self.condition_code(opcode) {
            self.cycle_no_access();
            self.set_pc(addr);
        }
    }

    #[inline(always)]
    fn jp_a16(&mut self, opcode: u8) {
        let mut addr = self.cycle_read(self.pc()) as u16;
        addr |= (self.cycle_read(self.pc().wrapping_add(1)) as u16) << 8;
        self.cycle_no_access();
        self.set_pc(addr);
    }

    fn call_cc_a16(&mut self, opcode: u8) {
        // Left out: call_addr (gb->pc - 1), which only the debugger's call hook uses.
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        if self.condition_code(opcode) {
            self.cycle_oam_bug(REGISTER_SP as u8);
            let sp = self.sp_pre_dec();
            self.cycle_write(sp, (self.pc() >> 8) as u8);
            let sp = self.sp_pre_dec();
            self.cycle_write(sp, (self.pc() & 0xFF) as u8);
            self.set_pc(addr);

            // Left out: GB_debugger_call_hook.
        }
    }

    fn push_rr(&mut self, opcode: u8) {
        self.cycle_oam_bug(REGISTER_SP as u8);
        let register_id = (((opcode >> 4) + 1) & 3) as usize;
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.registers[register_id] >> 8) as u8);
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.registers[register_id] & 0xFF) as u8);
    }

    fn add_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = (a.wrapping_add(value) as u16) << 8;
        if a.wrapping_add(value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) + (value & 0xF) > 0x0F {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32) + (value as u32) > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn adc_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        let carry = ((self.registers[REGISTER_AF] & CARRY_FLAG) != 0) as u8;
        self.registers[REGISTER_AF] = (a.wrapping_add(value).wrapping_add(carry) as u16) << 8;

        if self.registers[REGISTER_AF] == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) + (value & 0xF) + carry > 0x0F {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32) + (value as u32) + carry as u32 > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn sub_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a.wrapping_sub(value) as u16) << 8) | SUBTRACT_FLAG;
        if a == value {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if a < value {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn sbc_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        let carry = ((self.registers[REGISTER_AF] & CARRY_FLAG) != 0) as u8;
        self.registers[REGISTER_AF] =
            ((a.wrapping_sub(value).wrapping_sub(carry) as u16) << 8) | SUBTRACT_FLAG;

        if a.wrapping_sub(value).wrapping_sub(carry) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) + carry {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if (a as u32).wrapping_sub(value as u32).wrapping_sub(carry as u32) > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn and_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = (((a & value) as u16) << 8) | HALF_CARRY_FLAG;
        if (a & value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn xor_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a ^ value) as u16) << 8;
        if (a ^ value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn or_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] = ((a | value) as u16) << 8;
        if (a | value) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    #[inline(always)]
    fn cp_a_d8(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let value = self.cycle_read(pc);
        let a = (self.registers[REGISTER_AF] >> 8) as u8;
        self.registers[REGISTER_AF] &= 0xFF00;
        self.registers[REGISTER_AF] |= SUBTRACT_FLAG;
        if a == value {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
        if (a & 0xF) < (value & 0xF) {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }
        if a < value {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn rst(&mut self, opcode: u8) {
        // Left out: call_addr (gb->pc - 1), which only the debugger's call hook uses.
        self.cycle_oam_bug(REGISTER_SP as u8);
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.pc() >> 8) as u8);
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.pc() & 0xFF) as u8);
        self.set_pc((opcode ^ 0xC7) as u16);
        // Left out: GB_debugger_call_hook.
    }

    fn ret(&mut self, opcode: u8) {
        // Left out: GB_debugger_ret_hook.
        let sp = self.sp_post_inc();
        let pc = self.cycle_read(sp) as u16;
        self.set_pc(pc);
        let sp = self.sp_post_inc();
        let high = (self.cycle_read(sp) as u16) << 8;
        self.set_pc(self.pc() | high);
        self.cycle_no_access();
    }

    fn reti(&mut self, opcode: u8) {
        self.ret(opcode);
        self.ime = true;
    }

    fn ret_cc(&mut self, opcode: u8) {
        if self.condition_code(opcode) {
            self.cycle_no_access();
            self.ret(opcode);
        } else {
            self.cycle_no_access();
        }
    }

    fn call_a16(&mut self, opcode: u8) {
        // Left out: call_addr (gb->pc - 1), which only the debugger's call hook uses.
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        self.cycle_oam_bug(REGISTER_SP as u8);
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.pc() >> 8) as u8);
        let sp = self.sp_pre_dec();
        self.cycle_write(sp, (self.pc() & 0xFF) as u8);
        self.set_pc(addr);
        // Left out: GB_debugger_call_hook.
    }

    #[inline(always)]
    fn ld_da8_a(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let temp = self.cycle_read(pc);
        self.cycle_write(0xFF00 + temp as u16, self.a());
    }

    #[inline(always)]
    fn ld_a_da8(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF;
        let pc = self.pc_post_inc();
        let temp = self.cycle_read(pc);
        self.registers[REGISTER_AF] |= (self.cycle_read(0xFF00 + temp as u16) as u16) << 8;
    }

    fn ld_dc_a(&mut self, opcode: u8) {
        self.cycle_write(0xFF00 + (self.bc() & 0xFF), self.a());
    }

    fn ld_a_dc(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF;
        self.registers[REGISTER_AF] |= (self.cycle_read(0xFF00 + (self.bc() & 0xFF)) as u16) << 8;
    }

    fn add_sp_r8(&mut self, opcode: u8) {
        let sp = self.sp();
        let pc = self.pc_post_inc();
        let offset = self.cycle_read(pc) as i8 as i16;
        self.cycle_no_access();
        self.cycle_no_access();
        self.set_sp(self.sp().wrapping_add_signed(offset));

        self.registers[REGISTER_AF] &= 0xFF00;

        /* A new instruction, a new meaning for Half Carry! */
        if (sp & 0xF) + (offset & 0xF) as u16 > 0xF {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (sp & 0xFF) + (offset & 0xFF) as u16 > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn jp_hl(&mut self, opcode: u8) {
        self.set_pc(self.hl());
    }

    #[inline(always)]
    fn ld_da16_a(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        self.cycle_write(addr, self.a());
    }

    #[inline(always)]
    fn ld_a_da16(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF;
        let pc = self.pc_post_inc();
        let mut addr = self.cycle_read(pc) as u16;
        let pc = self.pc_post_inc();
        addr |= (self.cycle_read(pc) as u16) << 8;
        self.registers[REGISTER_AF] |= (self.cycle_read(addr) as u16) << 8;
    }

    fn di(&mut self, opcode: u8) {
        /* DI is NOT delayed, not even on a CGB. Mooneye's di_timing-GS test fails on a CGB
        for different reasons. */
        self.ime = false;
    }

    fn ei(&mut self, opcode: u8) {
        /* ei is actually "disable interrupts for one instruction, then enable them". */
        // Not in SameBoy: a pass of a loop that turns IME on may take an interrupt
        // that was pending, so it is not passed at once (`wait_quiet_passes`).
        self.wait_pass.clean = false;
        if !self.ime && !self.ime_toggle {
            self.ime_toggle = true;
        }
    }

    fn ld_hl_sp_r8(&mut self, opcode: u8) {
        self.registers[REGISTER_AF] &= 0xFF00;
        let pc = self.pc_post_inc();
        let offset = self.cycle_read(pc) as i8 as i16;
        self.cycle_no_access();
        self.set_hl(self.sp().wrapping_add_signed(offset));

        if (self.sp() & 0xF) + (offset & 0xF) as u16 > 0xF {
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
        }

        if (self.sp() & 0xFF) + (offset & 0xFF) as u16 > 0xFF {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
    }

    fn ld_sp_hl(&mut self, opcode: u8) {
        self.set_sp(self.hl());
        self.cycle_oam_bug(REGISTER_HL as u8);
    }

    fn rlc_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let carry = (value & 0x80) != 0;
        self.registers[REGISTER_AF] &= 0xFF00;
        self.set_src_value(opcode, (value << 1) | carry as u8);
        if carry {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn rrc_r(&mut self, opcode: u8) {
        let mut value = self.get_src_value(opcode);
        let carry = (value & 0x01) != 0;
        self.registers[REGISTER_AF] &= 0xFF00;
        value = (value >> 1) | ((carry as u8) << 7);
        self.set_src_value(opcode, value);
        if carry {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn rl_r(&mut self, opcode: u8) {
        let mut value = self.get_src_value(opcode);
        let carry = (self.registers[REGISTER_AF] & CARRY_FLAG) != 0;
        let bit7 = (value & 0x80) != 0;

        self.registers[REGISTER_AF] &= 0xFF00;
        value = (value << 1) | carry as u8;
        self.set_src_value(opcode, value);
        if bit7 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn rr_r(&mut self, opcode: u8) {
        let mut value = self.get_src_value(opcode);
        let carry = (self.registers[REGISTER_AF] & CARRY_FLAG) != 0;
        let bit1 = (value & 0x1) != 0;

        self.registers[REGISTER_AF] &= 0xFF00;
        value = (value >> 1) | ((carry as u8) << 7);
        self.set_src_value(opcode, value);
        if bit1 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn sla_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let carry = (value & 0x80) != 0;
        self.registers[REGISTER_AF] &= 0xFF00;
        self.set_src_value(opcode, value << 1);
        if carry {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if (value & 0x7F) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn sra_r(&mut self, opcode: u8) {
        let mut value = self.get_src_value(opcode);
        let bit7 = value & 0x80;
        self.registers[REGISTER_AF] &= 0xFF00;
        if (value & 1) != 0 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        value = (value >> 1) | bit7;
        self.set_src_value(opcode, value);
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn srl_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        self.registers[REGISTER_AF] &= 0xFF00;
        self.set_src_value(opcode, value >> 1);
        if (value & 1) != 0 {
            self.registers[REGISTER_AF] |= CARRY_FLAG;
        }
        if (value >> 1) == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn swap_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        self.registers[REGISTER_AF] &= 0xFF00;
        self.set_src_value(opcode, value.rotate_left(4)); // (value >> 4) | (value << 4)
        if value == 0 {
            self.registers[REGISTER_AF] |= ZERO_FLAG;
        }
    }

    fn bit_r(&mut self, opcode: u8) {
        let value = self.get_src_value(opcode);
        let bit: u8 = 1 << ((opcode >> 3) & 7);
        if (opcode & 0xC0) == 0x40 {
            /* Bit */
            self.registers[REGISTER_AF] &= 0xFF00 | CARRY_FLAG;
            self.registers[REGISTER_AF] |= HALF_CARRY_FLAG;
            if (bit & value) == 0 {
                self.registers[REGISTER_AF] |= ZERO_FLAG;
            }
        } else if (opcode & 0xC0) == 0x80 {
            /* res */
            self.set_src_value(opcode, value & !bit);
        } else if (opcode & 0xC0) == 0xC0 {
            /* set */
            self.set_src_value(opcode, value | bit);
        }
    }

    fn cb_prefix(&mut self, opcode: u8) {
        let pc = self.pc_post_inc();
        let opcode = self.cycle_read(pc);
        match opcode >> 3 {
            0 => self.rlc_r(opcode),
            1 => self.rrc_r(opcode),
            2 => self.rl_r(opcode),
            3 => self.rr_r(opcode),
            4 => self.sla_r(opcode),
            5 => self.sra_r(opcode),
            6 => self.swap_r(opcode),
            7 => self.srl_r(opcode),
            _ => self.bit_r(opcode),
        }
    }
}

impl Gb {
    #[inline(always)]
    fn dispatch_opcode(&mut self, opcode: u8) {
        match opcode {
            0x00 | 0x49 | 0x52 | 0x5B | 0x64 | 0x6D | 0x7F => {}
            0x01 | 0x11 | 0x21 | 0x31 => self.ld_rr_d16(opcode),
            0x02 | 0x12 => self.ld_drr_a(opcode),
            0x03 | 0x13 | 0x23 | 0x33 => self.inc_rr(opcode),
            0x04 | 0x14 | 0x24 | 0x3C => self.inc_hr(opcode),
            0x05 | 0x15 | 0x25 | 0x3D => self.dec_hr(opcode),
            0x06 | 0x16 | 0x26 | 0x3E => self.ld_hr_d8(opcode),
            0x07 => self.rlca(opcode),
            0x08 => self.ld_da16_sp(opcode),
            0x09 | 0x19 | 0x29 | 0x39 => self.add_hl_rr(opcode),
            0x0A | 0x1A => self.ld_a_drr(opcode),
            0x0B | 0x1B | 0x2B | 0x3B => self.dec_rr(opcode),
            0x0C | 0x1C | 0x2C => self.inc_lr(opcode),
            0x0D | 0x1D | 0x2D => self.dec_lr(opcode),
            0x0E | 0x1E | 0x2E => self.ld_lr_d8(opcode),
            0x0F => self.rrca(opcode),
            0x10 => self.stop(opcode),
            0x17 => self.rla(opcode),
            0x18 => self.jr_r8(opcode),
            0x1F => self.rra(opcode),
            0x20 | 0x28 | 0x30 | 0x38 => self.jr_cc_r8(opcode),
            0x22 => self.ld_dhli_a(opcode),
            0x27 => self.daa(opcode),
            0x2A => self.ld_a_dhli(opcode),
            0x2F => self.cpl(opcode),
            0x32 => self.ld_dhld_a(opcode),
            0x34 => self.inc_dhl(opcode),
            0x35 => self.dec_dhl(opcode),
            0x36 => self.ld_dhl_d8(opcode),
            0x37 => self.scf(opcode),
            0x3A => self.ld_a_dhld(opcode),
            0x3F => self.ccf(opcode),
            0x40 => self.ld_b_b(opcode),
            0x41 => self.ld_b_c(opcode),
            0x42 => self.ld_b_d(opcode),
            0x43 => self.ld_b_e(opcode),
            0x44 => self.ld_b_h(opcode),
            0x45 => self.ld_b_l(opcode),
            0x46 => self.ld_b_dhl(opcode),
            0x47 => self.ld_b_a(opcode),
            0x48 => self.ld_c_b(opcode),
            0x4A => self.ld_c_d(opcode),
            0x4B => self.ld_c_e(opcode),
            0x4C => self.ld_c_h(opcode),
            0x4D => self.ld_c_l(opcode),
            0x4E => self.ld_c_dhl(opcode),
            0x4F => self.ld_c_a(opcode),
            0x50 => self.ld_d_b(opcode),
            0x51 => self.ld_d_c(opcode),
            0x53 => self.ld_d_e(opcode),
            0x54 => self.ld_d_h(opcode),
            0x55 => self.ld_d_l(opcode),
            0x56 => self.ld_d_dhl(opcode),
            0x57 => self.ld_d_a(opcode),
            0x58 => self.ld_e_b(opcode),
            0x59 => self.ld_e_c(opcode),
            0x5A => self.ld_e_d(opcode),
            0x5C => self.ld_e_h(opcode),
            0x5D => self.ld_e_l(opcode),
            0x5E => self.ld_e_dhl(opcode),
            0x5F => self.ld_e_a(opcode),
            0x60 => self.ld_h_b(opcode),
            0x61 => self.ld_h_c(opcode),
            0x62 => self.ld_h_d(opcode),
            0x63 => self.ld_h_e(opcode),
            0x65 => self.ld_h_l(opcode),
            0x66 => self.ld_h_dhl(opcode),
            0x67 => self.ld_h_a(opcode),
            0x68 => self.ld_l_b(opcode),
            0x69 => self.ld_l_c(opcode),
            0x6A => self.ld_l_d(opcode),
            0x6B => self.ld_l_e(opcode),
            0x6C => self.ld_l_h(opcode),
            0x6E => self.ld_l_dhl(opcode),
            0x6F => self.ld_l_a(opcode),
            0x70 => self.ld_dhl_b(opcode),
            0x71 => self.ld_dhl_c(opcode),
            0x72 => self.ld_dhl_d(opcode),
            0x73 => self.ld_dhl_e(opcode),
            0x74 => self.ld_dhl_h(opcode),
            0x75 => self.ld_dhl_l(opcode),
            0x76 => self.halt(opcode),
            0x77 => self.ld_dhl_a(opcode),
            0x78 => self.ld_a_b(opcode),
            0x79 => self.ld_a_c(opcode),
            0x7A => self.ld_a_d(opcode),
            0x7B => self.ld_a_e(opcode),
            0x7C => self.ld_a_h(opcode),
            0x7D => self.ld_a_l(opcode),
            0x7E => self.ld_a_dhl(opcode),
            0x80..=0x87 => self.add_a_r(opcode),
            0x88..=0x8F => self.adc_a_r(opcode),
            0x90..=0x97 => self.sub_a_r(opcode),
            0x98..=0x9F => self.sbc_a_r(opcode),
            0xA0..=0xA7 => self.and_a_r(opcode),
            0xA8..=0xAF => self.xor_a_r(opcode),
            0xB0..=0xB7 => self.or_a_r(opcode),
            0xB8..=0xBF => self.cp_a_r(opcode),
            0xC0 | 0xC8 | 0xD0 | 0xD8 => self.ret_cc(opcode),
            0xC1 | 0xD1 | 0xE1 | 0xF1 => self.pop_rr(opcode),
            0xC2 | 0xCA | 0xD2 | 0xDA => self.jp_cc_a16(opcode),
            0xC3 => self.jp_a16(opcode),
            0xC4 | 0xCC | 0xD4 | 0xDC => self.call_cc_a16(opcode),
            0xC5 | 0xD5 | 0xE5 | 0xF5 => self.push_rr(opcode),
            0xC6 => self.add_a_d8(opcode),
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => self.rst(opcode),
            0xC9 => self.ret(opcode),
            0xCB => self.cb_prefix(opcode),
            0xCD => self.call_a16(opcode),
            0xCE => self.adc_a_d8(opcode),
            0xD6 => self.sub_a_d8(opcode),
            0xD9 => self.reti(opcode),
            0xDE => self.sbc_a_d8(opcode),
            0xE0 => self.ld_da8_a(opcode),
            0xE2 => self.ld_dc_a(opcode),
            0xE6 => self.and_a_d8(opcode),
            0xE8 => self.add_sp_r8(opcode),
            0xE9 => self.jp_hl(opcode),
            0xEA => self.ld_da16_a(opcode),
            0xEE => self.xor_a_d8(opcode),
            0xF0 => self.ld_a_da8(opcode),
            0xF2 => self.ld_a_dc(opcode),
            0xF3 => self.di(opcode),
            0xF6 => self.or_a_d8(opcode),
            0xF8 => self.ld_hl_sp_r8(opcode),
            0xF9 => self.ld_sp_hl(opcode),
            0xFA => self.ld_a_da16(opcode),
            0xFB => self.ei(opcode),
            0xFE => self.cp_a_d8(opcode),
            0xD3 | 0xDB | 0xDD | 0xE3 | 0xE4 | 0xEB | 0xEC | 0xED | 0xF4 | 0xFC | 0xFD => {
                self.ill(opcode);
            }
        }
    }

    pub(crate) fn cpu_run(&mut self) {
        let needs_timing_sync = (self.interrupt_enable & 0x10) != 0
            && self.ime
            && self.active_batch.deferred_steps == 0
            && self.cycles_since_last_sync >= (LCDC_PERIOD / 3) as u64;
        if !self.stopped
            && !self.halted
            && !self.ime_toggle
            && !needs_timing_sync
            && !(self.ime
                && (self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F) != 0)
        {
            self.just_halted = false;
            let pc = self.pc_post_inc();
            let opcode = self.cycle_read(pc);
            if self.hdma_on {
                self.wait_pass.clean = false;
                self.bus_hdma_run();
            }
            if self.halt_bug {
                self.wait_pass.clean = false;
                self.pc_dec();
                self.halt_bug = false;
            }
            self.dispatch_opcode(opcode);
            self.flush_pending_cycles();
            if self.pc() <= pc {
                self.wait_pass_end();
            }
            return;
        }
        self.cpu_run_slow();
    }

    pub(crate) fn cpu_run_burst(&mut self) {
        let needs_timing_sync = (self.interrupt_enable & 0x10) != 0
            && self.ime
            && self.active_batch.deferred_steps == 0
            && self.cycles_since_last_sync >= (LCDC_PERIOD / 3) as u64;
        if !self.stopped
            && !self.halted
            && !self.ime_toggle
            && !needs_timing_sync
            && !(self.ime
                && (self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F) != 0)
        {
            loop {
                self.just_halted = false;
                let pc = self.pc_post_inc();
                let opcode = self.cycle_read(pc);
                if self.hdma_on {
                    self.wait_pass.clean = false;
                    self.bus_hdma_run();
                }
                if self.halt_bug {
                    self.wait_pass.clean = false;
                    self.pc_dec();
                    self.halt_bug = false;
                }
                self.dispatch_opcode(opcode);
                self.flush_pending_cycles();
                if self.pc() <= pc {
                    self.wait_pass_end();
                }
                if self.active_batch.quiet_budget == 0
                    || self.cycles_since_run != 0
                    || self.halted
                    || self.stopped
                    || self.ime_toggle
                    || (self.ime
                        && (self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F) != 0)
                {
                    return;
                }
            }
        }
        self.cpu_run_slow();
    }

    #[cold]
    #[inline(never)]
    fn cpu_run_slow(&mut self) {
        if self.stopped {
            self.wait_pass.clean = false;
            self.invalidate_or_flush_quiet();
            self.bus_timing_sync();
            self.bus_advance_cycles(4);
            if (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30 {
                self.joyp_accessed = true;
            }
            if (self.io_registers[IO_JOYP as usize] & 0xF) != 0xF {
                self.leave_stop_mode();
                self.bus_advance_cycles(8);
            }
            return;
        }

        // Not in SameBoy: the halted steps in which nothing can happen, at once,
        // and then the step in which something may, below.
        if self.halted {
            self.wait_pass.clean = false;
            self.invalidate_or_flush_quiet();
            let quiet_steps = self.bus_halt_quiet_steps();
            if quiet_steps != 0 {
                self.advance_halted_quietly(quiet_steps);
            }
        }

        if (self.interrupt_enable & 0x10) != 0 && (self.ime || self.halted) {
            self.bus_timing_sync();
        }

        if self.halted && !self.is_cgb() && !self.just_halted {
            self.bus_advance_cycles(2);
        }

        let mut interrupt_queue = self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F;

        if self.halted {
            self.bus_advance_cycles(if self.is_cgb() || self.just_halted { 4 } else { 2 });
        }
        self.just_halted = false;

        let effective_ime = self.ime;
        if self.ime_toggle {
            self.ime = !self.ime;
            self.ime_toggle = false;
        }

        /* Wake up from HALT mode without calling interrupt code. */
        if self.halted && !effective_ime && interrupt_queue != 0 {
            self.halted = false;
            if self.hdma_on_hblank
                && (self.io_registers[IO_STAT as usize] & 3) == 0
                && self.allow_hdma_on_wake
            {
                self.hdma_on = true;
            }
            self.dma_cycles = 4;
            self.bus_dma_run();
            self.speed_switch_halt_countdown = 0;
        }
        /* Call interrupt */
        else if effective_ime && interrupt_queue != 0 {
            self.wait_pass.clean = false;
            self.invalidate_or_flush_quiet();
            self.halted = false;
            if self.hdma_on_hblank
                && (self.io_registers[IO_STAT as usize] & 3) == 0
                && self.allow_hdma_on_wake
            {
                self.hdma_on = true;
            }
            // TODO: verify the timing!
            self.dma_cycles = 4;
            self.bus_dma_run();
            self.speed_switch_halt_countdown = 0;
            // Left out: call_addr (gb->pc), which only the debugger's call hook uses.

            let pc = self.pc_post_inc();
            self.cycle_read(pc);
            self.cycle_oam_bug(REGISTER_PC as u8);
            self.pc_dec();
            self.bus_trigger_oam_bug(self.sp()); /* Todo: test T-cycle timing */
            self.cycle_no_access();

            let sp = self.sp_pre_dec();
            self.cycle_write(sp, (self.pc() >> 8) as u8);
            interrupt_queue = self.interrupt_enable;

            if self.sp() == IO_IF as u16 + 0xFF00 + 1 {
                self.set_sp(self.sp().wrapping_sub(1));
                interrupt_queue &= self.cycle_write_if((self.pc() & 0xFF) as u8);
            } else {
                let sp = self.sp_pre_dec();
                self.cycle_write(sp, (self.pc() & 0xFF) as u8);
                interrupt_queue &= (self.io_registers[IO_IF as usize]) & 0x1F;
            }

            if interrupt_queue != 0 {
                let mut interrupt_bit: u8 = 0;
                while (interrupt_queue & 1) == 0 {
                    interrupt_queue >>= 1;
                    interrupt_bit += 1;
                }
                debug_assert!(self.pending_cycles > 2);
                self.pending_cycles = self.pending_cycles.wrapping_sub(2);
                self.flush_pending_cycles();
                self.pending_cycles = 2;
                self.io_registers[IO_IF as usize] &= !(1u8 << interrupt_bit);
                self.set_pc(interrupt_bit as u16 * 8 + 0x40);
            } else {
                self.set_pc(0);
            }
            self.ime = false;
            // Left out: GB_debugger_call_hook.
        }
        /* Run mode */
        else if !self.halted {
            let pc = self.pc_post_inc();
            let opcode = self.cycle_read(pc);
            if self.hdma_on {
                self.wait_pass.clean = false;
                self.bus_hdma_run();
            }
            // Left out: the execution callback.
            if self.halt_bug {
                self.wait_pass.clean = false;
                self.pc_dec();
                self.halt_bug = false;
            }
            self.dispatch_opcode(opcode);
            self.flush_pending_cycles();
            // Not in SameBoy: going back in the program ends a pass of a loop,
            // which may be one that waits.
            if self.pc() <= pc {
                self.wait_pass_end();
            }
            return;
        }

        self.flush_pending_cycles();
    }
}

#[cfg(test)]
mod tests {
    //! The CPU against SingleStepTests' sm83 set
    //! (<https://github.com/SingleStepTests/sm83>, MIT, at
    //! f9c30210245dd691661db39f5ace022c465ecc2f): one file of 1,000 cases for each
    //! opcode, 500 files, 161 MB of JSON.
    //!
    //! It is not in the repository. `CHIP_TESTS` is the folder that has it as `sm83`
    //! (with its `v1` folder), as for forge's chips. Without that, the test says so
    //! and passes. Run it in release:
    //!
    //! ```sh
    //! CHIP_TESTS=FOLDER cargo test --release -p gbemu-core -- --nocapture sm83
    //! ```
    //!
    //! The CPU runs one instruction with `cpu_run` against a flat 64 KiB memory that
    //! stands in for the console (the `bus_*` functions take it while it is set), on a
    //! DMG with IF and JOYP clear. The set's cases start at the opcode's fetch and end
    //! before the next fetch, as `cpu_run` does. The test compares the registers, IME
    //! (and EI's pending IME), the memory the case names, the T-cycles, and every
    //! read and write in its order with its address and value.
    //!
    //! Where SameBoy does more than the set models, SameBoy is the base:
    //!
    //! - STOP (`10`) reads its second byte when no interrupt is pending, so PC ends
    //!   one further on than the set has it; its time and accesses depend on JOYP,
    //!   KEY1, IE and IF, which the set does not model, and are not compared.
    //! - HALT (`76`) takes the time of its halted state in the calls of `cpu_run`
    //!   that follow, so its time and accesses are not compared.
    //! - A write to an I/O register of the DMG's conflict map (`DMG_CONFLICT_MAP`,
    //!   such as LCDC, STAT and the palettes) is several accesses within its M-cycle,
    //!   for the PPU's sake. Accesses to those registers are left out of the
    //!   comparison of accesses on both sides; the memory they end with is compared.

    use std::cell::RefCell;
    use std::path::Path;

    use super::*;

    /// The memory and clock that stand in for the console in a test.
    struct FlatBus {
        memory: Vec<u8>,
        /// T-cycles advanced.
        cycles: u32,
        /// Every access: address, value, and whether it was a write.
        accesses: Vec<(u16, u8, bool)>,
    }

    thread_local! {
        static FLAT_BUS: RefCell<Option<FlatBus>> = const { RefCell::new(None) };
    }

    pub(super) fn flat_active() -> bool {
        FLAT_BUS.with(|bus| bus.borrow().is_some())
    }

    pub(super) fn flat_read(addr: u16) -> Option<u8> {
        FLAT_BUS.with(|bus| {
            bus.borrow_mut().as_mut().map(|bus| {
                let value = bus.memory[addr as usize];
                bus.accesses.push((addr, value, false));
                value
            })
        })
    }

    pub(super) fn flat_write(addr: u16, value: u8) -> bool {
        FLAT_BUS.with(|bus| {
            bus.borrow_mut()
                .as_mut()
                .map(|bus| {
                    bus.memory[addr as usize] = value;
                    bus.accesses.push((addr, value, true));
                })
                .is_some()
        })
    }

    pub(super) fn flat_advance(cycles: u8) -> bool {
        FLAT_BUS
            .with(|bus| bus.borrow_mut().as_mut().map(|bus| bus.cycles += cycles as u32).is_some())
    }

    /// Just enough JSON for the set: numbers, strings, null, arrays and objects.
    #[derive(Debug)]
    enum Json {
        Null,
        Number(i64),
        String(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        fn num(&self) -> i64 {
            match self {
                Json::Number(n) => *n,
                _ => panic!("not a number: {self:?}"),
            }
        }

        fn array(&self) -> &[Json] {
            match self {
                Json::Array(items) => items,
                _ => panic!("not an array: {self:?}"),
            }
        }

        fn str(&self) -> &str {
            match self {
                Json::String(s) => s,
                _ => panic!("not a string: {self:?}"),
            }
        }

        fn parse(text: &[u8]) -> Json {
            let mut at = 0;
            let value = Self::value(text, &mut at);
            Self::space(text, &mut at);
            assert_eq!(at, text.len(), "text after the JSON value");
            value
        }

        fn space(text: &[u8], at: &mut usize) {
            while *at < text.len() && text[*at].is_ascii_whitespace() {
                *at += 1;
            }
        }

        fn value(text: &[u8], at: &mut usize) -> Json {
            Self::space(text, at);
            match text[*at] {
                b'{' => {
                    *at += 1;
                    let mut fields = Vec::new();
                    loop {
                        Self::space(text, at);
                        if text[*at] == b'}' {
                            *at += 1;
                            return Json::Object(fields);
                        }
                        let Json::String(key) = Self::value(text, at) else {
                            panic!("an object's key is not a string at {at}");
                        };
                        Self::space(text, at);
                        assert_eq!(text[*at], b':');
                        *at += 1;
                        fields.push((key, Self::value(text, at)));
                        Self::space(text, at);
                        if text[*at] == b',' {
                            *at += 1;
                        }
                    }
                }
                b'[' => {
                    *at += 1;
                    let mut items = Vec::new();
                    loop {
                        Self::space(text, at);
                        if text[*at] == b']' {
                            *at += 1;
                            return Json::Array(items);
                        }
                        items.push(Self::value(text, at));
                        Self::space(text, at);
                        if text[*at] == b',' {
                            *at += 1;
                        }
                    }
                }
                b'"' => {
                    *at += 1;
                    let start = *at;
                    while text[*at] != b'"' {
                        assert_ne!(text[*at], b'\\', "escapes are not used in the set");
                        *at += 1;
                    }
                    let s = String::from_utf8(text[start..*at].to_vec()).unwrap();
                    *at += 1;
                    Json::String(s)
                }
                b'n' => {
                    assert_eq!(&text[*at..*at + 4], b"null");
                    *at += 4;
                    Json::Null
                }
                _ => {
                    let start = *at;
                    if text[*at] == b'-' {
                        *at += 1;
                    }
                    while *at < text.len() && text[*at].is_ascii_digit() {
                        *at += 1;
                    }
                    let digits = std::str::from_utf8(&text[start..*at]).unwrap();
                    Json::Number(digits.parse().unwrap_or_else(|_| panic!("a number at {start}")))
                }
            }
        }
    }

    /// What one case ends with, as the set gives it or as the CPU left it.
    #[derive(Debug, PartialEq, Eq)]
    struct Outcome {
        registers: [u16; REGISTERS_16_BIT],
        ime: bool,
        /// After the next instruction: the set's `ei`, or `ime_toggle` here.
        ime_after_next: bool,
        ram: Vec<(u16, u8)>,
    }

    fn registers_of(state: &Json) -> [u16; REGISTERS_16_BIT] {
        let byte = |key: &str| state.get(key).unwrap().num() as u16;
        let mut registers = [0; REGISTERS_16_BIT];
        registers[REGISTER_AF] = byte("a") << 8 | byte("f");
        registers[REGISTER_BC] = byte("b") << 8 | byte("c");
        registers[REGISTER_DE] = byte("d") << 8 | byte("e");
        registers[REGISTER_HL] = byte("h") << 8 | byte("l");
        registers[REGISTER_SP] = state.get("sp").unwrap().num() as u16;
        registers[REGISTER_PC] = state.get("pc").unwrap().num() as u16;
        registers
    }

    fn ram_of(state: &Json) -> Vec<(u16, u8)> {
        state
            .get("ram")
            .unwrap()
            .array()
            .iter()
            .map(|pair| (pair.array()[0].num() as u16, pair.array()[1].num() as u8))
            .collect()
    }

    /// The tallies of one run over the set.
    #[derive(Default)]
    struct Tally {
        cases: u32,
        state_failures: u32,
        cycle_failures: u32,
        access_failures: u32,
        /// The first few failures, to print.
        examples: Vec<String>,
    }

    /// Runs one case and adds it to the tally.
    fn run_case(case: &Json, opcode: &str, tally: &mut Tally) {
        let name = case.get("name").unwrap().str().to_owned();
        let initial = case.get("initial").unwrap();
        let expected_state = case.get("final").unwrap();

        let mut gb = Gb::zeroed();
        gb.registers = registers_of(initial);
        gb.ime = initial.get("ime").unwrap().num() != 0;
        gb.interrupt_enable = initial.get("ie").map_or(0, |ie| ie.num() as u8);
        let mut memory = vec![0u8; 0x10000];
        for (addr, value) in ram_of(initial) {
            memory[addr as usize] = value;
        }
        FLAT_BUS.with(|bus| {
            *bus.borrow_mut() = Some(FlatBus { memory, cycles: 0, accesses: Vec::new() })
        });
        gb.cpu_run();
        let bus = FLAT_BUS.with(|bus| bus.borrow_mut().take()).unwrap();

        let expected_ime = expected_state.get("ime").unwrap().num() != 0;
        let expected_ei = expected_state.get("ei").is_some_and(|ei| ei.num() != 0);
        let mut expected = Outcome {
            registers: registers_of(expected_state),
            ime: expected_ime,
            ime_after_next: expected_ime || expected_ei,
            ram: ram_of(expected_state),
        };
        if opcode == "10" {
            // STOP's second byte (see above).
            expected.registers[REGISTER_PC] = expected.registers[REGISTER_PC].wrapping_add(1);
        }
        let actual = Outcome {
            registers: gb.registers,
            ime: gb.ime,
            ime_after_next: gb.ime != gb.ime_toggle,
            ram: expected.ram.iter().map(|&(addr, _)| (addr, bus.memory[addr as usize])).collect(),
        };

        let cycles = case.get("cycles").unwrap().array();
        let expected_accesses: Vec<(u16, u8, bool)> = cycles
            .iter()
            .filter_map(|cycle| {
                let cycle = cycle.array();
                let kind = cycle[2].str();
                let access = |write| (cycle[0].num() as u16, cycle[1].num() as u8, write);
                match kind.as_bytes() {
                    [b'r', ..] => Some(access(false)),
                    [_, b'w', ..] => Some(access(true)),
                    _ => None,
                }
            })
            .collect();
        let conflicting = |&(addr, _, _): &(u16, u8, bool)| {
            (addr & 0xFF80) == 0xFF00
                && DMG_CONFLICT_MAP[(addr & 0x7F) as usize] != Conflict::ReadOld
        };
        let expected_accesses: Vec<_> =
            expected_accesses.into_iter().filter(|a| !conflicting(a)).collect();
        let accesses: Vec<_> = bus.accesses.into_iter().filter(|a| !conflicting(a)).collect();
        let timed = opcode != "10" && opcode != "76";

        tally.cases += 1;
        let mut failed = Vec::new();
        if actual != expected {
            tally.state_failures += 1;
            failed.push(format!("state: expected {expected:04x?}, got {actual:04x?}"));
        }
        if timed && bus.cycles != cycles.len() as u32 * 4 {
            tally.cycle_failures += 1;
            failed.push(format!("{} T-cycles, expected {}", bus.cycles, cycles.len() * 4));
        }
        if timed && accesses != expected_accesses {
            tally.access_failures += 1;
            failed
                .push(format!("accesses: expected {expected_accesses:04x?}, got {accesses:04x?}"));
        }
        if !failed.is_empty() && tally.examples.len() < 20 {
            tally.examples.push(format!("{name}: {}", failed.join("; ")));
        }
    }

    #[test]
    fn every_sm83_single_step_case_ends_as_the_set_says() {
        let Some(folder) = std::env::var_os("CHIP_TESTS") else {
            println!("CHIP_TESTS is not set: SingleStepTests' sm83 set was not run");
            return;
        };
        let folder = Path::new(&folder).join("sm83").join("v1");
        if !folder.is_dir() {
            println!("{} is not there: SingleStepTests' sm83 set was not run", folder.display());
            return;
        }

        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect();
        files.sort();

        let mut total = Tally::default();
        let mut by_file = Vec::new();
        for path in &files {
            let cases = Json::parse(&std::fs::read(path).unwrap());
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let mut tally = Tally::default();
            for case in cases.array() {
                run_case(case, &stem, &mut tally);
            }
            if tally.state_failures + tally.cycle_failures + tally.access_failures != 0 {
                by_file.push(format!(
                    "{stem}: {} of {} cases: {} state, {} cycles, {} accesses",
                    tally.state_failures.max(tally.cycle_failures).max(tally.access_failures),
                    tally.cases,
                    tally.state_failures,
                    tally.cycle_failures,
                    tally.access_failures,
                ));
            }
            total.cases += tally.cases;
            total.state_failures += tally.state_failures;
            total.cycle_failures += tally.cycle_failures;
            total.access_failures += tally.access_failures;
            for example in tally.examples.into_iter().take(2) {
                if total.examples.len() < 40 {
                    total.examples.push(example);
                }
            }
        }

        println!(
            "sm83: {} files, {} cases; differ in state: {}, in T-cycles: {}, in accesses: {}",
            files.len(),
            total.cases,
            total.state_failures,
            total.cycle_failures,
            total.access_failures
        );
        for line in &by_file {
            println!("  {line}");
        }
        for example in &total.examples {
            println!("  {example}");
        }
        assert_eq!(total.cases, 500_000, "the set has 500 files of 1,000 cases");
        assert_eq!(total.state_failures, 0, "cases whose registers or memory differ");
        assert_eq!(total.cycle_failures, 0, "cases whose T-cycles differ");
        assert_eq!(total.access_failures, 0, "cases whose reads and writes differ");
    }
}

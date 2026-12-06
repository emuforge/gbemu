//! The SM83 processor: its instructions, interrupts, HALT and STOP, and the
//! timing of each memory access within an instruction.
//!
//! Ported from SameBoy's `Core/sm83_cpu.c` (MIT). The disassembler
//! (`sm83_disassembler.c`) and the debugger hooks are left out.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/sm83_cpu.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::model::Model;

/// `opcode_t`: one entry of the opcode table. The table itself (`opcodes[256]`)
/// is `static OPCODES: [Opcode; 256]` of `Gb::nop`, `Gb::ld_rr_d16` and so on.
pub(crate) type Opcode = fn(&mut Gb, u8);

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

// sm83_cpu.c
impl Gb {
    fn cycle_read(&mut self, addr: u16) -> u8 {
        todo!("port sm83_cpu.c: cycle_read")
    }

    fn cycle_write_if(&mut self, value: u8) -> u8 {
        todo!("port sm83_cpu.c: cycle_write_if")
    }

    fn cycle_write(&mut self, addr: u16, value: u8) {
        todo!("port sm83_cpu.c: cycle_write")
    }

    fn cycle_no_access(&mut self) {
        todo!("port sm83_cpu.c: cycle_no_access")
    }

    fn cycle_oam_bug(&mut self, register_id: u8) {
        todo!("port sm83_cpu.c: cycle_oam_bug")
    }

    fn flush_pending_cycles(&mut self) {
        todo!("port sm83_cpu.c: flush_pending_cycles")
    }

    fn ill(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ill")
    }

    fn nop(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: nop")
    }

    fn enter_stop_mode(&mut self) {
        todo!("port sm83_cpu.c: enter_stop_mode")
    }

    fn leave_stop_mode(&mut self) {
        todo!("port sm83_cpu.c: leave_stop_mode")
    }

    fn stop(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: stop")
    }

    fn ld_rr_d16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_rr_d16")
    }

    fn ld_drr_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_drr_a")
    }

    fn inc_rr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: inc_rr")
    }

    fn inc_hr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: inc_hr")
    }

    fn dec_hr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: dec_hr")
    }

    fn ld_hr_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_hr_d8")
    }

    fn rlca(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rlca")
    }

    fn rla(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rla")
    }

    fn ld_da16_sp(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_da16_sp")
    }

    fn add_hl_rr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: add_hl_rr")
    }

    fn ld_a_drr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_drr")
    }

    fn dec_rr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: dec_rr")
    }

    fn inc_lr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: inc_lr")
    }

    fn dec_lr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: dec_lr")
    }

    fn ld_lr_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_lr_d8")
    }

    fn rrca(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rrca")
    }

    fn rra(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rra")
    }

    fn jr_r8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: jr_r8")
    }

    fn condition_code(&mut self, opcode: u8) -> bool {
        todo!("port sm83_cpu.c: condition_code")
    }

    fn jr_cc_r8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: jr_cc_r8")
    }

    fn daa(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: daa")
    }

    fn cpl(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: cpl")
    }

    fn scf(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: scf")
    }

    fn ccf(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ccf")
    }

    fn ld_dhli_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_dhli_a")
    }

    fn ld_dhld_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_dhld_a")
    }

    fn ld_a_dhli(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_dhli")
    }

    fn ld_a_dhld(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_dhld")
    }

    fn inc_dhl(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: inc_dhl")
    }

    fn dec_dhl(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: dec_dhl")
    }

    fn ld_dhl_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_dhl_d8")
    }

    fn get_src_value(&mut self, opcode: u8) -> u8 {
        todo!("port sm83_cpu.c: get_src_value")
    }

    fn set_src_value(&mut self, opcode: u8, value: u8) {
        todo!("port sm83_cpu.c: set_src_value")
    }

    fn ld_b_b(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_b_b (Left out: the software breakpoint; the rest is a nop)")
    }

    fn add_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: add_a_r")
    }

    fn adc_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: adc_a_r")
    }

    fn sub_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sub_a_r")
    }

    fn sbc_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sbc_a_r")
    }

    fn and_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: and_a_r")
    }

    fn xor_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: xor_a_r")
    }

    fn or_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: or_a_r")
    }

    fn cp_a_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: cp_a_r")
    }

    fn halt(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: halt")
    }

    fn pop_rr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: pop_rr")
    }

    fn jp_cc_a16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: jp_cc_a16")
    }

    fn jp_a16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: jp_a16")
    }

    fn call_cc_a16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: call_cc_a16")
    }

    fn push_rr(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: push_rr")
    }

    fn add_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: add_a_d8")
    }

    fn adc_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: adc_a_d8")
    }

    fn sub_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sub_a_d8")
    }

    fn sbc_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sbc_a_d8")
    }

    fn and_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: and_a_d8")
    }

    fn xor_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: xor_a_d8")
    }

    fn or_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: or_a_d8")
    }

    fn cp_a_d8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: cp_a_d8")
    }

    fn rst(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rst")
    }

    fn ret(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ret")
    }

    fn reti(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: reti")
    }

    fn ret_cc(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ret_cc")
    }

    fn call_a16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: call_a16")
    }

    fn ld_da8_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_da8_a")
    }

    fn ld_a_da8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_da8")
    }

    fn ld_dc_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_dc_a")
    }

    fn ld_a_dc(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_dc")
    }

    fn add_sp_r8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: add_sp_r8")
    }

    fn jp_hl(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: jp_hl")
    }

    fn ld_da16_a(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_da16_a")
    }

    fn ld_a_da16(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_a_da16")
    }

    fn di(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: di")
    }

    fn ei(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ei")
    }

    fn ld_hl_sp_r8(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_hl_sp_r8")
    }

    fn ld_sp_hl(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: ld_sp_hl")
    }

    fn rlc_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rlc_r")
    }

    fn rrc_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rrc_r")
    }

    fn rl_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rl_r")
    }

    fn rr_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: rr_r")
    }

    fn sla_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sla_r")
    }

    fn sra_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: sra_r")
    }

    fn srl_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: srl_r")
    }

    fn swap_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: swap_r")
    }

    fn bit_r(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: bit_r")
    }

    fn cb_prefix(&mut self, opcode: u8) {
        todo!("port sm83_cpu.c: cb_prefix")
    }

    pub(crate) fn cpu_run(&mut self) {
        todo!("port sm83_cpu.c: GB_cpu_run")
    }
}

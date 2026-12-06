//! Time: advancing every part of the console by CPU cycles, the DIV and TIMA
//! timers, serial clocking, the infrared port, the real-time clock and the camera's
//! busy time.
//!
//! Ported from SameBoy's `Core/timing.c` and `Core/timing.h` (MIT). The core reads
//! no clock: of SameBoy's two timing builds this is the one without timekeeping
//! (`GB_DISABLE_TIMEKEEPING`), and of its two RTC modes only
//! `GB_RTC_MODE_ACCURATE`, which counts emulated seconds. Left out: the printer
//! and the VGM recording of APU time.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/timing.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::model::Model;

// The values of `Gb::tima_reload_state`.
/// `GB_TIMA_RUNNING`.
pub(crate) const TIMA_RUNNING: u8 = 0;
/// `GB_TIMA_RELOADING`.
pub(crate) const TIMA_RELOADING: u8 = 1;
/// `GB_TIMA_RELOADED`.
pub(crate) const TIMA_RELOADED: u8 = 2;

/// `GB_STATE_MACHINE(gb, unit, cycles, divisor)` up to its `switch`: adds the
/// cycles to the unit and returns from the function if it has none to run.
/// `gb_state_machine!(self.display_cycles, cycles)`. The caller then starts its
/// `label` from `<unit>_state` (see PORTING.md, "State machines").
macro_rules! gb_state_machine {
    ($unit_cycles:expr, $cycles:expr) => {
        $unit_cycles = $unit_cycles.wrapping_add(($cycles) as i32);
        if $unit_cycles <= 0 {
            return;
        }
    };
}
pub(crate) use gb_state_machine;

/// `GB_SLEEP(gb, unit, state, cycles)` in a state machine of the given divisor:
/// `gb_sleep!(self.display_cycles, self.display_state, 2, label, 23, 1)`.
/// Subtracts `cycles * divisor`; if the unit has run out, stores `state` and
/// returns, and otherwise goes on at arm `state` (`label = state; continue`).
/// The arithmetic wraps as SameBoy's does, where an `unsigned` count is
/// subtracted from the `int32_t` cycles.
macro_rules! gb_sleep {
    ($unit_cycles:expr, $unit_state:expr, $divisor:expr, $label:ident, $state:expr, $cycles:expr) => {{
        $unit_cycles = $unit_cycles.wrapping_sub((($cycles) as i32).wrapping_mul($divisor));
        if $unit_cycles <= 0 {
            $unit_state = ($state) as i32;
            return;
        }
        $label = ($state) as u16;
        continue;
    }};
}
pub(crate) use gb_sleep;

/// `GB_BATCHPOINT(gb, unit, state, cycles)`: the first statement of arm `state`.
/// `gb_batchpoint!(self.display_cycles, self.display_state, allow_batching, 5, 80)`.
/// When batching is allowed and fewer than `cycles * 2` are left, stores `state`
/// and returns, to run the stretch as one batch on a later call.
macro_rules! gb_batchpoint {
    ($unit_cycles:expr, $unit_state:expr, $allow_batching:expr, $state:expr, $cycles:expr) => {
        if $allow_batching && $unit_cycles < (($cycles) as i32) * 2 {
            $unit_state = ($state) as i32;
            return;
        }
    };
}
pub(crate) use gb_batchpoint;

// timing.c
impl Gb {
    pub(crate) fn timing_sync_turbo(&mut self) -> bool {
        todo!("port timing.c: GB_timing_sync_turbo (the GB_DISABLE_TIMEKEEPING version)")
    }

    pub(crate) fn timing_sync(&mut self) {
        todo!(
            "port timing.c: GB_timing_sync (the GB_DISABLE_TIMEKEEPING version; Left out: the input hint callback)"
        )
    }

    fn ir_noise(&mut self) -> u16 {
        todo!("port timing.c: ir_noise")
    }

    fn ir_run(&mut self, cycles: u32) {
        todo!("port timing.c: ir_run")
    }

    fn advance_tima_state_machine(&mut self) {
        todo!("port timing.c: advance_tima_state_machine")
    }

    fn increase_tima(&mut self) {
        todo!("port timing.c: increase_tima")
    }

    pub(crate) fn serial_master_edge(&mut self) {
        todo!(
            "port timing.c: GB_serial_master_edge (no link partner: take the branches without the serial callbacks)"
        )
    }

    pub(crate) fn set_internal_div_counter(&mut self, value: u16) {
        todo!("port timing.c: GB_set_internal_div_counter")
    }

    fn timers_run(&mut self, cycles: u8) {
        todo!("port timing.c: timers_run")
    }

    pub(crate) fn set_rtc_multiplier(&mut self, multiplier: f64) {
        todo!("port timing.c: GB_set_rtc_multiplier")
    }

    pub(crate) fn rtc_set_time(&mut self, current_time: u64) {
        todo!("port timing.c: GB_rtc_set_time")
    }

    fn rtc_run(&mut self, cycles: u8) {
        todo!("port timing.c: rtc_run (GB_RTC_MODE_ACCURATE only)")
    }

    fn camera_run(&mut self, cycles: u8) {
        todo!("port timing.c: camera_run")
    }

    pub(crate) fn advance_cycles(&mut self, cycles: u8) {
        todo!(
            "port timing.c: GB_advance_cycles (Left out: printer_run, debugger ticks, GB_apu_vgm_advance)"
        )
    }

    pub(crate) fn emulate_timer_glitch(&mut self, old_tac: u8, new_tac: u8) {
        todo!("port timing.c: GB_emulate_timer_glitch")
    }
}

#[cfg(test)]
mod tests {
    use crate::gb::Gb;

    /// A machine in SameBoy's form, with its C labels 1 and 2 and the loop head
    /// as the Rust-only arm 100:
    ///
    /// ```c
    /// GB_STATE_MACHINE(gb, div, cycles, 1) { GB_STATE(gb, div, 1); GB_STATE(gb, div, 2); }
    /// while (true) { count += 1; GB_SLEEP(gb, div, 1, 3); count += 10; GB_SLEEP(gb, div, 2, 1); }
    /// ```
    fn run(gb: &mut Gb, cycles: u8, count: &mut u32) {
        gb_state_machine!(gb.div_cycles, cycles);
        let mut label: u16 = match gb.div_state {
            1 | 2 => gb.div_state as u16,
            _ => 0,
        };
        loop {
            match label {
                0 | 100 => {
                    *count += 1;
                    gb_sleep!(gb.div_cycles, gb.div_state, 1, label, 1, 3);
                }
                1 => {
                    *count += 10;
                    gb_sleep!(gb.div_cycles, gb.div_state, 1, label, 2, 1);
                }
                2 => {
                    label = 100;
                    continue;
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn a_state_machine_resumes_at_the_label_it_slept_at() {
        let mut gb = Gb::zeroed();
        let mut count = 0;
        run(&mut gb, 3, &mut count);
        assert_eq!((count, gb.div_state, gb.div_cycles), (1, 1, 0));
        run(&mut gb, 2, &mut count);
        assert_eq!((count, gb.div_state, gb.div_cycles), (12, 1, -2));
        run(&mut gb, 1, &mut count);
        assert_eq!((count, gb.div_state, gb.div_cycles), (12, 1, -1));
    }
}

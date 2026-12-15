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

use crate::display::{LINE_LENGTH, LINES};
use crate::gb::*;
use crate::mbc::MbcType;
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

/// `TAC_TRIGGER_BITS`: the bit of the DIV counter whose falling edge increases
/// TIMA, for each clock select of TAC.
const TAC_TRIGGER_BITS: [u16; 4] = [512, 8, 32, 128];

/// `IR_DECAY`.
const IR_DECAY: i32 = 23000;
/// `IR_NOISE`.
const IR_NOISE: i32 = 2048;
/// `IR_WARMUP`.
const IR_WARMUP: i32 = 32000;
/// `IR_DECAY_MAX`.
const IR_DECAY_MAX: i32 = IR_DECAY + IR_NOISE + IR_DECAY;
/// `IR_WARMUP_MAX`.
const IR_WARMUP_MAX: i32 = IR_WARMUP + IR_NOISE;

// timing.c
impl Gb {
    /// `GB_timing_sync_turbo` without timekeeping: never skips a frame.
    pub(crate) fn timing_sync_turbo(&mut self) -> bool {
        false
    }

    /// `GB_timing_sync` without timekeeping: the core never waits, it only starts
    /// counting again.
    pub(crate) fn timing_sync(&mut self) {
        // Left out: the debugger's backstep.
        if self.cycles_since_last_sync < (LCDC_PERIOD / 3) as u64 {
            return;
        }
        self.cycles_since_last_sync = 0;

        self.cycles_since_last_sync = 0;
        // Left out: the input hint callback.
    }

    /// `ir_noise`.
    fn ir_noise(&mut self) -> u16 {
        let mut noise: u16 = ((9 + self.div_counter as i32).wrapping_mul(127)
            ^ self.display_cycles.wrapping_mul(137)) as u16;
        noise >>= 3;
        noise %= IR_NOISE as u16;
        noise
    }

    /// `ir_run`.
    // Inlined into advance_cycles, as when it had only that caller.
    #[inline(always)]
    fn ir_run(&mut self, cycles: u32) {
        /* TODO: the way this thing works makes the CGB IR port behave inaccurately when used together with HUC1/3 IR ports*/
        if (self.model > Model::CgbE || !self.cgb_mode)
            && self.cartridge_type.mbc_type != MbcType::Huc1
            && self.cartridge_type.mbc_type != MbcType::Huc3
        {
            return;
        }
        let is_sensing = (self.io_registers[IO_RP as usize] & 0xC0) == 0xC0
            || (self.cartridge_type.mbc_type == MbcType::Huc1 && self.huc1.ir_mode)
            || (self.cartridge_type.mbc_type == MbcType::Huc3 && self.huc3.mode == 0xE);

        // Not sensing with both counts at 0, or sensing fully warmed up with no
        // input and zero decay: the code below keeps both counts clamped and
        // sets `effective_ir_input = false`, never calling `ir_noise`.
        if self.ir_decay == 0
            && ((!is_sensing && self.ir_warmup == 0)
                || (is_sensing
                    && self.ir_warmup == IR_WARMUP_MAX
                    && !self.infrared_input
                    && !self.cart_ir
                    && (self.io_registers[IO_RP as usize] & 1) == 0))
        {
            self.effective_ir_input = false;
            return;
        }
        self.ir_run_slow(cycles, is_sensing);
    }

    #[cold]
    #[inline(never)]
    fn ir_run_slow(&mut self, cycles: u32, is_sensing: bool) {
        let mut input =
            self.infrared_input || self.cart_ir || (self.io_registers[IO_RP as usize] & 1) != 0;
        if is_sensing {
            self.ir_warmup = self.ir_warmup.wrapping_add(cycles as i32);
            if self.ir_warmup > IR_WARMUP_MAX {
                self.ir_warmup = IR_WARMUP_MAX;
            }
        } else {
            self.ir_warmup = self.ir_warmup.wrapping_sub(cycles as i32);
            if self.ir_warmup < 0 {
                self.ir_warmup = 0;
            }
            input = false;
        }

        if self.ir_warmup < IR_WARMUP {
            input = false; // Not ready to sense yet
        } else if self.ir_warmup != IR_WARMUP_MAX {
            input &= (self.ir_noise() as i32) < self.ir_warmup - IR_WARMUP;
        }

        if input {
            self.ir_decay = self.ir_decay.wrapping_add(cycles as i32);
            if self.ir_decay > IR_DECAY_MAX {
                self.ir_decay = IR_DECAY_MAX;
            }
        } else {
            self.ir_decay = self.ir_decay.wrapping_sub(cycles as i32);
            if self.ir_decay < 0 {
                self.ir_decay = 0;
            }
        }

        if self.ir_decay >= IR_DECAY && self.ir_decay < IR_DECAY + IR_NOISE {
            input &= (self.ir_noise() as i32) > self.ir_decay - IR_DECAY;
        } else if self.ir_decay >= IR_DECAY + IR_NOISE {
            input = false;
        }

        self.effective_ir_input = input;
    }

    /// `advance_tima_state_machine`: after TIMA overflows it reads 0 for 4 cycles,
    /// then is reloaded from TMA and requests the timer interrupt.
    fn advance_tima_state_machine(&mut self) {
        if self.tima_reload_state == TIMA_RELOADED {
            self.tima_reload_state = TIMA_RUNNING;
        } else if self.tima_reload_state == TIMA_RELOADING {
            self.io_registers[IO_IF as usize] |= 4;
            self.tima_reload_state = TIMA_RELOADED;
        }
    }

    /// `increase_tima`.
    fn increase_tima(&mut self) {
        self.io_registers[IO_TIMA as usize] = self.io_registers[IO_TIMA as usize].wrapping_add(1);
        if self.io_registers[IO_TIMA as usize] == 0 {
            self.io_registers[IO_TIMA as usize] = self.io_registers[IO_TMA as usize];
            self.tima_reload_state = TIMA_RELOADING;
        }
    }

    /// `GB_serial_master_edge`. No link partner is connected: SameBoy's path
    /// without the serial callbacks, where a 1 is shifted in.
    pub(crate) fn serial_master_edge(&mut self) {
        self.serial_master_clock ^= true;

        if !self.serial_master_clock && (self.io_registers[IO_SC as usize] & 0x81) == 0x81 {
            self.serial_count = self.serial_count.wrapping_add(1);
            if self.serial_count == 8 {
                self.serial_count = 0;
                self.io_registers[IO_SC as usize] &= !0x80;
                self.io_registers[IO_IF as usize] |= 8;
            }

            self.io_registers[IO_SB as usize] <<= 1;

            // Left out: the bit end callback.
            self.io_registers[IO_SB as usize] |= 1;

            // Left out: the bit start callback, called while there are more bits
            // to send.
        }
    }

    /// `GB_set_internal_div_counter`.
    #[inline(always)]
    pub(crate) fn set_internal_div_counter(&mut self, value: u16) {
        /* TIMA increases when a specific high-bit becomes a low-bit. */
        let triggers = self.div_counter & !value;
        if (self.io_registers[IO_TAC as usize] & 4) != 0
            && (triggers & TAC_TRIGGER_BITS[(self.io_registers[IO_TAC as usize] & 3) as usize]) != 0
        {
            self.increase_tima();
        }

        if triggers & self.serial_mask as u16 != 0 {
            self.serial_master_edge();
        }

        /* TODO: Can switching to double speed mode trigger an event? */
        let apu_bit: u16 = if self.cgb_double_speed { 0x2000 } else { 0x1000 };
        if triggers & apu_bit != 0 {
            self.apu_div_event();
        } else {
            let secondary_triggers = !self.div_counter & value;
            if secondary_triggers & apu_bit != 0 {
                self.apu_div_secondary_event();
            }
        }
        self.div_counter = value;
    }

    /// `timers_run`: the DIV state machine, which steps DIV and TIMA and clocks
    /// the APU.
    #[inline(always)]
    fn timers_run(&mut self, cycles: u8) {
        // Fast path: running normally at state 2 (div_cycles in -3..=0) with a
        // 4-cycle M-cycle.
        if !self.stopped
            && self.div_state == 2
            && cycles == 4
            && (-3..=0).contains(&self.div_cycles)
        {
            if self.apu.pending_envelope_tick {
                self.apu_delayed_envelope_tick();
            }
            if self.tima_reload_state != TIMA_RUNNING {
                self.advance_tima_state_machine();
            }
            let old_div = self.div_counter;
            let new_div = old_div.wrapping_add(4);
            let triggers = old_div & !new_div;
            let apu_bit: u16 = if self.cgb_double_speed { 0x2000 } else { 0x1000 };
            let tac = self.io_registers[IO_TAC as usize];
            let tac_bit: u16 =
                if (tac & 4) != 0 { TAC_TRIGGER_BITS[(tac & 3) as usize] } else { 0 };
            if (triggers & (tac_bit | self.serial_mask as u16 | apu_bit)) != 0
                || ((!old_div & new_div) & apu_bit) != 0
            {
                self.set_internal_div_counter_slow(new_div);
            } else {
                self.div_counter = new_div;
            }
            let shift = (!self.cgb_double_speed) as u32;
            self.apu.apu_cycles = self.apu.apu_cycles.wrapping_add(1 << shift);
            self.apu_output.sample_cycles = self
                .apu_output
                .sample_cycles
                .wrapping_add((self.apu_output.sample_rate << shift) << 1);
            return;
        }
        self.timers_run_slow(cycles);
    }

    #[cold]
    #[inline(never)]
    fn set_internal_div_counter_slow(&mut self, value: u16) {
        self.set_internal_div_counter(value);
    }

    #[cold]
    #[inline(never)]
    fn timers_run_slow(&mut self, cycles: u8) {
        if self.stopped {
            if self.is_cgb() {
                self.apu.apu_cycles =
                    self.apu.apu_cycles.wrapping_add(1 << (!self.cgb_double_speed) as u32);
            }
            self.apu_output.sample_cycles = self.apu_output.sample_cycles.wrapping_add(
                (self.apu_output.sample_rate << (!self.cgb_double_speed) as u32) << 1,
            );
            return;
        }

        gb_state_machine!(self.div_cycles, cycles);
        let mut label: u16 = match self.div_state {
            1 | 2 => self.div_state as u16,
            _ => 0,
        };
        loop {
            match label {
                0 => gb_sleep!(self.div_cycles, self.div_state, 1, label, 1, 3),
                // Label 1, and the head of `while (true)` (arm 100).
                1 | 100 => {
                    self.advance_tima_state_machine();
                    self.set_internal_div_counter(self.div_counter.wrapping_add(4));
                    self.apu.apu_cycles =
                        self.apu.apu_cycles.wrapping_add(1 << (!self.cgb_double_speed) as u32);
                    self.apu_output.sample_cycles = self.apu_output.sample_cycles.wrapping_add(
                        (self.apu_output.sample_rate << (!self.cgb_double_speed) as u32) << 1,
                    );
                    gb_sleep!(self.div_cycles, self.div_state, 1, label, 2, 4);
                }
                2 => {
                    if self.apu.pending_envelope_tick {
                        self.apu_delayed_envelope_tick();
                    }
                    label = 100;
                    continue;
                }
                _ => unreachable!(),
            }
        }
    }

    /// `GB_set_rtc_multiplier`: speed multiplier for the RTC, mostly for TAS
    /// syncing.
    pub(crate) fn set_rtc_multiplier(&mut self, multiplier: f64) {
        if multiplier == 1.0 {
            self.rtc_second_length = 0;
            return;
        }

        self.rtc_second_length =
            (self.get_unmultiplied_clock_rate() as f64 * 2.0 * multiplier) as u32;
    }

    /// `GB_rtc_set_time`: advances the cartridge's clock to `current_time`, in
    /// the seconds of `last_rtc_second`.
    pub(crate) fn rtc_set_time(&mut self, current_time: u64) {
        if self.cartridge_type.mbc_type == MbcType::Huc3 {
            while self.last_rtc_second / 60 < current_time / 60 {
                self.last_rtc_second = self.last_rtc_second.wrapping_add(60);
                self.huc3.minutes = self.huc3.minutes.wrapping_add(1);
                if self.huc3.minutes == 60 * 24 {
                    self.huc3.days = self.huc3.days.wrapping_add(1);
                    self.huc3.minutes = 0;
                }
            }
            return;
        }

        let running = if self.cartridge_type.mbc_type == MbcType::Tpp1 {
            self.tpp1_mr4 & 0x4 != 0
        } else {
            (self.rtc_real.data[RTC_HIGH] & 0x40) == 0
        };

        if !running {
            return;
        }

        while self.last_rtc_second.wrapping_add(60 * 60 * 24) < current_time {
            self.last_rtc_second = self.last_rtc_second.wrapping_add(60 * 60 * 24);
            if self.cartridge_type.mbc_type == MbcType::Tpp1 {
                // `++weekday`, of 3 bits.
                let weekday = self.rtc_real.tpp1_weekday().wrapping_add(1) & 7;
                self.rtc_real.set_tpp1_weekday(weekday);
                if weekday == 7 {
                    self.rtc_real.set_tpp1_weekday(0);
                    self.rtc_real.data[RTC_DAYS] = self.rtc_real.data[RTC_DAYS].wrapping_add(1);
                    if self.rtc_real.data[RTC_DAYS] == 0 {
                        self.tpp1_mr4 |= 8; /* Overflow bit */
                    }
                }
            } else {
                self.rtc_real.data[RTC_DAYS] = self.rtc_real.data[RTC_DAYS].wrapping_add(1);
                if self.rtc_real.data[RTC_DAYS] == 0 {
                    if self.rtc_real.data[RTC_HIGH] & 1 != 0 {
                        /* Bit 8 of days*/
                        self.rtc_real.data[RTC_HIGH] |= 0x80; /* Overflow bit */
                    }

                    self.rtc_real.data[RTC_HIGH] ^= 1;
                }
            }
        }

        while self.last_rtc_second < current_time {
            self.last_rtc_second += 1;
            self.rtc_real.data[RTC_SECONDS] = self.rtc_real.data[RTC_SECONDS].wrapping_add(1);
            if self.rtc_real.data[RTC_SECONDS] != 60 {
                continue;
            }
            self.rtc_real.data[RTC_SECONDS] = 0;

            self.rtc_real.data[RTC_MINUTES] = self.rtc_real.data[RTC_MINUTES].wrapping_add(1);
            if self.rtc_real.data[RTC_MINUTES] != 60 {
                continue;
            }
            self.rtc_real.data[RTC_MINUTES] = 0;

            if self.cartridge_type.mbc_type == MbcType::Tpp1 {
                // `++hours`, of 5 bits, and `++weekday`, of 3.
                let hours = self.rtc_real.tpp1_hours().wrapping_add(1) & 0x1F;
                self.rtc_real.set_tpp1_hours(hours);
                if hours != 24 {
                    continue;
                }
                self.rtc_real.set_tpp1_hours(0);
                let weekday = self.rtc_real.tpp1_weekday().wrapping_add(1) & 7;
                self.rtc_real.set_tpp1_weekday(weekday);
                if weekday != 7 {
                    continue;
                }
                self.rtc_real.set_tpp1_weekday(0);
                self.rtc_real.data[RTC_DAYS] = self.rtc_real.data[RTC_DAYS].wrapping_add(1);
                if self.rtc_real.data[RTC_DAYS] == 0 {
                    self.tpp1_mr4 |= 8; /* Overflow bit */
                }
            } else {
                self.rtc_real.data[RTC_HOURS] = self.rtc_real.data[RTC_HOURS].wrapping_add(1);
                if self.rtc_real.data[RTC_HOURS] != 24 {
                    continue;
                }
                self.rtc_real.data[RTC_HOURS] = 0;

                self.rtc_real.data[RTC_DAYS] = self.rtc_real.data[RTC_DAYS].wrapping_add(1);
                if self.rtc_real.data[RTC_DAYS] != 0 {
                    continue;
                }

                if self.rtc_real.data[RTC_HIGH] & 1 != 0 {
                    /* Bit 8 of days*/
                    self.rtc_real.data[RTC_HIGH] |= 0x80; /* Overflow bit */
                }

                self.rtc_real.data[RTC_HIGH] ^= 1;
            }
        }
    }

    /// `rtc_run` in `GB_RTC_MODE_ACCURATE`, the only mode: a second passes every
    /// `rtc_second_length` 8 MHz cycles of emulated time.
    // Inlined into advance_cycles, as when it had only that caller.
    #[inline(always)]
    fn rtc_run(&mut self, cycles: u32) {
        if self.cartridge_type.mbc_type != MbcType::Huc3 && !self.cartridge_type.has_rtc {
            return;
        }
        self.rtc_run_active(cycles);
    }

    #[inline(never)]
    fn rtc_run_active(&mut self, cycles: u32) {
        self.rtc_cycles = self.rtc_cycles.wrapping_add(cycles);
        let rtc_second_length = if self.rtc_second_length != 0 {
            self.rtc_second_length
        } else {
            self.get_unmultiplied_clock_rate().wrapping_mul(2)
        };

        // Left out: GB_RTC_MODE_SYNC_TO_HOST, which reads the host's clock.
        if self.cartridge_type.mbc_type != MbcType::Huc3
            && (self.rtc_real.data[RTC_HIGH] & 0x40) != 0
        {
            self.rtc_cycles = self.rtc_cycles.wrapping_sub(cycles);
            return;
        }
        if self.rtc_cycles < rtc_second_length {
            return;
        }
        self.rtc_cycles -= rtc_second_length;
        let current_time = self.last_rtc_second.wrapping_add(1);

        self.rtc_set_time(current_time);
    }

    /// `camera_run`: counts down the time the camera takes to capture a picture.
    fn camera_run(&mut self, cycles: u8) {
        /* Do we have a camera? */
        if self.cartridge_type.mbc_type != MbcType::Camera {
            return;
        }

        /* The camera mapper uses the PHI pin to clock itself */

        /* PHI does not run in halt nor stop mode */
        if self.halted || self.stopped {
            return;
        }

        /* Only every other PHI is used (as the camera wants a 512KiHz clock) */
        self.camera_alignment = self.camera_alignment.wrapping_add(cycles);

        /* Is the camera processing an image? */
        if self.camera_countdown == 0 {
            return;
        }

        self.camera_countdown -= cycles as i32;
        if self.camera_countdown <= 0 {
            self.camera_countdown = 0;
            self.camera_updated();
        }
    }

    /// `GB_advance_cycles`: runs every part of the console for `cycles` CPU
    /// cycles (4 MHz units, or 8 MHz in double speed mode).
    pub(crate) fn advance_cycles(&mut self, mut cycles: u8) {
        if self.speed_switch_countdown != 0 {
            if self.speed_switch_countdown == cycles {
                self.cgb_double_speed ^= true;
                self.speed_switch_countdown = 0;
            } else if self.speed_switch_countdown > cycles {
                self.speed_switch_countdown -= cycles;
            } else {
                let old_cycles = self.speed_switch_countdown;
                cycles -= old_cycles;
                self.speed_switch_countdown = 0;
                self.advance_cycles(old_cycles);
                self.cgb_double_speed ^= true;
            }
        }
        self.apu.pcm_mask = [0xFF, 0xFF]; // Sort of hacky, but too many cross-component interactions to do it right
        // Affected by speed boost
        self.dma_cycles = cycles as u16;

        self.timers_run(cycles);
        if self.cartridge_type.mbc_type == MbcType::Camera {
            self.camera_run(cycles);
        }

        if self.speed_switch_halt_countdown != 0 {
            self.speed_switch_halt_countdown -= cycles as i32;
            if self.speed_switch_halt_countdown <= 0 {
                self.speed_switch_halt_countdown = 0;
                self.halted = false;
            }
        }

        // Left out: the debugger's ticks.

        if self.speed_switch_freeze != 0 {
            if self.speed_switch_freeze >= cycles {
                self.speed_switch_freeze -= cycles;
                return;
            }
            cycles -= self.speed_switch_freeze;
            self.speed_switch_freeze = 0;
        }

        if !self.cgb_double_speed {
            // `uint8_t` in C: the shift truncates.
            cycles <<= 1;
        }

        // Left out: the printer, and the debugger's busy and idle counters.

        // Not affected by speed boost
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            self.double_speed_alignment = self.double_speed_alignment.wrapping_add(cycles);
        }
        self.cycles_since_last_sync = self.cycles_since_last_sync.wrapping_add(cycles as u64);
        self.cycles_since_run = self.cycles_since_run.wrapping_add(cycles as u32);
        // Left out: GB_apu_vgm_advance.

        self.rumble_on_cycles =
            self.rumble_on_cycles.wrapping_add((self.rumble_strength & 3) as u32);
        self.rumble_off_cycles =
            self.rumble_off_cycles.wrapping_add(((self.rumble_strength & 3) ^ 3) as u32);

        if self.data_bus_decay_countdown != 0 {
            if self.data_bus_decay_countdown <= cycles as u32 {
                self.data_bus_decay_countdown = 0;
                self.data_bus = 0xFF;
            } else {
                self.data_bus_decay_countdown -= cycles as u32;
            }
        }

        if !self.joypad_is_stable || self.inputs_changed {
            self.joypad_run(cycles as u32);
        }
        self.apu_run_if_needed();
        self.display_run(cycles as u32, false);
        // `dma_run` returns at once while no OAM DMA runs (`dma_current_dest` is 0xA1),
        // so it is not called then.
        if !self.stopped && self.dma_current_dest != 0xA1 {
            // TODO: Verify what happens in STOP mode
            self.dma_run();
        }
        self.ir_run(cycles as u32);
        self.rtc_run(cycles as u32);
    }

    /// `GB_emulate_timer_glitch`.
    ///
    /// This glitch is based on the expected results of mooneye-gb rapid_toggle test.
    /// This glitch happens because how TIMA is increased, see GB_set_internal_div_counter.
    /// According to GiiBiiAdvance, GBC's behavior is different, but this was not tested or implemented.
    pub(crate) fn emulate_timer_glitch(&mut self, old_tac: u8, new_tac: u8) {
        /* Glitch only happens when old_tac is enabled. */
        if old_tac & 4 == 0 {
            return;
        }

        let old_clocks = TAC_TRIGGER_BITS[(old_tac & 3) as usize];
        let new_clocks = TAC_TRIGGER_BITS[(new_tac & 3) as usize];

        /* The bit used for overflow testing must have been 1 */
        if self.div_counter & old_clocks != 0 {
            /* And now either the timer must be disabled, or the new bit used for overflow testing be 0. */
            if new_tac & 4 == 0 || self.div_counter & new_clocks == 0 {
                self.increase_tima();
            }
        }
    }
}

/// The first multiple of `m` (a power of two, at most 0x10000) above `value`.
#[inline(always)]
fn next_multiple(value: u32, m: u32) -> u32 {
    (value & !(m - 1)) + m
}

// Not in SameBoy: the halted CPU's quiet stretches.
impl Gb {
    /// How many whole halted steps of `cpu_run` (4 CPU cycles each: two
    /// `advance_cycles(2)` on the DMG, one `advance_cycles(4)` on the CGB) can pass
    /// from now in which nothing can end the halt or be seen: no interrupt flag is
    /// set, the display runs none of its states (so there is no vblank, STAT
    /// change or HDMA), the timer does nothing but count DIV and TIMA up (no TIMA
    /// overflow, no DIV-APU event, no serial bit), and the joypad, the speed switch,
    /// the infrared port and the RTC are still. 0 when anything is not simple.
    ///
    /// In such a step only counters move, so what happens in the step after them
    /// is what the exact code does. The bound may be too early, never too late:
    /// each part gives the last cycle before it could act, and the step that
    /// reaches it is run in full.
    pub(crate) fn halt_quiet_steps(&self) -> u32 {
        // The CPU: halted and settled, with nothing that wakes it pending.
        if !self.halted
            || self.stopped
            || self.just_halted
            || self.ime_toggle
            || self.pending_cycles != 0
            || self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F != 0
        {
            return 0;
        }
        self.quiet_steps(false)
    }

    /// The part of `halt_quiet_steps` that does not depend on the CPU: how many
    /// whole steps of 4 CPU cycles can pass from now in which no part other than
    /// the CPU acts or can be seen, as long as the CPU only reads memory that no
    /// part changes (the halted CPU reads nothing; for a loop that waits, see
    /// `wait_quiet_passes`). 0 when anything is not simple.
    ///
    /// `synced`: the CPU reads I/O registers that sync the display first
    /// (`display_sync`). Then the display must not act even at a sync, so a batch
    /// point counts as acting as soon as its cycles are positive.
    #[inline(always)]
    pub(crate) fn quiet_steps(&self, synced: bool) -> u32 {
        self.quiet_steps_inner(synced, false)
    }

    #[inline(always)]
    fn quiet_steps_inner(&self, synced: bool, allow_mode3_active: bool) -> u32 {
        // Check the display first: during non-batchable states or near an event it
        // rejects immediately with no divisions.
        let shift: u32 = if self.cgb_double_speed { 2 } else { 3 };
        let unit: i64 = 1i64 << shift;
        if self.wy_check_scheduled && (!self.wy_triggered || allow_mode3_active) {
            return 0;
        }
        if self.delayed_glitch_hblank_interrupt && (self.current_line as u32) < LINES {
            return 0;
        }
        let display_cycles = self.display_cycles as i64;
        // Sleeping, it acts when display_cycles becomes positive; at a batch
        // point, when it reaches the batch's length, or at a sync (display_run
        // with 0 cycles and force) as soon as it is positive.
        // During active CPU batching in dot-by-dot mode 3 (states 21, 27, 41,
        // 20, 39, 40, 42), the PPU cannot finish mode 3 or fire a STAT IRQ
        // (while WX != 166) for at least `pixels_left - 1` dots, so deferred
        // cycles can be handed to `display_run(total, false)` in one batch.
        let threshold: i64 = match self.display_state {
            5 if !synced => 80 * 2,
            3 if !synced => self.mode3_batching_length as i64 * 2,
            21 | 27 | 41 | 20 | 39 | 40 | 42
                if allow_mode3_active
                    && !self.wx_166_interrupt_glitch
                    && self.io_registers[IO_WX as usize] != 166 =>
            {
                let pos = self.position_in_line;
                let pixels_left: i64 = if pos < 160 {
                    (160 - pos) as i64
                } else if pos >= 248 {
                    160u8.wrapping_sub(pos) as i64
                } else if pos >= 240 {
                    168
                } else {
                    0
                };
                if pixels_left > 1 { (pixels_left - 1) * 2 + 1 } else { 1 }
            }
            _ => 1,
        };
        let mut display_room = threshold - 1 - display_cycles;
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            // display_run's end-of-line check.
            display_room = display_room
                .min((LINE_LENGTH * 2) as i64 - self.cycles_for_line as i64 * 2 - display_cycles);
        }
        if display_room < unit {
            return 0;
        }
        let mut steps = (display_room >> shift) as u32;

        if self.speed_switch_countdown != 0
            || self.speed_switch_halt_countdown != 0
            || self.speed_switch_freeze != 0
        {
            return 0;
        }
        if !self.joypad_is_stable || self.inputs_changed {
            return 0;
        }

        // The timer: settled in its loop, with exactly one tick every 4 cycles
        // (div_cycles in -3..=0 at state 2), so step n ticks the n-th time.
        if self.div_state != 2
            || self.div_cycles <= -4
            || self.div_cycles > 0
            || self.tima_reload_state != TIMA_RUNNING
            || self.apu.pending_envelope_tick
        {
            return 0;
        }
        let div = self.div_counter as u32;
        let ticks_to = |value: u32| (value - div + 3) >> 2;
        // Both edges of the DIV-APU bit are APU events.
        let apu_bit = if self.cgb_double_speed { 0x2000 } else { 0x1000 };
        let mut event_tick = ticks_to(next_multiple(div, apu_bit));
        let tac = self.io_registers[IO_TAC as usize];
        if tac & 4 != 0 {
            // TIMA counts on each falling edge of its bit, and overflows on the
            // (256 - TIMA)-th.
            let period = TAC_TRIGGER_BITS[(tac & 3) as usize] as u32 * 2;
            let overflow = next_multiple(div, period)
                + (0xFF - self.io_registers[IO_TIMA as usize] as u32) * period;
            event_tick = event_tick.min(ticks_to(overflow));
        }
        if self.io_registers[IO_SC as usize] & 0x81 == 0x81 && self.serial_mask != 0 {
            event_tick = event_tick.min(ticks_to(next_multiple(div, self.serial_mask as u32 * 2)));
        }
        steps = steps.min(event_tick - 1);
        if steps == 0 {
            return 0;
        }

        // The infrared port, while it senses.
        if (self.model <= Model::CgbE && self.cgb_mode)
            || self.cartridge_type.mbc_type == MbcType::Huc1
            || self.cartridge_type.mbc_type == MbcType::Huc3
        {
            let is_sensing = (self.io_registers[IO_RP as usize] & 0xC0) == 0xC0
                || (self.cartridge_type.mbc_type == MbcType::Huc1 && self.huc1.ir_mode)
                || (self.cartridge_type.mbc_type == MbcType::Huc3 && self.huc3.mode == 0xE);
            if is_sensing
                && !(self.ir_warmup == IR_WARMUP_MAX
                    && self.ir_decay == 0
                    && !self.infrared_input
                    && !self.cart_ir
                    && (self.io_registers[IO_RP as usize] & 1) == 0)
            {
                return 0;
            }
        }

        // The RTC, up to its next second.
        if (self.cartridge_type.mbc_type == MbcType::Huc3 || self.cartridge_type.has_rtc)
            && !(self.cartridge_type.mbc_type != MbcType::Huc3
                && (self.rtc_real.data[RTC_HIGH] & 0x40) != 0)
        {
            let rtc_second_length = if self.rtc_second_length != 0 {
                self.rtc_second_length
            } else {
                self.get_unmultiplied_clock_rate().wrapping_mul(2)
            };
            let rtc_room = rtc_second_length as i64 - 1 - self.rtc_cycles as i64;
            if rtc_room < unit {
                return 0;
            }
            steps = steps.min((rtc_room >> shift) as u32);
        }

        steps
    }

    /// Runs `steps` halted steps that `halt_quiet_steps` found quiet, as many calls
    /// of `advance_cycles` would, with each part run once for all of them.
    ///
    /// Why the result is the same: in these steps no part acts on another. The
    /// display runs none of its states, so only its counters move, and
    /// `display_run` takes them all at once as it takes them one call at a time.
    /// The timer ticks once a step and only counts, so its ticks are run in their
    /// order, each with the APU's time and the APU run that `advance_cycles` gives
    /// it (the APU reads only STAT and LCDC of the other parts, and they do not
    /// change). Interrupt flags do not change, so neither does what `run` checks
    /// after each step. The rest are sums: of cycles, of saturating countdowns, and
    /// of what each call adds.
    pub(crate) fn advance_halted_quietly(&mut self, steps: u32) {
        let dmg = !self.is_cgb();
        // Calls of advance_cycles a step, and their CPU cycles.
        let calls = if dmg { steps * 2 } else { steps };
        let call_cycles: u16 = if dmg { 2 } else { 4 };
        // A step in 8 MHz units, after advance_cycles' doubling in single speed.
        let unit: u32 = if self.cgb_double_speed { 4 } else { 8 };
        let total = steps * unit;

        // timers_run's ticks, one a step (arm 2 and the loop head: no envelope
        // tick is pending, and TIMA's reload state machine is idle). In them DIV
        // counts up by 4, TIMA counts on each falling edge of its bit without
        // overflowing, and the serial clock only toggles on each falling edge of
        // its bit, as no transfer runs: so they are done at once. The DIV-APU bit
        // does not change. Nothing else reads these until the steps are over.
        let div = self.div_counter as u32;
        let new_div = div + 4 * steps;
        let falling_edges = |bit: u32| {
            let s = bit.trailing_zeros() + 1;
            (new_div >> s) - (div >> s)
        };
        let tac = self.io_registers[IO_TAC as usize];
        if tac & 4 != 0 {
            let edges = falling_edges(TAC_TRIGGER_BITS[(tac & 3) as usize] as u32);
            self.io_registers[IO_TIMA as usize] =
                self.io_registers[IO_TIMA as usize].wrapping_add(edges as u8);
        }
        if self.serial_mask != 0 && falling_edges(self.serial_mask as u32) & 1 != 0 {
            self.serial_master_clock ^= true;
        }
        self.div_counter = new_div as u16;

        // cpu_run's timing_sync at the start of each step.
        if self.interrupt_enable & 0x10 != 0 {
            for _ in 0..steps {
                self.timing_sync();
                self.cycles_since_last_sync = self.cycles_since_last_sync.wrapping_add(unit as u64);
            }
        } else {
            self.cycles_since_last_sync = self.cycles_since_last_sync.wrapping_add(total as u64);
        }

        // With each tick, the time timers_run gives the APU, and the apu_run(false)
        // of advance_cycles. That returns at once until the tick at which its
        // condition holds, found here from its time; between ticks it does
        // nothing, as its cycles are 0 or what they were at the last check.
        let apu_shift = (!self.cgb_double_speed) as u32;
        let apu_cycles = 1u32 << apu_shift;
        let sample_cycles = (self.apu_output.sample_rate << apu_shift) << 1;
        let clock_rate = self.get_clock_rate();
        let mut cached_sample_q: Option<u32> = None;
        let mut ticks = steps;
        while ticks != 0 {
            let mut due = 1;
            if !self.apu_runs_every_call() {
                let so_far = self.apu.apu_cycles as u32 + self.apu_output.cycles_since_render;
                let rem_apu = self.apu_output.max_cycles_per_sample.saturating_sub(so_far);
                due = ((rem_apu + apu_shift) >> apu_shift).max(1);
                if sample_cycles != 0 {
                    let rem = clock_rate.saturating_sub(self.apu_output.sample_cycles);
                    let cap = due.min(ticks);
                    if rem <= cap.saturating_mul(sample_cycles) {
                        let due_s = if rem <= sample_cycles {
                            1
                        } else {
                            let q =
                                *cached_sample_q.get_or_insert_with(|| clock_rate / sample_cycles);
                            let q_prod = q.saturating_mul(sample_cycles);
                            if rem > q_prod {
                                q + 1
                            } else if rem > q_prod - sample_cycles {
                                q
                            } else {
                                rem.div_ceil(sample_cycles)
                            }
                        };
                        due = due.min(due_s).max(1);
                    }
                }
            }
            let run = due <= ticks;
            let n = due.min(ticks);
            self.apu.apu_cycles = self.apu.apu_cycles.wrapping_add((apu_cycles * n) as u16);
            self.apu_output.sample_cycles =
                self.apu_output.sample_cycles.wrapping_add(sample_cycles * n);
            ticks -= n;
            // Each call of advance_cycles sets pcm_mask before apu_run.
            self.apu.pcm_mask = [0xFF, 0xFF];
            if run {
                self.apu_run(false);
                // A call of the DMG's after the tick sets it again: the tick is in
                // the first half of a step when 2 cycles bring div_cycles above 0.
                if ticks == 0 && dmg && self.div_cycles >= -1 {
                    self.apu.pcm_mask = [0xFF, 0xFF];
                }
            }
        }

        self.dma_cycles = call_cycles;
        // camera_run does nothing while halted, nor does dma_run.
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            self.double_speed_alignment = self.double_speed_alignment.wrapping_add(total as u8);
        }
        self.cycles_since_run = self.cycles_since_run.wrapping_add(total);
        self.rumble_on_cycles =
            self.rumble_on_cycles.wrapping_add((self.rumble_strength & 3) as u32 * calls);
        self.rumble_off_cycles =
            self.rumble_off_cycles.wrapping_add(((self.rumble_strength & 3) ^ 3) as u32 * calls);
        if self.data_bus_decay_countdown != 0 {
            if self.data_bus_decay_countdown <= total {
                self.data_bus_decay_countdown = 0;
                self.data_bus = 0xFF;
            } else {
                self.data_bus_decay_countdown -= total;
            }
        }
        // joypad_run does nothing while the joypad is stable.
        self.display_run(total, false);
        // Not sensing, the infrared port's counts only fall to 0.
        self.ir_run(total);
        // No second passes.
        self.rtc_run(total);

        // What `run` does after each step.
        if self.io_registers[IO_IF as usize] & 0x10 == 0
            && (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30
        {
            self.joyp_accessed = true;
        }
    }
}

/// The most calls of `advance_cycles` that a pass of a loop that waits may have.
pub(crate) const WAIT_CALLS_MAX: usize = 24;
/// The most reads of I/O registers that a pass of a loop that waits may have.
pub(crate) const WAIT_IO_READS_MAX: usize = 4;

/// Not in SameBoy: what the CPU has done since it last went back in the program
/// (a pass of a loop), so that a loop that waits can be passed at once
/// (`wait_quiet_passes`). It is not part of the console's state: a reset starts
/// it again, and nothing that is saved depends on it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WaitPass {
    /// The registers (PC is the head of the loop), IME and the data bus when the
    /// pass started.
    registers: [u16; REGISTERS_16_BIT],
    ime: bool,
    data_bus: u8,
    data_bus_decay_countdown: u32,
    /// Whether the pass could be repeated so far: it wrote nothing, read only
    /// ROM, WRAM, HRAM and the I/O registers of `passable_io_read`, took no
    /// interrupt, ran no `ei`, did not halt or stop, ran no HDMA, triggered no OAM
    /// bug, and started with no OAM DMA, pending IME change or halt bug.
    pub(crate) clean: bool,
    /// Whether the pass read an I/O register that syncs the display
    /// (`passable_io_read`): then `io_reads` has the register and the value
    /// that each read gave.
    pub(crate) synced: bool,
    pub(crate) io_reads: [(u8, u8); WAIT_IO_READS_MAX],
    pub(crate) io_reads_len: u8,
    /// The CPU cycles of each call of `advance_cycles` in the pass, in order.
    calls: [u8; WAIT_CALLS_MAX],
    len: u8,
    /// In a test that steps exactly: the passes that `wait_pass_end` found it
    /// could run at once, and the calls of each (`len` of them).
    #[cfg(test)]
    pub(crate) found: (u32, [u8; WAIT_CALLS_MAX], u8),
}

impl WaitPass {
    pub(crate) const NEW: WaitPass = WaitPass {
        registers: [0; REGISTERS_16_BIT],
        ime: false,
        data_bus: 0,
        data_bus_decay_countdown: 0,
        clean: false,
        synced: false,
        io_reads: [(0, 0); WAIT_IO_READS_MAX],
        io_reads_len: 0,
        calls: [0; WAIT_CALLS_MAX],
        len: 0,
        #[cfg(test)]
        found: (0, [0; WAIT_CALLS_MAX], 0),
    };

    /// Notes a call of `advance_cycles` by the CPU.
    #[inline(always)]
    pub(crate) fn record(&mut self, cycles: u8) {
        if self.clean {
            if (self.len as usize) < WAIT_CALLS_MAX {
                self.calls[self.len as usize] = cycles;
                self.len += 1;
            } else {
                self.clean = false;
            }
        }
    }
}

/// Set in a test to make the CPU run every pass of a loop that waits, as SameBoy
/// does, so that the test can compare `advance_waiting_quietly` with it.
#[cfg(test)]
thread_local! {
    pub(crate) static EXACT_WAIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Not in SameBoy: passing a loop that waits.
impl Gb {
    /// Called by `cpu_run` when an instruction has taken the CPU back in the
    /// program (to the same address or before it), which ends a pass of a loop
    /// and starts the next. When the pass ended as it started, the passes that
    /// `wait_quiet_passes` finds are run at once, and the next pass starts from
    /// the same state.
    #[inline(never)]
    pub(crate) fn wait_pass_end(&mut self) {
        if self.wait_pass.clean {
            self.invalidate_or_flush_quiet();
        } else {
            self.sync_data_bus_decay();
        }
        let pass = &self.wait_pass;
        let repeated = pass.clean
            && pass.registers == self.registers
            && pass.ime == self.ime
            && pass.data_bus == self.data_bus
            && pass.data_bus_decay_countdown == self.data_bus_decay_countdown
            && pass.io_reads[..pass.io_reads_len as usize]
                .iter()
                .all(|&(reg, value)| self.io_registers[reg as usize] == value);
        if repeated {
            let passes = self.wait_quiet_passes();
            if passes != 0 {
                let pass = self.wait_pass;
                if self.bus_wait_skipping_allowed() {
                    self.advance_waiting_quietly(passes, &pass.calls[..pass.len as usize]);
                } else {
                    #[cfg(test)]
                    {
                        self.wait_pass.found = (passes, pass.calls, pass.len);
                    }
                }
            }
        }
        let clean = self.dma_current_dest == 0xA1 && !self.ime_toggle && !self.halt_bug;
        let pass = &mut self.wait_pass;
        pass.registers = self.registers;
        pass.ime = self.ime;
        pass.data_bus = self.data_bus;
        pass.data_bus_decay_countdown = self.data_bus_decay_countdown;
        pass.clean = clean;
        pass.synced = false;
        pass.io_reads_len = 0;
        pass.len = 0;
    }

    /// How many more passes of the loop that the CPU has just been around can be
    /// run at once, with the calls of `advance_cycles` that the pass made, when
    /// the pass ended as it started (`wait_pass_end`). 0 when anything is not
    /// simple.
    ///
    /// Why the passes repeat exactly: the pass started and ended with the same
    /// registers, flags, IME and data bus, and wrote nothing (`WaitPass::clean`).
    /// It read ROM, WRAM and HRAM, which only the CPU's writes change (OAM DMA
    /// and HDMA write only OAM and VRAM, and neither runs: OAM DMA was idle at
    /// the start of the pass and only a write starts it, and the CPU ran no
    /// HDMA). Those reads change nothing but the data bus, which the pass leaves
    /// as it found it, and the address bus, which each pass leaves the same. It
    /// may also have read IF, STAT, LY and registers that only the CPU writes,
    /// which sync the display and then give the register's value: each still
    /// has the value that the pass read, and until the bound none changes (no
    /// display state runs, and no interrupt flag is set), nor does a sync do
    /// anything (`quiet_steps` with `synced`: the display's cycles stay at most
    /// 0 and its line does not end). So the next pass reads the same values,
    /// takes the same branches and makes the same calls of `advance_cycles`, as
    /// long as nothing else in the console changes what the CPU sees or does: no
    /// interrupt is taken (none is pending with IME set, the pass ran no `ei`,
    /// and no flag is set before the bound), no HDMA starts (only at an hblank,
    /// which is a display state), the speed does not switch, `timing_sync` is not
    /// called (only with the joypad interrupt enabled, which then rules this
    /// out), and the frame does not end now (`run_frame` stops after this
    /// instruction when a vblank happened in it). `quiet_steps` gives the steps
    /// of 4 CPU cycles in which no part acts, and only whole passes within them
    /// are counted.
    pub(crate) fn wait_quiet_passes(&self) -> u32 {
        // A frame that ends in this step ends where the CPU is now (`run_frame`).
        if self.vblank_just_occured
            || self.halted
            || self.stopped
            || self.ime_toggle
            || self.halt_bug
            || self.hdma_on
            || self.pending_cycles != 0
            || self.dma_current_dest != 0xA1
            || self.interrupt_enable & 0x10 != 0
            || (self.ime && self.interrupt_enable & self.io_registers[IO_IF as usize] & 0x1F != 0)
            // The camera counts the CPU's cycles too.
            || self.cartridge_type.mbc_type == MbcType::Camera
        {
            return 0;
        }
        let pass = &self.wait_pass;
        let calls = &pass.calls[..pass.len as usize];
        if calls.is_empty() || calls.iter().any(|&cycles| cycles % 4 != 0) {
            return 0;
        }
        let pass_steps: u32 = calls.iter().map(|&cycles| cycles as u32 / 4).sum();
        self.quiet_steps(pass.synced) / pass_steps
    }

    /// Runs `passes` passes of a loop that waits, each with the calls of
    /// `advance_cycles` in `calls` (CPU cycles, each a multiple of 4), that
    /// `wait_quiet_passes` found quiet, with each part run once for all of them.
    /// The CPU is left as it is: each pass would end where it started.
    ///
    /// Why the result is the same: it is `advance_halted_quietly`'s, with the
    /// CPU's calls. In these steps no part acts on another, so only counters move.
    /// A call of 4n cycles ticks the timer n times (one tick every 4 cycles), and
    /// the APU is run as each call runs it, where a call ends, found from its time.
    /// The data bus is left as it is: each pass leaves it as it found it.
    pub(crate) fn advance_waiting_quietly(&mut self, passes: u32, calls: &[u8]) {
        // The timer's ticks at the end of each call of a pass, from its start.
        let mut ends = [0u32; WAIT_CALLS_MAX];
        let mut pass_steps = 0;
        for (end, &cycles) in ends.iter_mut().zip(calls) {
            pass_steps += cycles as u32 / 4;
            *end = pass_steps;
        }
        let ends = &ends[..calls.len()];
        // Steps of 4 CPU cycles: one timer tick each.
        let steps = passes * pass_steps;
        // A step in 8 MHz units, after advance_cycles' doubling in single speed.
        let unit: u32 = if self.cgb_double_speed { 4 } else { 8 };
        let total = steps * unit;

        // timers_run's ticks, one a step, as in advance_halted_quietly.
        let div = self.div_counter as u32;
        let new_div = div + 4 * steps;
        let falling_edges = |bit: u32| {
            let s = bit.trailing_zeros() + 1;
            (new_div >> s) - (div >> s)
        };
        let tac = self.io_registers[IO_TAC as usize];
        if tac & 4 != 0 {
            let edges = falling_edges(TAC_TRIGGER_BITS[(tac & 3) as usize] as u32);
            self.io_registers[IO_TIMA as usize] =
                self.io_registers[IO_TIMA as usize].wrapping_add(edges as u8);
        }
        if self.serial_mask != 0 && falling_edges(self.serial_mask as u32) & 1 != 0 {
            self.serial_master_clock ^= true;
        }
        self.div_counter = new_div as u16;

        // The joypad interrupt is disabled, so cpu_run calls no timing_sync.
        self.cycles_since_last_sync = self.cycles_since_last_sync.wrapping_add(total as u64);

        // With each tick, the time timers_run gives the APU; and at the end of
        // each call, the apu_run(false) of advance_cycles. That returns at once
        // until the first call that ends at or after the tick at which its
        // condition holds, found as in advance_halted_quietly.
        let apu_shift = (!self.cgb_double_speed) as u32;
        let apu_cycles = 1u32 << apu_shift;
        let sample_cycles = (self.apu_output.sample_rate << apu_shift) << 1;
        let clock_rate = self.get_clock_rate();
        let mut cached_sample_q: Option<u32> = None;
        let mut pass_base = 0u32;
        let mut done = 0;
        while done != steps {
            let mut due = 1;
            let left = steps - done;
            if !self.apu_runs_every_call() {
                let so_far = self.apu.apu_cycles as u32 + self.apu_output.cycles_since_render;
                let rem_apu = self.apu_output.max_cycles_per_sample.saturating_sub(so_far);
                due = ((rem_apu + apu_shift) >> apu_shift).max(1);
                if sample_cycles != 0 {
                    let rem = clock_rate.saturating_sub(self.apu_output.sample_cycles);
                    let cap = due.min(left);
                    if rem <= cap.saturating_mul(sample_cycles) {
                        let due_s = if rem <= sample_cycles {
                            1
                        } else {
                            let q =
                                *cached_sample_q.get_or_insert_with(|| clock_rate / sample_cycles);
                            let q_prod = q.saturating_mul(sample_cycles);
                            if rem > q_prod {
                                q + 1
                            } else if rem > q_prod - sample_cycles {
                                q
                            } else {
                                rem.div_ceil(sample_cycles)
                            }
                        };
                        due = due.min(due_s).max(1);
                    }
                }
            }
            let run = due <= left;
            let to = if run {
                let tick = done + due;
                let rel = tick - pass_base;
                let into = if rel <= pass_steps {
                    rel
                } else if rel <= pass_steps.saturating_mul(2) {
                    pass_base += pass_steps;
                    rel - pass_steps
                } else {
                    let extra = (rel - 1) / pass_steps;
                    pass_base += extra * pass_steps;
                    tick - pass_base
                };
                pass_base + ends.iter().copied().find(|&end| end >= into).unwrap_or(pass_steps)
            } else {
                steps
            };
            let n = to - done;
            self.apu.apu_cycles = self.apu.apu_cycles.wrapping_add((apu_cycles * n) as u16);
            self.apu_output.sample_cycles =
                self.apu_output.sample_cycles.wrapping_add(sample_cycles * n);
            done = to;
            // Each call of advance_cycles sets pcm_mask before apu_run.
            self.apu.pcm_mask = [0xFF, 0xFF];
            if run {
                self.apu_run(false);
            }
        }

        self.dma_cycles = calls[calls.len() - 1] as u16;
        // camera_run does nothing without a camera, nor dma_run while no OAM DMA
        // runs.
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            self.double_speed_alignment = self.double_speed_alignment.wrapping_add(total as u8);
        }
        self.cycles_since_run = self.cycles_since_run.wrapping_add(total);
        let all_calls = passes * calls.len() as u32;
        self.rumble_on_cycles =
            self.rumble_on_cycles.wrapping_add((self.rumble_strength & 3) as u32 * all_calls);
        self.rumble_off_cycles = self
            .rumble_off_cycles
            .wrapping_add(((self.rumble_strength & 3) ^ 3) as u32 * all_calls);
        // joypad_run does nothing while the joypad is stable.
        self.display_run(total, false);
        // Not sensing, the infrared port's counts only fall to 0.
        self.ir_run(total);
        // No second passes.
        self.rtc_run(total);

        // What `run` does after each instruction.
        if self.io_registers[IO_IF as usize] & 0x10 == 0
            && (self.io_registers[IO_JOYP as usize] & 0x30) != 0x30
        {
            self.joyp_accessed = true;
        }
    }
}

/// Not in SameBoy: state for deferring consecutive 4n-cycle M-cycles while the
/// CPU executes pure ROM/WRAM/HRAM instructions inside a quiet stretch
/// (`quiet_steps(false)` capped before the next APU run). Not part of saved
/// state; always flushed before any peripheral access or at frame boundaries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveBatch {
    /// True while inside `run_frame`, where active M-cycle batching is enabled.
    pub(crate) enabled: bool,
    /// Remaining 4-cycle steps that may be deferred without any peripheral
    /// firing an event, APU run, or interrupt.
    pub(crate) quiet_budget: u32,
    /// Number of 4-cycle steps currently deferred and not yet applied to
    /// peripherals.
    pub(crate) deferred_steps: u32,
    /// Number of `advance_cycles` calls deferred (used for `rumble_on/off_cycles`).
    pub(crate) deferred_calls: u32,
    /// `deferred_steps` value at the most recent `Bus::Main` access that reset
    /// `data_bus_decay_countdown`.
    pub(crate) data_bus_decay_step: u32,
    /// The `cycles` argument of the most recent deferred `advance_cycles` call
    /// (for `dma_cycles`).
    pub(crate) last_dma_cycles: u8,
    /// Instructions to wait before trying to refill `quiet_budget` again after
    /// a slow-path memory access or failed refill, avoiding refill thrashing in
    /// I/O-polling loops.
    pub(crate) cooldown: u8,
}

impl ActiveBatch {
    pub(crate) const NEW: ActiveBatch = ActiveBatch {
        enabled: false,
        quiet_budget: 0,
        deferred_steps: 0,
        deferred_calls: 0,
        data_bus_decay_step: 0,
        last_dma_cycles: 4,
        cooldown: 0,
    };
}

/// Set in a test to disable active M-cycle batching and step one M-cycle at a time.
#[cfg(test)]
thread_local! {
    pub(crate) static EXACT_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Not in SameBoy: batching consecutive 4n-cycle M-cycles during active CPU
// execution across quiet stretches.
impl Gb {
    /// Applies any pending open-bus decay from deferred steps without flushing
    /// the rest of the hardware.
    #[inline(always)]
    pub(crate) fn sync_data_bus_decay(&mut self) {
        let decay_steps = self.active_batch.deferred_steps - self.active_batch.data_bus_decay_step;
        if decay_steps != 0 {
            self.active_batch.data_bus_decay_step = self.active_batch.deferred_steps;
            if self.data_bus_decay_countdown != 0 {
                let unit: u32 = if self.cgb_double_speed { 4 } else { 8 };
                let decay = decay_steps * unit;
                if self.data_bus_decay_countdown <= decay {
                    self.data_bus_decay_countdown = 0;
                    self.data_bus = 0xFF;
                } else {
                    self.data_bus_decay_countdown -= decay;
                }
            }
        }
    }

    /// Recomputes `active_batch.quiet_budget` when currently 0 and safe to batch.
    #[inline(never)]
    pub(crate) fn refill_active_quiet_budget(&mut self) {
        if !self.active_batch.enabled || self.active_batch.deferred_steps != 0 {
            return;
        }
        #[cfg(test)]
        if EXACT_ACTIVE.get() {
            return;
        }
        if self.vblank_just_occured
            || self.stopped
            || self.halted
            || self.hdma_on
            || self.dma_current_dest != 0xA1
            || self.cartridge_type.mbc_type == MbcType::Camera
            || !self.boot_rom_finished
            || self.returned_open_bus
            || self.apu_runs_every_call()
        {
            return;
        }
        let mut quiet = self.quiet_steps_inner(false, true);
        if quiet < 2 {
            return;
        }
        // When the joypad interrupt is enabled with IME set, `cpu_run` calls
        // `timing_sync()`, which is a no-op until `cycles_since_last_sync`
        // reaches `LCDC_PERIOD / 3`. Cap strictly below that threshold so
        // `timing_sync()` cannot fire mid-batch.
        if (self.interrupt_enable & 0x10) != 0 {
            let unit_shift: u32 = if self.cgb_double_speed { 2 } else { 3 };
            let sync_room = ((LCDC_PERIOD / 3) as u64).saturating_sub(self.cycles_since_last_sync);
            if sync_room <= (1u64 << unit_shift) {
                return;
            }
            let sync_steps = ((sync_room - 1) >> unit_shift).min(u32::MAX as u64) as u32;
            quiet = quiet.min(sync_steps);
            if quiet < 2 {
                return;
            }
        }
        let shift = (!self.cgb_double_speed) as u32;
        let so_far = self.apu.apu_cycles as u32 + self.apu_output.cycles_since_render;
        let rem_render = self.apu_output.max_cycles_per_sample.saturating_sub(so_far);
        let mut apu_due = (rem_render + ((1u32 << shift) - 1)) >> shift;
        let sample_cycles = (self.apu_output.sample_rate << shift) << 1;
        if sample_cycles != 0 && apu_due > 2 {
            let rem_sample = self.get_clock_rate().saturating_sub(self.apu_output.sample_cycles);
            // Avoid division when the quiet bound already fits before the next sample.
            if (quiet as u64) * (sample_cycles as u64) >= rem_sample as u64 {
                apu_due = apu_due.min(rem_sample.div_ceil(sample_cycles));
            }
        }
        if apu_due <= 2 {
            return;
        }
        let steps = quiet.min(apu_due - 1);
        if steps >= 2 {
            self.active_batch.quiet_budget = steps;
        }
    }

    /// Invalidates any remaining quiet budget and flushes any deferred M-cycles
    /// to hardware. Must be called before any peripheral/slow-memory access or
    /// state transition.
    #[inline(always)]
    pub(crate) fn invalidate_or_flush_quiet(&mut self) {
        self.active_batch.quiet_budget = 0;
        if self.active_batch.deferred_steps != 0 {
            self.flush_deferred_steps();
        }
    }

    /// Like `invalidate_or_flush_quiet`, for slow-path memory accesses: if this
    /// aborts a freshly refilled quiet stretch after fewer than 2 deferred
    /// steps (or hits during an active cooldown), arm a short refill cooldown
    /// so tight I/O-polling loops do not thrash `refill_active_quiet_budget`.
    #[inline(always)]
    pub(crate) fn invalidate_or_flush_quiet_slow_mem(&mut self) {
        if (self.active_batch.quiet_budget != 0 && self.active_batch.deferred_steps < 2)
            || self.active_batch.cooldown != 0
        {
            self.active_batch.cooldown = 6;
        }
        self.active_batch.quiet_budget = 0;
        if self.active_batch.deferred_steps != 0 {
            self.flush_deferred_steps();
        }
    }

    /// Applies `active_batch.deferred_steps` 4-cycle steps to every peripheral
    /// at once, matching the deferred `advance_cycles(4n)` calls.
    #[cold]
    #[inline(never)]
    pub(crate) fn flush_deferred_steps(&mut self) {
        let steps = self.active_batch.deferred_steps;
        if steps == 0 {
            return;
        }
        self.sync_data_bus_decay();
        let calls = self.active_batch.deferred_calls;
        let last_dma_cycles = self.active_batch.last_dma_cycles;
        self.active_batch.deferred_steps = 0;
        self.active_batch.deferred_calls = 0;
        self.active_batch.data_bus_decay_step = 0;
        self.active_batch.quiet_budget = 0;

        let unit: u32 = if self.cgb_double_speed { 4 } else { 8 };
        let total = steps * unit;

        // Timer ticks, one per 4-cycle step (no TIMA overflow, no DIV-APU event,
        // no active serial transfer bit). `bit` is always a power of two.
        let div = self.div_counter as u32;
        let new_div = div + 4 * steps;
        let falling_edges = |bit: u32| {
            let s = bit.trailing_zeros() + 1;
            (new_div >> s) - (div >> s)
        };
        let tac = self.io_registers[IO_TAC as usize];
        if tac & 4 != 0 {
            let edges = falling_edges(TAC_TRIGGER_BITS[(tac & 3) as usize] as u32);
            self.io_registers[IO_TIMA as usize] =
                self.io_registers[IO_TIMA as usize].wrapping_add(edges as u8);
        }
        if self.serial_mask != 0 && falling_edges(self.serial_mask as u32) & 1 != 0 {
            self.serial_master_clock ^= true;
        }
        self.div_counter = new_div as u16;

        // APU time: quiet_budget was capped below apu_due, so apu_run never fires.
        let shift = (!self.cgb_double_speed) as u32;
        self.apu.apu_cycles = self.apu.apu_cycles.wrapping_add((steps << shift) as u16);
        self.apu_output.sample_cycles = self
            .apu_output
            .sample_cycles
            .wrapping_add(((self.apu_output.sample_rate << shift) << 1) * steps);
        self.apu.pcm_mask = [0xFF, 0xFF];

        self.dma_cycles = last_dma_cycles as u16;
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            self.double_speed_alignment = self.double_speed_alignment.wrapping_add(total as u8);
        }
        self.cycles_since_last_sync = self.cycles_since_last_sync.wrapping_add(total as u64);
        self.cycles_since_run = self.cycles_since_run.wrapping_add(total);
        self.rumble_on_cycles =
            self.rumble_on_cycles.wrapping_add((self.rumble_strength & 3) as u32 * calls);
        self.rumble_off_cycles =
            self.rumble_off_cycles.wrapping_add(((self.rumble_strength & 3) ^ 3) as u32 * calls);
        self.display_run(total, false);
        self.ir_run(total);
        self.rtc_run(total);
    }
}

/// Set in a test to make `cpu_run` step one halted step at a time, as SameBoy
/// does, so that the test can compare `advance_halted_quietly` with it.
#[cfg(test)]
thread_local! {
    pub(crate) static EXACT_HALT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
mod halt_tests {
    use super::*;
    use crate::model::Model;

    /// What a program sets up before it halts or waits in a loop.
    pub(super) struct Setup {
        pub(super) model: Model,
        pub(super) cartridge: u8,
        pub(super) double_speed: bool,
        pub(super) tac: u8,
        pub(super) tma: u8,
        pub(super) stat: u8,
        pub(super) lyc: u8,
        pub(super) sc: u8,
        pub(super) ie: u8,
        pub(super) ime: bool,
        pub(super) sound: bool,
        /// Move the timer's ticks 2 cycles earlier after the boot program, so that
        /// on the DMG they fall in the first half of a halted step.
        pub(super) early_ticks: bool,
    }

    /// `ld a, value; ldh [register], a`.
    pub(super) fn write(code: &mut Vec<u8>, register: u8, value: u8) {
        code.extend_from_slice(&[0x3E, value, 0xE0, register]);
    }

    /// A 32 KiB ROM with the header of `setup`, and at $150 a program that sets
    /// the registers of `setup` and then goes on with what `code` adds.
    pub(super) fn rom_with(setup: &Setup, code: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp $150
        rom[0x143] = if setup.model >= Model::Cgb0 { 0x80 } else { 0 };
        rom[0x147] = setup.cartridge;
        rom[0x149] = 2;
        let mut program: Vec<u8> = vec![0xF3, 0x31, 0xFE, 0xFF]; // di; ld sp, $FFFE
        setup_code(setup, &mut program);
        code(&mut program);
        rom[0x150..0x150 + program.len()].copy_from_slice(&program);
        rom
    }

    /// Sets the registers of `setup`, and IME last.
    fn setup_code(setup: &Setup, code: &mut Vec<u8>) {
        if setup.double_speed {
            write(code, 0x4D, 1);
            code.extend_from_slice(&[0x10, 0x00]); // stop
        }
        if setup.sound {
            for (register, value) in [
                (0x26, 0x80),
                (0x24, 0x77),
                (0x25, 0xFF),
                (0x10, 0x17),
                (0x11, 0x80),
                (0x12, 0xF3),
                (0x13, 0x00),
                (0x14, 0x87),
                (0x16, 0x40),
                (0x17, 0x81),
                (0x19, 0x86),
                (0x21, 0xA1),
                (0x22, 0x31),
                (0x23, 0xC0),
            ] {
                write(code, register, value);
            }
        }
        for (register, value) in [
            (0x06, setup.tma),
            (0x07, setup.tac),
            (0x41, setup.stat),
            (0x45, setup.lyc),
            (0x02, setup.sc),
            (0xFF, setup.ie),
            (0x0F, 0),
        ] {
            write(code, register, value);
        }
        if setup.ime {
            code.push(0xFB); // ei
        }
    }

    /// A 32 KiB ROM: interrupt handlers that return, and at $150 a program that sets
    /// the registers of `setup`, then halts, clears IF and starts a serial transfer
    /// again, in a loop.
    fn rom(setup: &Setup) -> Vec<u8> {
        let mut rom = rom_with(setup, |code| {
            let top = code.len();
            code.push(0x76); // halt
            code.extend_from_slice(&[0xAF, 0xE0, 0x0F]); // xor a; ldh [IF], a
            write(code, 0x02, setup.sc);
            let back = top as i32 - (code.len() as i32 + 2);
            code.extend_from_slice(&[0x18, back as i8 as u8]); // jr top
        });
        for vector in [0x40, 0x48, 0x50, 0x58, 0x60] {
            rom[vector] = 0xD9; // reti
        }
        rom
    }

    fn console(setup: &Setup) -> Gb {
        console_with(setup, &rom(setup))
    }

    /// A console with `rom`, booted for `setup`'s model, with sound.
    pub(super) fn console_with(setup: &Setup, rom: &[u8]) -> Gb {
        let mut gb = Gb::init(setup.model);
        gb.load_boot_rom_from_buffer(crate::boot::for_model(if setup.model >= Model::Cgb0 {
            crate::Model::CgbE
        } else {
            crate::Model::DmgB
        }));
        gb.random_seed(0);
        gb.load_rom_from_buffer(rom);
        gb.reset();
        gb.set_sample_rate(48_000);
        gb
    }

    /// What a quiet step must leave as it was.
    pub(super) fn seen(gb: &Gb) -> String {
        format!(
            "{:?}",
            (
                (gb.halted, gb.vblank_just_occured, gb.io_registers[IO_IF as usize]),
                (
                    gb.display_state,
                    gb.io_registers[IO_STAT as usize],
                    gb.io_registers[IO_LY as usize]
                ),
                (gb.tima_reload_state, gb.apu.div_divider, gb.io_registers[IO_SC as usize]),
                (gb.last_rtc_second, gb.speed_switch_countdown, gb.cgb_double_speed),
            )
        )
    }

    pub(super) fn state(gb: &Gb) -> String {
        let mut text = String::new();
        gb.write_saved_fields(&mut text);
        text.push_str(&format!(
            "{:?} {} {} {} {} {}",
            gb.apu_output.samples,
            gb.cycles_since_last_sync,
            gb.rumble_on_cycles,
            gb.rumble_off_cycles,
            gb.effective_ir_input,
            gb.data_bus
        ));
        text
    }

    /// Runs `frames` frames one halted step at a time. At each halted step, the
    /// steps that `halt_quiet_steps` finds are stepped exactly: in each nothing may
    /// change that it says cannot, and after them the console must be what
    /// `advance_halted_quietly` leaves. Returns how many steps were checked.
    fn check(setup: &Setup, frames: u32) -> u32 {
        EXACT_HALT.set(true);
        let mut gb = console(setup);
        while !gb.boot_rom_finished || gb.pc() < 0x150 {
            gb.run();
        }
        if setup.early_ticks {
            gb.div_cycles += 2;
        }
        if setup.cartridge == 0x10 {
            // Let a second of the clock pass during the test.
            gb.rtc_cycles = gb.get_unmultiplied_clock_rate() * 2 - 50_000;
        }
        let mut checked = 0;
        let mut frame = 0;
        while frame < frames {
            let steps = gb.halt_quiet_steps();
            if steps != 0 {
                let mut quick = gb.clone();
                quick.advance_halted_quietly(steps);
                let before = seen(&gb);
                for _ in 0..steps {
                    gb.run();
                    assert_eq!(seen(&gb), before);
                }
                let (quick, exact) = (state(&quick), state(&gb));
                if let Some((field, (a, b))) =
                    quick.split(';').zip(exact.split(';')).enumerate().find(|(_, (a, b))| a != b)
                {
                    let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
                    let from = a[..at].rfind(", ").unwrap_or(0);
                    panic!(
                        "after {steps} quiet steps, field {field} is {:.80}, not {:.80}",
                        &a[from..],
                        &b[from..]
                    );
                }
                checked += steps;
            }
            gb.run();
            if gb.vblank_just_occured {
                frame += 1;
                gb.apu_output.samples.clear();
            }
        }
        checked
    }

    #[test]
    fn dmg_with_the_timer_lyc_serial_and_a_clock() {
        let setup = Setup {
            model: Model::DmgB,
            cartridge: 0x10,
            double_speed: false,
            tac: 5,
            tma: 0x80,
            stat: 0x40,
            lyc: 0x40,
            sc: 0x81,
            ie: 0x1F,
            ime: true,
            sound: true,
            early_ticks: true,
        };
        assert!(check(&setup, 2) > 2_000);
    }

    #[test]
    fn dmg_waiting_for_vblank() {
        let setup = Setup {
            model: Model::DmgB,
            cartridge: 0x10,
            double_speed: false,
            tac: 0,
            tma: 0,
            stat: 0,
            lyc: 0,
            sc: 0,
            ie: 1,
            ime: false,
            sound: true,
            early_ticks: false,
        };
        assert!(check(&setup, 2) > 20_000);
    }

    #[test]
    fn cgb_with_hblank_interrupts_and_the_timer() {
        let setup = Setup {
            model: Model::CgbE,
            cartridge: 0x10,
            double_speed: false,
            tac: 4,
            tma: 0xF0,
            stat: 0x08,
            lyc: 0,
            sc: 0x81,
            ie: 0x0F,
            ime: false,
            sound: true,
            early_ticks: false,
        };
        assert!(check(&setup, 2) > 2_000);
    }

    #[test]
    fn cgb_in_double_speed() {
        let setup = Setup {
            model: Model::CgbE,
            cartridge: 0,
            double_speed: true,
            tac: 6,
            tma: 0,
            stat: 0x20,
            lyc: 0,
            sc: 0x81,
            ie: 0x0D,
            ime: true,
            sound: true,
            early_ticks: false,
        };
        assert!(check(&setup, 2) > 2_000);
    }

    #[test]
    fn cgb_in_double_speed_with_the_fast_serial_clock() {
        let setup = Setup {
            model: Model::CgbE,
            cartridge: 0,
            double_speed: true,
            tac: 6,
            tma: 0,
            stat: 0x20,
            lyc: 0,
            sc: 0x83,
            ie: 0x0D,
            ime: true,
            sound: true,
            early_ticks: false,
        };
        assert!(check(&setup, 2) > 1_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mbc::{CART_DEFS, TPP1_CART};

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

    /// A console as `memset` leaves it, with TAC, TIMA and TMA set.
    fn with_timer(tac: u8, tima: u8, tma: u8) -> Gb {
        let mut gb = Gb::zeroed();
        gb.io_registers[IO_TAC as usize] = tac;
        gb.io_registers[IO_TIMA as usize] = tima;
        gb.io_registers[IO_TMA as usize] = tma;
        gb
    }

    #[test]
    fn tima_increases_when_the_selected_div_bit_falls() {
        // TAC 5: enabled, DIV bit 3 (262144 Hz).
        let mut gb = with_timer(5, 0x10, 0);
        gb.set_internal_div_counter(8);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x10);
        gb.set_internal_div_counter(16);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x11);
    }

    #[test]
    fn a_disabled_timer_does_not_increase_tima() {
        let mut gb = with_timer(1, 0x10, 0);
        gb.set_internal_div_counter(8);
        gb.set_internal_div_counter(16);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x10);
    }

    #[test]
    fn tima_overflow_reloads_tma_and_interrupts_at_the_next_step() {
        let mut gb = with_timer(5, 0xFF, 0x42);
        gb.set_internal_div_counter(8);
        gb.set_internal_div_counter(16);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x42);
        assert_eq!(gb.tima_reload_state, TIMA_RELOADING);
        assert_eq!(gb.io_registers[IO_IF as usize] & 4, 0);
        gb.advance_tima_state_machine();
        assert_eq!(gb.tima_reload_state, TIMA_RELOADED);
        assert_eq!(gb.io_registers[IO_IF as usize] & 4, 4);
        gb.advance_tima_state_machine();
        assert_eq!(gb.tima_reload_state, TIMA_RUNNING);
    }

    #[test]
    fn div_counts_4_every_4_cycles_after_3_cycles_from_reset() {
        let mut gb = Gb::zeroed();
        gb.timers_run(3);
        assert_eq!((gb.div_counter, gb.div_state), (0, 1));
        gb.timers_run(4);
        assert_eq!((gb.div_counter, gb.div_state), (4, 2));
        gb.timers_run(2);
        assert_eq!(gb.div_counter, 8);
        gb.timers_run(2);
        assert_eq!(gb.div_counter, 8);
        gb.timers_run(8);
        assert_eq!(gb.div_counter, 16);
        // The APU's 2 MHz clock ticks twice per step in single speed.
        assert_eq!(gb.apu.apu_cycles, 8);
    }

    #[test]
    fn a_stopped_console_does_not_count_div() {
        let mut gb = Gb::zeroed();
        gb.stopped = true;
        gb.timers_run(16);
        assert_eq!(gb.div_counter, 0);
    }

    #[test]
    fn turning_the_timer_off_while_its_bit_is_set_increases_tima() {
        let mut gb = with_timer(5, 0x10, 0);
        gb.div_counter = 8;
        gb.emulate_timer_glitch(5, 1);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x11);
    }

    #[test]
    fn switching_to_a_clock_whose_bit_is_also_set_does_not_increase_tima() {
        let mut gb = with_timer(5, 0x10, 0);
        gb.div_counter = 8 | 32;
        gb.emulate_timer_glitch(5, 6);
        assert_eq!(gb.io_registers[IO_TIMA as usize], 0x10);
    }

    #[test]
    fn the_internal_serial_clock_shifts_in_ones_and_interrupts_after_8_bits() {
        let mut gb = Gb::zeroed();
        gb.io_registers[IO_SC as usize] = 0x81;
        gb.io_registers[IO_SB as usize] = 0x00;
        for _ in 0..15 {
            gb.serial_master_edge();
        }
        assert_eq!(gb.io_registers[IO_IF as usize] & 8, 0);
        gb.serial_master_edge();
        assert_eq!(gb.io_registers[IO_SB as usize], 0xFF);
        assert_eq!(gb.io_registers[IO_SC as usize], 0x01);
        assert_eq!(gb.io_registers[IO_IF as usize] & 8, 8);
    }

    #[test]
    fn the_mbc3_clock_carries_into_the_ninth_day_bit_and_overflows() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = CART_DEFS[0x10];
        gb.rtc_real.data = [59, 59, 23, 255, 1];
        gb.last_rtc_second = RTC_EPOCH;
        gb.rtc_set_time(RTC_EPOCH + 1);
        assert_eq!(gb.rtc_real.data, [0, 0, 0, 0, 0x80]);
        assert_eq!(gb.last_rtc_second, RTC_EPOCH + 1);
    }

    #[test]
    fn a_halted_mbc3_clock_does_not_advance() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = CART_DEFS[0x10];
        gb.rtc_real.data = [5, 0, 0, 0, 0x40];
        gb.last_rtc_second = RTC_EPOCH;
        gb.rtc_set_time(RTC_EPOCH + 100);
        assert_eq!(gb.rtc_real.data[RTC_SECONDS], 5);
        assert_eq!(gb.last_rtc_second, RTC_EPOCH);
    }

    #[test]
    fn whole_days_are_added_before_the_seconds() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = CART_DEFS[0x10];
        gb.last_rtc_second = RTC_EPOCH;
        gb.rtc_set_time(RTC_EPOCH + 3 * 86400 + 61);
        assert_eq!(gb.rtc_real.data, [1, 1, 0, 3, 0]);
    }

    #[test]
    fn a_tpp1_week_rolls_over_after_its_seventh_day() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = TPP1_CART;
        gb.tpp1_mr4 = 4;
        gb.rtc_real.set_tpp1_weekday(6);
        gb.rtc_real.data[RTC_DAYS] = 255;
        gb.last_rtc_second = RTC_EPOCH;
        gb.rtc_set_time(RTC_EPOCH + 86401);
        assert_eq!(gb.rtc_real.tpp1_weekday(), 0);
        assert_eq!(gb.rtc_real.data[RTC_DAYS], 0);
        assert_eq!(gb.tpp1_mr4 & 8, 8);
        assert_eq!(gb.rtc_real.data[RTC_SECONDS], 1);
    }

    #[test]
    fn the_huc3_clock_counts_whole_minutes() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = CART_DEFS[0xFE];
        gb.huc3.minutes = 60 * 24 - 1;
        gb.last_rtc_second = RTC_EPOCH;
        gb.rtc_set_time(RTC_EPOCH + 59);
        assert_eq!(gb.huc3.minutes, 60 * 24 - 1);
        gb.rtc_set_time(RTC_EPOCH + 60);
        assert_eq!((gb.huc3.minutes, gb.huc3.days), (0, 1));
    }

    #[test]
    fn the_accurate_rtc_ticks_once_per_second_of_emulated_time() {
        let mut gb = Gb::zeroed();
        gb.cartridge_type = CART_DEFS[0x10];
        gb.unmultiplied_clock_rate = CPU_FREQUENCY;
        gb.last_rtc_second = RTC_EPOCH;
        // A second is CPU_FREQUENCY * 2 cycles of 8 MHz.
        gb.rtc_cycles = CPU_FREQUENCY * 2 - 10;
        gb.rtc_run(9);
        assert_eq!(gb.rtc_real.data[RTC_SECONDS], 0);
        gb.rtc_run(1);
        assert_eq!(gb.rtc_real.data[RTC_SECONDS], 1);
        assert_eq!((gb.rtc_cycles, gb.last_rtc_second), (0, RTC_EPOCH + 1));
    }

    #[test]
    fn a_doubled_rtc_multiplier_makes_a_second_twice_as_long() {
        let mut gb = Gb::zeroed();
        gb.unmultiplied_clock_rate = CPU_FREQUENCY;
        gb.set_rtc_multiplier(2.0);
        assert_eq!(gb.rtc_second_length, CPU_FREQUENCY * 4);
        gb.set_rtc_multiplier(1.0);
        assert_eq!(gb.rtc_second_length, 0);
    }
}

#[cfg(test)]
mod wait_tests {
    use super::halt_tests::{Setup, console_with, rom_with, seen, state, write};
    use super::*;
    use crate::model::Model;

    /// The loops that wait, as games write them.
    #[derive(Clone, Copy)]
    enum Wait {
        /// `ldh a, [$80]; and a; jr z`: a flag in HRAM that the interrupt handlers
        /// set.
        Hram,
        /// `ld a, [$C000]; and a; jp z`: the same in WRAM, with a jump that makes a
        /// call of 8 cycles.
        Wram,
        /// `bit 0, [hl]; jr z` with HL at $FF80.
        BitHl,
        /// `ldh a, [LY]; cp $90; jr nz`, then the same with `jr z`: until vblank
        /// starts, and then until it ends.
        Ly,
        /// `ldh a, [STAT]; and 3; jr nz`, then with `jr z`: into hblank and out.
        Stat,
        /// `ldh a, [IF]; and $1F; jr z`, then clearing IF: with IME off.
        If,
    }

    /// A ROM whose interrupt handlers set the flag at `$FF80` and `$C000` and
    /// return, and whose program sets up `setup` and then waits in `wait`, and
    /// clears the flag, IF and starts a serial transfer again after each wait.
    fn rom(setup: &Setup, wait: Wait) -> Vec<u8> {
        let mut rom = rom_with(setup, |code| {
            code.extend_from_slice(&[0x21, 0x80, 0xFF]); // ld hl, $FF80
            let top = 0x150 + code.len() as u16;
            let jr_back = |code: &mut Vec<u8>, opcode: u8, to: u16| {
                let back = to as i32 - (0x150 + code.len() as i32 + 2);
                code.extend_from_slice(&[opcode, back as i8 as u8]);
            };
            match wait {
                Wait::Hram => {
                    code.extend_from_slice(&[0xF0, 0x80, 0xA7]); // ldh a, [$80]; and a
                    jr_back(code, 0x28, top); // jr z
                }
                Wait::Wram => {
                    code.extend_from_slice(&[0xFA, 0x00, 0xC0, 0xA7]); // ld a, [$C000]; and a
                    code.extend_from_slice(&[0xCA, top as u8, (top >> 8) as u8]); // jp z
                }
                Wait::BitHl => {
                    code.extend_from_slice(&[0xCB, 0x46]); // bit 0, [hl]
                    jr_back(code, 0x28, top); // jr z
                }
                Wait::Ly | Wait::Stat => {
                    let (register, and, compare) =
                        if let Wait::Ly = wait { (0x44, 0xFF, 0x90) } else { (0x41, 3, 0) };
                    code.extend_from_slice(&[0xF0, register, 0xE6, and, 0xFE, compare]);
                    jr_back(code, 0x20, top); // jr nz
                    let second = 0x150 + code.len() as u16;
                    code.extend_from_slice(&[0xF0, register, 0xE6, and, 0xFE, compare]);
                    jr_back(code, 0x28, second); // jr z
                }
                Wait::If => {
                    code.extend_from_slice(&[0xF0, 0x0F, 0xE6, 0x1F]); // ldh a, [IF]; and $1F
                    jr_back(code, 0x28, top); // jr z
                }
            }
            code.extend_from_slice(&[0xAF, 0xE0, 0x80, 0xEA, 0x00, 0xC0]); // xor a; ldh [$80], a; ld [$C000], a
            code.extend_from_slice(&[0xE0, 0x0F]); // ldh [IF], a
            write(code, 0x02, setup.sc);
            code.extend_from_slice(&[0xC3, top as u8, (top >> 8) as u8]); // jp top
        });
        for vector in [0x40, 0x48, 0x50, 0x58, 0x60] {
            // push af; ld a, 1; ldh [$80], a; ld [$C000], a; pop af; reti: 10 bytes,
            // so the handler starts at the vector and jumps to the rest.
            rom[vector..vector + 3].copy_from_slice(&[0xC3, 0x00, 0x02]); // jp $200
        }
        rom[0x200..0x20A]
            .copy_from_slice(&[0xF5, 0x3E, 0x01, 0xE0, 0x80, 0xEA, 0x00, 0xC0, 0xF1, 0xD9]);
        rom
    }

    fn console(setup: &Setup, wait: Wait) -> Gb {
        let mut gb = console_with(setup, &rom(setup, wait));
        while !gb.boot_rom_finished || gb.pc() < 0x150 {
            gb.run();
        }
        gb.wait_pass.found.0 = 0;
        if setup.cartridge == 0x10 {
            // Let a second of the clock pass during the test.
            gb.rtc_cycles = gb.get_unmultiplied_clock_rate() * 2 - 50_000;
        }
        gb
    }

    /// Runs `frames` frames one instruction at a time, as SameBoy does. Where
    /// `wait_pass_end` finds passes that it could run at once, they are run
    /// exactly: in each instruction nothing may change that it says cannot, and
    /// after them the console must be what `advance_waiting_quietly` leaves.
    /// Returns how many passes were checked.
    fn check(setup: &Setup, wait: Wait, frames: u32) -> u32 {
        EXACT_WAIT.set(true);
        let mut gb = console(setup, wait);
        let mut checked = 0;
        let mut frame = 0;
        while frame < frames {
            let (passes, calls, len) = gb.wait_pass.found;
            if passes != 0 {
                let calls = &calls[..len as usize];
                let mut quick = gb.clone();
                quick.advance_waiting_quietly(passes, calls);
                // In 8 MHz units.
                let unit = if gb.cgb_double_speed { 1 } else { 2 };
                let total = passes * calls.iter().map(|&cycles| cycles as u32 * unit).sum::<u32>();
                let before = seen(&gb);
                let registers = gb.registers;
                let mut ran = 0;
                while ran < total {
                    gb.wait_pass.found.0 = 0;
                    ran += gb.run();
                    assert_eq!(seen(&gb), before);
                    assert!(!gb.vblank_just_occured);
                }
                assert_eq!(ran, total);
                assert_eq!(gb.registers, registers);
                let (quick, exact) = (state(&quick), state(&gb));
                if let Some((field, (a, b))) =
                    quick.split(';').zip(exact.split(';')).enumerate().find(|(_, (a, b))| a != b)
                {
                    panic!(
                        "after {passes} passes of {calls:?}, field {field} is {a:.80}, not {b:.80}"
                    );
                }
                checked += passes;
                continue;
            }
            gb.run();
            if gb.vblank_just_occured {
                frame += 1;
                gb.apu_output.samples.clear();
            }
        }
        EXACT_WAIT.set(false);
        checked
    }

    /// Runs `frames` frames as `run_frame` does, once passing loops at once and
    /// once exactly, and compares the consoles after each frame.
    fn frames_match(setup: &Setup, wait: Wait, frames: u32) {
        let mut exact = console(setup, wait);
        let mut quick = exact.clone();
        for frame in 0..frames {
            EXACT_WAIT.set(true);
            exact.run_frame();
            EXACT_WAIT.set(false);
            quick.run_frame();
            assert_eq!(state(&quick), state(&exact), "frame {frame}");
            exact.apu_output.samples.clear();
            quick.apu_output.samples.clear();
        }
    }

    const DMG: Setup = Setup {
        model: Model::DmgB,
        cartridge: 0x10,
        double_speed: false,
        tac: 5,
        tma: 0x80,
        stat: 0x40,
        lyc: 0x40,
        sc: 0x81,
        ie: 0x0F,
        ime: true,
        sound: true,
        early_ticks: false,
    };

    const CGB: Setup = Setup {
        model: Model::CgbE,
        cartridge: 0,
        double_speed: false,
        tac: 4,
        tma: 0xF0,
        stat: 0x08,
        lyc: 0,
        sc: 0x81,
        ie: 0x0F,
        ime: true,
        sound: true,
        early_ticks: false,
    };

    const CGB_DOUBLE: Setup = Setup {
        model: Model::CgbE,
        cartridge: 0,
        double_speed: true,
        tac: 6,
        tma: 0,
        stat: 0x20,
        lyc: 0,
        sc: 0x81,
        ie: 0x0D,
        ime: true,
        sound: true,
        early_ticks: false,
    };

    /// Without interrupts: only the display and IF end the waits.
    const QUIET: Setup = Setup {
        model: Model::DmgB,
        cartridge: 0,
        double_speed: false,
        tac: 0,
        tma: 0,
        stat: 0,
        lyc: 0,
        sc: 0,
        ie: 0x01,
        ime: false,
        sound: true,
        early_ticks: false,
    };

    fn all(wait: Wait, at_least: u32) {
        for (n, setup) in [&DMG, &CGB, &CGB_DOUBLE, &QUIET].into_iter().enumerate() {
            let checked = check(setup, wait, 3);
            assert!(checked >= at_least, "setup {n}: {checked} passes");
            frames_match(setup, wait, 10);
        }
    }

    #[test]
    fn a_flag_in_hram() {
        all(Wait::Hram, 300);
    }

    #[test]
    fn a_flag_in_wram_with_a_jump() {
        all(Wait::Wram, 300);
    }

    #[test]
    fn a_bit_of_hram_through_hl() {
        all(Wait::BitHl, 300);
    }

    #[test]
    fn ly_until_vblank_and_after() {
        all(Wait::Ly, 100);
    }

    #[test]
    fn stat_into_hblank_and_out() {
        all(Wait::Stat, 100);
    }

    #[test]
    fn if_with_ime_off() {
        all(Wait::If, 50);
    }

    /// A loop that writes is never passed at once.
    #[test]
    fn a_loop_that_writes_is_run() {
        let rom = rom_with(&QUIET, |code| {
            let top = 0x150 + code.len() as u16;
            code.extend_from_slice(&[0xAF, 0xE0, 0x81]); // xor a; ldh [$81], a
            code.extend_from_slice(&[0xC3, top as u8, (top >> 8) as u8]); // jp top
        });
        EXACT_WAIT.set(true);
        let mut gb = console_with(&QUIET, &rom);
        for _ in 0..3 {
            gb.run_frame();
            assert_eq!(gb.wait_pass.found.0, 0);
        }
        EXACT_WAIT.set(false);
    }
}

#[cfg(test)]
mod active_batch_tests {
    use super::halt_tests::{Setup, console_with, rom_with, state};
    use super::*;
    use crate::model::Model;

    /// Runs an active program mixing WRAM/HRAM/ROM arithmetic, 8-cycle branches,
    /// stack pushes/pops, open-bus decay, and periodic I/O reads, comparing
    /// exact M-cycle stepping (`EXACT_ACTIVE = true`) against active batching.
    fn check_active_batch(setup: &Setup, frames: u32) {
        let rom = rom_with(setup, |code| {
            // Initialize HL = $C100, B = 0.
            code.extend_from_slice(&[0x21, 0x00, 0xC1, 0x06, 0x00]);
            let top = 0x150 + code.len() as u16;
            // Pure WRAM/HRAM/ROM work + 8-cycle calls/branches/pushes:
            code.extend_from_slice(&[
                0xC5, // push bc (16T = 4+4+4+4)
                0x04, // inc b
                0x78, // ld a, b
                0x77, // ld [hl], a
                0xE0, 0x90, // ldh [$90], a
                0xF0, 0x90, // ldh a, [$90]
                0x86, // add a, [hl]
                0x23, // inc hl (8T)
                0x7C, // ld a, h
                0xFE, 0xDF, // cp $DF
                0x20, 0x02, // jr nz, +2 (12T taken, 8T not taken)
                0x26, 0xC1, // ld h, $C1
                0xC1, // pop bc
                0x04, // inc b
                0x78, // ld a, b
                0xE6, 0x1F, // and $1F
                0x20, 0x02, // jr nz, +2
                0xF0, 0x44, // ldh a, [LY] (forces periodic flush)
            ]);
            code.extend_from_slice(&[0xC3, top as u8, (top >> 8) as u8]); // jp top
        });

        EXACT_ACTIVE.set(true);
        let mut exact = console_with(setup, &rom);
        let mut exact_samples = Vec::new();
        for _ in 0..frames {
            exact.run_frame();
            exact_samples.extend_from_slice(&exact.apu_output.samples);
            exact.apu_output.samples.clear();
        }
        let exact_state = state(&exact);
        EXACT_ACTIVE.set(false);

        let mut batched = console_with(setup, &rom);
        let mut batched_samples = Vec::new();
        for _ in 0..frames {
            batched.run_frame();
            batched_samples.extend_from_slice(&batched.apu_output.samples);
            batched.apu_output.samples.clear();
        }
        let batched_state = state(&batched);

        assert_eq!(batched_state, exact_state, "console state diverged");
        assert_eq!(batched.screen, exact.screen, "screen diverged");
        assert_eq!(batched.ram, exact.ram, "wram diverged");
        assert_eq!(batched_samples, exact_samples, "audio samples diverged");
    }

    #[test]
    fn active_batch_matches_exact_on_dmg_cgb_double_speed_mode3_and_joypad_ie() {
        let setups = [
            // DMG with timer + serial + sound
            Setup {
                model: Model::DmgB,
                cartridge: 0,
                double_speed: false,
                tac: 5,
                tma: 0x80,
                stat: 0x40,
                lyc: 72,
                sc: 0x81,
                ie: 0x0F,
                ime: true,
                sound: true,
                early_ticks: false,
            },
            // CGB single speed with joypad IE (0x10) + HBlank STAT IRQ (dot-by-dot mode 3)
            Setup {
                model: Model::CgbE,
                cartridge: 0x10,
                double_speed: false,
                tac: 6,
                tma: 0x40,
                stat: 0x08,
                lyc: 0,
                sc: 0,
                ie: 0x17,
                ime: true,
                sound: true,
                early_ticks: false,
            },
            // CGB double speed with HBlank STAT IRQ (dot-by-dot mode 3) + fast serial + joypad IE
            Setup {
                model: Model::CgbE,
                cartridge: 0,
                double_speed: true,
                tac: 7,
                tma: 0xC0,
                stat: 0x08,
                lyc: 40,
                sc: 0x83,
                ie: 0x1F,
                ime: true,
                sound: true,
                early_ticks: false,
            },
        ];
        for setup in &setups {
            check_active_batch(setup, 6);
        }
    }
}

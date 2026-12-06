//! The joypad: the keys of up to four players, the JOYP register and its
//! interrupt, key bouncing, and faux analog input for the directions.
//!
//! Ported from SameBoy's `Core/joypad.c` and `Core/joypad.h` (MIT). Left out: the
//! Super Game Boy's multiplayer (the current player is always 0), the ICD
//! interface (`GB_icd_set_joyp`) and the input hint callback.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/joypad.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::model::*;

/// `GB_key_t`: an index into `keys[player]` and `key_bounce_timing`.
pub(crate) type Key = usize;
/// `GB_KEY_RIGHT`.
pub(crate) const KEY_RIGHT: Key = 0;
/// `GB_KEY_LEFT`.
pub(crate) const KEY_LEFT: Key = 1;
/// `GB_KEY_UP`.
pub(crate) const KEY_UP: Key = 2;
/// `GB_KEY_DOWN`.
pub(crate) const KEY_DOWN: Key = 3;
/// `GB_KEY_A`.
pub(crate) const KEY_A: Key = 4;
/// `GB_KEY_B`.
pub(crate) const KEY_B: Key = 5;
/// `GB_KEY_SELECT`.
pub(crate) const KEY_SELECT: Key = 6;
/// `GB_KEY_START`.
pub(crate) const KEY_START: Key = 7;
/// `GB_KEY_MAX`.
pub(crate) const KEY_MAX: usize = 8;

/// `GB_key_mask_t`: a set of keys, bit `n` for key `n` (`1 << KEY_RIGHT` and so on).
pub(crate) type KeyMask = u8;

/// One of `faux_analog_inputs`: the stick, from -8 to 8 on each axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FauxAnalog {
    /// Left is negative.
    pub(crate) x: i8,
    /// Up is negative.
    pub(crate) y: i8,
}

/// C's `MIN` (defs.h) on doubles: `a < b ? a : b`.
fn c_min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// C's `MAX` (defs.h) on doubles: `a < b ? b : a`.
fn c_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

// joypad.c
impl Gb {
    fn should_bounce(&mut self) -> bool {
        // Bouncing is super rare on an AGS, so don't emulate it on GB_MODEL_AGB_B (when addeed)
        // Never a Super Game Boy.
        !self.no_bouncing_emulation && (self.model.bits() & MODEL_GBP_BIT) == 0 /*&& gb->model != GB_MODEL_AGB_B*/
    }

    fn bounce_for_key(&mut self, key: Key) -> u16 {
        if self.model > Model::CgbE {
            // AGB are less bouncy
            return 0xBFF;
        }
        if key == KEY_START || key == KEY_SELECT {
            return 0x1FFF;
        }
        0xFFF
    }

    fn get_input(&mut self, player: u8, key: Key) -> bool {
        let player = player as usize;
        if self.use_faux_analog[player] && key <= KEY_DOWN {
            if self.keys[player][key] {
                return true;
            }
            let pattern: u8;
            let index_in_pattern: u8;
            let input = self.faux_analog_inputs[player];
            match key {
                // Most games only sample inputs in 30FPS, so we shift right once.
                KEY_RIGHT => {
                    if input.x <= 0 {
                        return false;
                    }
                    pattern = (input.x as i32 - 1) as u8;
                    index_in_pattern = self.faux_analog_ticks;
                }
                KEY_LEFT => {
                    if input.x >= 0 {
                        return false;
                    }
                    pattern = (-(input.x as i32) - 1) as u8;
                    index_in_pattern = self.faux_analog_ticks;
                }
                KEY_UP => {
                    if input.y >= 0 {
                        return false;
                    }
                    pattern = (-(input.y as i32) - 1) as u8;
                    index_in_pattern = self.faux_analog_ticks.wrapping_add(2);
                }
                KEY_DOWN => {
                    if input.y <= 0 {
                        return false;
                    }
                    pattern = (input.y as i32 - 1) as u8;
                    index_in_pattern = self.faux_analog_ticks.wrapping_add(2);
                }
                _ => unreachable!(),
            }
            if pattern == 7 {
                return true;
            }
            /* Dithering pattern */
            const PATTERNS: [u8; 7] = [0x1, 0x11, 0x94, 0x55, 0x6d, 0x77, 0x7f];
            return PATTERNS[pattern as usize] & (1 << (index_in_pattern & 6)) != 0;
        }
        if player != 0 {
            return self.keys[player][key];
        }
        let mut ret = self.keys[player][key];

        if self.key_bounce_timing[key] == 0 {
            return ret;
        }
        if (self.key_bounce_timing[key] & 0x3FF) > 0x300 {
            return ret;
        }
        let mut semi_random = (((((key as i32) << 5) + self.div_counter as i32).wrapping_mul(17))
            ^ self.display_cycles.wrapping_mul(13)) as u16;
        semi_random >>= 3;
        if semi_random < self.key_bounce_timing[key] {
            ret ^= true;
        }
        ret
    }

    pub(crate) fn update_joyp(&mut self) {
        // The model is never a Super Game Boy without its SFC (GB_MODEL_NO_SFC_BIT).

        let previous_state = self.io_registers[IO_JOYP as usize] & 0xF;
        let key_selection = (self.io_registers[IO_JOYP as usize] >> 4) & 3;
        self.io_registers[IO_JOYP as usize] &= 0xF0;
        // Never a Super Game Boy: one player.
        let current_player: u8 = 0;
        match key_selection {
            3 => {
                /* Nothing is wired, all up */
                self.io_registers[IO_JOYP as usize] |= 0x0F;
            }

            2 => {
                /* Direction keys */
                for i in 0..4u8 {
                    self.io_registers[IO_JOYP as usize] |=
                        (!self.get_input(current_player, i as Key) as u8) << i;
                }
                /* Forbid pressing two opposing keys, this breaks a lot of games; even if it's somewhat possible. */
                if !self.illegal_inputs_allowed {
                    if self.io_registers[IO_JOYP as usize] & 1 == 0 {
                        self.io_registers[IO_JOYP as usize] |= 2;
                    }
                    if self.io_registers[IO_JOYP as usize] & 4 == 0 {
                        self.io_registers[IO_JOYP as usize] |= 8;
                    }
                }
            }

            1 => {
                /* Other keys */
                for i in 0..4u8 {
                    self.io_registers[IO_JOYP as usize] |=
                        (!self.get_input(current_player, i as Key + 4) as u8) << i;
                }
            }

            0 => {
                for i in 0..4u8 {
                    let pressed = self.get_input(current_player, i as Key)
                        || self.get_input(current_player, i as Key + 4);
                    self.io_registers[IO_JOYP as usize] |= (!pressed as u8) << i;
                }
            }

            _ => unreachable!(),
        }

        // TODO: Implement the lame anti-debouncing mechanism as seen on the DMG schematics
        if previous_state & !(self.io_registers[IO_JOYP as usize] & 0xF) != 0
            && self.io_registers[IO_IF as usize] & 0x10 == 0
        {
            self.joyp_accessed = true;
            self.io_registers[IO_IF as usize] |= 0x10;
        }

        self.io_registers[IO_JOYP as usize] |= 0xC0;
    }

    pub(crate) fn set_key_state(&mut self, index: Key, pressed: bool) {
        debug_assert!(index < KEY_MAX);
        if self.should_bounce() && pressed != self.keys[0][index] {
            self.joypad_is_stable = false;
            self.key_bounce_timing[index] = self.bounce_for_key(index);
        }
        self.keys[0][index] = pressed;
        self.inputs_changed = true;
    }

    pub(crate) fn set_key_state_for_player(&mut self, index: Key, player: u32, pressed: bool) {
        debug_assert!(index < KEY_MAX);
        debug_assert!(player < 4);
        let player = player as usize;
        if self.should_bounce() && pressed != self.keys[player][index] {
            self.joypad_is_stable = false;
            self.key_bounce_timing[index] = self.bounce_for_key(index);
        }
        self.keys[player][index] = pressed;
        self.inputs_changed = true;
    }

    pub(crate) fn set_key_mask(&mut self, mask: KeyMask) {
        for i in 0..KEY_MAX {
            let pressed = mask & (1 << i) != 0;
            if self.should_bounce() && pressed != self.keys[0][i] {
                self.joypad_is_stable = false;
                self.key_bounce_timing[i] = self.bounce_for_key(i);
            }
            self.keys[0][i] = pressed;
        }

        self.inputs_changed = true;
    }

    pub(crate) fn set_key_mask_for_player(&mut self, mask: KeyMask, player: u32) {
        let player = player as usize;
        for i in 0..KEY_MAX {
            let pressed = mask & (1 << i) != 0;
            if self.should_bounce() && pressed != self.keys[player][i] {
                self.joypad_is_stable = false;
                self.key_bounce_timing[i] = self.bounce_for_key(i);
            }
            self.keys[player][i] = pressed;
        }

        self.inputs_changed = true;
    }

    pub(crate) fn joypad_run(&mut self, cycles: u32) {
        if self.joypad_is_stable {
            if self.inputs_changed {
                self.update_joyp();
                self.inputs_changed = false;
            }
            return;
        }
        // Never a Super Game Boy: the current player is 0.
        let mut should_update_joyp = self.use_faux_analog[0];
        self.joypad_is_stable = true;
        if self.joyp_switching_delay != 0 {
            self.joypad_is_stable = false;
            if self.joyp_switching_delay as u32 > cycles {
                self.joyp_switching_delay = (self.joyp_switching_delay as u32 - cycles) as u8;
            } else {
                self.joyp_switching_delay = 0;
                self.io_registers[IO_JOYP as usize] =
                    (self.joyp_switch_value & 0xF0) | (self.io_registers[IO_JOYP as usize] & 0x0F);
                should_update_joyp = true;
            }
        }

        for i in 0..KEY_MAX {
            if self.key_bounce_timing[i] != 0 {
                self.joypad_is_stable = false;
                should_update_joyp = true;
                if self.key_bounce_timing[i] as u32 > cycles {
                    self.key_bounce_timing[i] = (self.key_bounce_timing[i] as u32 - cycles) as u16;
                } else {
                    self.key_bounce_timing[i] = 0;
                }
            }
        }

        if self.inputs_changed || should_update_joyp {
            self.update_joyp();
            self.inputs_changed = false;
        }
    }

    pub(crate) fn get_joyp_accessed(&mut self) -> bool {
        self.joyp_accessed
    }

    pub(crate) fn clear_joyp_accessed(&mut self) {
        self.joyp_accessed = false;
    }

    pub(crate) fn set_allow_illegal_inputs(&mut self, allow: bool) {
        self.illegal_inputs_allowed = allow;
    }

    pub(crate) fn set_emulate_joypad_bouncing(&mut self, emulate: bool) {
        self.no_bouncing_emulation = !emulate;
    }

    pub(crate) fn set_use_faux_analog_inputs(&mut self, player: u32, r#use: bool) {
        let player = player as usize;
        if self.use_faux_analog[player] == r#use {
            return;
        }
        self.use_faux_analog[player] = r#use;
        self.keys[player][KEY_RIGHT..=KEY_DOWN].fill(false);
        self.inputs_changed = true;
    }

    pub(crate) fn set_faux_analog_inputs(&mut self, player: u32, mut x: f64, mut y: f64) {
        let player = player as usize;
        // As SameBoy's comparisons do, clamp leaves NaN as it is.
        x = x.clamp(-1.0, 1.0);
        y = y.clamp(-1.0, 1.0);

        let mut abs_x = libm::fabs(x);
        let mut abs_y = libm::fabs(y);
        if abs_x <= 0.1 {
            abs_x = 0.0;
            x = 0.0;
        }
        if abs_y <= 0.1 {
            abs_y = 0.0;
            y = 0.0;
        }
        if x == 0.0 && y == 0.0 {
            self.faux_analog_inputs[player].x = 0;
            self.faux_analog_inputs[player].y = 0;
        } else {
            if x != 0.0 {
                abs_x = (abs_x - 0.1) / 0.9;
                x = if x > 0.0 { abs_x } else { -abs_x };
            }
            if y != 0.0 {
                abs_y = (abs_y - 0.1) / 0.9;
                y = if y > 0.0 { abs_y } else { -abs_y };
            }
            // Square the circle
            let distance = c_min(libm::sqrt(x * x + y * y), 1.0);
            let multiplier = 8.0 * distance / c_max(abs_x, abs_y);

            self.faux_analog_inputs[player].x = libm::round(x * multiplier) as i8;
            self.faux_analog_inputs[player].y = libm::round(y * multiplier) as i8;
        }
        self.inputs_changed = true;
    }

    pub(crate) fn update_faux_analog(&mut self) {
        self.faux_analog_ticks = self.faux_analog_ticks.wrapping_add(1);
        for i in 0..4 {
            if !self.use_faux_analog[i] {
                continue;
            }
            let input = self.faux_analog_inputs[i];
            if (input.x != 0 && input.x != 8 && input.x != -8)
                || (input.y != 0 && input.y != 8 && input.y != -8)
            {
                self.joypad_is_stable = false;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console_without_bouncing() -> Gb {
        let mut gb = Gb::zeroed();
        gb.set_emulate_joypad_bouncing(false);
        gb
    }

    #[test]
    fn a_pressed_key_reads_as_0_in_its_selected_row() {
        let mut gb = console_without_bouncing();
        gb.set_key_state(KEY_A, true);
        gb.set_key_state(KEY_DOWN, true);
        // P15 low: the buttons.
        gb.io_registers[IO_JOYP as usize] = 0x10;
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_JOYP as usize], 0xDE);
        // P14 low: the directions.
        gb.io_registers[IO_JOYP as usize] = 0x20;
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_JOYP as usize], 0xE7);
        // Neither: nothing is wired.
        gb.io_registers[IO_JOYP as usize] = 0x30;
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_JOYP as usize], 0xFF);
    }

    #[test]
    fn opposing_directions_are_not_pressed_together_unless_illegal_inputs_are_allowed() {
        let mut gb = console_without_bouncing();
        gb.set_key_mask((1 << KEY_RIGHT) | (1 << KEY_LEFT));
        gb.io_registers[IO_JOYP as usize] = 0x20;
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_JOYP as usize] & 0xF, 0xE);
        gb.set_allow_illegal_inputs(true);
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_JOYP as usize] & 0xF, 0xC);
    }

    #[test]
    fn pressing_a_selected_key_requests_the_joypad_interrupt() {
        let mut gb = console_without_bouncing();
        gb.io_registers[IO_JOYP as usize] = 0x10;
        gb.update_joyp();
        assert_eq!(gb.io_registers[IO_IF as usize] & 0x10, 0);
        gb.set_key_state(KEY_START, true);
        gb.joypad_run(4);
        assert_eq!(gb.io_registers[IO_IF as usize] & 0x10, 0x10);
        assert!(gb.get_joyp_accessed());
    }

    #[test]
    fn a_pressed_key_bounces_for_a_while_when_bouncing_is_emulated() {
        let mut gb = Gb::zeroed();
        gb.set_key_state(KEY_SELECT, true);
        assert_eq!(gb.key_bounce_timing[KEY_SELECT], 0x1FFF);
        assert!(!gb.joypad_is_stable);
        gb.joypad_run(0x2000);
        assert_eq!(gb.key_bounce_timing[KEY_SELECT], 0);
        gb.joypad_run(4);
        assert!(gb.joypad_is_stable);
    }

    #[test]
    fn a_full_stick_is_8_steps_and_a_small_one_is_none() {
        let mut gb = console_without_bouncing();
        gb.set_faux_analog_inputs(0, 1.0, 0.0);
        assert_eq!(gb.faux_analog_inputs[0], FauxAnalog { x: 8, y: 0 });
        gb.set_faux_analog_inputs(0, 0.05, -0.08);
        assert_eq!(gb.faux_analog_inputs[0], FauxAnalog { x: 0, y: 0 });
        gb.set_faux_analog_inputs(0, -2.0, -2.0);
        assert_eq!(gb.faux_analog_inputs[0], FauxAnalog { x: -8, y: -8 });
    }

    #[test]
    fn a_half_stick_presses_its_direction_part_of_the_time() {
        let mut gb = console_without_bouncing();
        gb.set_use_faux_analog_inputs(0, true);
        gb.faux_analog_inputs[0] = FauxAnalog { x: 4, y: 0 };
        let mut pressed = 0;
        for tick in 0..8 {
            gb.faux_analog_ticks = tick;
            pressed += gb.get_input(0, KEY_RIGHT) as u32;
            assert!(!gb.get_input(0, KEY_LEFT));
        }
        // Pattern 0x55 over the even ticks 0, 2, 4 and 6.
        assert_eq!(pressed, 8);
        gb.faux_analog_inputs[0] = FauxAnalog { x: 2, y: 0 };
        pressed = 0;
        for tick in 0..8 {
            gb.faux_analog_ticks = tick;
            pressed += gb.get_input(0, KEY_RIGHT) as u32;
        }
        // Pattern 0x11: bit 0 and bit 4.
        assert_eq!(pressed, 4);
    }
}

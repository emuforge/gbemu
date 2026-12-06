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

// joypad.c
impl Gb {
    fn should_bounce(&mut self) -> bool {
        todo!("port joypad.c: should_bounce")
    }

    fn bounce_for_key(&mut self, key: Key) -> u16 {
        todo!("port joypad.c: bounce_for_key")
    }

    fn get_input(&mut self, player: u8, key: Key) -> bool {
        todo!("port joypad.c: get_input")
    }

    pub(crate) fn update_joyp(&mut self) {
        todo!(
            "port joypad.c: GB_update_joyp (Left out: SGB players; the NO_SFC model test is always false)"
        )
    }

    pub(crate) fn set_key_state(&mut self, index: Key, pressed: bool) {
        todo!("port joypad.c: GB_set_key_state")
    }

    pub(crate) fn set_key_state_for_player(&mut self, index: Key, player: u32, pressed: bool) {
        todo!("port joypad.c: GB_set_key_state_for_player")
    }

    pub(crate) fn set_key_mask(&mut self, mask: KeyMask) {
        todo!("port joypad.c: GB_set_key_mask")
    }

    pub(crate) fn set_key_mask_for_player(&mut self, mask: KeyMask, player: u32) {
        todo!("port joypad.c: GB_set_key_mask_for_player")
    }

    pub(crate) fn joypad_run(&mut self, cycles: u32) {
        todo!("port joypad.c: GB_joypad_run")
    }

    pub(crate) fn get_joyp_accessed(&mut self) -> bool {
        todo!("port joypad.c: GB_get_joyp_accessed")
    }

    pub(crate) fn clear_joyp_accessed(&mut self) {
        todo!("port joypad.c: GB_clear_joyp_accessed")
    }

    pub(crate) fn set_allow_illegal_inputs(&mut self, allow: bool) {
        todo!("port joypad.c: GB_set_allow_illegal_inputs")
    }

    pub(crate) fn set_emulate_joypad_bouncing(&mut self, emulate: bool) {
        todo!("port joypad.c: GB_set_emulate_joypad_bouncing")
    }

    pub(crate) fn set_use_faux_analog_inputs(&mut self, player: u32, r#use: bool) {
        todo!("port joypad.c: GB_set_use_faux_analog_inputs")
    }

    pub(crate) fn set_faux_analog_inputs(&mut self, player: u32, x: f64, y: f64) {
        todo!("port joypad.c: GB_set_faux_analog_inputs")
    }

    pub(crate) fn update_faux_analog(&mut self) {
        todo!("port joypad.c: GB_update_faux_analog")
    }
}

//! Rumble: how strongly a cartridge's motor runs, or, for games without one,
//! a rumble made from the sound.
//!
//! Ported from SameBoy's `Core/rumble.c` and `Core/rumble.h` (MIT). The rumble
//! callback became [`Gb::rumble_amplitude`].

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/rumble.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;

/// `GB_rumble_mode_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RumbleMode {
    /// `GB_RUMBLE_DISABLED`.
    #[default]
    Disabled,
    /// `GB_RUMBLE_CARTRIDGE_ONLY`.
    CartridgeOnly,
    /// `GB_RUMBLE_ALL_GAMES`.
    AllGames,
}

// rumble.c
impl Gb {
    pub(crate) fn set_rumble_mode(&mut self, mode: RumbleMode) {
        todo!(
            "port rumble.c: GB_set_rumble_mode (the callback with 0 is self.rumble_amplitude = 0.0)"
        )
    }

    pub(crate) fn handle_rumble(&mut self) {
        todo!(
            "port rumble.c: GB_handle_rumble (the callback is self.rumble_amplitude = ...; SameBoy does nothing without a callback, the port always computes it)"
        )
    }
}

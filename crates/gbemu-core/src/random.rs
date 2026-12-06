//! The console's random numbers: what RAM and other parts hold at power on, and
//! the camera's noise.
//!
//! Ported from SameBoy's `Core/random.c` and `Core/random.h` (MIT). SameBoy keeps
//! the seed in a static that a constructor seeds from the host's clock; here it is
//! [`Gb::random_seed`], which the core's user sets, so two runs with the same
//! seed are the same.

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/random.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;

impl Gb {
    /// `GB_random`: the next byte, or 0 if random numbers are disabled.
    pub(crate) fn random(&mut self) -> u8 {
        if !self.random_enabled {
            return 0;
        }
        self.random_seed = self.random_seed.wrapping_mul(0x27BB_2EE6_87B0_B0FD);
        self.random_seed = self.random_seed.wrapping_add(0xB504_F32D);
        (self.random_seed >> 56) as u8
    }

    /// `GB_random32`.
    pub(crate) fn random32(&mut self) -> u32 {
        self.random();
        (self.random_seed >> 32) as u32
    }

    /// `GB_random_seed`.
    pub(crate) fn random_seed(&mut self, new_seed: u64) {
        self.random_seed = new_seed;
    }

    /// `GB_random_set_enabled`.
    pub(crate) fn random_set_enabled(&mut self, enable: bool) {
        self.random_enabled = enable;
    }
}

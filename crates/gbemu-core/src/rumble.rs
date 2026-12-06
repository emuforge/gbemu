//! Rumble: how strongly a cartridge's motor runs, or, for games without one,
//! a rumble made from the sound.
//!
//! Ported from SameBoy's `Core/rumble.c` and `Core/rumble.h` (MIT). The rumble
//! callback became [`Gb::rumble_amplitude`].

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/rumble.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::apu::{NOISE, SQUARE_1};
use crate::gb::*;
use crate::mbc::MbcType;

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

/// C's `MIN` (defs.h) on doubles: `a < b ? a : b`.
fn c_min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// C's `MAX` (defs.h) on doubles: `a < b ? b : a`.
fn c_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

// rumble.c
impl Gb {
    pub(crate) fn set_rumble_mode(&mut self, mode: RumbleMode) {
        self.rumble_mode = mode;
        // Was the rumble callback with 0.
        self.rumble_amplitude = 0.0;
    }

    /// `GB_handle_rumble`. SameBoy does this only when its rumble callback is
    /// set; the port always does, and sets [`Gb::rumble_amplitude`] where SameBoy
    /// calls the callback.
    pub(crate) fn handle_rumble(&mut self) {
        if self.rumble_mode == RumbleMode::Disabled {
            return;
        }
        if self.cartridge_type.has_rumble
            && (self.cartridge_type.mbc_type != MbcType::Tpp1 || (self.rom[0x153] & 1 != 0))
        {
            let cycles = self.rumble_on_cycles.wrapping_add(self.rumble_off_cycles);
            if cycles != 0 {
                self.rumble_amplitude = self.rumble_on_cycles as f64 / cycles as f64;
                self.rumble_on_cycles = 0;
                self.rumble_off_cycles = 0;
            }
        } else if self.rumble_mode == RumbleMode::AllGames {
            let nr50 = self.io_registers[IO_NR50 as usize] as u32;
            let nr51 = self.io_registers[IO_NR51 as usize];
            let nr43 = self.io_registers[IO_NR43 as usize];
            let nr10 = self.io_registers[IO_NR10 as usize];
            let volume: u32 = (nr50 & 7) + 1 + ((nr50 >> 4) & 7) + 1;
            let ch4_volume: u32 = volume * ((nr51 & 8 != 0) as u32 + (nr51 & 0x80 != 0) as u32);
            let ch1_volume: u32 = volume * ((nr51 & 1 != 0) as u32 + (nr51 & 0x10 != 0) as u32);
            let mut ch4_divisor: u32 = ((nr43 & 0x07) as u32) << 1;
            if ch4_divisor == 0 {
                ch4_divisor = 1;
            }
            let ch4_sample_length: u32 = (ch4_divisor << (nr43 >> 4)) - 1;

            let noise_volume = self.apu.noise_channel.current_volume as u32;
            // `(signed)v * v * ch4_volume` is unsigned in C, as ch4_volume is.
            let length =
                (ch4_sample_length * if self.apu.noise_channel.narrow { 8 } else { 1 }).min(4096);
            let mut ch4_rumble = (length as f64
                * ((noise_volume * noise_volume * ch4_volume) as f64 / 32.0 - 50.0)
                - 2048.0)
                / 2048.0;

            ch4_rumble = c_min(ch4_rumble, 1.0);
            ch4_rumble = c_max(ch4_rumble, 0.0);

            let mut ch1_rumble = 0.0;
            if (nr10 & 0x7 != 0) && (nr10 & 0x70 != 0) {
                let sweep_speed = (nr10 & 7) as f64 / ((nr10 >> 4) & 7) as f64;
                ch1_rumble = (self.apu.square_channels[SQUARE_1].current_volume as u32 * ch1_volume)
                    as f64
                    / 32.0
                    * sweep_speed
                    / 8.0
                    - 0.5;
                ch1_rumble = c_min(ch1_rumble, 1.0);
                ch1_rumble = c_max(ch1_rumble, 0.0);
            }

            if !self.apu.is_active[NOISE] {
                ch4_rumble = 0.0;
            }

            if !self.apu.is_active[SQUARE_1] {
                ch1_rumble = 0.0;
            }

            // Was the rumble callback.
            self.rumble_amplitude = c_min(c_max(ch1_rumble / 2.0 + ch4_rumble, 0.0), 1.0);
        }
    }
}

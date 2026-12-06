//! The Game Boy Camera's sensor and its registers: taking a picture, processing
//! it as the camera chip does, and reading it as tiles.
//!
//! Ported from SameBoy's `Core/camera.c` and `Core/camera.h` (MIT). The front end
//! gives the picture in [`Gb::camera_image`] (it was the get-pixel callback);
//! SameBoy's update-request callback is left out, so a shot always takes the
//! time the real camera takes. The noise seed, a static in SameBoy, is
//! [`Gb::camera_noise_seed`].

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/camera.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;

/// The sensor's width, the `x` that SameBoy's get-pixel callback takes (0-127).
pub(crate) const CAMERA_WIDTH: usize = 128;
/// The sensor's height, the `y` that SameBoy's get-pixel callback takes (0-111).
pub(crate) const CAMERA_HEIGHT: usize = 112;

/// `GB_CAMERA_SHOOT_AND_1D_FLAGS`, an index into `camera_registers`.
pub(crate) const CAMERA_SHOOT_AND_1D_FLAGS: usize = 0;
/// `GB_CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS`.
pub(crate) const CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS: usize = 1;
/// `GB_CAMERA_EXPOSURE_HIGH`.
pub(crate) const CAMERA_EXPOSURE_HIGH: usize = 2;
/// `GB_CAMERA_EXPOSURE_LOW`.
pub(crate) const CAMERA_EXPOSURE_LOW: usize = 3;
/// `GB_CAMERA_EDGE_ENHANCEMENT_INVERT_AND_VOLTAGE`.
pub(crate) const CAMERA_EDGE_ENHANCEMENT_INVERT_AND_VOLTAGE: usize = 4;
/// `GB_CAMERA_DITHERING_PATTERN_START`.
pub(crate) const CAMERA_DITHERING_PATTERN_START: usize = 6;
/// `GB_CAMERA_DITHERING_PATTERN_END`.
pub(crate) const CAMERA_DITHERING_PATTERN_END: usize = 0x35;

// This is not a complete emulation of the camera chip. Only the features used by the Game Boy Camera ROMs are supported.
// We also do not emulate the timing of the real cart when a webcam is used, as it might be actually faster than the webcam.

// camera.c
impl Gb {
    fn generate_noise(&self, x: u8, y: u8) -> u8 {
        let mut value: u32 = (x as u32 * 151 + y as u32 * 149) ^ self.camera_noise_seed;
        let mut hash: u32 = 0;

        while value != 0 {
            hash <<= 1;
            if hash & 0x100 != 0 {
                hash ^= 0x101;
            }
            if value & 0x8000_0000 != 0 {
                hash ^= 0xA1;
            }
            value <<= 1;
        }
        hash as u8
    }

    fn get_processed_color(&mut self, mut x: u8, mut y: u8) -> i64 {
        if x == 128 {
            x = 127;
        } else if x > 128 {
            x = 0;
        }

        if y == 112 {
            y = 111;
        } else if y >= 112 {
            y = 0;
        }

        // Was the get-pixel callback. A picture shorter than the sensor reads 0
        // where it has no pixel.
        let mut color: i64 = match &self.camera_image {
            Some(image) => {
                image.get(y as usize * CAMERA_WIDTH + x as usize).copied().unwrap_or(0) as i64
            }
            None => self.generate_noise(x, y) as i64,
        };

        const GAIN_VALUES: [f64; 32] = [
            0.8809390, 0.9149149, 0.9457498, 0.9739758, 1.0000000, 1.0241412, 1.0466537, 1.0677433,
            1.0875793, 1.1240310, 1.1568911, 1.1868043, 1.2142561, 1.2396208, 1.2743837, 1.3157323,
            1.3525190, 1.3856512, 1.4157897, 1.4434309, 1.4689574, 1.4926697, 1.5148087, 1.5355703,
            1.5551159, 1.5735801, 1.5910762, 1.6077008, 1.6235366, 1.6386550, 1.6531183, 1.6669808,
        ];
        /* Multiply color by gain value */
        color = (color as f64
            * GAIN_VALUES
                [(self.camera_registers[CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS] & 0x1F) as usize])
            as i64;

        /* Color is multiplied by the exposure register to simulate exposure. */
        color = color
            * (((self.camera_registers[CAMERA_EXPOSURE_HIGH] as i64) << 8)
                + self.camera_registers[CAMERA_EXPOSURE_LOW] as i64)
            / 0x1000;

        color
    }

    pub(crate) fn camera_read_image(&mut self, addr: u16) -> u8 {
        let tile_x = (addr / 0x10 % 0x10) as u8;
        let tile_y = (addr / 0x10 / 0x10) as u8;

        let y = (((addr >> 1) & 0x7) as u8).wrapping_add(tile_y.wrapping_mul(8));
        let bit = (addr & 1) as u8;

        let mut ret: u8 = 0;

        // `tile_x * 8 + 8` is an int in C: the loop ends at 128 for the last tile.
        let end = tile_x as u32 * 8 + 8;
        let mut x = tile_x.wrapping_mul(8);
        while (x as u32) < end {
            let mut color = self.get_processed_color(x, y);

            const EDGE_ENHANCEMENT_RATIOS: [f64; 8] = [0.5, 0.75, 1.0, 1.25, 2.0, 3.0, 4.0, 5.0];
            let edge_enhancement_ratio = EDGE_ENHANCEMENT_RATIOS[((self.camera_registers
                [CAMERA_EDGE_ENHANCEMENT_INVERT_AND_VOLTAGE]
                >> 4)
                & 0x7) as usize];
            if (self.camera_registers[CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS] & 0xE0) == 0xE0 {
                // `color += double` and `color -= double` convert back to long, truncating.
                color = (color as f64 + (color * 4) as f64 * edge_enhancement_ratio) as i64;
                color = (color as f64
                    - self.get_processed_color(x.wrapping_sub(1), y) as f64
                        * edge_enhancement_ratio) as i64;
                color = (color as f64
                    - self.get_processed_color(x.wrapping_add(1), y) as f64
                        * edge_enhancement_ratio) as i64;
                color = (color as f64
                    - self.get_processed_color(x, y.wrapping_sub(1)) as f64
                        * edge_enhancement_ratio) as i64;
                color = (color as f64
                    - self.get_processed_color(x, y.wrapping_add(1)) as f64
                        * edge_enhancement_ratio) as i64;
            }

            /* The camera's registers are used as a threshold pattern, which defines the dithering */
            let pattern_base =
                ((x & 3) as usize + (y & 3) as usize * 4) * 3 + CAMERA_DITHERING_PATTERN_START;

            if color < self.camera_registers[pattern_base] as i64 {
                color = 3;
            } else if color < self.camera_registers[pattern_base + 1] as i64 {
                color = 2;
            } else if color < self.camera_registers[pattern_base + 2] as i64 {
                color = 1;
            } else {
                color = 0;
            }

            ret <<= 1;
            ret |= ((color >> bit) & 1) as u8;
            x = x.wrapping_add(1);
        }

        ret
    }

    pub(crate) fn camera_updated(&mut self) {
        self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] &= !1;
    }

    pub(crate) fn camera_write_register(&mut self, mut addr: u16, mut value: u8) {
        addr &= 0x7F;
        if addr == CAMERA_SHOOT_AND_1D_FLAGS as u16 {
            value &= 0x7;
            self.camera_noise_seed = self.random() as u32;
            if (value & 1 != 0) && (self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] & 1 == 0) {
                // Left out: the update request callback, which is never set.
                /* If no callback is set, wait the amount of time the real camera would take before clearing the busy bit */
                let exposure: u16 = ((self.camera_registers[CAMERA_EXPOSURE_HIGH] as u16) << 8)
                    | self.camera_registers[CAMERA_EXPOSURE_LOW] as u16;
                self.camera_countdown = 129792
                    + if self.camera_registers[CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS] & 0x80 != 0 {
                        0
                    } else {
                        2048
                    }
                    + (exposure as i32 * 64)
                    + (self.camera_alignment & 4) as i32;
            }

            if (value & 1 == 0) && (self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] & 1 != 0) {
                /* We don't support cancelling a camera shoot */
                self.attributed_log(
                    LOG_WARNING,
                    format_args!(
                        "ROM attempted to cancel camera shoot, which is currently not supported. The camera shoot will not be cancelled.\n"
                    ),
                );
                value |= 1;
            }

            self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS] = value;
        } else {
            if addr >= 0x36 {
                self.attributed_log(
                    LOG_WARNING,
                    format_args!("Wrote invalid camera register {addr:02x}: {value:2x}\n"),
                );
                return;
            }
            self.camera_registers[addr as usize] = value;
        }
    }

    pub(crate) fn camera_read_register(&mut self, addr: u16) -> u8 {
        if (addr & 0x7F) == 0 {
            return self.camera_registers[CAMERA_SHOOT_AND_1D_FLAGS];
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera_seeing(level: u8) -> Gb {
        let mut gb = Gb::zeroed();
        gb.camera_image = Some(vec![level; CAMERA_WIDTH * CAMERA_HEIGHT]);
        // A gain of 1.0, an exposure of 1.0, no edge enhancement.
        gb.camera_registers[CAMERA_GAIN_AND_EDGE_ENHACEMENT_FLAGS] = 4;
        gb.camera_registers[CAMERA_EXPOSURE_HIGH] = 0x10;
        gb.camera_registers[CAMERA_EXPOSURE_LOW] = 0x00;
        gb.camera_registers[CAMERA_DITHERING_PATTERN_START..=CAMERA_DITHERING_PATTERN_END]
            .fill(0x80);
        gb
    }

    #[test]
    fn a_dark_picture_reads_as_black_tiles_and_a_bright_one_as_white() {
        let mut dark = camera_seeing(0x10);
        assert_eq!(dark.camera_read_image(0), 0xFF);
        assert_eq!(dark.camera_read_image(0xDFF), 0xFF);
        let mut bright = camera_seeing(0xF0);
        assert_eq!(bright.camera_read_image(0), 0x00);
        assert_eq!(bright.camera_read_image(0xDFF), 0x00);
    }

    #[test]
    fn a_shot_keeps_the_camera_busy_for_the_time_the_real_camera_takes() {
        let mut gb = camera_seeing(0);
        gb.camera_alignment = 4;
        gb.camera_write_register(0xA000, 0x03);
        assert_eq!(gb.camera_read_register(0xA000), 0x03);
        assert_eq!(gb.camera_countdown, 129792 + 2048 + 0x1000 * 64 + 4);
        // A shot cannot be cancelled.
        gb.camera_write_register(0xA000, 0x00);
        assert_eq!(gb.camera_read_register(0xA000), 0x01);
        gb.camera_updated();
        assert_eq!(gb.camera_read_register(0xA000), 0x00);
    }

    #[test]
    fn without_a_picture_the_camera_sees_the_same_noise_for_the_same_seed() {
        let mut a = Gb::zeroed();
        let mut b = Gb::zeroed();
        a.camera_noise_seed = 0x1234;
        b.camera_noise_seed = 0x1234;
        a.camera_registers[CAMERA_EXPOSURE_HIGH] = 0x10;
        b.camera_registers[CAMERA_EXPOSURE_HIGH] = 0x10;
        let first: Vec<i64> = (0..128).map(|x| a.get_processed_color(x, 7)).collect();
        let second: Vec<i64> = (0..128).map(|x| b.get_processed_color(x, 7)).collect();
        assert_eq!(first, second);
        assert!(first.iter().any(|&c| c != first[0]));
    }
}

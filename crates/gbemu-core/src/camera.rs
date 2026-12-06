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

// camera.c
impl Gb {
    fn generate_noise(&self, x: u8, y: u8) -> u8 {
        todo!(
            "port camera.c: generate_noise (noise_seed was a static in camera.c; it is self.camera_noise_seed)"
        )
    }

    fn get_processed_color(&mut self, x: u8, y: u8) -> i64 {
        todo!(
            "port camera.c: get_processed_color (the get-pixel callback is self.camera_image; long is i64)"
        )
    }

    pub(crate) fn camera_read_image(&mut self, addr: u16) -> u8 {
        todo!("port camera.c: GB_camera_read_image")
    }

    pub(crate) fn camera_updated(&mut self) {
        todo!("port camera.c: GB_camera_updated")
    }

    pub(crate) fn camera_write_register(&mut self, addr: u16, value: u8) {
        todo!(
            "port camera.c: GB_camera_write_register (Left out: the update-request callback; take its else branch)"
        )
    }

    pub(crate) fn camera_read_register(&mut self, addr: u16) -> u8 {
        todo!("port camera.c: GB_camera_read_register")
    }
}

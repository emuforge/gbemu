//! The picture processing unit: modes 0-3, the pixel FIFOs and fetcher, STAT
//! interrupts, palettes and color correction, and the end of each frame.
//!
//! Ported from SameBoy's `Core/display.c` (MIT). Left out: the Super Game Boy
//! (`render_line_sgb`, its screen buffer and its curve), borders, the ICD and LCD
//! line callbacks, turbo frame skipping and the CPU usage counters of the debugger.
//! The vblank and RGB-encode callbacks became [`Gb::vblank_type`] and
//! [`Gb::rgb_encode`].

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/display.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use crate::gb::*;
use crate::model::*;
use crate::timing::{gb_batchpoint, gb_sleep, gb_state_machine};

#[cfg(test)]
thread_local! {
    /// Set by tests to run the exact code in place of the display's shortcuts.
    static EXACT: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// How many lines `render_line` drew with its shortcuts, for the tests.
    static DRAWN: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// Whether the display may take its shortcuts: always, except in a test that
/// compares them with the exact code.
#[inline(always)]
fn shortcuts() -> bool {
    #[cfg(test)]
    return !EXACT.with(|exact| exact.get());
    #[cfg(not(test))]
    true
}

/// An object's pixel in a line that `render_line` draws at once. SameBoy's bit
/// fields: pixel:2, priority:6, palette:3, bg_priority:1.
#[derive(Clone, Copy, Default)]
struct ObjectPixel {
    /// Color, 0-3.
    pixel: u8,
    /// Object priority – 0 in DMG, OAM index in CGB.
    priority: u8,
    /// Palette, 0 - 7 (CGB); 0-1 in DMG (or just 0 for BG).
    palette: u8,
    /// BG priority bit.
    bg_priority: bool,
}

/// For each byte of a tile's row, its pixels' bits 2 apart, from bit 7 at bit 0
/// to bit 0 at bit 14: with the other byte's shifted left by one, pixel i of the
/// row is bits 2i and 2i + 1.
const SPREAD: [u16; 256] = {
    let mut spread = [0u16; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut i = 0;
        while i < 8 {
            if byte & (0x80 >> i) != 0 {
                spread[byte] |= 1 << (2 * i);
            }
            i += 1;
        }
        byte += 1;
    }
    spread
};

/// The colors of a line that `render_line` draws at once.
struct LineColors<'a> {
    /// `background_palettes_rgb[pixel + (attributes & 7) * 4]`, the pixel through
    /// BGP outside CGB mode, at `[(attributes & 7) * 4 + the tile's pixel]`.
    background: &'a [u32; 32],
    /// `object_palettes_rgb[pixel + palette * 4]`, the pixel through OBP0 or
    /// OBP1 outside CGB mode, at `[palette * 4 + the object's pixel]`.
    object: &'a [u32; 32],
    /// The objects' pixels, when there are any.
    objects: Option<&'a [ObjectPixel; 160 + 16]>,
    /// LCDC's BG enable bit.
    bg_enabled: bool,
}

impl LineColors<'_> {
    /// SameBoy's DO_PIXEL for `count` pixels from x: the tile's pixels are the
    /// high bits of data0 and data1.
    #[inline(always)]
    fn draw(
        &self,
        line: &mut [u32; WIDTH as usize],
        x: usize,
        count: usize,
        data0: u8,
        data1: u8,
        attributes: u8,
    ) {
        let base = (attributes & 7) as usize * 4;
        let colors = [
            self.background[base],
            self.background[base + 1],
            self.background[base + 2],
            self.background[base + 3],
        ];
        let pixels = SPREAD[data0 as usize] | (SPREAD[data1 as usize] << 1);
        let Some(objects) = self.objects else {
            if count == 8 {
                let dots: &mut [u32; 8] = (&mut line[x..x + 8]).try_into().unwrap();
                dots[0] = colors[(pixels & 3) as usize];
                dots[1] = colors[((pixels >> 2) & 3) as usize];
                dots[2] = colors[((pixels >> 4) & 3) as usize];
                dots[3] = colors[((pixels >> 6) & 3) as usize];
                dots[4] = colors[((pixels >> 8) & 3) as usize];
                dots[5] = colors[((pixels >> 10) & 3) as usize];
                dots[6] = colors[((pixels >> 12) & 3) as usize];
                dots[7] = colors[((pixels >> 14) & 3) as usize];
                return;
            }
            for (i, dot) in line[x..x + count].iter_mut().enumerate() {
                *dot = colors[((pixels >> (2 * i)) & 3) as usize];
            }
            return;
        };
        let dots = &mut line[x..x + count];
        let attr_pri = (attributes & 0x80) != 0;
        for (i, (dot, object)) in dots.iter_mut().zip(&objects[x + 8..]).enumerate() {
            let pixel = (pixels >> (2 * i)) & 3;
            *dot = if object.pixel != 0
                && (pixel == 0 || !(object.bg_priority || attr_pri) || !self.bg_enabled)
            {
                self.object[(object.palette * 4 + object.pixel) as usize]
            } else {
                colors[pixel as usize]
            };
        }
    }
}

/// `MODE2_LENGTH`: OAM search, in cycles.
pub(crate) const MODE2_LENGTH: u32 = 80;
/// `LINE_LENGTH`: one line, in cycles.
pub(crate) const LINE_LENGTH: u32 = 456;
/// `LINES`: visible lines.
pub(crate) const LINES: u32 = 144;
/// `WIDTH`: visible pixels in a line.
pub(crate) const WIDTH: u32 = 160;
/// `VIRTUAL_LINES`: lines in a frame (154).
pub(crate) const VIRTUAL_LINES: u32 = LCDC_PERIOD / LINE_LENGTH;

/// `GB_OBJECT_PRIORITY_X`, a value of [`Gb::object_priority`].
pub(crate) const OBJECT_PRIORITY_X: u8 = 0;
/// `GB_OBJECT_PRIORITY_INDEX`.
pub(crate) const OBJECT_PRIORITY_INDEX: u8 = 1;

/// `GB_FRAMESKIP_LCD_TURNED_ON`, a value of [`Gb::frame_skip_state`]. On a DMG,
/// the LCD renders a blank screen during this state; on a CGB, the previous frame
/// is repeated.
pub(crate) const FRAMESKIP_LCD_TURNED_ON: u8 = 0;
/// `GB_FRAMESKIP_FIRST_FRAME_RENDERED`.
pub(crate) const FRAMESKIP_FIRST_FRAME_RENDERED: u8 = 1;

// fetcher_step_t, the values of `fetcher_state`. VRAM reads take 2 T-cycles: the
// read address is determined in the first cycle, and the read completes in the
// second.
/// `GB_FETCHER_GET_TILE_T1`.
pub(crate) const FETCHER_GET_TILE_T1: u8 = 0;
/// `GB_FETCHER_GET_TILE_T2`.
pub(crate) const FETCHER_GET_TILE_T2: u8 = 1;
/// `GB_FETCHER_GET_TILE_DATA_LOWER_T1`.
pub(crate) const FETCHER_GET_TILE_DATA_LOWER_T1: u8 = 2;
/// `GB_FETCHER_GET_TILE_DATA_LOWER_T2`.
pub(crate) const FETCHER_GET_TILE_DATA_LOWER_T2: u8 = 3;
/// `GB_FETCHER_GET_TILE_DATA_HIGH_T1`.
pub(crate) const FETCHER_GET_TILE_DATA_HIGH_T1: u8 = 4;
/// `GB_FETCHER_GET_TILE_DATA_HIGH_T2`.
pub(crate) const FETCHER_GET_TILE_DATA_HIGH_T2: u8 = 5;
/// `GB_FETCHER_PUSH`.
pub(crate) const FETCHER_PUSH: u8 = 6;

/// `struct GB_color_s`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Color {
    /// Red.
    pub(crate) r: u8,
    /// Green.
    pub(crate) g: u8,
    /// Blue.
    pub(crate) b: u8,
}

/// `GB_palette_t`: the four shades of a DMG, darkest first, and the color of the
/// LCD when it is off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Palette {
    /// The colors.
    pub(crate) colors: [Color; 5],
}

const fn palette(c: [[u8; 3]; 5]) -> Palette {
    let mut colors = [Color { r: 0, g: 0, b: 0 }; 5];
    let mut i = 0;
    while i < 5 {
        colors[i] = Color { r: c[i][0], g: c[i][1], b: c[i][2] };
        i += 1;
    }
    Palette { colors }
}

/// `GB_PALETTE_GREY`.
pub(crate) const PALETTE_GREY: Palette = palette([
    [0x00, 0x00, 0x00],
    [0x55, 0x55, 0x55],
    [0xAA, 0xAA, 0xAA],
    [0xFF, 0xFF, 0xFF],
    [0xFF, 0xFF, 0xFF],
]);
/// `GB_PALETTE_DMG`.
pub(crate) const PALETTE_DMG: Palette = palette([
    [0x08, 0x18, 0x10],
    [0x39, 0x61, 0x39],
    [0x84, 0xA5, 0x63],
    [0xC6, 0xDE, 0x8C],
    [0xD2, 0xE6, 0xA6],
]);
/// `GB_PALETTE_MGB`.
pub(crate) const PALETTE_MGB: Palette = palette([
    [0x07, 0x10, 0x0E],
    [0x3A, 0x4C, 0x3A],
    [0x81, 0x8D, 0x66],
    [0xC2, 0xCE, 0x93],
    [0xCF, 0xDA, 0xAC],
]);
/// `GB_PALETTE_GBL`.
pub(crate) const PALETTE_GBL: Palette = palette([
    [0x0A, 0x1C, 0x15],
    [0x35, 0x78, 0x62],
    [0x56, 0xB4, 0x95],
    [0x7F, 0xE2, 0xC3],
    [0x91, 0xEA, 0xD0],
]);

/// `GB_vblank_type_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VblankType {
    /// An actual Vblank-triggered frame.
    #[default]
    NormalFrame,
    /// An artificial frame pushed while the LCD was off.
    LcdOff,
    /// An artificial frame pushed for some other reason.
    Artificial,
    /// A frame that would not render on actual hardware, but the screen should
    /// retain the previous frame.
    Repeat,
    // GB_VBLANK_TYPE_SKIPPED_FRAME is only for turbo mode, which is left out.
}

/// `GB_fifo_item_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FifoItem {
    /// Color, 0-3.
    pub(crate) pixel: u8,
    /// Palette, 0 - 7 (CGB); 0-1 in DMG (or just 0 for BG).
    pub(crate) palette: u8,
    /// Object priority: 0 in DMG, OAM index in CGB.
    pub(crate) priority: u8,
    /// For the object FIFO, the BG priority bit. For the BG FIFO, the CGB
    /// attributes priority bit.
    pub(crate) bg_priority: bool,
}

/// `GB_FIFO_LENGTH`.
pub(crate) const FIFO_LENGTH: usize = 8;

/// `GB_fifo_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fifo {
    /// The items, a ring.
    pub(crate) fifo: [FifoItem; FIFO_LENGTH],
    /// Where the next item is read.
    pub(crate) read_end: u8,
    /// How many items there are.
    pub(crate) size: u8,
}

/// `object_t`: one object in OAM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Object {
    /// Y + 16.
    pub(crate) y: u8,
    /// X + 8.
    pub(crate) x: u8,
    /// Tile index.
    pub(crate) tile: u8,
    /// Attributes.
    pub(crate) flags: u8,
}

/// `GB_palette_type_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PaletteType {
    /// `GB_PALETTE_NONE`.
    #[default]
    None,
    /// `GB_PALETTE_BACKGROUND`.
    Background,
    /// `GB_PALETTE_OAM`.
    Oam,
    /// `GB_PALETTE_AUTO`.
    Auto,
}

/// `GB_map_type_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MapType {
    /// `GB_MAP_AUTO`.
    #[default]
    Auto,
    /// `GB_MAP_9800`.
    Map9800,
    /// `GB_MAP_9C00`.
    Map9C00,
}

/// `GB_tileset_type_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TilesetType {
    /// `GB_TILESET_AUTO`.
    #[default]
    Auto,
    /// `GB_TILESET_8800`.
    Tileset8800,
    /// `GB_TILESET_8000`.
    Tileset8000,
}

/// `GB_oam_info_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OamInfo {
    /// The object's picture, 8 x 16 pixels.
    pub(crate) image: [u32; 128],
    /// X in OAM.
    pub(crate) x: u8,
    /// Y in OAM.
    pub(crate) y: u8,
    /// Tile index.
    pub(crate) tile: u8,
    /// Attributes.
    pub(crate) flags: u8,
    /// Its address in OAM.
    pub(crate) oam_addr: u16,
    /// Whether the 10-objects-per-line limit hides it.
    pub(crate) obscured_by_line_limit: bool,
}

/// `GB_color_correction_mode_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ColorCorrectionMode {
    /// `GB_COLOR_CORRECTION_DISABLED`.
    #[default]
    Disabled,
    /// `GB_COLOR_CORRECTION_CORRECT_CURVES`.
    CorrectCurves,
    /// `GB_COLOR_CORRECTION_MODERN_BALANCED`.
    ModernBalanced,
    /// `GB_COLOR_CORRECTION_MODERN_BOOST_CONTRAST`.
    ModernBoostContrast,
    /// `GB_COLOR_CORRECTION_REDUCE_CONTRAST`.
    ReduceContrast,
    /// `GB_COLOR_CORRECTION_LOW_CONTRAST`.
    LowContrast,
    /// `GB_COLOR_CORRECTION_MODERN_ACCURATE`.
    ModernAccurate,
}

impl Gb {
    /// Was the RGB-encode callback (`gb->rgb_encode_callback(gb, r, g, b)`): a
    /// pixel of [`Gb::screen`], with red in the low byte, then green, blue and
    /// 0xFF, so that `to_le_bytes` gives RGBA. Where SameBoy tests whether the
    /// callback is set, it is.
    pub(crate) const fn rgb_encode(&self, r: u8, g: u8, b: u8) -> u32 {
        u32::from_le_bytes([r, g, b, 0xFF])
    }

    /// `GB_display_sync(gb)`: `GB_display_run(gb, 0, true)`.
    pub(crate) fn display_sync(&mut self) {
        self.display_run(0, true);
    }
}

// display.c
impl Gb {
    /// `GB_update_dmg_palette`: the RGB colors of a monochrome console's four
    /// shades, and of its LCD when it is off.
    pub(crate) fn update_dmg_palette(&mut self) {
        let palette = self.dmg_palette.unwrap_or(PALETTE_GREY);
        if !self.is_cgb() {
            let c = palette.colors;
            let color = self.rgb_encode(c[3].r, c[3].g, c[3].b);
            self.object_palettes_rgb[4] = color;
            self.object_palettes_rgb[0] = color;
            self.background_palettes_rgb[0] = color;
            let color = self.rgb_encode(c[2].r, c[2].g, c[2].b);
            self.object_palettes_rgb[5] = color;
            self.object_palettes_rgb[1] = color;
            self.background_palettes_rgb[1] = color;
            let color = self.rgb_encode(c[1].r, c[1].g, c[1].b);
            self.object_palettes_rgb[6] = color;
            self.object_palettes_rgb[2] = color;
            self.background_palettes_rgb[2] = color;
            let color = self.rgb_encode(c[0].r, c[0].g, c[0].b);
            self.object_palettes_rgb[7] = color;
            self.object_palettes_rgb[3] = color;
            self.background_palettes_rgb[3] = color;

            // LCD off color
            self.background_palettes_rgb[4] = self.rgb_encode(c[4].r, c[4].g, c[4].b);
        }
    }

    /// `GB_set_palette`: `None` is SameBoy's NULL, which shows grey.
    pub(crate) fn set_palette(&mut self, palette: Option<Palette>) {
        self.dmg_palette = palette;
        self.update_dmg_palette();
    }

    /// `GB_get_palette`.
    pub(crate) fn get_palette(&self) -> Option<Palette> {
        self.dmg_palette
    }

    /// `GB_display_vblank`: a frame is finished. The frame is in `screen`, and
    /// `vblank_type` says what kind it is (it was the vblank callback's argument).
    pub(crate) fn display_vblank(&mut self, r#type: VblankType) {
        self.vblank_just_occured = true;
        self.cycles_since_vblank_callback = 0;
        self.lcd_disabled_outside_of_vblank = false;

        // Left out: the debugger's CPU usage counters, the Super Game Boy's render
        // and turbo mode's frame skipping.

        if self.is_cgb()
            && r#type == VblankType::NormalFrame
            && self.frame_repeat_countdown > 0
            && self.frame_skip_state == FRAMESKIP_LCD_TURNED_ON
        {
            self.handle_rumble();

            self.vblank_type = VblankType::Repeat;
            self.timing_sync();
            return;
        }

        let is_ppu_stopped = !self.is_cgb()
            && self.stopped
            && self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0;

        if !self.disable_rendering
            && ((self.io_registers[IO_LCDC as usize] & LCDC_ENABLE == 0 || is_ppu_stopped)
                || self.frame_skip_state == FRAMESKIP_LCD_TURNED_ON)
        {
            // LCD is off, set screen to white or black (if LCD is on in stop mode)
            let color = if self.is_cgb() {
                self.convert_rgb15(0x7FFF)
            } else if is_ppu_stopped {
                self.background_palettes_rgb[0]
            } else {
                self.background_palettes_rgb[4]
            };
            self.screen[..(WIDTH * LINES) as usize].fill(color);
        }

        // Left out: borders.
        self.handle_rumble();

        self.vblank_type = r#type;
        self.timing_sync();
    }

    /// `GB_convert_rgb15`: a CGB color (5 bits each of red, green and blue) as a
    /// pixel of `screen`, through the color correction mode and the light
    /// temperature. Borders are left out, so SameBoy's `for_border` is false.
    pub(crate) fn convert_rgb15(&mut self, color: u16) -> u32 {
        let mut r = (color & 0x1F) as u8;
        let mut g = ((color >> 5) & 0x1F) as u8;
        let mut b = ((color >> 10) & 0x1F) as u8;

        if self.color_correction_mode == ColorCorrectionMode::Disabled {
            r = scale_channel(r);
            g = scale_channel(g);
            b = scale_channel(b);
        } else {
            // Left out: the Super Game Boy's curve (there is no Super Game Boy, and
            // no border).
            let agb = self.model > Model::CgbE;
            r = if agb { scale_channel_with_curve_agb(r) } else { scale_channel_with_curve(r) };
            g = if agb { scale_channel_with_curve_agb(g) } else { scale_channel_with_curve(g) };
            b = if agb { scale_channel_with_curve_agb(b) } else { scale_channel_with_curve(b) };

            if self.color_correction_mode != ColorCorrectionMode::CorrectCurves {
                let mut new_r: u8;
                let mut new_g: u8;
                let mut new_b: u8;
                if g != b {
                    // Minor optimization
                    let mut gamma = 2.2;
                    if (self.color_correction_mode as u8)
                        < (ColorCorrectionMode::ReduceContrast as u8)
                    {
                        /* Don't use absolutely gamma-correct mixing for the high-contrast
                        modes, to prevent the blue hues from being too washed out */
                        gamma = 1.6;
                    }

                    let g = g as f64 / 255.0;
                    let b = b as f64 / 255.0;
                    new_g = if agb {
                        libm::round(
                            libm::pow(
                                (libm::pow(g, gamma) * 5.0 + libm::pow(b, gamma)) / 6.0,
                                1.0 / gamma,
                            ) * 255.0,
                        ) as u8
                    } else {
                        libm::round(
                            libm::pow(
                                (libm::pow(g, gamma) * 3.0 + libm::pow(b, gamma)) / 4.0,
                                1.0 / gamma,
                            ) * 255.0,
                        ) as u8
                    };
                } else {
                    new_g = g;
                }

                new_r = r;
                new_b = b;
                if self.color_correction_mode == ColorCorrectionMode::ReduceContrast {
                    r = new_r;
                    g = new_g;
                    b = new_b;

                    new_r = (new_r as u32 * 15 / 16 + (g as u32 + b as u32) / 32) as u8;
                    new_g = (new_g as u32 * 15 / 16 + (r as u32 + b as u32) / 32) as u8;
                    new_b = (new_b as u32 * 15 / 16 + (r as u32 + g as u32) / 32) as u8;

                    if agb {
                        new_r = (new_r as u32 * (224 - 20) / 255 + 20) as u8;
                        new_g = (new_g as u32 * (220 - 18) / 255 + 18) as u8;
                        new_b = (new_b as u32 * (216 - 16) / 255 + 16) as u8;
                    } else {
                        new_r = (new_r as u32 * (220 - 40) / 255 + 40) as u8;
                        new_g = (new_g as u32 * (224 - 36) / 255 + 36) as u8;
                        new_b = (new_b as u32 * (216 - 32) / 255 + 32) as u8;
                    }
                } else if self.color_correction_mode == ColorCorrectionMode::LowContrast {
                    r = new_r;
                    g = new_g;
                    b = new_b;

                    new_r = (new_r as u32 * 15 / 16 + (g as u32 + b as u32) / 32) as u8;
                    new_g = (new_g as u32 * 15 / 16 + (r as u32 + b as u32) / 32) as u8;
                    new_b = (new_b as u32 * 15 / 16 + (r as u32 + g as u32) / 32) as u8;

                    if agb {
                        new_r = (new_r as u32 * (167 - 27) / 255 + 27) as u8;
                        new_g = (new_g as u32 * (165 - 24) / 255 + 24) as u8;
                        new_b = (new_b as u32 * (157 - 22) / 255 + 22) as u8;
                    } else {
                        new_r = (new_r as u32 * (162 - 45) / 255 + 45) as u8;
                        new_g = (new_g as u32 * (167 - 41) / 255 + 41) as u8;
                        new_b = (new_b as u32 * (157 - 38) / 255 + 38) as u8;
                    }
                } else if self.color_correction_mode == ColorCorrectionMode::ModernBoostContrast {
                    let old_max = r.max(g.max(b));
                    let new_max = new_r.max(new_g.max(new_b));

                    if new_max != 0 {
                        new_r = (new_r as u32 * old_max as u32 / new_max as u32) as u8;
                        new_g = (new_g as u32 * old_max as u32 / new_max as u32) as u8;
                        new_b = (new_b as u32 * old_max as u32 / new_max as u32) as u8;
                    }

                    let old_min = r.min(g.min(b));
                    let new_min = new_r.min(new_g.min(new_b));

                    if new_min != 0xFF {
                        let old_range = 0xFF - old_min as i32;
                        let new_range = 0xFF - new_min as i32;
                        new_r = (0xFF - (0xFF - new_r as i32) * old_range / new_range) as u8;
                        new_g = (0xFF - (0xFF - new_g as i32) * old_range / new_range) as u8;
                        new_b = (0xFF - (0xFF - new_b as i32) * old_range / new_range) as u8;
                    }
                }
                r = new_r;
                g = new_g;
                b = new_b;
            }
        }

        if self.light_temperature != 0.0 {
            let mut light_r = 0.0;
            let mut light_g = 0.0;
            let mut light_b = 0.0;
            temperature_tint(self.light_temperature, &mut light_r, &mut light_g, &mut light_b);
            r = libm::round(light_r * r as f64) as u8;
            g = libm::round(light_g * g as f64) as u8;
            b = libm::round(light_b * b as f64) as u8;
        }

        self.rgb_encode(r, g, b)
    }

    /// `GB_palette_changed`: converts the CGB color at `index` (a byte offset
    /// into the palette data) again.
    pub(crate) fn palette_changed(&mut self, background_palette: bool, index: u8) {
        if !self.is_cgb() {
            return;
        }
        let palette_data = if background_palette {
            &self.background_palettes_data
        } else {
            &self.object_palettes_data
        };
        let color = palette_data[(index & !1) as usize] as u16
            | (palette_data[(index | 1) as usize] as u16) << 8;

        let rgb = self.convert_rgb15(color);
        if background_palette {
            self.background_palettes_rgb[(index / 2) as usize] = rgb;
        } else {
            self.object_palettes_rgb[(index / 2) as usize] = rgb;
        }
    }

    /// `GB_set_color_correction_mode`.
    pub(crate) fn set_color_correction_mode(&mut self, mode: ColorCorrectionMode) {
        self.color_correction_mode = mode;
        if self.is_cgb() {
            for i in 0..32 {
                self.palette_changed(false, i * 2);
                self.palette_changed(true, i * 2);
            }
        }
    }

    /// `GB_set_light_temperature`: -1.0 (blue) to 1.0 (red); 0.0 is none.
    pub(crate) fn set_light_temperature(&mut self, temperature: f64) {
        self.light_temperature = temperature;
        if self.is_cgb() {
            for i in 0..32 {
                self.palette_changed(false, i * 2);
                self.palette_changed(true, i * 2);
            }
        }
    }

    /// `wy_check`.
    fn wy_check(&mut self) {
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE == 0 {
            return;
        }

        let mut comparison = self.current_line;
        // SameBoy compares the 16-bit ly_for_comparison with (uint8_t)-1, which
        // is 0xFF, so 0xFFFF passes and its low byte is compared with WY.
        if (!self.is_cgb() || self.cgb_double_speed) && self.ly_for_comparison != 0xFF {
            comparison = self.ly_for_comparison as u8;
        }

        if (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0
            && self.io_registers[IO_WY as usize] == comparison
        {
            self.wy_triggered = true;
        }
    }

    /// `GB_STAT_update`: the LY=LYC bit, and the STAT interrupt on a rising edge
    /// of its line.
    pub(crate) fn stat_update(&mut self) {
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE == 0 {
            return;
        }
        if self.is_dma_active() && (self.io_registers[IO_STAT as usize] & 3) == 2 {
            self.io_registers[IO_STAT as usize] &= !3;
        }

        let previous_interrupt_line = self.stat_interrupt_line;
        /* Set LY=LYC bit */
        if self.ly_for_comparison != 0xFFFF || (self.model <= Model::CgbC && !self.cgb_double_speed)
        {
            if self.ly_for_comparison == self.io_registers[IO_LYC as usize] as u16 {
                self.lyc_interrupt_line = true;
                self.io_registers[IO_STAT as usize] |= 4;
            } else {
                if self.ly_for_comparison != 0xFFFF {
                    self.lyc_interrupt_line = false;
                }
                self.io_registers[IO_STAT as usize] &= !4;
            }
        }

        self.stat_interrupt_line = match self.mode_for_interrupt {
            0 => self.io_registers[IO_STAT as usize] & 8 != 0,
            1 => self.io_registers[IO_STAT as usize] & 0x10 != 0,
            2 => self.io_registers[IO_STAT as usize] & 0x20 != 0,
            _ => false,
        };

        /* User requested a LY=LYC interrupt and the LY=LYC bit is on */
        if (self.io_registers[IO_STAT as usize] & 0x40) != 0 && self.lyc_interrupt_line {
            self.stat_interrupt_line = true;
        }

        if self.stat_interrupt_line && !previous_interrupt_line {
            self.io_registers[IO_IF as usize] |= 2;
        }
    }

    /// `GB_lcd_off`.
    pub(crate) fn lcd_off(&mut self) {
        self.cycles_for_line = 0;
        self.display_state = 0;
        self.display_cycles = 0;
        /* When the LCD is disabled, state is constant */

        if self.hdma_on_hblank && (self.io_registers[IO_STAT as usize] & 3) != 0 {
            self.hdma_on = true;
        }

        /* When the LCD is off, LY is 0 and STAT mode is 0.  */
        self.io_registers[IO_LY as usize] = 0;
        self.io_registers[IO_STAT as usize] &= !3;

        self.oam_read_blocked = false;
        self.vram_read_blocked = false;
        self.oam_write_blocked = false;
        self.vram_write_blocked = false;
        self.cgb_palettes_blocked = false;

        self.current_line = 0;
        self.ly_for_comparison = 0;

        self.accessed_oam_row = 0xFF;
        self.wy_triggered = false;

        // Left out: the LCD line callback.
    }

    /// `oam_read`: what the PPU reads from OAM, which an OAM DMA can take over.
    fn oam_read(&mut self, addr: u8) -> u8 {
        if self.oam_ppu_blocked {
            return 0xFF;
        }
        if self.dma_current_dest <= 0xA0 && self.dma_current_dest > 0 {
            // TODO: what happens in the last and first M cycles?
            if self.hdma_in_progress {
                return self.read_oam(((self.hdma_current_src & !1) | (addr as u16 & 1)) as u8);
            }
            if self.dma_current_dest != 0xA0 {
                return self.oam[((self.dma_current_dest & !1) | (addr & 1)) as usize];
            }
        }
        self.oam[addr as usize]
    }

    /// `add_object_from_index`: one step of the OAM search (mode 2).
    fn add_object_from_index(&mut self, index: u32) {
        if !self.is_dma_active() || self.halted || self.stopped {
            self.mode2_y_bus = self.oam_read((index * 4) as u8);
            self.mode2_x_bus = self.oam_read((index * 4 + 1) as u8);
        }

        if self.n_visible_objs == 10 {
            return;
        }

        /* TODO: It appears that DMA blocks PPU access to OAM, but it needs verification. */
        /* CGB-0 to CGB-D: Halted DMA blocks Mode 2;
        Pre-CGB: Unit specific behavior, some units read FFs, some units read using
                 several different corruption pattterns. For simplicity, we emulate
                 FFs. */
        if self.is_dma_active() && (self.halted || self.stopped) && self.model < Model::CgbE {
            return;
        }

        if self.oam_ppu_blocked {
            return;
        }

        self.add_object_if_on_line(index);
    }

    /// `add_object_from_index` while no OAM DMA is active and the CPU does not
    /// block the PPU's reads of OAM: then `oam_read` is `oam[addr]`, as the DMA's
    /// destination (0xA1) is outside 1..=0xA0, and neither early return applies.
    #[inline(always)]
    fn add_object_from_index_unblocked(&mut self, index: u32) {
        self.mode2_y_bus = self.oam[index as usize * 4];
        self.mode2_x_bus = self.oam[index as usize * 4 + 1];
        if self.n_visible_objs == 10 {
            return;
        }
        self.add_object_if_on_line(index);
    }

    /// The end of `add_object_from_index`: adds the object whose Y and X are on
    /// the buses to the visible ones when it is on the current line.
    #[inline(always)]
    fn add_object_if_on_line(&mut self, index: u32) {
        let height_16 = (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_SIZE) != 0;
        let y = self.mode2_y_bus as i32 - 16;
        let current_line = self.current_line as i32;
        /* This reverse sorts the visible objects by location and priority */
        if y <= current_line && y + (if height_16 { 16 } else { 8 }) > current_line {
            let n = self.n_visible_objs as usize;
            let mut j = 0;
            while j < n {
                if self.objects_x[j] <= self.mode2_x_bus {
                    break;
                }
                j += 1;
            }
            self.visible_objs.copy_within(j..n, j + 1);
            self.objects_x.copy_within(j..n, j + 1);
            self.objects_y.copy_within(j..n, j + 1);
            self.visible_objs[j] = index as u8;
            self.objects_x[j] = self.mode2_x_bus;
            self.objects_y[j] = self.mode2_y_bus;
            self.n_visible_objs += 1;
        }
    }

    /// `render_pixel_if_possible`: pops a pixel from the FIFOs, mixes it and
    /// draws it.
    #[inline(always)]
    fn render_pixel_if_possible(&mut self) {
        let mut fifo_item: FifoItem;
        let mut oam_fifo_item = FifoItem::default();
        let mut draw_oam = false;
        let mut bg_enabled = true;
        let mut bg_priority: bool;

        // Rendering (including scrolling adjustment) does not occur as long as an object at x=0 is pending
        if self.n_visible_objs != 0
            && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN != 0 || self.is_cgb())
            && self.objects_x[self.n_visible_objs as usize - 1] == 0
        {
            return;
        }

        if fifo_size(&self.bg_fifo) == 0 {
            return;
        }

        if self.insert_bg_pixel {
            self.insert_bg_pixel = false;
            fifo_item = FifoItem::default();
        } else {
            fifo_item = fifo_pop(&mut self.bg_fifo);
        }
        bg_priority = fifo_item.bg_priority;

        if fifo_size(&self.oam_fifo) != 0 {
            oam_fifo_item = fifo_pop(&mut self.oam_fifo);
            if oam_fifo_item.pixel != 0
                && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN) != 0
                && !self.objects_disabled
            {
                draw_oam = true;
                bg_priority |= oam_fifo_item.bg_priority;
            }
        }

        // (gb->position_in_line + 16 < 8) is (gb->position_in_line < -8) in unsigned logic
        if self.position_in_line.wrapping_add(16) < 8 {
            if self.position_in_line == (-17i8) as u8 {
                self.position_in_line = (-16i8) as u8;
            } else if (self.position_in_line & 7) == (self.io_registers[IO_SCX as usize] & 7) {
                self.position_in_line = (-8i8) as u8;
            } else if self.window_is_being_fetched
                && (self.position_in_line & 7) == 6
                && (self.io_registers[IO_SCX as usize] & 7) == 7
            {
                // TODO: Why does this happen?
                self.position_in_line = (-8i8) as u8;
            } else if self.position_in_line == (-9i8) as u8 {
                self.position_in_line = (-16i8) as u8;
                return;
            } else {
                self.line_has_fractional_scrolling = true;
            }
        }

        self.window_is_being_fetched = false;

        /* Drop pixels for scrollings */
        // gb->sgb is NULL: there is no Super Game Boy.
        if self.position_in_line >= 160 || self.disable_rendering {
            self.position_in_line = self.position_in_line.wrapping_add(1);
            return;
        }

        /* Mixing */

        if (self.io_registers[IO_LCDC as usize] & LCDC_BG_EN) == 0 {
            if self.cgb_mode {
                bg_priority = false;
            } else {
                bg_enabled = false;
            }
        }

        if self.background_disabled {
            bg_enabled = false;
            fifo_item = FifoItem::default();
        }

        // Left out: the Super Game Boy's screen buffer and the ICD pixel callback.
        let dest = self.lcd_x as usize + self.current_line as usize * WIDTH as usize;

        let mut bg_pixel = if bg_enabled { fifo_item.pixel } else { 0 };
        if bg_pixel != 0 && bg_priority {
            draw_oam = false;
        }
        if self.cgb_palettes_ppu_blocked {
            self.screen[dest] = self.rgb_encode(0, 0, 0);
        } else if draw_oam {
            let mut pixel = oam_fifo_item.pixel;
            if !self.cgb_mode {
                /* Todo: Verify access timings */
                let register = if oam_fifo_item.palette != 0 { IO_OBP1 } else { IO_OBP0 };
                pixel = (self.io_registers[register as usize] >> (pixel << 1)) & 3;
            }
            self.screen[dest] =
                self.object_palettes_rgb[(oam_fifo_item.palette * 4 + pixel) as usize];
        } else {
            if !self.cgb_mode {
                bg_pixel = (self.io_registers[IO_BGP as usize] >> (bg_pixel << 1)) & 3;
            }
            self.screen[dest] =
                self.background_palettes_rgb[(fifo_item.palette * 4 + bg_pixel) as usize];
        }

        self.position_in_line = self.position_in_line.wrapping_add(1);
        self.lcd_x = self.lcd_x.wrapping_add(1);
    }

    /// `dma_sync`: runs the OAM DMA up to the PPU's current time, so that a
    /// conflicting read sees what the DMA did so far.
    fn dma_sync(&mut self, cycles: &mut u32) {
        if self.is_dma_active() {
            let mut offset = cycles.wrapping_sub(self.display_cycles as u32); // Time passed in 8MHz ticks
            if offset != 0 {
                *cycles = self.display_cycles as u32;
                if !self.cgb_double_speed {
                    offset >>= 1; // Convert to T-cycles
                }
                let old = self.dma_cycles as u32;
                self.dma_cycles = offset as u16;
                self.dma_run();
                self.dma_cycles = old.wrapping_sub(offset) as u16;
            }
        }
    }

    /// `fetcher_y`.
    fn fetcher_y(&mut self) -> u8 {
        if self.wx_triggered {
            self.window_y
        } else {
            self.current_line.wrapping_add(self.io_registers[IO_SCY as usize])
        }
    }

    /// `vram_read`: what the PPU reads from VRAM, which an HDMA or an OAM DMA
    /// from VRAM can take over.
    fn vram_read(&mut self, mut addr: u16) -> u8 {
        if self.vram_ppu_blocked {
            return 0xFF;
        }
        if self.hdma_in_progress {
            self.addr_for_hdma_conflict = addr;
            return 0;
        }
        // TODO: what if both?
        else if self.dma_current_dest <= 0xA0
            && self.dma_current_dest > 0
            && (self.dma_current_src & 0xE000) == 0x8000
        {
            // TODO: what happens in the last and first M cycles?
            // DMAing from VRAM!
            /* TODO: AGS has its own, very different pattern, but AGS is not currently a supported model */
            /* TODO: Research this when researching odd modes */
            /* TODO: probably not 100% on the first few reads during halt/stop modes*/
            let offset: u16 = 1 - (self.halted || self.stopped) as u16;
            if self.is_cgb() {
                if self.dma_ppu_vram_conflict {
                    addr = (self.dma_ppu_vram_conflict_addr & 0x1FFF) | (addr & 0x2000);
                } else if self.dma_cycles_modulo != 0 && !self.halted && !self.stopped {
                    addr &= 0x2000;
                    addr |= self.dma_current_src.wrapping_sub(offset) & 0x1FFF;
                } else {
                    addr &= 0x2000 | (self.dma_current_src.wrapping_sub(offset) & 0x1FFF);
                    self.dma_ppu_vram_conflict_addr = addr;
                    self.dma_ppu_vram_conflict = !self.halted && !self.stopped;
                }
            } else {
                addr |= self.dma_current_src.wrapping_sub(offset) & 0x1FFF;
            }
            let value =
                self.vram[((addr & 0x1FFF) | if self.cgb_vram_bank { 0x2000 } else { 0 }) as usize];
            let index = (self.dma_current_dest as u16 - offset) as usize;
            if index < self.oam.len() {
                self.oam[index] = value;
            } else {
                // SameBoy writes oam[0xA0] (DMA at its end while halted or stopped),
                // which is past the array, in background_palettes_data[0].
                self.background_palettes_data[index - self.oam.len()] = value;
            }
        }
        self.vram[addr as usize]
    }

    /// `data_for_tile_sel_glitch`.
    fn data_for_tile_sel_glitch(&mut self, should_use: &mut bool, cgb_d_glitch: &mut bool) -> u8 {
        /*
        Based on Matt Currie's research here:
        https://github.com/mattcurrie/mealybug-tearoom-tests/blob/master/the-comprehensive-game-boy-ppu-documentation.md#tile_sel-bit-4
        */
        *should_use = true;
        *cgb_d_glitch = false;

        if self.last_tileset {
            if self.model != Model::CgbD {
                *should_use = (self.current_tile & 0x80) == 0;
                return self.current_tile;
            }
            *cgb_d_glitch = true;
            *should_use = false;
            self.last_tile_data_address &= !0x1000;
            if self.fetcher_state == FETCHER_GET_TILE_DATA_LOWER_T2 {
                *cgb_d_glitch = true;
                return 0;
            }
            return 0;
        }
        self.data_for_sel_glitch
    }

    /// `GB_update_wx_glitch`.
    pub(crate) fn update_wx_glitch(&mut self) {
        if !self.is_cgb() {
            return;
        }
        if (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) == 0 || !self.wy_triggered {
            self.cgb_wx_glitch = false;
            return;
        }
        if self.io_registers[IO_WX as usize] == 0 {
            // (gb->position_in_line + 16 <= 8) is (gb->position_in_line <= -8) in unsigned
            self.cgb_wx_glitch = self.position_in_line.wrapping_add(16) <= 8
                || (self.position_in_line == (-7i8) as u8 && self.line_has_fractional_scrolling);
            return;
        }
        self.cgb_wx_glitch =
            self.position_in_line.wrapping_add(7).wrapping_add(self.window_is_being_fetched as u8)
                == self.io_registers[IO_WX as usize];
    }

    /// `advance_fetcher_state_machine`: one T-cycle of the background and window
    /// fetcher.
    fn advance_fetcher_state_machine(&mut self, cycles: &mut u32) {
        // GB_FETCHER_GET_TILE_DATA_HIGH_T2 falls through to GB_FETCHER_PUSH, which
        // is also the default.
        let mut push = false;
        match self.fetcher_state {
            FETCHER_GET_TILE_T1 => {
                self.update_wx_glitch();
                let mut map: u16 = 0x1800;

                if (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) == 0 {
                    self.wx_triggered = false;
                }

                if (self.io_registers[IO_LCDC as usize] & LCDC_BG_MAP != 0 && !self.wx_triggered)
                    || (self.io_registers[IO_LCDC as usize] & LCDC_WIN_MAP != 0
                        && self.wx_triggered)
                {
                    map = 0x1C00;
                }

                let y = self.fetcher_y();
                let x: u8 = if self.wx_triggered {
                    self.window_tile_x
                } else if self.position_in_line.wrapping_add(16) < 8 {
                    self.io_registers[IO_SCX as usize] >> 3
                } else {
                    (((self.io_registers[IO_SCX as usize] as u32
                        + self.position_in_line as u32
                        + 8
                        - (self.is_cgb() && !self.during_object_fetch) as u32)
                        / 8)
                        & 0x1F) as u8
                };
                if self.model > Model::CgbC {
                    /* This value is cached on the CGB-D and newer, so it cannot be used to mix tiles together */
                    self.fetcher_y = y;
                }
                self.last_tile_index_address = map + x as u16 + (y / 8) as u16 * 32;
                self.fetcher_state += 1;
            }
            FETCHER_GET_TILE_T2 => {
                if self.cgb_wx_glitch {
                    self.fetcher_state += 1;
                    return;
                }
                self.dma_sync(cycles);
                self.current_tile = self.vram_read(self.last_tile_index_address);
                if self.is_cgb() {
                    /* The CGB actually accesses both the tile index AND the attributes in the same T-cycle.
                    This probably means the CGB has a 16-bit data bus for the VRAM. */
                    self.current_tile_attributes =
                        self.vram_read(self.last_tile_index_address.wrapping_add(0x2000));
                }
                self.fetcher_state += 1;
            }
            FETCHER_GET_TILE_DATA_LOWER_T1 => {
                self.update_wx_glitch();

                let mut y_flip = 0;
                let mut tile_address: u16;
                let y = if self.model > Model::CgbC { self.fetcher_y } else { self.fetcher_y() };

                self.last_tileset = self.io_registers[IO_LCDC as usize] & LCDC_TILE_SEL != 0;
                if self.last_tileset {
                    tile_address = self.current_tile as u16 * 0x10;
                } else {
                    tile_address = ((self.current_tile as i8 as i32) * 0x10 + 0x1000) as u16;
                }
                if self.current_tile_attributes & 8 != 0 {
                    tile_address += 0x2000;
                }
                if self.current_tile_attributes & 0x40 != 0 {
                    y_flip = 0x7;
                }
                self.last_tile_data_address = tile_address + (((y & 7) ^ y_flip) as u16) * 2;
                self.fetcher_state += 1;
            }
            FETCHER_GET_TILE_DATA_LOWER_T2 => {
                if self.cgb_wx_glitch {
                    self.current_tile_data[0] = self.current_tile_data[1];
                    self.fetcher_state += 1;
                    return;
                }
                self.dma_sync(cycles);
                let mut use_glitched = false;
                let mut cgb_d_glitch = false;
                if self.tile_sel_glitch {
                    self.current_tile_data[0] =
                        self.data_for_tile_sel_glitch(&mut use_glitched, &mut cgb_d_glitch);
                }
                if !use_glitched {
                    self.current_tile_data[0] = self.vram_read(self.last_tile_data_address);
                }
                if self.last_tileset && self.tile_sel_glitch {
                    self.data_for_sel_glitch = self.vram_read(self.last_tile_data_address);
                } else if cgb_d_glitch {
                    self.data_for_sel_glitch =
                        self.vram_read(self.last_tile_data_address & !0x1000);
                }
                self.fetcher_state += 1;
            }
            FETCHER_GET_TILE_DATA_HIGH_T1 => {
                self.update_wx_glitch();

                let mut tile_address: u16;
                let y = if self.model > Model::CgbC { self.fetcher_y } else { self.fetcher_y() };

                self.last_tileset = self.io_registers[IO_LCDC as usize] & LCDC_TILE_SEL != 0;
                if self.last_tileset {
                    tile_address = self.current_tile as u16 * 0x10;
                } else {
                    tile_address = ((self.current_tile as i8 as i32) * 0x10 + 0x1000) as u16;
                }
                if self.current_tile_attributes & 8 != 0 {
                    tile_address += 0x2000;
                }
                let mut y_flip = 0;
                if self.current_tile_attributes & 0x40 != 0 {
                    y_flip = 0x7;
                }
                self.last_tile_data_address = tile_address + (((y & 7) ^ y_flip) as u16) * 2 + 1;
                self.fetcher_state += 1;
            }
            FETCHER_GET_TILE_DATA_HIGH_T2 => {
                if self.cgb_wx_glitch {
                    self.current_tile_data[1] = self.current_tile_data[0];
                    self.fetcher_state += 1;
                    if self.wx_triggered {
                        self.window_tile_x = self.window_tile_x.wrapping_add(1);
                        self.window_tile_x &= 0x1F;
                    }
                    return;
                }
                self.dma_sync(cycles);
                let mut use_glitched = false;
                let mut cgb_d_glitch = false;
                if self.tile_sel_glitch {
                    self.current_tile_data[1] =
                        self.data_for_tile_sel_glitch(&mut use_glitched, &mut cgb_d_glitch);
                    if cgb_d_glitch {
                        self.last_tile_data_address = self.last_tile_data_address.wrapping_sub(1);
                    }
                }
                if !use_glitched {
                    self.current_tile_data[1] = self.vram_read(self.last_tile_data_address);
                    self.data_for_sel_glitch = self.current_tile_data[1];
                }
                if self.last_tileset && self.tile_sel_glitch {
                    self.data_for_sel_glitch = self.vram_read(self.last_tile_data_address);
                } else if cgb_d_glitch {
                    // As in SameBoy, this masks tile_sel_glitch (a bool), so it reads
                    // VRAM address 1 or 2.
                    self.data_for_sel_glitch =
                        self.vram_read((self.tile_sel_glitch as u16 & !0x1000) + 1);
                }
                if self.wx_triggered {
                    self.window_tile_x = self.window_tile_x.wrapping_add(1);
                    self.window_tile_x &= 0x1F;
                }
                // fallthrough
                push = true;
            }
            _ => push = true,
        }

        if push {
            self.fetcher_state = FETCHER_PUSH;
            if fifo_size(&self.bg_fifo) > 0 {
                return;
            }

            if self.wy_triggered
                && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) == 0
                && !self.is_cgb()
                && !self.disable_window_pixel_insertion_glitch
            {
                /* See https://github.com/LIJI32/SameBoy/issues/278 for documentation */
                let mut logical_position = self.position_in_line.wrapping_add(7);
                if logical_position > 167 {
                    logical_position = 0;
                }
                if self.io_registers[IO_WX as usize] == logical_position {
                    self.bg_fifo.read_end = self.bg_fifo.read_end.wrapping_sub(1);
                    self.bg_fifo.read_end &= (FIFO_LENGTH - 1) as u8;
                    self.bg_fifo.fifo[self.bg_fifo.read_end as usize] = FifoItem::default();
                    self.bg_fifo.size = 1;
                    return;
                }
            }

            fifo_push_bg_row(
                &mut self.bg_fifo,
                self.current_tile_data[0],
                self.current_tile_data[1],
                self.current_tile_attributes & 7,
                self.current_tile_attributes & 0x80 != 0,
                self.current_tile_attributes & 0x20 != 0,
            );
            self.fetcher_state = FETCHER_GET_TILE_T1;
        }
    }

    /// `get_object_line_address`: the VRAM address of an object's row on the
    /// current line.
    fn get_object_line_address(&mut self, y: u8, tile: u8, flags: u8) -> u16 {
        let height_16 = (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_SIZE) != 0; /* Todo: Which T-cycle actually reads this? */
        let mut tile_y = self.current_line.wrapping_sub(y) & if height_16 { 0xF } else { 7 };

        if flags & 0x40 != 0 {
            /* Flip Y */
            tile_y ^= if height_16 { 0xF } else { 7 };
        }

        /* Todo: I'm not 100% sure an access to OAM can't trigger the OAM bug while we're accessing this */
        let mut line_address =
            (if height_16 { tile & 0xFE } else { tile }) as u16 * 0x10 + tile_y as u16 * 2;

        if self.cgb_mode && (flags & 0x8) != 0 {
            /* Use VRAM bank 2 */
            line_address += 0x2000;
        }
        line_address
    }

    /// `get_tile_data`: a background tile's row, for the batched renderer.
    fn get_tile_data(
        &self,
        tile_x: u8,
        y: u8,
        map: u16,
        attributes: &mut u8,
        data0: &mut u8,
        data1: &mut u8,
    ) {
        let index = map as usize + (tile_x & 0x1F) as usize + (y / 8) as usize * 32;
        let current_tile = self.vram[index];
        *attributes = if self.is_cgb() { self.vram[0x2000 + index] } else { 0 };

        let mut tile_address: u16 = if self.io_registers[IO_LCDC as usize] & LCDC_TILE_SEL != 0 {
            current_tile as u16 * 0x10
        } else {
            ((current_tile as i8 as i32) * 0x10 + 0x1000) as u16
        };
        if *attributes & 8 != 0 {
            tile_address += 0x2000;
        }
        let mut y_flip = 0;
        if *attributes & 0x40 != 0 {
            y_flip = 0x7;
        }

        let row = tile_address as usize + (((y & 7) ^ y_flip) as usize) * 2;
        *data0 = self.vram[row];
        *data1 = self.vram[row + 1];

        if *attributes & 0x20 != 0 {
            *data0 = flip(*data0);
            *data1 = flip(*data1);
        }
    }

    /// `render_line`: draws a whole line at once, for a mode 3 whose timing is
    /// known in advance (see `mode3_batching_length`).
    ///
    /// SameBoy's code, with the pixels that one tile's row gives drawn as one run.
    /// Nothing else runs during the call, so the registers, VRAM and OAM it reads
    /// stay as they are: the colors of the line's palettes are looked up once,
    /// with BGP and OBP0/1 applied as SameBoy applies them to each pixel, and a run
    /// ends at the pixel where SameBoy's check of each pixel would start the
    /// window (WX - 7). A line without object pixels skips the mixing, which
    /// would choose the background for each pixel. The tiles fetched, the window
    /// and the state left are SameBoy's. [`Gb::render_line_exact`] is SameBoy's
    /// code as it is, and a test compares the two.
    fn render_line(&mut self) {
        #[cfg(test)]
        if !shortcuts() {
            self.render_line_exact();
            return;
        }
        #[cfg(test)]
        DRAWN.with(|drawn| drawn.set(drawn.get() + 1));
        if self.disable_rendering {
            return;
        }
        // gb->screen is never NULL here.
        if self.current_line > 144 {
            return; // Corrupt save state
        }

        // allocate extra to avoid per pixel checks; all empty unless objects are drawn
        let mut object_buffer = [ObjectPixel::default(); 160 + 16];
        let mut any_object = false;

        if self.n_visible_objs != 0
            && !self.objects_disabled
            && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN) != 0
        {
            while self.n_visible_objs != 0 {
                let object_index = self.visible_objs[self.n_visible_objs as usize - 1] as usize;
                let priority: u32 =
                    if self.object_priority == OBJECT_PRIORITY_X { 0 } else { object_index as u32 };
                let object = Object {
                    y: self.oam[object_index * 4],
                    x: self.oam[object_index * 4 + 1],
                    tile: self.oam[object_index * 4 + 2],
                    flags: self.oam[object_index * 4 + 3],
                };
                self.n_visible_objs -= 1;

                let line_address =
                    self.get_object_line_address(object.y, object.tile, object.flags);
                let mut data0 = self.vram[line_address as usize];
                let mut data1 = self.vram[line_address as usize + 1];
                if self.n_visible_objs == 0 {
                    self.data_for_sel_glitch = data1;
                }
                if object.flags & 0x20 != 0 {
                    data0 = flip(data0);
                    data1 = flip(data1);
                }

                if object.x >= 168 {
                    continue;
                }
                for p in &mut object_buffer[object.x as usize..object.x as usize + 8] {
                    let pixel = (data0 >> 7) | ((data1 >> 7) << 1);
                    data0 <<= 1;
                    data1 <<= 1;
                    if pixel != 0 && (p.pixel == 0 || priority < p.priority as u32) {
                        any_object = true;
                        p.pixel = pixel & 3;
                        p.priority = (priority & 0x3F) as u8;

                        if self.cgb_mode {
                            p.palette = object.flags & 0x7;
                        } else {
                            p.palette = (object.flags & 0x10) >> 4;
                        }
                        p.bg_priority = object.flags & 0x80 != 0;
                    }
                }
            }
        }

        let lcdc = self.io_registers[IO_LCDC as usize];
        let start = WIDTH as usize * self.current_line as usize;
        let mut line = [0u32; WIDTH as usize];

        // object_palettes_rgb[pixel + palette * 4], the pixel through OBP0 or
        // OBP1 outside CGB mode, at [palette * 4 + the object's pixel].
        let mut dmg_object_colors = [0u32; 32];
        let object_colors: &[u32; 32] = if self.cgb_mode {
            &self.object_palettes_rgb
        } else {
            if any_object {
                for palette in 0..2 {
                    let obp = self.io_registers[(IO_OBP0 + palette) as usize];
                    for pixel in 0..4 {
                        let mapped = (obp >> (pixel << 1)) & 3;
                        dmg_object_colors[(palette * 4 + pixel) as usize] =
                            self.object_palettes_rgb[(mapped + palette * 4) as usize];
                    }
                }
            }
            &dmg_object_colors
        };

        if self.background_disabled || (!self.cgb_mode && (lcdc & LCDC_BG_EN) == 0) {
            let bg = self.background_palettes_rgb
                [if self.cgb_mode { 0 } else { (self.io_registers[IO_BGP as usize] & 3) as usize }];
            if any_object {
                for (dot, object) in line.iter_mut().zip(&object_buffer[8..]) {
                    *dot = if object.pixel != 0 {
                        object_colors[(object.palette * 4 + object.pixel) as usize]
                    } else {
                        bg
                    };
                }
            } else {
                line.fill(bg);
            }
            self.screen[start..start + WIDTH as usize].copy_from_slice(&line);
            return;
        }

        // background_palettes_rgb[pixel + (attributes & 7) * 4], the pixel through
        // BGP outside CGB mode, at [(attributes & 7) * 4 + the tile's pixel]. Only a
        // CGB reads attributes.
        let mut dmg_bg_colors = [0u32; 32];
        let background_colors: &[u32; 32] = if self.cgb_mode {
            &self.background_palettes_rgb
        } else {
            let bgp = self.io_registers[IO_BGP as usize];
            for palette in 0..if self.is_cgb() { 8 } else { 1 } {
                for pixel in 0..4 {
                    let mapped = (bgp >> (pixel << 1)) & 3;
                    dmg_bg_colors[(palette * 4 + pixel) as usize] =
                        self.background_palettes_rgb[(mapped + palette * 4) as usize];
                }
            }
            &dmg_bg_colors
        };
        let colors = LineColors {
            background: background_colors,
            object: object_colors,
            objects: if any_object { Some(&object_buffer) } else { None },
            bg_enabled: (lcdc & LCDC_BG_EN) != 0,
        };

        let mut pixels: usize = 0;
        let mut tile_x = self.io_registers[IO_SCX as usize] / 8;
        let fractional_scroll = self.io_registers[IO_SCX as usize] & 7;
        let mut map: u16 = if lcdc & LCDC_BG_MAP != 0 { 0x1C00 } else { 0x1800 };
        let mut y = self.current_line.wrapping_add(self.io_registers[IO_SCY as usize]);
        let mut attributes = 0;
        let mut data0 = 0;
        let mut data1 = 0;
        self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);

        // SameBoy checks before each pixel whether WX == pixels + 7.
        let wx = self.io_registers[IO_WX as usize] as usize;
        let mut window_at = if self.wy_triggered && (lcdc & LCDC_WIN_ENABLE) != 0 && wx >= 7 {
            wx - 7
        } else {
            usize::MAX
        };
        // Draws up to `count` pixels of the tile's row, and stops before the one
        // where the window starts: then it returns true (`goto activate_window`).
        let run = |line: &mut [u32; WIDTH as usize],
                   pixels: &mut usize,
                   count: usize,
                   window_at: usize,
                   data0: u8,
                   data1: u8,
                   attributes: u8| {
            let drawn = if (*pixels..*pixels + count).contains(&window_at) {
                window_at - *pixels
            } else {
                count
            };
            colors.draw(line, *pixels, drawn, data0, data1, attributes);
            *pixels += drawn;
            drawn < count
        };

        // First 1-8 pixels
        let mut activate_window = run(
            &mut line,
            &mut pixels,
            8 - fractional_scroll as usize,
            window_at,
            data0 << fractional_scroll,
            data1 << fractional_scroll,
            attributes,
        );
        loop {
            if activate_window {
                // activate_window:
                activate_window = false;
                window_at = usize::MAX;
                map = if lcdc & LCDC_WIN_MAP != 0 { 0x1C00 } else { 0x1800 };
                tile_x = 0xFF; // -1
                self.window_y = self.window_y.wrapping_add(1);
                y = self.window_y;
            }
            tile_x = tile_x.wrapping_add(1);

            while pixels < 160 - 8 {
                self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
                if run(&mut line, &mut pixels, 8, window_at, data0, data1, attributes) {
                    activate_window = true;
                    break;
                }
                tile_x = tile_x.wrapping_add(1);
            }
            if activate_window {
                continue;
            }

            self.fetcher_state = ((160 - pixels) & 7) as u8;
            self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
            let rest = 160 - pixels;
            if run(&mut line, &mut pixels, rest, window_at, data0, data1, attributes) {
                activate_window = true;
                continue;
            }
            break;
        }
        tile_x = tile_x.wrapping_add(1);

        let mut data0 = 0;
        let mut data1 = 0;
        self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
        self.current_tile_data = [data0, data1];
        self.screen[start..start + WIDTH as usize].copy_from_slice(&line);
    }

    /// SameBoy's `render_line` as it is, which [`Gb::render_line`] draws faster;
    /// for the test that compares the two.
    #[cfg(test)]
    fn render_line_exact(&mut self) {
        if self.disable_rendering {
            return;
        }
        // gb->screen is never NULL here.
        if self.current_line > 144 {
            return; // Corrupt save state
        }

        // allocate extra to avoid per pixel checks; all empty unless objects are drawn
        let mut object_buffer = [ObjectPixel::default(); 160 + 16];

        if self.n_visible_objs != 0
            && !self.objects_disabled
            && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN) != 0
        {
            while self.n_visible_objs != 0 {
                let object_index = self.visible_objs[self.n_visible_objs as usize - 1] as usize;
                let priority: u32 =
                    if self.object_priority == OBJECT_PRIORITY_X { 0 } else { object_index as u32 };
                let object = Object {
                    y: self.oam[object_index * 4],
                    x: self.oam[object_index * 4 + 1],
                    tile: self.oam[object_index * 4 + 2],
                    flags: self.oam[object_index * 4 + 3],
                };
                self.n_visible_objs -= 1;

                let line_address =
                    self.get_object_line_address(object.y, object.tile, object.flags);
                let mut data0 = self.vram[line_address as usize];
                let mut data1 = self.vram[line_address as usize + 1];
                if self.n_visible_objs == 0 {
                    self.data_for_sel_glitch = data1;
                }
                if object.flags & 0x20 != 0 {
                    data0 = flip(data0);
                    data1 = flip(data1);
                }

                if object.x >= 168 {
                    continue;
                }
                for p in &mut object_buffer[object.x as usize..object.x as usize + 8] {
                    let pixel = (data0 >> 7) | ((data1 >> 7) << 1);
                    data0 <<= 1;
                    data1 <<= 1;
                    if pixel != 0 && (p.pixel == 0 || priority < p.priority as u32) {
                        p.pixel = pixel & 3;
                        p.priority = (priority & 0x3F) as u8;

                        if self.cgb_mode {
                            p.palette = object.flags & 0x7;
                        } else {
                            p.palette = (object.flags & 0x10) >> 4;
                        }
                        p.bg_priority = object.flags & 0x80 != 0;
                    }
                }
            }
        }

        let mut p = WIDTH as usize * self.current_line as usize;
        let mut object_buffer_pointer = 8;

        if self.background_disabled
            || (!self.cgb_mode && (self.io_registers[IO_LCDC as usize] & LCDC_BG_EN) == 0)
        {
            let bg = self.background_palettes_rgb
                [if self.cgb_mode { 0 } else { (self.io_registers[IO_BGP as usize] & 3) as usize }];
            for _ in 0..160 {
                let object = object_buffer[object_buffer_pointer];
                if object.pixel != 0 {
                    let mut pixel = object.pixel;
                    if !self.cgb_mode {
                        pixel = (self.io_registers[(IO_OBP0 + object.palette) as usize]
                            >> (pixel << 1))
                            & 3;
                    }
                    self.screen[p] =
                        self.object_palettes_rgb[(pixel + (object.palette & 7) * 4) as usize];
                } else {
                    self.screen[p] = bg;
                }
                p += 1;
                object_buffer_pointer += 1;
            }
            return;
        }

        let mut pixels: u32 = 0;
        let mut tile_x = self.io_registers[IO_SCX as usize] / 8;
        let fractional_scroll = self.io_registers[IO_SCX as usize] & 7;
        let mut map: u16 = 0x1800;
        if self.io_registers[IO_LCDC as usize] & LCDC_BG_MAP != 0 {
            map = 0x1C00;
        }
        let mut y = self.current_line.wrapping_add(self.io_registers[IO_SCY as usize]);
        let mut attributes = 0;
        let mut data0 = 0;
        let mut data1 = 0;
        self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);

        // SameBoy's DO_PIXEL.
        macro_rules! do_pixel {
            () => {
                let mut pixel = (data0 >> 7) | ((data1 >> 7) << 1);
                data0 <<= 1;
                data1 <<= 1;

                let object = object_buffer[object_buffer_pointer];
                if object.pixel != 0
                    && (pixel == 0
                        || !(object.bg_priority || (attributes & 0x80) != 0)
                        || (self.io_registers[IO_LCDC as usize] & LCDC_BG_EN) == 0)
                {
                    pixel = object.pixel;
                    if !self.cgb_mode {
                        pixel = (self.io_registers[(IO_OBP0 + object.palette) as usize]
                            >> (pixel << 1))
                            & 3;
                    }
                    self.screen[p] =
                        self.object_palettes_rgb[(pixel + (object.palette & 7) * 4) as usize];
                } else {
                    if !self.cgb_mode {
                        pixel = (self.io_registers[IO_BGP as usize] >> (pixel << 1)) & 3;
                    }
                    self.screen[p] =
                        self.background_palettes_rgb[(pixel + (attributes & 7) * 4) as usize];
                }
                p += 1;
                pixels += 1;
                object_buffer_pointer += 1;
            };
        }

        // First 1-8 pixels
        data0 <<= fractional_scroll;
        data1 <<= fractional_scroll;
        let mut check_window =
            self.wy_triggered && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0;
        // SameBoy's `goto activate_window` from the later loops jumps into this
        // first loop, activates the window and breaks out of it; here each loop
        // breaks out with activate_window set, and the outer loop starts over
        // after the first one.
        let mut activate_window = false;
        for _ in fractional_scroll..8 {
            if check_window && self.io_registers[IO_WX as usize] as u32 == pixels + 7 {
                activate_window = true;
                break;
            }
            do_pixel!();
        }
        loop {
            if activate_window {
                // activate_window:
                activate_window = false;
                check_window = false;
                map = if self.io_registers[IO_LCDC as usize] & LCDC_WIN_MAP != 0 {
                    0x1C00
                } else {
                    0x1800
                };
                tile_x = 0xFF; // -1
                self.window_y = self.window_y.wrapping_add(1);
                y = self.window_y;
            }
            tile_x = tile_x.wrapping_add(1);

            while pixels < 160 - 8 {
                self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
                for _ in 0..8 {
                    if check_window && self.io_registers[IO_WX as usize] as u32 == pixels + 7 {
                        activate_window = true;
                        break;
                    }
                    do_pixel!();
                }
                if activate_window {
                    break;
                }
                tile_x = tile_x.wrapping_add(1);
            }
            if activate_window {
                continue;
            }

            self.fetcher_state = ((160 - pixels) & 7) as u8;
            self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
            while pixels < 160 {
                if check_window && self.io_registers[IO_WX as usize] as u32 == pixels + 7 {
                    activate_window = true;
                    break;
                }
                do_pixel!();
            }
            if activate_window {
                continue;
            }
            break;
        }
        tile_x = tile_x.wrapping_add(1);

        let mut data0 = 0;
        let mut data1 = 0;
        self.get_tile_data(tile_x, y, map, &mut attributes, &mut data0, &mut data1);
        self.current_tile_data = [data0, data1];
    }

    /// `mode3_batching_length`: how long mode 3 takes when it can be drawn at
    /// once by `render_line`, or 0 when it cannot.
    fn mode3_batching_length(&mut self) -> u16 {
        if self.position_in_line != (-16i8) as u8 {
            return 0;
        }
        // GB_MODEL_NO_SFC_BIT is 0: there is no Super Game Boy.
        if self.hdma_on {
            return 0;
        }
        if self.stopped {
            return 0;
        }
        if self.is_dma_active() {
            return 0;
        }
        if self.wx_triggered {
            return 0;
        }
        if self.wy_triggered {
            if self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE != 0 {
                let wx = self.io_registers[IO_WX as usize];
                if wx < 7 || wx == 166 || wx == 167 {
                    return 0;
                }
            } else if self.io_registers[IO_WX as usize] < 167 && !self.is_cgb() {
                return 0;
            }
        }

        // No objects or window, timing is trivial
        if self.n_visible_objs == 0
            && !(self.wy_triggered && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0)
        {
            return 167 + (self.io_registers[IO_SCX as usize] & 7) as u16;
        }

        if self.hdma_on_hblank {
            return 0;
        }

        // 300 is a bit more than the maximum Mode 3 length

        // No HBlank interrupt
        if self.io_registers[IO_STAT as usize] & 0x8 == 0 {
            return 300;
        }
        // No STAT interrupt requested
        if self.interrupt_enable & 2 == 0 {
            return 300;
        }

        0
    }

    /// What the OAM search does at its 37th object.
    #[inline(always)]
    fn oam_search_at_37(&mut self) {
        self.vram_read_blocked = !self.is_cgb();
        self.vram_write_blocked = false;
        self.cgb_palettes_blocked = false;
        self.oam_write_blocked = self.is_cgb();
    }

    /// Mode 3 after the window's check (arm 109): a pixel inserted where the
    /// window starts, and the objects that are passed.
    #[inline(always)]
    fn mode3_after_window(&mut self) {
        if self.io_registers[IO_WX as usize] == self.position_in_line.wrapping_add(7)
            && (!self.is_cgb() || self.io_registers[IO_WX as usize] == 0)
            && self.wx_triggered
            && !self.window_is_being_fetched
            && self.fetcher_state == FETCHER_GET_TILE_T1
            && self.bg_fifo.size == 8
        {
            // Insert a pixel right at the FIFO's end
            self.insert_bg_pixel = true;
        }

        /* Handle objects */
        /* When the object enabled bit is off, this proccess is skipped entirely on the DMG, but not on the CGB.
        On the CGB, this bit is checked only when the pixel is actually popped from the FIFO. */

        while self.n_visible_objs != 0
            && self.objects_x[self.n_visible_objs as usize - 1] < self.x_for_object_match()
        {
            self.n_visible_objs -= 1;
        }

        self.during_object_fetch = true;
    }

    /// Whether an object is fetched here (arm 110).
    #[inline(always)]
    fn mode3_object_here(&mut self) -> bool {
        self.n_visible_objs != 0
            && (self.io_registers[IO_LCDC as usize] & LCDC_OBJ_EN != 0 || self.is_cgb())
            && self.objects_x[self.n_visible_objs as usize - 1] == self.x_for_object_match()
    }

    /// `x_for_object_match`.
    fn x_for_object_match(&mut self) -> u8 {
        let ret = self.position_in_line.wrapping_add(8);
        if ret > (-16i8) as u8 {
            return 0;
        }
        ret
    }

    /// `update_frame_parity`.
    fn update_frame_parity(&mut self) {
        if self.model <= Model::CgbE {
            self.is_odd_frame ^= true;
        } else {
            // Faster than division, it's normally only once
            while self.frame_parity_ticks > LCDC_PERIOD * 2 {
                self.frame_parity_ticks -= LCDC_PERIOD * 2;
                self.is_odd_frame ^= true;
            }
        }
    }

    /*
    TODO: It seems that the STAT register's mode bits are always "late" by 4 T-cycles.
          The PPU logic can be greatly simplified if that delay is simply emulated.
    */
    /// `GB_display_run`: runs the PPU for `cycles` (8 MHz units). SameBoy's
    /// state machine, in the form PORTING.md gives: arm N is C's label N, and
    /// the Rust-only arms are:
    ///
    /// - 100: the head of the `while (true)` while the LCD is off
    /// - 101: `mode_3_start`
    /// - 102: the outer `while (true)`, and the condition of "Lines 0 - 143"
    /// - 103: the increment of "Lines 0 - 143"
    /// - 104, 105, 106: the init, condition and increment of the OAM search
    /// - 107: after the OAM search
    /// - 108: the head of mode 3's `while (true)` (the window)
    /// - 109: after the window (objects that are passed)
    /// - 110: the condition of the object fetching loop
    /// - 111: the condition of the loop that waits for the fetcher
    /// - 112: after that loop
    /// - 113: `abort_fetching_object`
    /// - 114: `skip_slow_mode_3`
    /// - 115, 116: the condition and increment of "Lines 144 - 152"
    /// - 117: "Lines 153"
    ///
    /// Most calls only add their cycles: the PPU is asleep for longer than they
    /// last, and nothing at the start of `GB_display_run` applies. Those are done
    /// here, in a small function that the callers inline, and the rest in
    /// [`Gb::display_run_full`]. The checks are those of `display_run_full`, in the
    /// same order: no WY check is scheduled (so the first `if` changes nothing), the
    /// line does not end within the cycles, no delayed hblank interrupt is pending,
    /// the console is not stopped, and the state machine's `GB_STATE_MACHINE` would
    /// return, or it would go on at a batch point that returns at once.
    ///
    /// The batch points are states 5 (the OAM search, `GB_BATCHPOINT(..., 5, 80)`)
    /// and 3 (mode 3 drawn at once, `GB_BATCHPOINT(..., 3,
    /// mode3_batching_length)`); no `GB_SLEEP` stores either. Entered at one, the
    /// state machine's first statement is the batch point, which stores the same
    /// state and returns when batching is allowed (`!force`, as the WY check that
    /// could set `force` is not scheduled) and the cycles are fewer than it waits
    /// for. Then the whole call has only added the cycles, as here.
    #[inline(always)]
    pub(crate) fn display_run(&mut self, cycles: u32, force: bool) {
        let display_cycles = self.display_cycles.wrapping_add(cycles as i32);
        if self.wy_check_scheduled
            || ((self.io_registers[IO_LCDC as usize] & LCDC_ENABLE) != 0
                && ((self.cycles_for_line as u32 * 2)
                    .wrapping_add(cycles)
                    .wrapping_add(self.display_cycles as u32) as i32)
                    > (LINE_LENGTH * 2) as i32)
            || self.delayed_glitch_hblank_interrupt
            || self.stopped
            || (display_cycles > 0
                && (force
                    || display_cycles
                        >= match self.display_state {
                            5 => 80 * 2,
                            3 => self.mode3_batching_length as i32 * 2,
                            _ => 1,
                        }))
        {
            self.display_run_full(cycles, force);
            return;
        }
        self.cycles_since_vblank_callback =
            self.cycles_since_vblank_callback.wrapping_add(cycles / 2);
        self.frame_parity_ticks = self.frame_parity_ticks.wrapping_add(cycles);
        self.wy_check_modulo = self.wy_check_modulo.wrapping_add(cycles as u8);
        if cycles < self.frame_repeat_countdown {
            self.frame_repeat_countdown -= cycles;
        } else {
            self.frame_repeat_countdown = 0;
        }
        self.display_cycles = display_cycles;
    }

    /// `GB_display_run`, all of it: see [`Gb::display_run`].
    #[cold]
    #[inline(never)]
    fn display_run_full(&mut self, mut cycles: u32, mut force: bool) {
        if self.wy_triggered {
            self.wy_check_scheduled = false;
        } else if self.wy_check_scheduled {
            force = true;
            // TODO: When speed-switching while the LCD is on, the modulo might be affected. Odd-modes are going to be fun.
            let cycles_to_check: u32 = if self.cgb_double_speed {
                8 - ((self.wy_check_modulo as u32 + 6) & 7)
            } else if self.is_cgb() {
                8 - (self.wy_check_modulo as u32 & 7)
            } else {
                8 - ((self.wy_check_modulo as u32 + 2) & 7)
            };

            if cycles >= cycles_to_check {
                self.wy_check_scheduled = false;
                self.display_run(cycles_to_check, true);
                self.wy_check();
                if self.display_state == 21 && self.is_cgb() && !self.cgb_double_speed {
                    self.wy_just_checked = true;
                }
                cycles -= cycles_to_check;
            }
        }

        if (self.io_registers[IO_LCDC as usize] & LCDC_ENABLE) != 0
            && ((self.cycles_for_line as u32 * 2)
                .wrapping_add(cycles)
                .wrapping_add(self.display_cycles as u32) as i32)
                > (LINE_LENGTH * 2) as i32
        {
            let first_batch = (LINE_LENGTH * 2)
                .wrapping_sub(self.cycles_for_line as u32 * 2)
                .wrapping_add(self.display_cycles as u32);
            self.display_run(first_batch, force);
            cycles = cycles.wrapping_sub(first_batch);
            if self.display_state == 22 {
                self.io_registers[IO_STAT as usize] &= !3;
                self.mode_for_interrupt = 0;
                self.stat_update();
            }
            self.display_state = 9;
            self.display_cycles = 0;
        }
        if self.delayed_glitch_hblank_interrupt && cycles != 0 && (self.current_line as u32) < LINES
        {
            self.delayed_glitch_hblank_interrupt = false;
            self.mode_for_interrupt = 0;
            self.stat_update();
            self.mode_for_interrupt = 3;
        }
        self.cycles_since_vblank_callback =
            self.cycles_since_vblank_callback.wrapping_add(cycles / 2);

        self.frame_parity_ticks = self.frame_parity_ticks.wrapping_add(cycles);
        self.wy_check_modulo = self.wy_check_modulo.wrapping_add(cycles as u8);

        if cycles < self.frame_repeat_countdown {
            self.frame_repeat_countdown -= cycles;
        } else {
            self.frame_repeat_countdown = 0;
        }

        /* The PPU does not advance while in STOP mode on the DMG */
        if self.stopped && !self.is_cgb() {
            if self.cycles_since_vblank_callback >= LCDC_PERIOD {
                self.display_vblank(VblankType::Artificial);
            }
            return;
        }

        let allow_batching = !force;
        gb_state_machine!(self.display_cycles, cycles);
        let mut label: u16 = match self.display_state {
            1..=17 | 19..=24 | 26..=29 | 31..=43 => self.display_state as u16,
            _ => 0,
        };
        loop {
            match label {
                0 => {
                    self.wy_check_modulo = cycles as u8;
                    self.wy_just_checked = false;

                    if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE == 0 {
                        label = 100;
                        continue;
                    }

                    if !self.is_cgb() {
                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 23, 1);
                    }
                    label = 23;
                }
                100 => {
                    // while (true) while the LCD is off
                    if self.cycles_since_vblank_callback < LCDC_PERIOD {
                        gb_sleep!(
                            self.display_cycles,
                            self.display_state,
                            2,
                            label,
                            1,
                            LCDC_PERIOD - self.cycles_since_vblank_callback
                        );
                    }
                    label = 1;
                }
                1 => {
                    self.update_frame_parity(); // TODO: test actual timing
                    self.display_vblank(VblankType::LcdOff);
                    label = 100;
                }
                23 => {
                    /* Handle mode 2 on the very first line 0 */
                    self.current_line = 0;
                    self.window_y = 0xFF; // -1
                    self.wy_triggered = false;
                    self.position_in_line = (-16i8) as u8;
                    self.line_has_fractional_scrolling = false;

                    self.ly_for_comparison = 0;
                    self.io_registers[IO_STAT as usize] &= !3;
                    self.mode_for_interrupt = 0xFF; // -1
                    self.oam_read_blocked = false;
                    self.vram_read_blocked = false;
                    self.oam_write_blocked = false;
                    self.vram_write_blocked = false;
                    self.cgb_palettes_blocked = false;
                    self.cycles_for_line = (MODE2_LENGTH - 4) as u16;
                    self.stat_update();
                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        2,
                        MODE2_LENGTH - 4
                    );
                }
                2 => {
                    self.oam_write_blocked = true;
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    self.stat_update();
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 34, 2);
                }
                34 => {
                    self.n_visible_objs = 0;
                    self.orig_n_visible_objs = 0;
                    // Mode 0 is shorter on the first line 0, so we augment cycles_for_line by 8 extra cycles.
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(8);

                    self.io_registers[IO_STAT as usize] &= !3;
                    self.io_registers[IO_STAT as usize] |= 3;
                    self.mode_for_interrupt = 3;

                    self.oam_write_blocked = true;
                    self.oam_read_blocked = true;
                    self.vram_read_blocked = self.cgb_double_speed;
                    self.vram_write_blocked = self.cgb_double_speed;
                    if !self.is_cgb() {
                        self.vram_read_blocked = true;
                        self.vram_write_blocked = true;
                    }
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 37, 2);
                }
                37 => {
                    self.cgb_palettes_blocked = true;
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(3);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 38, 3);
                }
                38 => {
                    self.vram_read_blocked = true;
                    self.vram_write_blocked = true;
                    self.wx_triggered = false;
                    label = 101; // goto mode_3_start
                }
                9 => {
                    // Mode 3 abort, state 9
                    // TODO: Timing of things in this scenario is almost completely untested
                    if (self.current_line as u32) < LINES && !self.disable_rendering {
                        let line = self.current_line;
                        self.attributed_log(
                            LOG_WARNING,
                            format_args!(
                                "The ROM is preventing line {line} from fully rendering, this could damage a real device's LCD display.\n"
                            ),
                        );
                        let mut dest =
                            self.lcd_x as usize + self.current_line as usize * WIDTH as usize;
                        let color = if self.is_cgb() {
                            self.convert_rgb15(0x7FFF)
                        } else {
                            self.background_palettes_rgb[4]
                        };
                        while self.lcd_x < 160 {
                            self.screen[dest] = color;
                            dest += 1;
                            self.lcd_x += 1;
                        }
                    }
                    self.n_visible_objs = self.orig_n_visible_objs;
                    self.current_line = self.current_line.wrapping_add(1);
                    self.wy_check();
                    self.cycles_for_line = 0;
                    if self.current_line as u32 != LINES {
                        self.cycles_for_line = 2;
                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 28, 2);
                    }
                    if self.position_in_line >= 156 && self.position_in_line < (-16i8) as u8 {
                        self.delayed_glitch_hblank_interrupt = true;
                    }
                    self.position_in_line = (-16i8) as u8;
                    self.line_has_fractional_scrolling = false;
                    label = 102;
                }
                28 => {
                    self.io_registers[IO_LY as usize] = self.current_line;
                    if self.position_in_line >= 156 && self.position_in_line < (-16i8) as u8 {
                        self.delayed_glitch_hblank_interrupt = true;
                    }
                    self.stat_update();
                    self.position_in_line = (-15i8) as u8;
                    label = 101; // goto mode_3_start
                }
                102 => {
                    /* Lines 0 - 143 */
                    if (self.current_line as u32) < LINES {
                        self.wy_check();

                        // Left out: the LCD line callback.

                        self.oam_write_blocked = self.is_cgb() && !self.cgb_double_speed;
                        self.accessed_oam_row = 0;

                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 35, 2);
                    }
                    label = 115;
                }
                35 => {
                    self.oam_write_blocked = self.is_cgb();

                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 6, 1);
                }
                6 => {
                    self.io_registers[IO_LY as usize] = self.current_line;
                    self.oam_read_blocked = !self.cgb_double_speed || self.model >= Model::CgbD;
                    self.ly_for_comparison = if self.current_line != 0 { 0xFFFF } else { 0 };

                    /* The OAM STAT interrupt occurs 1 T-cycle before STAT actually changes, except on line 0.
                    PPU glitch? */
                    if self.current_line != 0 {
                        self.mode_for_interrupt = 2;
                        self.io_registers[IO_STAT as usize] &= !3;
                    } else if !self.is_cgb() {
                        self.io_registers[IO_STAT as usize] &= !3;
                    }
                    self.stat_update();

                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 7, 1);
                }
                7 => {
                    self.oam_read_blocked = true;
                    self.io_registers[IO_STAT as usize] &= !3;
                    self.io_registers[IO_STAT as usize] |= 2;
                    self.mode_for_interrupt = 2;
                    self.oam_write_blocked = true;
                    self.ly_for_comparison = self.current_line as u16;
                    self.wy_check();

                    self.stat_update();
                    self.mode_for_interrupt = 0xFF; // -1
                    self.stat_update();
                    self.n_visible_objs = 0;
                    self.orig_n_visible_objs = 0;

                    label = if !self.is_dma_active() && !self.oam_ppu_blocked { 5 } else { 104 };
                }
                5 => {
                    gb_batchpoint!(self.display_cycles, self.display_state, allow_batching, 5, 80);
                    label = 104;
                }
                104 => {
                    self.oam_search_index = 0;
                    label = 105;
                }
                105 => {
                    if self.oam_search_index < 40
                        && !self.is_dma_active()
                        && !self.oam_ppu_blocked
                        && shortcuts()
                    {
                        // The loop below as one loop, while nothing blocks the
                        // PPU's reads of OAM. Only the display runs in this call,
                        // and it sets neither the DMA nor oam_ppu_blocked.
                        let cgb = self.is_cgb();
                        loop {
                            let index = self.oam_search_index as u32;
                            if cgb {
                                self.add_object_from_index_unblocked(index);
                            }
                            // GB_SLEEP(gb, display, 8, 2)
                            self.display_cycles = self.display_cycles.wrapping_sub(4);
                            if self.display_cycles <= 0 {
                                self.display_state = 8;
                                return;
                            }
                            if !cgb {
                                self.add_object_from_index_unblocked(index);
                                self.accessed_oam_row =
                                    (self.oam_search_index & !1).wrapping_mul(4).wrapping_add(8);
                            }
                            if self.oam_search_index == 37 {
                                self.oam_search_at_37();
                            }
                            self.oam_search_index = self.oam_search_index.wrapping_add(1);
                            if self.oam_search_index >= 40 {
                                break;
                            }
                        }
                        label = 107;
                        continue;
                    }
                    if self.oam_search_index < 40 {
                        if self.is_cgb() {
                            self.add_object_from_index(self.oam_search_index as u32);
                            /* The CGB does not care about the accessed OAM row as there's no OAM bug */
                        }
                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 8, 2);
                    }
                    label = 107;
                }
                8 => {
                    if !self.is_cgb() {
                        self.add_object_from_index(self.oam_search_index as u32);
                        self.accessed_oam_row =
                            (self.oam_search_index & !1).wrapping_mul(4).wrapping_add(8);
                    }
                    if self.oam_search_index == 37 {
                        self.oam_search_at_37();
                    }
                    label = 106;
                }
                106 => {
                    self.oam_search_index = self.oam_search_index.wrapping_add(1);
                    label = 105;
                }
                107 => {
                    self.cycles_for_line = (MODE2_LENGTH + 4) as u16;
                    self.orig_n_visible_objs = self.n_visible_objs;
                    self.accessed_oam_row = 0xFF; // -1
                    self.io_registers[IO_STAT as usize] &= !3;
                    self.io_registers[IO_STAT as usize] |= 3;
                    self.mode_for_interrupt = 3;
                    self.vram_read_blocked = true;
                    self.vram_write_blocked = true;
                    self.cgb_palettes_blocked = false;
                    self.oam_write_blocked = true;
                    self.oam_read_blocked = true;

                    self.stat_update();

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(3);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 10, 3);
                }
                10 => {
                    self.cgb_palettes_blocked = true;
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 32, 2);
                }
                32 => {
                    label = 101;
                }
                101 => {
                    // mode_3_start:
                    self.disable_window_pixel_insertion_glitch = false;

                    fifo_clear(&mut self.bg_fifo);
                    fifo_clear(&mut self.oam_fifo);
                    /* Fill the FIFO with 8 pixels of "junk", it's going to be dropped anyway. */
                    fifo_push_bg_row(&mut self.bg_fifo, 0, 0, 0, false, false);
                    self.lcd_x = 0;

                    /* The actual rendering cycle */
                    self.fetcher_state = FETCHER_GET_TILE_T1;
                    self.mode3_batching_length = self.mode3_batching_length();
                    label = if self.mode3_batching_length != 0 { 3 } else { 108 };
                }
                3 => {
                    gb_batchpoint!(
                        self.display_cycles,
                        self.display_state,
                        allow_batching,
                        3,
                        self.mode3_batching_length
                    );
                    if self.display_cycles / 2 >= self.mode3_batching_length as i32 {
                        // Successfully batched!
                        self.position_in_line = 160;
                        self.lcd_x = 160;
                        self.cycles_for_line =
                            self.cycles_for_line.wrapping_add(self.mode3_batching_length);
                        // Left out: render_line_sgb (there is no Super Game Boy).
                        self.render_line();
                        gb_sleep!(
                            self.display_cycles,
                            self.display_state,
                            2,
                            label,
                            4,
                            self.mode3_batching_length
                        );
                    }
                    label = 108;
                }
                4 => {
                    label = 114; // goto skip_slow_mode_3
                }
                108 => {
                    /* Handle window */
                    /* TODO: It appears that WX checks if the window begins *next* pixel, not *this* pixel. For this reason,
                    WX=167 has no effect at all (It checks if the PPU X position is 161, which never happens) and WX=166
                    has weird artifacts (It appears to activate the window during HBlank, as PPU X is temporarily 160 at
                    that point. The code should be updated to represent this, and this will fix the time travel hack in
                    WX's access conflict code. */
                    self.wx_166_interrupt_glitch = false;
                    if self.wy_just_checked {
                        self.wy_just_checked = false;
                    } else if !self.wx_triggered
                        && self.wy_triggered
                        && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0
                    {
                        let mut should_activate_window = false;
                        if self.io_registers[IO_WX as usize] == 0 {
                            if self.position_in_line == (-7i8) as u8
                                || (self.position_in_line == (-16i8) as u8
                                    && (self.io_registers[IO_SCX as usize] & 7) != 0)
                                || ((-15i8) as u8..=(-8i8) as u8).contains(&self.position_in_line)
                            {
                                should_activate_window = true;
                            }
                        } else if (self.io_registers[IO_WX as usize] as u32)
                            < 166 + self.is_cgb() as u32
                        {
                            // TODO: 166 on the CGB behaves a bit weird
                            if self.io_registers[IO_WX as usize]
                                == self.position_in_line.wrapping_add(7)
                            {
                                should_activate_window = true;
                            } else if !self.is_cgb()
                                && self.io_registers[IO_WX as usize]
                                    == self.position_in_line.wrapping_add(6)
                                && !self.wx_just_changed
                            {
                                should_activate_window = true;
                                /* LCD-PPU horizontal desync! It only appears to happen on DMGs, but not all of them.
                                This doesn't seem to be CPU revision dependent, but most revisions */
                                if (self.model.bits() & MODEL_FAMILY_MASK) == MODEL_DMG_FAMILY
                                    && self.lcd_x > 0
                                {
                                    self.lcd_x -= 1;
                                }
                            }
                        }

                        if should_activate_window {
                            self.window_y = self.window_y.wrapping_add(1);
                            self.window_tile_x = 0;
                            fifo_clear(&mut self.bg_fifo);
                            /* TODO: Verify fetcher access timings in this case */
                            if self.io_registers[IO_WX as usize] == 0
                                && (self.io_registers[IO_SCX as usize] & 7) != 0
                                && !self.is_cgb()
                            {
                                self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                                gb_sleep!(self.display_cycles, self.display_state, 2, label, 42, 1);
                            } else if self.io_registers[IO_WX as usize] == 166 {
                                self.wx_166_interrupt_glitch = true;
                            }
                            label = 42;
                            continue;
                        } else if !self.is_cgb()
                            && self.io_registers[IO_WX as usize] == 166
                            && self.io_registers[IO_WX as usize]
                                == self.position_in_line.wrapping_add(7)
                        {
                            self.window_y = self.window_y.wrapping_add(1);
                        }
                    }
                    label = 109;
                }
                42 => {
                    self.wx_triggered = true;
                    self.fetcher_state = FETCHER_GET_TILE_T1;
                    self.window_is_being_fetched = true;
                    label = 109;
                }
                109 => {
                    self.mode3_after_window();
                    label = 110;
                }
                110 => {
                    label = if self.mode3_object_here() { 111 } else { 113 };
                }
                111 => {
                    if self.fetcher_state < FETCHER_GET_TILE_DATA_HIGH_T2
                        || fifo_size(&self.bg_fifo) == 0
                    {
                        self.advance_fetcher_state_machine(&mut cycles);
                        self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 27, 1);
                    }
                    label = 112;
                }
                27 => {
                    label = if self.object_fetch_aborted { 113 } else { 111 };
                }
                112 => {
                    /* TODO: Can this be deleted?  { */
                    self.advance_fetcher_state_machine(&mut cycles);
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 41, 1);
                }
                41 => {
                    if self.object_fetch_aborted {
                        label = 113;
                        continue;
                    }
                    /* } */

                    self.advance_fetcher_state_machine(&mut cycles);
                    self.dma_sync(&mut cycles);
                    let object = self.visible_objs[self.n_visible_objs as usize - 1];
                    self.mode2_y_bus = self.oam_read(object.wrapping_mul(4).wrapping_add(2));
                    // gb->object_flags is the same bus as mode2_x_bus.
                    self.mode2_x_bus = self.oam_read(object.wrapping_mul(4).wrapping_add(3));

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 20, 2);
                }
                20 => {
                    if self.object_fetch_aborted {
                        label = 113;
                        continue;
                    }

                    /* TODO: timing not verified */
                    self.dma_sync(&mut cycles);
                    self.object_low_line_address = self.get_object_line_address(
                        self.objects_y[self.n_visible_objs as usize - 1],
                        self.mode2_y_bus,
                        self.mode2_x_bus,
                    );
                    self.object_tile_data[0] = self.vram_read(self.object_low_line_address);

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 39, 2);
                }
                39 => {
                    if self.object_fetch_aborted {
                        label = 113;
                        continue;
                    }

                    self.during_object_fetch = false;
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                    self.object_low_line_address = self.get_object_line_address(
                        self.objects_y[self.n_visible_objs as usize - 1],
                        self.mode2_y_bus,
                        self.mode2_x_bus,
                    );

                    self.dma_sync(&mut cycles);
                    self.object_tile_data[1] =
                        self.vram_read(self.object_low_line_address.wrapping_add(1));
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 40, 1);
                }
                40 => {
                    let object_flags = self.mode2_x_bus;
                    let mut palette = if (object_flags & 0x10) != 0 { 1 } else { 0 };
                    if self.cgb_mode {
                        palette = object_flags & 0x7;
                    }
                    let priority = if self.object_priority == OBJECT_PRIORITY_INDEX {
                        self.visible_objs[self.n_visible_objs as usize - 1]
                    } else {
                        0
                    };
                    fifo_overlay_object_row(
                        &mut self.oam_fifo,
                        self.object_tile_data[0],
                        self.object_tile_data[1],
                        palette,
                        object_flags & 0x80 != 0,
                        priority,
                        object_flags & 0x20 != 0,
                    );

                    self.data_for_sel_glitch = if self.vram_ppu_blocked {
                        0xFF
                    } else {
                        self.vram[self.object_low_line_address as usize + 1]
                    };
                    self.n_visible_objs -= 1;
                    label = 110;
                }
                113 => {
                    if shortcuts() {
                        let lcdc = self.io_registers[IO_LCDC as usize];
                        let is_cgb = self.is_cgb();
                        let win_en = (lcdc & LCDC_WIN_ENABLE) != 0;
                        let can_fast_mode3 = !self.is_dma_active()
                            && !(self.dma_current_dest <= 0xA0 && self.dma_current_dest > 0)
                            && !self.hdma_in_progress
                            && !self.vram_ppu_blocked
                            && !self.cgb_palettes_ppu_blocked
                            && !self.tile_sel_glitch
                            && !self.cgb_wx_glitch
                            && !self.wx_166_interrupt_glitch
                            && !self.disable_rendering
                            && !self.background_disabled
                            && !self.objects_disabled
                            && !self.insert_bg_pixel
                            && !self.window_is_being_fetched
                            && !self.wx_triggered
                            && (!self.wy_triggered || !win_en)
                            && (!self.wy_triggered
                                || is_cgb
                                || self.disable_window_pixel_insertion_glitch)
                            && (self.current_line as u32) < LINES
                            && ((self.position_in_line < 160
                                && self.lcd_x == self.position_in_line)
                                || (self.position_in_line >= 160 && self.lcd_x == 0));

                        if can_fast_mode3 {
                            // Specialized dot-by-dot Mode 3 loop: all invariants (screen row slice,
                            // LCDC/SCX/SCY/BGP/OBP registers, DMG palette LUTs, next object X) are
                            // hoisted out of the per-dot loop. Identical state transitions and
                            // pixels to arms 113 -> 21 -> 108 -> 109 -> 110.
                            let cgb_mode = self.cgb_mode;
                            let scx = self.io_registers[IO_SCX as usize];
                            let scx_low7 = scx & 7;
                            let scx_tile = scx >> 3;
                            let bg_y =
                                self.current_line.wrapping_add(self.io_registers[IO_SCY as usize]);
                            let bg_map: u16 =
                                if (lcdc & LCDC_BG_MAP) != 0 { 0x1C00 } else { 0x1800 };
                            let bg_map_row: u16 = bg_map + (bg_y / 8) as u16 * 32;
                            let tileset = (lcdc & LCDC_TILE_SEL) != 0;
                            let obj_en = (lcdc & LCDC_OBJ_EN) != 0;
                            let obj_check = obj_en || is_cgb;
                            let bg_en = (lcdc & LCDC_BG_EN) != 0;
                            let cache_fetcher_y = self.model > Model::CgbC;
                            let bgp = self.io_registers[IO_BGP as usize];
                            let obp0 = self.io_registers[IO_OBP0 as usize];
                            let obp1 = self.io_registers[IO_OBP1 as usize];
                            let dmg_bg_lut = [
                                self.background_palettes_rgb[(bgp & 3) as usize],
                                self.background_palettes_rgb[((bgp >> 2) & 3) as usize],
                                self.background_palettes_rgb[((bgp >> 4) & 3) as usize],
                                self.background_palettes_rgb[((bgp >> 6) & 3) as usize],
                            ];
                            let dmg_obj_lut = [
                                [
                                    self.object_palettes_rgb[(obp0 & 3) as usize],
                                    self.object_palettes_rgb[((obp0 >> 2) & 3) as usize],
                                    self.object_palettes_rgb[((obp0 >> 4) & 3) as usize],
                                    self.object_palettes_rgb[((obp0 >> 6) & 3) as usize],
                                ],
                                [
                                    self.object_palettes_rgb[4 + (obp1 & 3) as usize],
                                    self.object_palettes_rgb[4 + ((obp1 >> 2) & 3) as usize],
                                    self.object_palettes_rgb[4 + ((obp1 >> 4) & 3) as usize],
                                    self.object_palettes_rgb[4 + ((obp1 >> 6) & 3) as usize],
                                ],
                            ];
                            let row_base = self.current_line as usize * WIDTH as usize;
                            let screen_row = &mut self.screen[row_base..row_base + WIDTH as usize];
                            let bg_pal_rgb = &self.background_palettes_rgb;
                            let obj_pal_rgb = &self.object_palettes_rgb;
                            let vram = &self.vram;
                            let mut next_obj_x = if self.n_visible_objs != 0 {
                                self.objects_x[self.n_visible_objs as usize - 1]
                            } else {
                                0xFF
                            };

                            loop {
                                self.object_fetch_aborted = false;
                                self.during_object_fetch = false;

                                // Inlined clean `render_pixel_if_possible`:
                                if !(obj_check && next_obj_x == 0) && self.bg_fifo.size != 0 {
                                    let fifo_item = fifo_pop(&mut self.bg_fifo);
                                    let mut bg_priority = fifo_item.bg_priority;
                                    let mut draw_oam = false;
                                    let mut oam_fifo_item = FifoItem::default();
                                    if self.oam_fifo.size != 0 {
                                        oam_fifo_item = fifo_pop(&mut self.oam_fifo);
                                        if oam_fifo_item.pixel != 0 && obj_en {
                                            draw_oam = true;
                                            bg_priority |= oam_fifo_item.bg_priority;
                                        }
                                    }

                                    let pos = self.position_in_line;
                                    if pos < 160 {
                                        let mut bg_pixel =
                                            if bg_en || cgb_mode { fifo_item.pixel } else { 0 };
                                        if !bg_en && cgb_mode {
                                            bg_priority = false;
                                        }
                                        if bg_pixel != 0 && bg_priority {
                                            draw_oam = false;
                                        }
                                        let color = if draw_oam {
                                            if cgb_mode {
                                                obj_pal_rgb[(oam_fifo_item.palette * 4
                                                    + oam_fifo_item.pixel)
                                                    as usize]
                                            } else {
                                                let pal = usize::from(oam_fifo_item.palette != 0);
                                                dmg_obj_lut[pal][oam_fifo_item.pixel as usize]
                                            }
                                        } else if cgb_mode {
                                            bg_pal_rgb[(fifo_item.palette * 4 + bg_pixel) as usize]
                                        } else if !is_cgb {
                                            dmg_bg_lut[bg_pixel as usize]
                                        } else {
                                            bg_pixel = (bgp >> (bg_pixel << 1)) & 3;
                                            bg_pal_rgb[(fifo_item.palette * 4 + bg_pixel) as usize]
                                        };
                                        screen_row[self.lcd_x as usize] = color;
                                        self.position_in_line = pos + 1;
                                        self.lcd_x = self.lcd_x.wrapping_add(1);
                                    } else {
                                        let mut drop_done = false;
                                        if pos.wrapping_add(16) < 8 {
                                            if pos == (-17i8) as u8 {
                                                self.position_in_line = (-16i8) as u8;
                                            } else if (pos & 7) == scx_low7 {
                                                self.position_in_line = (-8i8) as u8;
                                            } else if pos == (-9i8) as u8 {
                                                self.position_in_line = (-16i8) as u8;
                                                drop_done = true;
                                            } else {
                                                self.line_has_fractional_scrolling = true;
                                            }
                                        }
                                        if !drop_done {
                                            self.position_in_line =
                                                self.position_in_line.wrapping_add(1);
                                        }
                                    }
                                }

                                // Inlined clean `advance_fetcher_state_machine`:
                                match self.fetcher_state {
                                    FETCHER_GET_TILE_T1 => {
                                        let pos = self.position_in_line;
                                        let x: u8 = if pos.wrapping_add(16) < 8 {
                                            scx_tile
                                        } else {
                                            (((scx as u32 + pos as u32 + 8 - is_cgb as u32) >> 3)
                                                & 0x1F)
                                                as u8
                                        };
                                        if cache_fetcher_y {
                                            self.fetcher_y = bg_y;
                                        }
                                        self.last_tile_index_address = bg_map_row + x as u16;
                                        self.fetcher_state = FETCHER_GET_TILE_T2;
                                    }
                                    FETCHER_GET_TILE_T2 => {
                                        let addr = self.last_tile_index_address;
                                        self.current_tile = vram[addr as usize];
                                        if is_cgb {
                                            self.current_tile_attributes =
                                                vram[addr.wrapping_add(0x2000) as usize];
                                        }
                                        self.fetcher_state = FETCHER_GET_TILE_DATA_LOWER_T1;
                                    }
                                    FETCHER_GET_TILE_DATA_LOWER_T1 => {
                                        let y = if cache_fetcher_y { self.fetcher_y } else { bg_y };
                                        self.last_tileset = tileset;
                                        let mut tile_address = if tileset {
                                            self.current_tile as u16 * 0x10
                                        } else {
                                            ((self.current_tile as i8 as i32) * 0x10 + 0x1000)
                                                as u16
                                        };
                                        if self.current_tile_attributes & 8 != 0 {
                                            tile_address += 0x2000;
                                        }
                                        let y_flip = if self.current_tile_attributes & 0x40 != 0 {
                                            7u16
                                        } else {
                                            0
                                        };
                                        self.last_tile_data_address =
                                            tile_address + (((y & 7) as u16 ^ y_flip) << 1);
                                        self.fetcher_state = FETCHER_GET_TILE_DATA_LOWER_T2;
                                    }
                                    FETCHER_GET_TILE_DATA_LOWER_T2 => {
                                        self.current_tile_data[0] =
                                            vram[self.last_tile_data_address as usize];
                                        self.fetcher_state = FETCHER_GET_TILE_DATA_HIGH_T1;
                                    }
                                    FETCHER_GET_TILE_DATA_HIGH_T1 => {
                                        let y = if cache_fetcher_y { self.fetcher_y } else { bg_y };
                                        self.last_tileset = tileset;
                                        let mut tile_address = if tileset {
                                            self.current_tile as u16 * 0x10
                                        } else {
                                            ((self.current_tile as i8 as i32) * 0x10 + 0x1000)
                                                as u16
                                        };
                                        if self.current_tile_attributes & 8 != 0 {
                                            tile_address += 0x2000;
                                        }
                                        let y_flip = if self.current_tile_attributes & 0x40 != 0 {
                                            7u16
                                        } else {
                                            0
                                        };
                                        self.last_tile_data_address =
                                            tile_address + (((y & 7) as u16 ^ y_flip) << 1) + 1;
                                        self.fetcher_state = FETCHER_GET_TILE_DATA_HIGH_T2;
                                    }
                                    FETCHER_GET_TILE_DATA_HIGH_T2 => {
                                        let b1 = vram[self.last_tile_data_address as usize];
                                        self.current_tile_data[1] = b1;
                                        self.data_for_sel_glitch = b1;
                                        self.fetcher_state = FETCHER_PUSH;
                                        if self.bg_fifo.size == 0 {
                                            fifo_push_bg_row(
                                                &mut self.bg_fifo,
                                                self.current_tile_data[0],
                                                b1,
                                                self.current_tile_attributes & 7,
                                                self.current_tile_attributes & 0x80 != 0,
                                                self.current_tile_attributes & 0x20 != 0,
                                            );
                                            self.fetcher_state = FETCHER_GET_TILE_T1;
                                        }
                                    }
                                    _ => {
                                        self.fetcher_state = FETCHER_PUSH;
                                        if self.bg_fifo.size == 0 {
                                            fifo_push_bg_row(
                                                &mut self.bg_fifo,
                                                self.current_tile_data[0],
                                                self.current_tile_data[1],
                                                self.current_tile_attributes & 7,
                                                self.current_tile_attributes & 0x80 != 0,
                                                self.current_tile_attributes & 0x20 != 0,
                                            );
                                            self.fetcher_state = FETCHER_GET_TILE_T1;
                                        }
                                    }
                                }

                                if self.position_in_line == 160 {
                                    label = 114;
                                    break;
                                }

                                self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                                // GB_SLEEP(gb, display, 21, 1)
                                self.display_cycles = self.display_cycles.wrapping_sub(2);
                                if self.display_cycles <= 0 {
                                    self.display_state = 21;
                                    return;
                                }

                                // 21 & 108: wx_166_interrupt_glitch is false and window cannot trigger
                                self.wy_just_checked = false;

                                // 109 & 110: skip passed objects and check if an object starts here
                                let x_match = {
                                    let r = self.position_in_line.wrapping_add(8);
                                    if r > (-16i8) as u8 { 0 } else { r }
                                };
                                self.during_object_fetch = true;
                                if next_obj_x <= x_match {
                                    while self.n_visible_objs != 0
                                        && self.objects_x[self.n_visible_objs as usize - 1]
                                            < x_match
                                    {
                                        self.n_visible_objs -= 1;
                                    }
                                    next_obj_x = if self.n_visible_objs != 0 {
                                        self.objects_x[self.n_visible_objs as usize - 1]
                                    } else {
                                        0xFF
                                    };
                                    if obj_check && next_obj_x == x_match {
                                        label = 111;
                                        break;
                                    }
                                }
                            }
                            continue;
                        }

                        // Arms 113, 21, 108, 109 and 110 in one loop, for as long
                        // as they go from one to the next: the same statements in
                        // the same order. At the head of 108 when the window may
                        // start, and of 111 when an object is here, the loop gives
                        // the arm to the state machine before running any of it.
                        loop {
                            // abort_fetching_object:
                            self.object_fetch_aborted = false;
                            self.during_object_fetch = false;

                            self.render_pixel_if_possible();
                            self.advance_fetcher_state_machine(&mut cycles);
                            if self.position_in_line == 160 {
                                label = 114;
                                break;
                            }

                            self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                            // GB_SLEEP(gb, display, 21, 1)
                            self.display_cycles = self.display_cycles.wrapping_sub(2);
                            if self.display_cycles <= 0 {
                                self.display_state = 21;
                                return;
                            }

                            // 21
                            if self.wx_166_interrupt_glitch {
                                self.mode_for_interrupt = 0;
                                self.stat_update();
                            }

                            // 108
                            if !self.wy_just_checked
                                && !self.wx_triggered
                                && self.wy_triggered
                                && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0
                            {
                                label = 108;
                                break;
                            }
                            self.wx_166_interrupt_glitch = false;
                            self.wy_just_checked = false;

                            // 109
                            self.mode3_after_window();

                            // 110
                            if self.mode3_object_here() {
                                label = 111;
                                break;
                            }
                        }
                        continue;
                    }
                    // abort_fetching_object:
                    self.object_fetch_aborted = false;
                    self.during_object_fetch = false;

                    self.render_pixel_if_possible();
                    self.advance_fetcher_state_machine(&mut cycles);
                    if self.position_in_line == 160 {
                        label = 114;
                        continue;
                    }

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 21, 1);
                }
                21 => {
                    if self.wx_166_interrupt_glitch {
                        self.mode_for_interrupt = 0;
                        self.stat_update();
                    }
                    label = 108;
                }
                114 => {
                    // skip_slow_mode_3:
                    self.position_in_line = (-16i8) as u8;
                    self.line_has_fractional_scrolling = false;

                    /* TODO: Commented code seems incorrect (glitches Tesserae), verify further */

                    if self.fetcher_state == FETCHER_GET_TILE_DATA_HIGH_T1
                        || self.fetcher_state == FETCHER_GET_TILE_DATA_HIGH_T2
                    {
                        // Make sure current_tile_data[1] holds the last tile data byte read
                        self.current_tile_data[1] = self.current_tile_data[0];

                        //gb->data_for_sel_glitch = gb->current_tile_data[0];
                    }
                    /*
                    else {
                        gb->data_for_sel_glitch = gb->current_tile_data[1];
                    }
                    */
                    // gb->screen is never NULL, and gb->sgb is NULL.
                    while self.lcd_x != 160 && !self.disable_rendering {
                        /* Oh no! The PPU and LCD desynced! Fill the rest of the line with the last color. */
                        let dest =
                            self.lcd_x as usize + self.current_line as usize * WIDTH as usize;
                        self.screen[dest] = if self.lcd_x == 0 {
                            self.background_palettes_rgb[0]
                        } else {
                            self.screen[dest - 1]
                        };
                        self.lcd_x += 1;
                    }

                    /* TODO: Verify timing { */
                    if self.current_line == 143 {
                        self.window_y = 0xFF; // -1
                    }
                    if !self.is_cgb()
                        && self.wy_triggered
                        && (self.io_registers[IO_LCDC as usize] & LCDC_WIN_ENABLE) != 0
                        && self.io_registers[IO_WX as usize] == 166
                    {
                        self.wx_triggered = true;
                        self.window_tile_x = 1;
                        self.window_y = self.window_y.wrapping_add(1);
                    } else {
                        self.wx_triggered = false;
                    }
                    /* } */

                    if !self.cgb_double_speed {
                        self.io_registers[IO_STAT as usize] &= !3;
                        self.mode_for_interrupt = 0;
                        self.oam_read_blocked = self.model >= Model::CgbD;
                        self.vram_read_blocked = false;
                        self.oam_write_blocked = false;
                        self.vram_write_blocked = false;
                    }

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(1);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 22, 1);
                }
                22 => {
                    self.io_registers[IO_STAT as usize] &= !3;
                    self.mode_for_interrupt = 0;
                    self.oam_read_blocked = false;
                    self.vram_read_blocked = false;
                    self.oam_write_blocked = false;
                    self.vram_write_blocked = false;
                    self.stat_update();

                    /* Todo: Measure this value */
                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 33, 2);
                }
                33 => {
                    self.cgb_palettes_blocked = !self.cgb_double_speed;

                    if self.hdma_on_hblank && !self.halted && !self.stopped {
                        self.hdma_on = true;
                    }

                    self.cycles_for_line = self.cycles_for_line.wrapping_add(2);
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 36, 2);
                }
                36 => {
                    self.cgb_palettes_blocked = false;

                    if self.cycles_for_line as u32 > LINE_LENGTH - 2 {
                        self.cycles_for_line = 0;
                        gb_sleep!(
                            self.display_cycles,
                            self.display_state,
                            2,
                            label,
                            43,
                            LINE_LENGTH - self.cycles_for_line as u32
                        );
                    }

                    let cycles_for_line = self.cycles_for_line as u32;
                    self.cycles_for_line = 0;
                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        11,
                        LINE_LENGTH - cycles_for_line - 2
                    );
                }
                43 => {
                    label = 9; // goto display9
                }
                11 => {
                    self.cycles_for_line = 0;
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 31, 2);
                }
                31 => {
                    if self.current_line as u32 != LINES - 1 {
                        self.mode_for_interrupt = 2;
                    }

                    // Todo: unverified timing
                    self.current_lcd_line = self.current_lcd_line.wrapping_add(1);
                    // Left out: the Super Game Boy's vblank at current_lcd_line == LINES,
                    // and the ICD hreset callback.
                    label = 103;
                }
                103 => {
                    self.current_line = self.current_line.wrapping_add(1);
                    label = 102;
                }
                115 => {
                    /* Lines 144 - 152 */
                    if (self.current_line as u32) < VIRTUAL_LINES - 1 {
                        self.ly_for_comparison = 0xFFFF; // -1
                        // Left out: the LCD line callback.
                        self.stat_update();
                        gb_sleep!(self.display_cycles, self.display_state, 2, label, 26, 2);
                    }
                    label = 117;
                }
                26 => {
                    self.io_registers[IO_LY as usize] = self.current_line;
                    if self.current_line as u32 == LINES
                        && !self.stat_interrupt_line
                        && (self.io_registers[IO_STAT as usize] & 0x20) != 0
                    {
                        self.io_registers[IO_IF as usize] |= 2;
                    }
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 12, 2);
                }
                12 => {
                    if self.delayed_glitch_hblank_interrupt {
                        self.delayed_glitch_hblank_interrupt = false;
                        self.mode_for_interrupt = 0;
                    }
                    self.ly_for_comparison = self.current_line as u16;
                    self.stat_update();
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 24, 1);
                }
                24 => {
                    if self.current_line as u32 == LINES {
                        /* Entering VBlank state triggers the OAM interrupt */
                        self.io_registers[IO_STAT as usize] &= !3;
                        self.io_registers[IO_STAT as usize] |= 1;
                        self.io_registers[IO_IF as usize] |= 1;
                        if !self.stat_interrupt_line
                            && (self.io_registers[IO_STAT as usize] & 0x20) != 0
                        {
                            self.io_registers[IO_IF as usize] |= 2;
                        }
                        self.mode_for_interrupt = 1;
                        self.stat_update();

                        if self.frame_skip_state == FRAMESKIP_LCD_TURNED_ON {
                            if self.is_cgb() {
                                self.display_vblank(VblankType::NormalFrame);
                                self.frame_skip_state = FRAMESKIP_FIRST_FRAME_RENDERED;
                            } else {
                                self.update_frame_parity(); // TODO: test actual timing
                                self.display_vblank(VblankType::NormalFrame);
                                self.frame_skip_state = FRAMESKIP_FIRST_FRAME_RENDERED;
                            }
                        } else {
                            self.update_frame_parity(); // TODO: test actual timing
                            self.display_vblank(VblankType::NormalFrame);
                        }
                    }

                    /* 3640 is just a few cycles less than 4 lines, no clue where the
                    AGB constant comes from (These are measured and confirmed)  */
                    self.frame_repeat_countdown = LINES * LINE_LENGTH * 2
                        + if self.model > Model::CgbE { 5982 } else { 3640 }; // 8MHz units
                    if (self.display_cycles as u32) < self.frame_repeat_countdown {
                        self.frame_repeat_countdown -= self.display_cycles as u32;
                    } else {
                        self.frame_repeat_countdown = 0;
                    }

                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        13,
                        LINE_LENGTH - 5
                    );
                }
                13 => {
                    label = 116;
                }
                116 => {
                    self.current_line = self.current_line.wrapping_add(1);
                    label = 115;
                }
                117 => {
                    /* Lines 153 */
                    self.ly_for_comparison = 0xFFFF; // -1
                    self.stat_update();
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 19, 2);
                }
                19 => {
                    self.io_registers[IO_LY as usize] = 153;
                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        14,
                        if self.model > Model::CgbC { 2 } else { 4 }
                    );
                }
                14 => {
                    if self.model <= Model::CgbC && !self.cgb_double_speed {
                        self.io_registers[IO_LY as usize] = 0;
                    }
                    self.ly_for_comparison = 153;
                    self.stat_update();
                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        15,
                        if self.model > Model::CgbC { 4 } else { 2 }
                    );
                }
                15 => {
                    self.io_registers[IO_LY as usize] = 0;
                    self.ly_for_comparison = if self.model > Model::CgbC || self.cgb_double_speed {
                        153
                    } else {
                        0xFFFF
                    };
                    self.stat_update();
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 16, 4);
                }
                16 => {
                    self.ly_for_comparison = 0;
                    self.stat_update();
                    /* Writing to LYC during this period on a CGB has side effects */
                    gb_sleep!(self.display_cycles, self.display_state, 2, label, 29, 12);
                }
                29 => {
                    gb_sleep!(
                        self.display_cycles,
                        self.display_state,
                        2,
                        label,
                        17,
                        LINE_LENGTH - 24
                    );
                }
                17 => {
                    self.current_line = 0;
                    self.wy_triggered = false;

                    // TODO: not the correct timing
                    self.current_lcd_line = 0;
                    // Left out: the ICD vreset callback.
                    label = 102;
                }
                _ => unreachable!(),
            }
        }
    }

    /// `GB_draw_tileset`: the tiles of VRAM, 256 x 192 pixels, into `dest`.
    pub(crate) fn draw_tileset(
        &mut self,
        dest: &mut [u32],
        palette_type: PaletteType,
        palette_index: u8,
    ) {
        let palette: [u32; 4] = match if self.is_cgb() { palette_type } else { PaletteType::None } {
            PaletteType::Background => {
                let base = 4 * (palette_index & 7) as usize;
                self.background_palettes_rgb[base..base + 4].try_into().unwrap()
            }
            PaletteType::Oam => {
                let base = 4 * (palette_index & 7) as usize;
                self.object_palettes_rgb[base..base + 4].try_into().unwrap()
            }
            // default:
            PaletteType::None | PaletteType::Auto => [
                self.rgb_encode(0xFF, 0xFF, 0xFF),
                self.rgb_encode(0xAA, 0xAA, 0xAA),
                self.rgb_encode(0x55, 0x55, 0x55),
                self.rgb_encode(0, 0, 0),
            ],
        };

        let mut dest = dest.iter_mut();
        for y in 0..192u32 {
            for x in 0..256u32 {
                let Some(out) = dest.next() else { return };
                if x >= 128 && !self.is_cgb() {
                    *out = self.background_palettes_rgb[0];
                    continue;
                }
                let tile = (x % 128) / 8 + y / 8 * 16;
                let tile_address = (tile * 0x10 + if x >= 128 { 0x2000 } else { 0 }) as usize;
                let row = tile_address + (y & 7) as usize * 2;
                let mut pixel = ((self.vram[row] >> ((!x) & 7)) & 1)
                    | ((self.vram[row + 1] >> ((!x) & 7)) & 1) << 1;

                if !self.cgb_mode {
                    if palette_type == PaletteType::Background {
                        pixel = (self.io_registers[IO_BGP as usize] >> (pixel << 1)) & 3;
                    } else if palette_type == PaletteType::Oam {
                        let register = if palette_index == 0 { IO_OBP0 } else { IO_OBP1 };
                        pixel = (self.io_registers[register as usize] >> (pixel << 1)) & 3;
                    }
                }

                *out = palette[pixel as usize];
            }
        }
    }

    /// `GB_draw_tilemap`: a background map, 256 x 256 pixels, into `dest`.
    pub(crate) fn draw_tilemap(
        &mut self,
        dest: &mut [u32],
        palette_type: PaletteType,
        palette_index: u8,
        map_type: MapType,
        mut tileset_type: TilesetType,
    ) {
        let mut map: usize = 0x1800;

        let palette: Option<[u32; 4]> =
            match if self.is_cgb() { palette_type } else { PaletteType::None } {
                PaletteType::None => Some([
                    self.rgb_encode(0xFF, 0xFF, 0xFF),
                    self.rgb_encode(0xAA, 0xAA, 0xAA),
                    self.rgb_encode(0x55, 0x55, 0x55),
                    self.rgb_encode(0, 0, 0),
                ]),
                PaletteType::Background => {
                    let base = 4 * (palette_index & 7) as usize;
                    Some(self.background_palettes_rgb[base..base + 4].try_into().unwrap())
                }
                PaletteType::Oam => {
                    let base = 4 * (palette_index & 7) as usize;
                    Some(self.object_palettes_rgb[base..base + 4].try_into().unwrap())
                }
                PaletteType::Auto => None,
            };

        if map_type == MapType::Map9C00
            || (map_type == MapType::Auto && self.io_registers[IO_LCDC as usize] & LCDC_BG_MAP != 0)
        {
            map = 0x1C00;
        }

        if tileset_type == TilesetType::Auto {
            tileset_type = if self.io_registers[IO_LCDC as usize] & LCDC_TILE_SEL != 0 {
                TilesetType::Tileset8800
            } else {
                TilesetType::Tileset8000
            };
        }

        let mut dest = dest.iter_mut();
        for y in 0..256u32 {
            for x in 0..256u32 {
                let Some(out) = dest.next() else { return };
                let index = map + (x / 8) as usize + (y / 8) as usize * 32;
                let tile = self.vram[index];
                let mut attributes = 0;

                let mut tile_address: usize = if tileset_type == TilesetType::Tileset8800 {
                    tile as usize * 0x10
                } else {
                    ((tile as i8 as i32) * 0x10 + 0x1000) as usize
                };

                if self.cgb_mode {
                    attributes = self.vram[index + 0x2000];
                }

                if attributes & 0x8 != 0 {
                    tile_address += 0x2000;
                }

                let row_y = if attributes & 0x40 != 0 { !y } else { y } & 7;
                let shift = if attributes & 0x20 != 0 { x } else { !x } & 7;
                let row = tile_address + row_y as usize * 2;
                let mut pixel =
                    ((self.vram[row] >> shift) & 1) | ((self.vram[row + 1] >> shift) & 1) << 1;

                if !self.cgb_mode
                    && (palette_type == PaletteType::Background
                        || palette_type == PaletteType::Auto)
                {
                    pixel = (self.io_registers[IO_BGP as usize] >> (pixel << 1)) & 3;
                }

                *out = match palette {
                    Some(palette) => palette[pixel as usize],
                    None => self.background_palettes_rgb[((attributes & 7) * 4 + pixel) as usize],
                };
            }
        }
    }

    /// `GB_get_oam_info`: the objects that are on screen, with their pictures.
    /// Returns how many there are.
    pub(crate) fn get_oam_info(&mut self, dest: &mut [OamInfo; 40], object_height: &mut u8) -> u8 {
        let mut count: u8 = 0;
        *object_height =
            if self.io_registers[IO_LCDC as usize] & LCDC_OBJ_SIZE != 0 { 16 } else { 8 };
        let mut oam_to_dest_index = [0u8; 40];
        for y in 0..LINES as i32 {
            let mut objects_in_line: u8 = 0;
            let mut obscured = false;
            for i in 0..40usize {
                let object = Object {
                    y: self.oam[i * 4],
                    x: self.oam[i * 4 + 1],
                    tile: self.oam[i * 4 + 2],
                    flags: self.oam[i * 4 + 3],
                };
                let object_y = object.y as i32 - 16;
                // Is object not in this line?
                if object_y > y || object_y + *object_height as i32 <= y {
                    continue;
                }
                objects_in_line += 1;
                if objects_in_line == 11 {
                    obscured = true;
                }

                let info: &mut OamInfo;
                if oam_to_dest_index[i] == 0 {
                    info = &mut dest[count as usize];
                    count += 1;
                    oam_to_dest_index[i] = count;
                    info.x = object.x;
                    info.y = object.y;
                    info.tile = if *object_height == 16 { object.tile & 0xFE } else { object.tile };
                    info.flags = object.flags;
                    info.obscured_by_line_limit = false;
                    info.oam_addr = 0xFE00 + i as u16 * 4;
                } else {
                    info = &mut dest[oam_to_dest_index[i] as usize - 1];
                }
                info.obscured_by_line_limit |= obscured;
            }
        }

        for info in &mut dest[..count as usize] {
            let mut vram_address = info.tile as usize * 0x10;
            let flags = info.flags;
            let palette = if self.cgb_mode {
                flags & 7
            } else if flags & 0x10 != 0 {
                1
            } else {
                0
            };
            if self.is_cgb() && (flags & 0x8) != 0 {
                vram_address += 0x2000;
            }

            let mut dmg_palette =
                self.io_registers[if palette != 0 { IO_OBP1 } else { IO_OBP0 } as usize];
            if dmg_palette == 0xFF {
                dmg_palette = 0xFC;
            } else if dmg_palette == 0x00 {
                dmg_palette = 0x03;
            }

            for y in 0..*object_height as usize {
                for x in 0..8usize {
                    let mut color = ((self.vram[vram_address] >> ((!x) & 7)) & 1)
                        | ((self.vram[vram_address + 1] >> ((!x) & 7)) & 1) << 1;

                    if !self.cgb_mode {
                        color = (dmg_palette >> (color << 1)) & 3;
                    }
                    let image_x = if flags & 0x20 != 0 { 7 - x } else { x };
                    let image_y =
                        if flags & 0x40 != 0 { *object_height as usize - 1 - y } else { y };
                    info.image[image_x + image_y * 8] =
                        self.object_palettes_rgb[(palette * 4 + color) as usize];
                }
                vram_address += 2;
            }
        }
        count
    }

    /// `GB_is_odd_frame`.
    pub(crate) fn is_odd_frame(&mut self) -> bool {
        self.is_odd_frame
    }

    /// `GB_set_object_rendering_disabled`.
    pub(crate) fn set_object_rendering_disabled(&mut self, disabled: bool) {
        self.objects_disabled = disabled;
    }

    /// `GB_set_background_rendering_disabled`.
    pub(crate) fn set_background_rendering_disabled(&mut self, disabled: bool) {
        self.background_disabled = disabled;
    }

    /// `GB_is_object_rendering_disabled`.
    pub(crate) fn is_object_rendering_disabled(&mut self) -> bool {
        self.objects_disabled
    }

    /// `GB_is_background_rendering_disabled`.
    pub(crate) fn is_background_rendering_disabled(&mut self) -> bool {
        self.background_disabled
    }

    /// `GB_get_screen_width`: there are no borders, so always `WIDTH`.
    pub(crate) fn get_screen_width(&mut self) -> u32 {
        WIDTH
    }

    /// `GB_get_screen_height`: there are no borders, so always `LINES`.
    pub(crate) fn get_screen_height(&mut self) -> u32 {
        LINES
    }

    /// `GB_get_usual_frame_rate`.
    pub(crate) fn get_usual_frame_rate(&mut self) -> f64 {
        self.get_clock_rate() as f64 / LCDC_PERIOD as f64
    }
}

/* FIFO functions */

/// `fifo_size`.
fn fifo_size(fifo: &Fifo) -> u32 {
    fifo.size as u32
}

/// `fifo_clear`.
fn fifo_clear(fifo: &mut Fifo) {
    fifo.size = 0;
    fifo.read_end = 0;
}

/// `fifo_pop`: SameBoy returns a pointer into the FIFO, which is read before
/// the FIFO is written again; here it is a copy.
#[inline(always)]
fn fifo_pop(fifo: &mut Fifo) -> FifoItem {
    debug_assert!(fifo.size != 0);
    debug_assert!(fifo.size <= 8);
    let idx = fifo.read_end as usize & (FIFO_LENGTH - 1);
    let ret = fifo.fifo[idx];
    fifo.read_end = (idx as u8).wrapping_add(1) & (FIFO_LENGTH - 1) as u8;
    fifo.size = fifo.size.wrapping_sub(1);
    ret
}

/// `fifo_push_bg_row`.
fn fifo_push_bg_row(
    fifo: &mut Fifo,
    mut lower: u8,
    mut upper: u8,
    palette: u8,
    bg_priority: bool,
    flip_x: bool,
) {
    debug_assert!(fifo.size == 0);
    fifo.size = 8;
    if !flip_x {
        for item in &mut fifo.fifo {
            *item = FifoItem {
                pixel: (lower >> 7) | ((upper >> 7) << 1),
                palette,
                priority: 0,
                bg_priority,
            };
            lower <<= 1;
            upper <<= 1;
        }
    } else {
        for item in &mut fifo.fifo {
            *item = FifoItem {
                pixel: (lower & 1) | ((upper & 1) << 1),
                palette,
                priority: 0,
                bg_priority,
            };
            lower >>= 1;
            upper >>= 1;
        }
    }
}

/// `fifo_overlay_object_row`: mixes an object's row into the object FIFO,
/// where the pixels already there win unless they are transparent or have a
/// lower priority.
fn fifo_overlay_object_row(
    fifo: &mut Fifo,
    mut lower: u8,
    mut upper: u8,
    palette: u8,
    bg_priority: bool,
    priority: u8,
    flip_x: bool,
) {
    while (fifo.size as usize) < FIFO_LENGTH {
        fifo.fifo[(fifo.read_end as usize + fifo.size as usize) & (FIFO_LENGTH - 1)] =
            FifoItem::default();
        fifo.size += 1;
    }

    let flip_xor: usize = if flip_x { 0 } else { 0x7 };

    for i in (0..8usize).rev() {
        let pixel = (lower >> 7) | ((upper >> 7) << 1);
        let target = &mut fifo.fifo[(fifo.read_end as usize + (i ^ flip_xor)) & (FIFO_LENGTH - 1)];
        if pixel != 0 && (target.pixel == 0 || target.priority > priority) {
            target.pixel = pixel;
            target.palette = palette;
            target.bg_priority = bg_priority;
            target.priority = priority;
        }
        lower <<= 1;
        upper <<= 1;
    }
}

/// `temperature_tint`: how much of each channel a light of this temperature
/// (-1.0 to 1.0) lets through.
fn temperature_tint(temperature: f64, r: &mut f64, g: &mut f64, b: &mut f64) {
    if temperature >= 0.0 {
        *r = 1.0;
        *g = libm::pow(1.0 - temperature, 0.375);
        if temperature >= 0.75 {
            *b = 0.0;
        } else {
            *b = libm::sqrt(0.75 - temperature) / libm::sqrt(0.75);
        }
    } else {
        *b = 1.0;
        let squared = libm::pow(temperature, 2.0);
        *g = 0.125 * squared + 0.3 * temperature + 1.0;
        *r = 0.21875 * squared + 0.5 * temperature + 1.0;
    }
}

/// `scale_channel`: 5 bits to 8.
fn scale_channel(x: u8) -> u8 {
    (((x as u32) << 3) | ((x as u32) >> 2)) as u8
}

/// `scale_channel_with_curve`: 5 bits to 8, along the CGB screen's curve.
fn scale_channel_with_curve(x: u8) -> u8 {
    const CURVE: [u8; 32] = [
        0, 6, 12, 20, 28, 36, 45, 56, 66, 76, 88, 100, 113, 125, 137, 149, 161, 172, 182, 192, 202,
        210, 218, 225, 232, 238, 243, 247, 250, 252, 254, 255,
    ];
    CURVE[x as usize]
}

/// `scale_channel_with_curve_agb`: 5 bits to 8, along the AGB screen's curve.
fn scale_channel_with_curve_agb(x: u8) -> u8 {
    const CURVE: [u8; 32] = [
        0, 3, 8, 14, 20, 26, 33, 40, 47, 54, 62, 70, 78, 86, 94, 103, 112, 120, 129, 138, 147, 157,
        166, 176, 185, 195, 205, 215, 225, 235, 245, 255,
    ];
    CURVE[x as usize]
}

/// `flip`: the bits of a byte in reverse order.
#[inline(always)]
fn flip(x: u8) -> u8 {
    x.reverse_bits()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dmg() -> Gb {
        let mut gb = Gb::zeroed();
        gb.vram = vec![0; 0x2000];
        gb.screen = vec![0; (WIDTH * LINES) as usize];
        gb.update_dmg_palette();
        gb
    }

    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        u32::from_le_bytes([r, g, b, 0xFF])
    }

    #[test]
    fn flip_reverses_the_bits_of_a_byte() {
        assert_eq!(flip(0x01), 0x80);
        assert_eq!(flip(0xF0), 0x0F);
        assert_eq!(flip(0b1100_1010), 0b0101_0011);
    }

    #[test]
    fn a_channel_without_correction_repeats_its_high_bits_below_its_five_bits() {
        assert_eq!(scale_channel(0), 0);
        assert_eq!(scale_channel(0x10), 0x84);
        assert_eq!(scale_channel(0x1F), 0xFF);
    }

    #[test]
    fn a_cgb_color_without_correction_is_its_channels_scaled() {
        let mut gb = Gb::zeroed();
        assert_eq!(gb.convert_rgb15(0x7FFF), rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(gb.convert_rgb15(0x001F), rgb(0xFF, 0, 0));
        assert_eq!(gb.convert_rgb15(0x0200), rgb(0, 0x84, 0));
    }

    #[test]
    fn corrected_curves_are_the_cgb_curve_on_a_cgb_and_the_agb_curve_on_an_agb() {
        let mut gb = Gb::zeroed();
        gb.color_correction_mode = ColorCorrectionMode::CorrectCurves;
        gb.model = Model::CgbE;
        assert_eq!(gb.convert_rgb15(0x0010), rgb(161, 0, 0));
        gb.model = Model::AgbA;
        assert_eq!(gb.convert_rgb15(0x0010), rgb(112, 0, 0));
    }

    #[test]
    fn modern_balanced_correction_mixes_blue_into_green() {
        let mut gb = Gb::zeroed();
        gb.color_correction_mode = ColorCorrectionMode::ModernBalanced;
        gb.model = Model::CgbE;
        // Green is round(((0 * 3 + 1) / 4) ^ (1 / 1.6) * 255) = round(107.21).
        assert_eq!(gb.convert_rgb15(0x7C00), rgb(0, 107, 255));
        // Equal green and blue are left alone.
        assert_eq!(gb.convert_rgb15(0x7FFF), rgb(255, 255, 255));
    }

    #[test]
    fn the_warmest_light_lets_only_red_through() {
        let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
        temperature_tint(1.0, &mut r, &mut g, &mut b);
        assert_eq!((r, g, b), (1.0, 0.0, 0.0));
        temperature_tint(0.0, &mut r, &mut g, &mut b);
        assert_eq!((r, g, b), (1.0, 1.0, 1.0));
        temperature_tint(-1.0, &mut r, &mut g, &mut b);
        assert_eq!((r, g, b), (0.71875, 0.825, 1.0));
    }

    #[test]
    fn a_monochrome_console_without_a_palette_is_grey_and_white_when_off() {
        let gb = dmg();
        assert_eq!(gb.background_palettes_rgb[0], rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(gb.background_palettes_rgb[1], rgb(0xAA, 0xAA, 0xAA));
        assert_eq!(gb.object_palettes_rgb[6], rgb(0x55, 0x55, 0x55));
        assert_eq!(gb.object_palettes_rgb[3], rgb(0, 0, 0));
        assert_eq!(gb.background_palettes_rgb[4], rgb(0xFF, 0xFF, 0xFF));
    }

    #[test]
    fn a_background_row_comes_out_of_the_fifo_from_its_left_pixel() {
        let mut fifo = Fifo::default();
        fifo_push_bg_row(&mut fifo, 0b1000_0000, 0b1100_0000, 2, true, false);
        let pixels: Vec<u8> = (0..8).map(|_| fifo_pop(&mut fifo).pixel).collect();
        assert_eq!(pixels, [3, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(fifo_size(&fifo), 0);

        fifo_push_bg_row(&mut fifo, 0b1000_0000, 0b1100_0000, 2, true, true);
        let first = fifo_pop(&mut fifo);
        assert_eq!((first.pixel, first.palette, first.bg_priority), (0, 2, true));
        let pixels: Vec<u8> = (0..7).map(|_| fifo_pop(&mut fifo).pixel).collect();
        assert_eq!(pixels, [0, 0, 0, 0, 0, 2, 3]);
    }

    #[test]
    fn an_object_pixel_replaces_only_a_transparent_one_or_one_of_lower_priority() {
        let mut fifo = Fifo::default();
        fifo_overlay_object_row(&mut fifo, 0b1100_0000, 0, 1, false, 5, false);
        // The first pixel has priority 5; a pixel of priority 7 does not replace
        // it, but fills the transparent third pixel.
        fifo_overlay_object_row(&mut fifo, 0b1010_0000, 0b1010_0000, 2, false, 7, false);
        let items: Vec<FifoItem> = (0..3).map(|_| fifo_pop(&mut fifo)).collect();
        assert_eq!((items[0].pixel, items[0].palette), (1, 1));
        assert_eq!((items[1].pixel, items[1].palette), (1, 1));
        assert_eq!((items[2].pixel, items[2].palette), (3, 2));
        // A pixel of priority 3 replaces one of priority 5.
        let mut fifo = Fifo::default();
        fifo_overlay_object_row(&mut fifo, 0b1000_0000, 0, 1, false, 5, false);
        fifo_overlay_object_row(&mut fifo, 0, 0b1000_0000, 2, false, 3, false);
        assert_eq!(fifo_pop(&mut fifo).pixel, 2);
    }

    #[test]
    fn a_line_drawn_at_once_maps_the_background_through_bgp() {
        let mut gb = dmg();
        gb.io_registers[IO_LCDC as usize] = LCDC_ENABLE | LCDC_BG_EN | LCDC_TILE_SEL;
        gb.io_registers[IO_BGP as usize] = 0xE4;
        // Tile 0, row 0: color 1 in every pixel; the map is all tile 0.
        gb.vram[0] = 0xFF;
        gb.render_line();
        assert!(gb.screen[..160].iter().all(|&p| p == rgb(0xAA, 0xAA, 0xAA)));
        // Row 1 of the tile is color 0.
        assert_eq!(gb.screen[160], 0);
    }

    #[test]
    fn a_line_drawn_at_once_puts_objects_over_the_background() {
        let mut gb = dmg();
        gb.io_registers[IO_LCDC as usize] = LCDC_ENABLE | LCDC_BG_EN | LCDC_OBJ_EN | LCDC_TILE_SEL;
        gb.io_registers[IO_BGP as usize] = 0xE4;
        gb.io_registers[IO_OBP0 as usize] = 0xE4;
        gb.vram[0] = 0xFF;
        // Object 0 at the top left, tile 1, whose row 0 is color 3 in its first pixel.
        gb.oam[..4].copy_from_slice(&[16, 8, 1, 0]);
        gb.vram[0x10] = 0x80;
        gb.vram[0x11] = 0x80;
        gb.visible_objs[0] = 0;
        gb.n_visible_objs = 1;
        gb.render_line();
        assert_eq!(gb.screen[0], rgb(0, 0, 0));
        assert_eq!(gb.screen[1], rgb(0xAA, 0xAA, 0xAA));
        assert_eq!(gb.n_visible_objs, 0);
    }

    #[test]
    fn oam_info_lists_each_object_on_screen_once() {
        let mut gb = dmg();
        gb.oam[..4].copy_from_slice(&[16, 8, 3, 0x20]);
        gb.oam[4..8].copy_from_slice(&[20, 8, 3, 0]);
        let blank = OamInfo {
            image: [0; 128],
            x: 0,
            y: 0,
            tile: 0,
            flags: 0,
            oam_addr: 0,
            obscured_by_line_limit: false,
        };
        let mut dest = [blank; 40];
        let mut height = 0;
        assert_eq!(gb.get_oam_info(&mut dest, &mut height), 2);
        assert_eq!(height, 8);
        assert_eq!((dest[0].oam_addr, dest[0].flags), (0xFE00, 0x20));
        assert_eq!((dest[1].oam_addr, dest[1].y), (0xFE04, 20));
    }

    /// Runs the boot program of `model` without a cartridge for `steps`
    /// instructions, and every 61st instruction runs the PPU on two copies of the
    /// console, one through `display_run` and one through `display_run_full`, for
    /// several cycle counts, with and without `force`. Both copies must then save
    /// the same state and show the same picture. Returns how many of the checks
    /// started where the PPU sleeps through the cycles, the case that
    /// `display_run` shortens.
    fn display_run_matches_display_run_full(model: Model, boot: &[u8], steps: u32) -> (u32, u32) {
        let mut gb = Gb::init(model);
        gb.load_boot_rom_from_buffer(boot);
        gb.reset();
        let (mut sleeping, mut waiting) = (0, 0);
        for step in 0..steps {
            if step % 61 == 0 {
                // Fixed amounts, and those that end just before, at and just after
                // the time when the state machine acts.
                let wait = match gb.display_state {
                    5 => 160,
                    3 => gb.mode3_batching_length as i32 * 2,
                    _ => 1,
                };
                let edge = wait.wrapping_sub(gb.display_cycles) as u32;
                let edges = [edge.wrapping_sub(1), edge, edge.wrapping_add(1)];
                let mut calls = vec![(0, true), (4, false), (8, false), (24, false), (64, false)];
                calls.extend(edges.iter().filter(|&&c| c < 1000).map(|&c| (c, false)));
                calls.extend(edges.iter().filter(|&&c| c < 1000).map(|&c| (c, true)));
                for (cycles, force) in calls {
                    let after = gb.display_cycles.wrapping_add(cycles as i32);
                    if after <= 0 {
                        sleeping += 1;
                    } else if !force
                        && ((gb.display_state == 5 && after < 160)
                            || (gb.display_state == 3
                                && after < gb.mode3_batching_length as i32 * 2))
                    {
                        waiting += 1;
                    }
                    let mut short = gb.clone();
                    let mut full = gb.clone();
                    short.display_run(cycles, force);
                    full.display_run_full(cycles, force);
                    let (mut a, mut b) = (String::new(), String::new());
                    short.write_saved_fields(&mut a);
                    full.write_saved_fields(&mut b);
                    assert!(a == b, "step {step}, {cycles} cycles: the saved state differs");
                    assert!(short.screen == full.screen, "step {step}: the picture differs");
                }
            }
            gb.cpu_run();
        }
        (sleeping, waiting)
    }

    #[test]
    fn display_run_leaves_what_display_run_full_leaves_on_a_dmg() {
        let (sleeping, waiting) =
            display_run_matches_display_run_full(Model::DmgB, &crate::boot::DMG, 300_000);
        assert!(sleeping > 1000, "only {sleeping} checks while the PPU sleeps");
        assert!(waiting > 1000, "only {waiting} checks while it waits at a batch point");
    }

    #[test]
    fn display_run_leaves_what_display_run_full_leaves_on_a_cgb() {
        let (sleeping, waiting) =
            display_run_matches_display_run_full(Model::CgbE, &crate::boot::CGB, 300_000);
        assert!(sleeping > 1000, "only {sleeping} checks while the PPU sleeps");
        assert!(waiting > 1000, "only {waiting} checks while it waits at a batch point");
    }

    /// A small random number generator for the tests.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
    }

    /// Puts random objects, tiles, maps and registers of the picture into `gb`, as
    /// a game could have them: objects mostly near the lines and often crowded on
    /// a few, the window mostly on
    /// the screen, sometimes the STAT interrupts that end mode 3's batching.
    fn scramble(gb: &mut Gb, rng: &mut Lcg) {
        // Every other time, most objects near one line, so that lines have 10.
        let band = if rng.next().is_multiple_of(2) { Some(rng.next() % 160) } else { None };
        for (i, byte) in gb.oam.iter_mut().enumerate().take(0xA0) {
            *byte = match (i % 4, band) {
                (0, Some(band)) if !rng.next().is_multiple_of(4) => (band + rng.next() % 24) as u8,
                (0, _) => (rng.next() % 180) as u8,
                _ => rng.next() as u8,
            };
        }
        for _ in 0..512 {
            let i = rng.next() as usize % gb.vram.len();
            gb.vram[i] = rng.next() as u8;
        }
        // Through the bus, as the LCD has to be on.
        gb.write_memory(0xFF00 | IO_LCDC as u16, LCDC_ENABLE | rng.next() as u8);
        for register in [IO_SCX, IO_SCY, IO_BGP, IO_OBP0, IO_OBP1] {
            gb.io_registers[register as usize] = rng.next() as u8;
        }
        gb.io_registers[IO_WY as usize] = (rng.next() % 160) as u8;
        gb.io_registers[IO_WX as usize] =
            if rng.next().is_multiple_of(4) { 166 } else { (rng.next() % 176) as u8 };
        gb.io_registers[IO_STAT as usize] =
            (gb.io_registers[IO_STAT as usize] & 7) | (rng.next() as u8 & 0x78);
        gb.interrupt_enable = rng.next() as u8;
        for color in gb.background_palettes_rgb.iter_mut().chain(&mut gb.object_palettes_rgb) {
            *color = rng.next();
        }
        if gb.is_cgb() {
            gb.cgb_mode = rng.next().is_multiple_of(2);
        }
        gb.object_priority = (rng.next() % 2) as u8;
        gb.objects_disabled = rng.next().is_multiple_of(8);
        gb.background_disabled = rng.next().is_multiple_of(8);
    }

    /// Runs the display of a console whose LCD is on, with a random picture that
    /// changes every 600 steps, in steps of up to 32 cycles as the CPU gives them,
    /// some forced, and now and then a check of WY scheduled. At every 7th step, and every step in the OAM search or at a
    /// batch point, it runs the display from there twice, with its shortcuts and
    /// with the exact code, in the same 8 calls, and compares the saved state and
    /// the picture after each. Returns how many checks started in the OAM search
    /// (states 5 and 8), how many with objects on the line, and how many lines
    /// were drawn at once.
    fn shortcuts_match_the_exact_code(model: Model, steps: u32, seed: u64) -> (u32, u32, u32) {
        let mut gb = Gb::init(model);
        gb.reset();
        let mut rng = Lcg(seed);
        let (mut in_search, mut with_objects) = (0, 0);
        DRAWN.with(|drawn| drawn.set(0));
        for step in 0..steps {
            if step % 600 == 0 {
                scramble(&mut gb, &mut rng);
            }
            let searching = matches!(gb.display_state, 5 | 8);
            if step % 7 == 0 || searching || gb.display_state == 3 {
                in_search += searching as u32;
                with_objects += (gb.n_visible_objs != 0) as u32;
                let mut fast = gb.clone();
                let mut exact = gb.clone();
                for call in 0..8 {
                    let cycles = rng.next() % 33;
                    let force = rng.next().is_multiple_of(16);
                    fast.display_run_full(cycles, force);
                    EXACT.with(|e| e.set(true));
                    exact.display_run_full(cycles, force);
                    EXACT.with(|e| e.set(false));
                    let (mut a, mut b) = (String::new(), String::new());
                    fast.write_saved_fields(&mut a);
                    exact.write_saved_fields(&mut b);
                    assert!(a == b, "step {step}, call {call}: the saved state differs");
                    assert!(
                        fast.screen == exact.screen,
                        "step {step}, call {call}: the picture differs"
                    );
                }
            }
            // As a write to WY or LCDC would.
            if rng.next().is_multiple_of(256) {
                gb.wy_check_scheduled = true;
            }
            gb.display_run(rng.next() % 33, rng.next().is_multiple_of(64));
        }
        (in_search, with_objects, DRAWN.with(|drawn| drawn.get()))
    }

    #[test]
    fn the_display_s_shortcuts_leave_what_the_exact_code_leaves_on_a_dmg() {
        let (in_search, with_objects, drawn) =
            shortcuts_match_the_exact_code(Model::DmgB, 30_000, 1);
        assert!(drawn > 1000, "only {drawn} lines drawn at once");
        assert!(in_search > 1000, "only {in_search} checks in the OAM search");
        assert!(with_objects > 1000, "only {with_objects} checks with objects");
    }

    #[test]
    fn the_display_s_shortcuts_leave_what_the_exact_code_leaves_on_a_cgb() {
        let (in_search, with_objects, drawn) =
            shortcuts_match_the_exact_code(Model::CgbE, 30_000, 2);
        assert!(drawn > 1000, "only {drawn} lines drawn at once");
        assert!(in_search > 1000, "only {in_search} checks in the OAM search");
        assert!(with_objects > 1000, "only {with_objects} checks with objects");
    }

    #[test]
    fn dot_by_dot_mode3_fast_loop_matches_exact_code_on_dmg_and_cgb() {
        for (seed, model) in [(11, Model::DmgB), (22, Model::CgbE), (33, Model::CgbC)] {
            let mut gb = Gb::init(model);
            gb.reset();
            let mut rng = Lcg(seed);
            let mut mode3_checks = 0u32;
            for step in 0..8_000 {
                if step % 400 == 0 {
                    scramble(&mut gb, &mut rng);
                    // Disable window half the time so the clean dot-by-dot Mode 3 fast path runs.
                    if rng.next().is_multiple_of(2) {
                        gb.io_registers[IO_LCDC as usize] &= !LCDC_WIN_ENABLE;
                    }
                    gb.objects_disabled = false;
                    gb.background_disabled = false;
                }
                if gb.display_state == 3 || gb.display_state == 21 {
                    mode3_checks += 1;
                    let mut fast = gb.clone();
                    let mut exact = gb.clone();
                    // Force dot-by-dot mode 3 (like mid-line STAT/LY reads).
                    for call in 0..6 {
                        let cycles = 2 + (rng.next() % 40);
                        fast.display_run_full(cycles, true);
                        EXACT.with(|e| e.set(true));
                        exact.display_run_full(cycles, true);
                        EXACT.with(|e| e.set(false));
                        let (mut a, mut b) = (String::new(), String::new());
                        fast.write_saved_fields(&mut a);
                        exact.write_saved_fields(&mut b);
                        assert!(a == b, "{model:?} step {step} call {call}: saved state differs");
                        assert!(
                            fast.screen == exact.screen,
                            "{model:?} step {step} call {call}: screen differs"
                        );
                    }
                }
                gb.display_run(2 + (rng.next() % 28), true);
            }
            assert!(mode3_checks > 200, "{model:?}: only {mode3_checks} mode 3 checks");
        }
    }
}

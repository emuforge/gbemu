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
    pub(crate) fn update_dmg_palette(&mut self) {
        todo!("port display.c: GB_update_dmg_palette")
    }

    pub(crate) fn set_palette(&mut self, palette: Option<Palette>) {
        todo!("port display.c: GB_set_palette")
    }

    pub(crate) fn get_palette(&self) -> Option<Palette> {
        todo!("port display.c: GB_get_palette")
    }

    pub(crate) fn display_vblank(&mut self, r#type: VblankType) {
        todo!(
            "port display.c: GB_display_vblank (Left out: SGB render, turbo skipping, borders, debugger usage counters; the vblank callback is self.vblank_type)"
        )
    }

    pub(crate) fn convert_rgb15(&mut self, color: u16) -> u32 {
        todo!(
            "port display.c: GB_convert_rgb15 (for_border dropped (borders are left out): take for_border = false)"
        )
    }

    pub(crate) fn palette_changed(&mut self, background_palette: bool, index: u8) {
        todo!("port display.c: GB_palette_changed")
    }

    pub(crate) fn set_color_correction_mode(&mut self, mode: ColorCorrectionMode) {
        todo!("port display.c: GB_set_color_correction_mode")
    }

    pub(crate) fn set_light_temperature(&mut self, temperature: f64) {
        todo!("port display.c: GB_set_light_temperature")
    }

    fn wy_check(&mut self) {
        todo!("port display.c: wy_check")
    }

    pub(crate) fn stat_update(&mut self) {
        todo!("port display.c: GB_STAT_update")
    }

    pub(crate) fn lcd_off(&mut self) {
        todo!("port display.c: GB_lcd_off")
    }

    fn oam_read(&mut self, addr: u8) -> u8 {
        todo!("port display.c: oam_read")
    }

    fn add_object_from_index(&mut self, index: u32) {
        todo!("port display.c: add_object_from_index")
    }

    fn render_pixel_if_possible(&mut self) {
        todo!("port display.c: render_pixel_if_possible")
    }

    fn dma_sync(&mut self, cycles: &mut u32) {
        todo!("port display.c: dma_sync")
    }

    fn fetcher_y(&mut self) -> u8 {
        todo!("port display.c: fetcher_y")
    }

    fn vram_read(&mut self, addr: u16) -> u8 {
        todo!("port display.c: vram_read")
    }

    fn data_for_tile_sel_glitch(&mut self, should_use: &mut bool, cgb_d_glitch: &mut bool) -> u8 {
        todo!("port display.c: data_for_tile_sel_glitch")
    }

    pub(crate) fn update_wx_glitch(&mut self) {
        todo!("port display.c: GB_update_wx_glitch")
    }

    fn advance_fetcher_state_machine(&mut self, cycles: &mut u32) {
        todo!("port display.c: advance_fetcher_state_machine")
    }

    fn get_object_line_address(&mut self, y: u8, tile: u8, flags: u8) -> u16 {
        todo!("port display.c: get_object_line_address")
    }

    fn get_tile_data(
        &self,
        tile_x: u8,
        y: u8,
        map: u16,
        attributes: &mut u8,
        data0: &mut u8,
        data1: &mut u8,
    ) {
        todo!("port display.c: get_tile_data")
    }

    fn render_line(&mut self) {
        todo!("port display.c: render_line")
    }

    fn mode3_batching_length(&mut self) -> u16 {
        todo!("port display.c: mode3_batching_length")
    }

    fn x_for_object_match(&mut self) -> u8 {
        todo!("port display.c: x_for_object_match")
    }

    fn update_frame_parity(&mut self) {
        todo!("port display.c: update_frame_parity")
    }

    pub(crate) fn display_run(&mut self, cycles: u32, force: bool) {
        todo!("port display.c: GB_display_run")
    }

    pub(crate) fn draw_tileset(
        &mut self,
        dest: &mut [u32],
        palette_type: PaletteType,
        palette_index: u8,
    ) {
        todo!("port display.c: GB_draw_tileset")
    }

    pub(crate) fn draw_tilemap(
        &mut self,
        dest: &mut [u32],
        palette_type: PaletteType,
        palette_index: u8,
        map_type: MapType,
        tileset_type: TilesetType,
    ) {
        todo!("port display.c: GB_draw_tilemap")
    }

    pub(crate) fn get_oam_info(&mut self, dest: &mut [OamInfo; 40], object_height: &mut u8) -> u8 {
        todo!("port display.c: GB_get_oam_info")
    }

    pub(crate) fn is_odd_frame(&mut self) -> bool {
        todo!("port display.c: GB_is_odd_frame")
    }

    pub(crate) fn set_object_rendering_disabled(&mut self, disabled: bool) {
        todo!("port display.c: GB_set_object_rendering_disabled")
    }

    pub(crate) fn set_background_rendering_disabled(&mut self, disabled: bool) {
        todo!("port display.c: GB_set_background_rendering_disabled")
    }

    pub(crate) fn is_object_rendering_disabled(&mut self) -> bool {
        todo!("port display.c: GB_is_object_rendering_disabled")
    }

    pub(crate) fn is_background_rendering_disabled(&mut self) -> bool {
        todo!("port display.c: GB_is_background_rendering_disabled")
    }

    pub(crate) fn get_screen_width(&mut self) -> u32 {
        todo!("port display.c: GB_get_screen_width (no borders: always WIDTH)")
    }

    pub(crate) fn get_screen_height(&mut self) -> u32 {
        todo!("port display.c: GB_get_screen_height (no borders: always LINES)")
    }

    pub(crate) fn get_usual_frame_rate(&mut self) -> f64 {
        todo!("port display.c: GB_get_usual_frame_rate")
    }
}

fn fifo_size(fifo: &Fifo) -> u32 {
    todo!("port display.c: fifo_size")
}

fn fifo_clear(fifo: &mut Fifo) {
    todo!("port display.c: fifo_clear")
}

fn fifo_pop(fifo: &mut Fifo) -> FifoItem {
    todo!("port display.c: fifo_pop")
}

fn fifo_push_bg_row(
    fifo: &mut Fifo,
    lower: u8,
    upper: u8,
    palette: u8,
    bg_priority: bool,
    flip_x: bool,
) {
    todo!("port display.c: fifo_push_bg_row")
}

fn fifo_overlay_object_row(
    fifo: &mut Fifo,
    lower: u8,
    upper: u8,
    palette: u8,
    bg_priority: bool,
    priority: u8,
    flip_x: bool,
) {
    todo!("port display.c: fifo_overlay_object_row")
}

fn temperature_tint(temperature: f64, r: &mut f64, g: &mut f64, b: &mut f64) {
    todo!("port display.c: temperature_tint")
}

fn scale_channel(x: u8) -> u8 {
    todo!("port display.c: scale_channel")
}

fn scale_channel_with_curve(x: u8) -> u8 {
    todo!("port display.c: scale_channel_with_curve")
}

fn scale_channel_with_curve_agb(x: u8) -> u8 {
    todo!("port display.c: scale_channel_with_curve_agb")
}

fn flip(x: u8) -> u8 {
    todo!("port display.c: flip")
}

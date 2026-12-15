//! gbemu's standalone mode. The app is forge's: this says what the Game Boy is, and joins its
//! core to it.
//!
//! It is a library so that Android, and a front end with several cores in it, can load it: the
//! desktop's `main` (`main.rs`) and Android's `android_main` both start forge-app with
//! [`EMULATOR`], and a front end takes the core as [`CORE`].
#![deny(unsafe_code)]

use forge_app::screen::Screen;
#[cfg(feature = "palettes")]
use forge_app::standalone::Files;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start, Values,
};
#[cfg(feature = "lcd")]
use forge_extra_lcd::{
    BLEND_CHOICES, BlendMode, ColorProfile, DARK_FILTER_CHOICES, FrameBlender, LcdColorCorrector,
    dark_filter_from_index,
};
use gbemu_core::button as pad;
use gbemu_core::{
    CHOICES, ColorCorrection, DmgPalette, GameBoy, HighpassFilter, Model, NAMES, SCREEN_HEIGHT,
    SCREEN_WIDTH, boot,
};

const fn button(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// The Game Boy's buttons, where they are on a standard gamepad: A on the right of the face
/// buttons and B below it, as on the console.
static BUTTONS: [Button; 8] = [
    button("a", "east"),
    button("b", "south"),
    button("select", "select"),
    button("start", "start"),
    button("up", "up"),
    button("down", "down"),
    button("left", "left"),
    button("right", "right"),
];

/// What each of them is for the core, in the same order.
const BITS: [u8; 8] =
    [pad::A, pad::B, pad::SELECT, pad::START, pad::UP, pad::DOWN, pad::LEFT, pad::RIGHT];

/// The choices for a game for the monochrome models on the Color: as its header gives them, or one
/// of the 12 that the console offers for buttons held at power on, by their colours.
static MONOCHROME_COLOURS: [&str; NAMES.len() + 1] = {
    let mut all = ["Auto, by the game"; NAMES.len() + 1];
    let mut at = 0;
    while at < NAMES.len() {
        all[at + 1] = NAMES[at];
        at += 1;
    }
    all
};

#[cfg(feature = "palettes")]
const SHADE_CHOICES: &[&str] = &[
    "Olive green",
    "Greyscale",
    "Game Boy Pocket",
    "Game Boy Light",
    "Amber",
    "Crimson",
    "Ice Blue",
];

#[cfg(not(feature = "palettes"))]
const SHADE_CHOICES: &[&str] = &["Olive green", "Greyscale", "Game Boy Pocket", "Game Boy Light"];

const fn setting(
    name: &'static str,
    label: &'static str,
    values: Values,
    default: i32,
    at_reset: bool,
) -> Setting {
    Setting {
        name,
        label,
        values,
        default,
        at_reset,
        on_controls: false,
        excludes: "",
        per_game: false,
    }
}

/// Flat player-first settings list (most-used at the top, hardware/extra tweaks below).
const SETTINGS: &[Setting] = &[
    // Auto: the Color for a game whose header says that it is made for the Color, and the
    // Game Boy for the others.
    setting(
        "model",
        "Model",
        Values::Choice(&[
            "Auto",
            "Game Boy",
            "Game Boy Color",
            "Game Boy Pocket (MGB)",
            "Game Boy Advance (AGB)",
            "Game Boy Player",
        ]),
        0,
        true,
    ),
    #[cfg(feature = "palettes")]
    setting(
        "shades",
        "Game Boy screen",
        Values::Files(Files::new(SHADE_CHOICES, "palettes")),
        0,
        false,
    ),
    #[cfg(not(feature = "palettes"))]
    setting("shades", "Game Boy screen", Values::Choice(SHADE_CHOICES), 0, false),
    setting(
        "colour_correction",
        "Color screen",
        Values::Choice(&[
            "Modern, balanced",
            "Modern, more contrast",
            "Modern, accurate",
            "As the game wrote it",
            "The console's curves",
            "Less contrast",
            "Low contrast",
        ]),
        0,
        false,
    ),
    setting(
        "monochrome_colours",
        "Game Boy games on the Color",
        Values::Choice(&MONOCHROME_COLOURS),
        0,
        false,
    ),
    #[cfg(feature = "lcd")]
    setting("frame_blending", "Frame Blending", Values::Choice(BLEND_CHOICES), 0, false),
    #[cfg(feature = "lcd")]
    setting("dark_filter", "Dark Filter", Values::Choice(DARK_FILTER_CHOICES), 0, false),
    setting(
        "audio_high_pass",
        "Audio High-Pass Filter",
        Values::Choice(&["Accurate", "Remove DC", "Off"]),
        0,
        false,
    ),
    #[cfg(feature = "audio_interference")]
    setting("audio_hum", "Audio Interference Hum", Values::Toggle, 0, false),
    #[cfg(feature = "rumble_plus")]
    setting(
        "artificial_rumble",
        "Artificial Rumble",
        Values::Choice(&["Off", "Light", "Medium", "Strong"]),
        0,
        false,
    ),
    setting("rtc_mode", "Real-Time Clock", Values::Choice(&["Wall Clock", "Emulated"]), 0, false),
];

fn setting_index(name: &str) -> Option<usize> {
    SETTINGS.iter().position(|s| s.name == name)
}

fn setting_value(values: &[i32], name: &str) -> i32 {
    setting_index(name)
        .and_then(|idx| values.get(idx).copied())
        .unwrap_or_else(|| SETTINGS.iter().find(|s| s.name == name).map_or(0, |s| s.default))
}

#[cfg(feature = "palettes")]
const PALETTE_AMBER: [[u8; 3]; 5] = [
    [0x18, 0x0C, 0x00],
    [0x6B, 0x3A, 0x04],
    [0xC4, 0x7A, 0x16],
    [0xFF, 0xCC, 0x5C],
    [0xFF, 0xCC, 0x5C],
];
#[cfg(feature = "palettes")]
const PALETTE_CRIMSON: [[u8; 3]; 5] = [
    [0x16, 0x00, 0x04],
    [0x6E, 0x0B, 0x14],
    [0xC6, 0x28, 0x28],
    [0xFF, 0xB3, 0xB3],
    [0xFF, 0xB3, 0xB3],
];
#[cfg(feature = "palettes")]
const PALETTE_ICE_BLUE: [[u8; 3]; 5] = [
    [0x08, 0x18, 0x24],
    [0x2C, 0x5E, 0x7A],
    [0x78, 0xB4, 0xCC],
    [0xE0, 0xF4, 0xFF],
    [0xE0, 0xF4, 0xFF],
];

fn shades(value: i32) -> DmgPalette {
    match value {
        1 => DmgPalette::Grey,
        2 => DmgPalette::Mgb,
        3 => DmgPalette::Gbl,
        #[cfg(feature = "palettes")]
        4 => DmgPalette::Custom(PALETTE_AMBER),
        #[cfg(feature = "palettes")]
        5 => DmgPalette::Custom(PALETTE_CRIMSON),
        #[cfg(feature = "palettes")]
        6 => DmgPalette::Custom(PALETTE_ICE_BLUE),
        _ => DmgPalette::Dmg,
    }
}

/// Parses a custom `.pal` file (12-byte or 15-byte binary RGB, or 4/5 hex `#RRGGBB` lines)
/// into the 5-color `[darkest..lightest, lcd_off]` table expected by [`DmgPalette::Custom`].
#[cfg(feature = "palettes")]
fn parse_dmg_palette(bytes: &[u8]) -> Option<[[u8; 3]; 5]> {
    if bytes.len() == 15 {
        return Some([
            [bytes[0], bytes[1], bytes[2]],
            [bytes[3], bytes[4], bytes[5]],
            [bytes[6], bytes[7], bytes[8]],
            [bytes[9], bytes[10], bytes[11]],
            [bytes[12], bytes[13], bytes[14]],
        ]);
    }
    if bytes.len() == 12 {
        let lightest = [bytes[9], bytes[10], bytes[11]];
        return Some([
            [bytes[0], bytes[1], bytes[2]],
            [bytes[3], bytes[4], bytes[5]],
            [bytes[6], bytes[7], bytes[8]],
            lightest,
            lightest,
        ]);
    }
    let text = core::str::from_utf8(bytes).ok()?;
    let mut parsed = [[0u8; 3]; 5];
    let mut count = 0usize;
    for raw_line in text.lines() {
        let line = raw_line.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let hex = line.strip_prefix('#').or_else(|| line.strip_prefix("0x")).unwrap_or(line);
        if hex.len() == 6
            && let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            )
        {
            if count < 5 {
                parsed[count] = [r, g, b];
                count += 1;
            }
            if count == 5 {
                break;
            }
        }
    }
    if count == 4 {
        parsed[4] = parsed[3];
        Some(parsed)
    } else if count == 5 {
        Some(parsed)
    } else {
        None
    }
}

/// The colours of the Monochrome setting's value: `None` for those of the boot program.
fn monochrome_colours(value: i32) -> Option<&'static gbemu_core::Colours> {
    usize::try_from(value).ok()?.checked_sub(1).and_then(|at| CHOICES.get(at))
}

fn colour_correction(value: i32) -> ColorCorrection {
    match value {
        1 => ColorCorrection::ModernBoostContrast,
        2 => ColorCorrection::ModernAccurate,
        3 => ColorCorrection::Disabled,
        4 => ColorCorrection::CorrectCurves,
        5 => ColorCorrection::ReduceContrast,
        6 => ColorCorrection::LowContrast,
        _ => ColorCorrection::ModernBalanced,
    }
}

const fn highpass_filter(value: i32) -> HighpassFilter {
    match value {
        1 => HighpassFilter::RemoveDcOffset,
        2 => HighpassFilter::Off,
        _ => HighpassFilter::Accurate,
    }
}

/// The model a game is played on, for the Model setting.
fn model_for(setting: i32, rom: &[u8]) -> Model {
    match setting {
        1 => Model::DmgB,
        2 => Model::CgbE,
        3 => Model::Mgb,
        4 => Model::AgbA,
        5 => Model::GbpA,
        _ => auto_model(rom),
    }
}

/// The model that Auto plays a game on, which the lab chooses too: the Color for a game whose
/// header's byte at $0143 has bit 7, as one made for the Color has, and the Game Boy for the others.
pub fn auto_model(rom: &[u8]) -> Model {
    if rom.get(0x143).is_some_and(|flag| flag & 0x80 != 0) { Model::CgbE } else { Model::DmgB }
}

/// Subtle deterministic DMG/GBC LCD scan-hum and power-rail buzz mixed in when `audio_hum` is on.
#[cfg(feature = "audio_interference")]
fn apply_audio_hum(samples: &mut [i16], phase: &mut u32) {
    // 48,000 Hz / 59.7275 Hz ~= 804 samples per LCD frame; 9198 Hz HBlank ~= 5.2 samples.
    const FRAME_PERIOD: u32 = 804;
    for pair in samples.as_chunks_mut::<2>().0 {
        let p = *phase;
        *phase = p.wrapping_add(1);
        let in_frame = p % FRAME_PERIOD;
        // Soft 59.7 Hz triangle wave plus subtle 9.2 kHz LCD scanline pulse.
        let half = FRAME_PERIOD / 2;
        let tri = if in_frame < half {
            (in_frame as i32) - (half as i32 / 2)
        } else {
            (half as i32) - ((in_frame - half) as i32) - (half as i32 / 2)
        };
        let hum = (tri * 240) / (half as i32);
        let scan = if p.is_multiple_of(5) { 48 } else { -12 };
        let delta = (hum + scan) as i16;
        pair[0] = pair[0].saturating_add(delta);
        pair[1] = pair[1].saturating_add(delta);
    }
}

/// Computes a smooth rumble intensity (`0.0..=1.0`) from low-frequency audio energy at strength
/// level `1` (Light), `2` (Medium), or `3` (Strong).
#[cfg(feature = "rumble_plus")]
fn compute_artificial_rumble(samples: &[i16], bass_lp: &mut i32, current: f32, level: u8) -> f32 {
    if level == 0 {
        return 0.0;
    }
    if samples.is_empty() {
        return (current * 0.7).max(0.0);
    }
    let mut energy: u64 = 0;
    let mut count: u64 = 0;
    for pair in samples.as_chunks::<2>().0 {
        let mono = (i32::from(pair[0]) + i32::from(pair[1])) >> 1;
        // ~180 Hz 1-pole low-pass at 48 kHz (alpha = 1/32).
        *bass_lp += (mono - *bass_lp) >> 5;
        energy += u64::from((*bass_lp).unsigned_abs());
        count += 1;
    }
    let avg = energy.checked_div(count).map_or(0.0, |v| v as f32 / 32_768.0);
    let (threshold, gain, cap) = match level {
        1 => (0.055, 3.2, 0.45),
        2 => (0.045, 5.0, 0.75),
        _ => (0.032, 7.5, 1.00),
    };
    let target = if avg > threshold { ((avg - threshold) * gain).min(cap) } else { 0.0 };
    if target > current {
        target
    } else {
        let decayed = current * 0.72;
        if decayed < 0.02 { 0.0 } else { decayed }
    }
}

#[cfg(not(target_family = "wasm"))]
fn unix_now_secs() -> Option<u64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// The sound's rate, in samples a second for each side.
const SOUND_RATE: u32 = 48_000;

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "gbemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["gb", "gbc", "sgb"],
    buttons: &BUTTONS,
    // A handheld: its picture is in the shape of its own screen at first, not 4:3.
    own_screen: true,
    settings: SETTINGS,
    help: "\
Keys: arrows or W A S D, X (A), Z (B), Enter (Start), Backspace (Select)
Gamepad: D-pad or left stick, right face button (A), bottom face button (B), start, select",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

/// The core's buttons for the app's bits.
fn held_buttons(held: u32) -> u8 {
    BITS.iter()
        .enumerate()
        .fold(0, |all, (at, bit)| if held & 1 << at != 0 { all | bit } else { all })
}

struct Game {
    gb: GameBoy,
    /// The game's file, which its id is made from.
    data: Vec<u8>,
    /// Filtered copy of the last frame's sound when `audio_hum` is active.
    #[cfg(feature = "audio_interference")]
    sound: Vec<i16>,
    #[cfg(feature = "audio_interference")]
    sound_filtered: bool,
    /// The cartridge's battery RAM as it was last written, when it has any.
    battery: Option<Vec<u8>>,
    /// `0` = Wall Clock, `1` = Emulated.
    #[cfg(not(target_family = "wasm"))]
    rtc_mode: i32,
    #[cfg(not(target_family = "wasm"))]
    rtc_frame_counter: u32,
    #[cfg(feature = "palettes")]
    palette_files: Option<Files>,
    #[cfg(feature = "lcd")]
    dark_corrector: LcdColorCorrector,
    #[cfg(feature = "lcd")]
    blend_mode: BlendMode,
    #[cfg(feature = "lcd")]
    blender: FrameBlender,
    #[cfg(feature = "audio_interference")]
    audio_hum: bool,
    #[cfg(feature = "audio_interference")]
    hum_phase: u32,
    #[cfg(feature = "rumble_plus")]
    artificial_rumble: u8,
    #[cfg(feature = "rumble_plus")]
    rumble_enabled: bool,
    #[cfg(feature = "rumble_plus")]
    rumble_bass_lp: i32,
    #[cfg(feature = "rumble_plus")]
    artificial_rumble_level: f32,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let settings = start.settings();
        let model = model_for(setting_value(settings, "model"), game);
        let mut gb = GameBoy::new(model, boot::for_model(model), 0).map_err(|e| e.to_string())?;
        gb.load_rom(game).map_err(|e| e.to_string())?;
        gb.set_sample_rate(SOUND_RATE);
        #[cfg(feature = "palettes")]
        let palette_files = setting_index("shades").and_then(|idx| start.files(idx));
        let shades_val = setting_value(settings, "shades");
        #[cfg(feature = "palettes")]
        let dmg_pal = resolve_shades(shades_val, palette_files);
        #[cfg(not(feature = "palettes"))]
        let dmg_pal = shades(shades_val);
        gb.set_dmg_palette(dmg_pal);
        gb.set_color_correction(colour_correction(setting_value(settings, "colour_correction")));
        gb.set_monochrome_colours(monochrome_colours(setting_value(
            settings,
            "monochrome_colours",
        )));
        gb.set_highpass_filter(highpass_filter(setting_value(settings, "audio_high_pass")));
        #[cfg(not(target_family = "wasm"))]
        let rtc_mode = setting_value(settings, "rtc_mode");
        #[cfg(not(target_family = "wasm"))]
        if rtc_mode == 0
            && let Some(now) = unix_now_secs()
        {
            gb.sync_rtc_to_unix_time(now);
        }
        let battery = (gb.battery_size() > 0).then(|| gb.save_battery());
        Ok(Self {
            gb,
            data: game.to_vec(),
            #[cfg(feature = "audio_interference")]
            sound: Vec::new(),
            #[cfg(feature = "audio_interference")]
            sound_filtered: false,
            battery,
            #[cfg(not(target_family = "wasm"))]
            rtc_mode,
            #[cfg(not(target_family = "wasm"))]
            rtc_frame_counter: 0,
            #[cfg(feature = "palettes")]
            palette_files,
            #[cfg(feature = "lcd")]
            dark_corrector: LcdColorCorrector::with_settings(
                ColorProfile::Off,
                dark_filter_from_index(setting_value(settings, "dark_filter").max(0) as usize),
            ),
            #[cfg(feature = "lcd")]
            blend_mode: BlendMode::from_blend_index(
                setting_value(settings, "frame_blending").max(0) as usize,
            ),
            #[cfg(feature = "lcd")]
            blender: FrameBlender::new(),
            #[cfg(feature = "audio_interference")]
            audio_hum: setting_value(settings, "audio_hum") != 0,
            #[cfg(feature = "audio_interference")]
            hum_phase: 0,
            #[cfg(feature = "rumble_plus")]
            artificial_rumble: setting_value(settings, "artificial_rumble").clamp(0, 3) as u8,
            #[cfg(feature = "rumble_plus")]
            rumble_enabled: false,
            #[cfg(feature = "rumble_plus")]
            rumble_bass_lp: 0,
            #[cfg(feature = "rumble_plus")]
            artificial_rumble_level: 0.0,
        })
    }
}

#[cfg(feature = "palettes")]
fn resolve_shades(value: i32, files: Option<Files>) -> DmgPalette {
    if let Some(path) = files.and_then(|f| f.path(value))
        && let Ok(bytes) = std::fs::read(path)
        && let Some(colors) = parse_dmg_palette(&bytes)
    {
        return DmgPalette::Custom(colors);
    }
    shades(value)
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        let model = match self.gb.model() {
            Model::DmgB => "Game Boy",
            Model::Mgb => "Game Boy Pocket",
            Model::AgbA => "Game Boy Advance",
            Model::GbpA => "Game Boy Player",
            _ => "Game Boy Color",
        };
        ("Model", model.into())
    }

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        #[cfg(not(target_family = "wasm"))]
        if self.rtc_mode == 0 {
            self.rtc_frame_counter = self.rtc_frame_counter.wrapping_add(1);
            if self.rtc_frame_counter.is_multiple_of(60)
                && let Some(now) = unix_now_secs()
            {
                self.gb.sync_rtc_to_unix_time(now);
            }
        }
        self.gb.run_frame(held_buttons(input[0].buttons));
        #[cfg(feature = "audio_interference")]
        if self.audio_hum {
            self.sound.clear();
            self.sound.extend_from_slice(self.gb.samples_pcm());
            apply_audio_hum(&mut self.sound, &mut self.hum_phase);
            self.sound_filtered = true;
        } else {
            self.sound_filtered = false;
        }
        #[cfg(feature = "rumble_plus")]
        if self.artificial_rumble > 0 && self.rumble_enabled && !self.gb.has_rumble() {
            #[cfg(feature = "audio_interference")]
            let samples: &[i16] =
                if self.sound_filtered { &self.sound } else { self.gb.samples_pcm() };
            #[cfg(not(feature = "audio_interference"))]
            let samples: &[i16] = self.gb.samples_pcm();
            self.artificial_rumble_level = compute_artificial_rumble(
                samples,
                &mut self.rumble_bass_lp,
                self.artificial_rumble_level,
                self.artificial_rumble,
            );
        } else {
            self.artificial_rumble_level = 0.0;
        }
        if self.gb.battery_dirty() {
            self.gb.clear_battery_dirty();
            self.battery = Some(self.gb.save_battery());
        }
        Ok(())
    }

    /// The console has no reset button: this turns it off and on.
    fn reset(&mut self) -> bool {
        self.gb.reset();
        #[cfg(feature = "lcd")]
        self.blender.reset();
        #[cfg(feature = "audio_interference")]
        {
            self.hum_phase = 0;
            self.sound_filtered = false;
        }
        #[cfg(feature = "rumble_plus")]
        {
            self.rumble_bass_lp = 0;
            self.artificial_rumble_level = 0.0;
        }
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        // Each dot is written once, where the screen wants it: the core's pixels are RGBA with
        // red in the low byte.
        let into = screen.pixels(SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
        for (&pixel, out) in self.gb.frame().iter().zip(into.as_chunks_mut::<4>().0) {
            *out = pixel.to_le_bytes();
            out[3] = 0xFF;
        }
        #[cfg(feature = "lcd")]
        {
            self.blender.apply_rgba(into, self.blend_mode);
            self.dark_corrector.apply_rgba(into);
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        SCREEN_WIDTH as f64 / SCREEN_HEIGHT as f64
    }

    fn sound(&self) -> &[i16] {
        #[cfg(feature = "audio_interference")]
        if self.sound_filtered {
            return &self.sound;
        }
        self.gb.samples_pcm()
    }

    fn sound_rate(&self) -> f64 {
        SOUND_RATE.into()
    }

    fn frame_rate(&self) -> f64 {
        self.gb.frame_rate()
    }

    fn set(&mut self, setting: usize, value: i32) {
        let Some(def) = SETTINGS.get(setting) else {
            return;
        };
        match def.name {
            "shades" => {
                #[cfg(feature = "palettes")]
                let pal = resolve_shades(value, self.palette_files);
                #[cfg(not(feature = "palettes"))]
                let pal = shades(value);
                self.gb.set_dmg_palette(pal);
            }
            "colour_correction" => self.gb.set_color_correction(colour_correction(value)),
            "monochrome_colours" => self.gb.set_monochrome_colours(monochrome_colours(value)),
            "audio_high_pass" => self.gb.set_highpass_filter(highpass_filter(value)),
            "rtc_mode" => {
                #[cfg(not(target_family = "wasm"))]
                {
                    self.rtc_mode = value;
                    if self.rtc_mode == 0
                        && let Some(now) = unix_now_secs()
                    {
                        self.gb.sync_rtc_to_unix_time(now);
                    }
                }
                #[cfg(target_family = "wasm")]
                let _ = value;
            }
            #[cfg(feature = "lcd")]
            "frame_blending" => {
                self.blend_mode = BlendMode::from_blend_index(value.max(0) as usize);
                if self.blend_mode.is_off() {
                    self.blender.reset();
                }
            }
            #[cfg(feature = "lcd")]
            "dark_filter" => {
                self.dark_corrector.set_dark_filter(dark_filter_from_index(value.max(0) as usize));
            }
            #[cfg(feature = "audio_interference")]
            "audio_hum" => {
                self.audio_hum = value != 0;
                if !self.audio_hum {
                    self.hum_phase = 0;
                }
            }
            #[cfg(feature = "rumble_plus")]
            "artificial_rumble" => {
                self.artificial_rumble = value.clamp(0, 3) as u8;
                if self.artificial_rumble == 0 {
                    self.rumble_bass_lp = 0;
                    self.artificial_rumble_level = 0.0;
                }
            }
            _ => {}
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.gb.save_state()
    }

    /// A cartridge with a rumble motor rumbles the gamepad, and with `rumble_plus` compiled in
    /// any game can toggle artificial rumble live without restarting.
    fn rumbles(&self) -> bool {
        #[cfg(feature = "rumble_plus")]
        {
            true
        }
        #[cfg(not(feature = "rumble_plus"))]
        {
            self.gb.has_rumble()
        }
    }

    fn set_rumble(&mut self, on: bool) {
        self.gb.set_rumble(on);
        #[cfg(feature = "rumble_plus")]
        {
            self.rumble_enabled = on;
            if !on {
                self.artificial_rumble_level = 0.0;
            }
        }
    }

    fn rumble(&self, _player: usize) -> f32 {
        #[cfg(feature = "rumble_plus")]
        if !self.gb.has_rumble() && self.artificial_rumble > 0 {
            return self.artificial_rumble_level;
        }
        self.gb.rumble()
    }

    /// The cartridge's battery RAM is the state's from now on, and is what the app keeps (it
    /// copied the one from before first).
    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.gb.load_state(state)?;
        self.gb.clear_battery_dirty();
        self.battery = (self.gb.battery_size() > 0).then(|| self.gb.save_battery());
        #[cfg(feature = "lcd")]
        self.blender.reset();
        #[cfg(feature = "audio_interference")]
        {
            self.hum_phase = 0;
            self.sound_filtered = false;
        }
        #[cfg(feature = "rumble_plus")]
        {
            self.rumble_bass_lp = 0;
            self.artificial_rumble_level = 0.0;
        }
        Ok(())
    }

    fn battery(&self) -> Option<&[u8]> {
        self.battery.as_deref()
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        if self.gb.battery_size() == 0 {
            return false;
        }
        self.gb.load_battery(kept);
        #[cfg(not(target_family = "wasm"))]
        if self.rtc_mode == 0
            && let Some(now) = unix_now_secs()
        {
            self.gb.sync_rtc_to_unix_time(now);
        }
        self.battery = Some(self.gb.save_battery());
        true
    }

    fn system_ram(&mut self) -> Option<&mut [u8]> {
        Some(self.gb.work_ram_mut())
    }
}

/// The core as a front end takes it: a game is a file that is read whole.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Files };

/// What the desktop knows the app by: its id, its icon and its desktop entry (forge-app's
/// `desktop`). A front end can show the icon too.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "gbemu",
    icon: Some(include_bytes!("../../../packaging/linux/gbemu.png")),
    entry: Some(include_str!("../../../packaging/linux/gbemu.desktop")),
};

/// Does all that the desktop app does.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main(&EMULATOR)
}

/// Where Android starts the app (forge-app's NativeActivity). A front end with several cores in
/// one library has its own, and turns this one off (the `activity` feature).
#[cfg(all(target_os = "android", feature = "activity"))]
#[allow(unsafe_code, reason = "the activity finds the app by this name")]
#[unsafe(no_mangle)]
fn android_main(app: forge_app::standalone::AndroidApp) {
    forge_app::standalone::android_main(&EMULATOR, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_button_is_its_own_on_the_controller() {
        let all = (0..BUTTONS.len()).fold(0u8, |all, at| {
            let bit = held_buttons(1 << at);
            assert!(bit.is_power_of_two() && all & bit == 0, "{}", BUTTONS[at].name);
            all | bit
        });
        assert_eq!(all, 0xFF);
    }

    /// A cartridge with RAM and a battery, whose program counts in the first byte of its RAM.
    fn counting_cartridge() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp $0150
        rom[0x147] = 0x03; // MBC1, RAM and a battery
        rom[0x149] = 2; // 8 KiB
        rom[0x150..0x15C].copy_from_slice(&[
            0x3E, 0x0A, 0xEA, 0x00, 0x00, // ld a,$0A; ld ($0000),a: RAM on
            0x3C, 0xEA, 0x00, 0xA0, // inc a; ld ($A000),a
            0xC3, 0x55, 0x01, // jp $0155
        ]);
        rom
    }

    #[test]
    fn a_loaded_state_s_battery_ram_is_what_the_app_keeps() {
        let start = Start::for_tests(&[0; SETTINGS.len()]);
        let mut game = Game::load(&counting_cartridge(), &start).unwrap();
        let input = [Input::default(); PLAYERS];
        for _ in 0..60 {
            game.step(&input).unwrap();
        }
        let state = game.save_state();
        let then = game.gb.save_battery();
        for _ in 0..10 {
            game.step(&input).unwrap();
        }
        assert_ne!(game.battery(), Some(&then[..]));
        game.load_state(&state).unwrap();
        assert_eq!(game.battery(), Some(&then[..]));
        assert!(game.load_state(b"no state").is_err());
        assert_eq!(game.battery(), Some(&then[..]));
    }

    #[test]
    fn the_colours_of_monochrome_games_are_auto_then_each_choice_by_its_name() {
        assert_eq!(MONOCHROME_COLOURS.len(), 13);
        assert!(monochrome_colours(0).is_none());
        for (at, name) in MONOCHROME_COLOURS.iter().enumerate().skip(1) {
            assert_eq!(monochrome_colours(at as i32).map(|c| c.name), Some(*name));
        }
        assert!(monochrome_colours(13).is_none());
    }

    #[test]
    fn auto_plays_a_game_for_the_color_on_the_color() {
        let mut header = vec![0; 0x150];
        assert_eq!(model_for(0, &header), Model::DmgB);
        header[0x143] = 0x80;
        assert_eq!(model_for(0, &header), Model::CgbE);
        assert_eq!(model_for(1, &header), Model::DmgB);
        assert_eq!(model_for(3, &header), Model::Mgb);
        assert_eq!(model_for(4, &header), Model::AgbA);
        assert_eq!(model_for(5, &header), Model::GbpA);
    }

    #[test]
    fn settings_defaults_and_zero_cost_extras_when_off() {
        for s in SETTINGS {
            assert_eq!(s.default, 0, "setting {} should default to 0", s.name);
        }
        let start = Start::for_tests(&[0; SETTINGS.len()]);
        let mut game = Game::load(&counting_cartridge(), &start).unwrap();
        assert_eq!(game.system_ram().unwrap().len(), 8 * 1024);
        assert_eq!(game.rumbles(), cfg!(feature = "rumble_plus"));
        assert_eq!(game.rumble(0), 0.0);

        #[cfg(feature = "lcd")]
        {
            assert!(game.dark_corrector.is_off());
            assert!(!game.dark_corrector.has_lut());
            assert!(game.blend_mode.is_off());
            assert!(!game.blender.has_history());
        }
        #[cfg(feature = "audio_interference")]
        assert!(!game.audio_hum);
        #[cfg(feature = "rumble_plus")]
        assert_eq!(game.artificial_rumble, 0);

        let input = [Input::default(); PLAYERS];
        game.step(&input).unwrap();
        assert_eq!(game.sound().as_ptr(), game.gb.samples_pcm().as_ptr());
        assert_eq!(game.sound().len(), game.gb.samples_pcm().len());
    }

    #[test]
    fn extras_transforms_work_when_enabled() {
        #[cfg(feature = "palettes")]
        {
            let bin12 = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
            let pal = parse_dmg_palette(&bin12).unwrap();
            assert_eq!(pal[0], [1, 2, 3]);
            assert_eq!(pal[3], [10, 11, 12]);
            assert_eq!(pal[4], [10, 11, 12]);

            let text = b"#000000\n#555555\n#AAAAAA\n#FFFFFF\n";
            let pal_txt = parse_dmg_palette(text).unwrap();
            assert_eq!(pal_txt[0], [0, 0, 0]);
            assert_eq!(pal_txt[3], [0xFF, 0xFF, 0xFF]);
        }

        #[cfg(feature = "audio_interference")]
        {
            let mut buf = vec![0i16; 64];
            let mut phase = 0u32;
            apply_audio_hum(&mut buf, &mut phase);
            assert!(buf.iter().any(|&s| s != 0));
        }

        #[cfg(feature = "rumble_plus")]
        {
            let loud_bass = vec![24_000i16; 256];
            let mut lp = 0i32;
            let light = compute_artificial_rumble(&loud_bass, &mut lp, 0.0, 1);
            let strong = compute_artificial_rumble(&loud_bass, &mut lp, 0.0, 3);
            assert!(light > 0.0 && light <= 0.45);
            assert!(strong > light && strong <= 1.0);
            let quiet = vec![0i16; 256];
            let decayed = compute_artificial_rumble(&quiet, &mut lp, strong, 3);
            assert!(decayed < strong);
        }
    }
}

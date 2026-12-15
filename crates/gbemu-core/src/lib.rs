//! The Game Boy / Game Boy Color as a library.
//!
//! Every mode of the one binary (standalone, `--core`, the C API and libretro)
//! uses it through emuforge's own interface, and so do the lab and the tests.
//! The core has no window, sound device, gamepad, clock or file dialog: a mode
//! gives it input and shows what it makes. The same settings, game and input
//! give the same output on every machine.
//!
//! A [`GameBoy`] is made for a [`Model`] from the image of the boot ROM it runs
//! first (gbemu supplies its own) and a seed for what its RAM holds at power on.
//! The game is given as bytes with [`GameBoy::load_rom`], and battery saves go in
//! and out as bytes. [`GameBoy::run_frame`] runs the console to its next frame
//! with the buttons held; then [`GameBoy::frame`] has the picture and
//! [`GameBoy::samples`] the sound of that frame. [`GameBoy::save_state`] and
//! [`GameBoy::load_state`] keep and restore all of it between two frames.
#![forbid(unsafe_code)]
// Until the port is complete.
#![allow(dead_code, unused)]
// SameBoy's functions keep their parameters, some of them many.
#![allow(clippy::too_many_arguments)]

mod apu;
pub mod boot;
mod camera;
mod choices;
mod compatibility;
mod cpu;
mod display;
mod gb;
mod joypad;
mod mbc;
mod memory;
mod model;
mod random;
mod rumble;
mod snapshot;
mod state;
mod timing;

pub use choices::{CHOICES, Colours, NAMES};
pub use snapshot::Snapshot;

use core::fmt;

use display::{Color, ColorCorrectionMode, Palette};
use forge_state::StateIo;
use gb::{Gb, LCDC_PERIOD};

/// The width of the picture, in pixels.
pub const SCREEN_WIDTH: usize = display::WIDTH as usize;
/// The height of the picture, in pixels.
pub const SCREEN_HEIGHT: usize = display::LINES as usize;

/// The bits of the buttons held, for [`GameBoy::run_frame`], in SameBoy's key
/// order.
pub mod button {
    /// Right on the control pad.
    pub const RIGHT: u8 = 1 << 0;
    /// Left on the control pad.
    pub const LEFT: u8 = 1 << 1;
    /// Up on the control pad.
    pub const UP: u8 = 1 << 2;
    /// Down on the control pad.
    pub const DOWN: u8 = 1 << 3;
    /// A.
    pub const A: u8 = 1 << 4;
    /// B.
    pub const B: u8 = 1 << 5;
    /// Select.
    pub const SELECT: u8 = 1 << 6;
    /// Start.
    pub const START: u8 = 1 << 7;
}

/// A console: which Game Boy or Game Boy Color, down to its revision, as they
/// differ in what their RAM holds at power on and in their timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    /// The Game Boy (DMG-01), CPU revision B.
    DmgB,
    /// The Game Boy Pocket and Game Boy Light.
    Mgb,
    /// The Game Boy Color, CPU revision 0.
    Cgb0,
    /// The Game Boy Color, CPU revision A.
    CgbA,
    /// The Game Boy Color, CPU revision B.
    CgbB,
    /// The Game Boy Color, CPU revision C.
    CgbC,
    /// The Game Boy Color, CPU revision D.
    CgbD,
    /// The Game Boy Color, CPU revision E.
    CgbE,
    /// The Game Boy Advance, running a Game Boy or Game Boy Color game.
    AgbA,
    /// The Game Boy Player: a Game Boy Advance in a GameCube.
    GbpA,
}

impl Model {
    /// The size of this model's boot ROM, in bytes: 256 for the Game Boy and the
    /// Pocket, 2304 for the Color and the Advance.
    pub const fn boot_rom_size(self) -> usize {
        if self.is_color() { 0x900 } else { 0x100 }
    }

    /// Whether this model can run Game Boy Color games.
    pub const fn is_color(self) -> bool {
        !matches!(self, Model::DmgB | Model::Mgb)
    }

    const fn internal(self) -> model::Model {
        match self {
            Model::DmgB => model::Model::DmgB,
            Model::Mgb => model::Model::Mgb,
            Model::Cgb0 => model::Model::Cgb0,
            Model::CgbA => model::Model::CgbA,
            Model::CgbB => model::Model::CgbB,
            Model::CgbC => model::Model::CgbC,
            Model::CgbD => model::Model::CgbD,
            Model::CgbE => model::Model::CgbE,
            Model::AgbA => model::Model::AgbA,
            Model::GbpA => model::Model::GbpA,
        }
    }
}

/// How the Game Boy Color's colours are shown on a modern screen, as SameBoy
/// offers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorCorrection {
    /// The colours as the game wrote them, scaled to 8 bits.
    #[default]
    Disabled,
    /// The brightness curves of the console's screen.
    CorrectCurves,
    /// A modern screen's colours, balanced.
    ModernBalanced,
    /// A modern screen's colours, with more contrast.
    ModernBoostContrast,
    /// Less contrast, as on the console's screen.
    ReduceContrast,
    /// Even less contrast.
    LowContrast,
    /// A modern screen's colours, as close as SameBoy measures them.
    ModernAccurate,
}

impl ColorCorrection {
    const fn internal(self) -> ColorCorrectionMode {
        match self {
            ColorCorrection::Disabled => ColorCorrectionMode::Disabled,
            ColorCorrection::CorrectCurves => ColorCorrectionMode::CorrectCurves,
            ColorCorrection::ModernBalanced => ColorCorrectionMode::ModernBalanced,
            ColorCorrection::ModernBoostContrast => ColorCorrectionMode::ModernBoostContrast,
            ColorCorrection::ReduceContrast => ColorCorrectionMode::ReduceContrast,
            ColorCorrection::LowContrast => ColorCorrectionMode::LowContrast,
            ColorCorrection::ModernAccurate => ColorCorrectionMode::ModernAccurate,
        }
    }
}

/// The four shades of the monochrome models' screen, as SameBoy offers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DmgPalette {
    /// Black, two greys and white.
    #[default]
    Grey,
    /// The green of the Game Boy's screen.
    Dmg,
    /// The Game Boy Pocket's screen.
    Mgb,
    /// The Game Boy Light's screen, lit.
    Gbl,
    /// Five colours as `[red, green, blue]`: the four shades, darkest first, then
    /// the colour of the screen when it is off.
    Custom([[u8; 3]; 5]),
}

impl DmgPalette {
    fn internal(self) -> Palette {
        match self {
            DmgPalette::Grey => display::PALETTE_GREY,
            DmgPalette::Dmg => display::PALETTE_DMG,
            DmgPalette::Mgb => display::PALETTE_MGB,
            DmgPalette::Gbl => display::PALETTE_GBL,
            DmgPalette::Custom(colors) => {
                Palette { colors: colors.map(|[r, g, b]| Color { r, g, b }) }
            }
        }
    }
}

/// High-pass audio filter mode matching Game Boy hardware DAC coupling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HighpassFilter {
    /// Do not apply any high-pass filter (keep DC offset).
    #[default]
    Off,
    /// Apply a high-pass filter matching hardware DAC behavior.
    Accurate,
    /// Remove DC offset without altering the active waveform.
    RemoveDcOffset,
}

impl HighpassFilter {
    const fn internal(self) -> apu::HighpassMode {
        match self {
            HighpassFilter::Off => apu::HighpassMode::Off,
            HighpassFilter::Accurate => apu::HighpassMode::Accurate,
            HighpassFilter::RemoveDcOffset => apu::HighpassMode::RemoveDcOffset,
        }
    }
}

/// The console's memories, for [`GameBoy::copy_memory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// Video memory, both banks.
    Video,
    /// Object memory.
    Object,
    /// Work memory, all banks.
    Work,
    /// High memory, `$FF80-$FFFE`.
    High,
}

/// What the core refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The boot ROM image is not the size of the model's boot ROM.
    BootRomSize {
        /// The model.
        model: Model,
        /// The size of its boot ROM ([`Model::boot_rom_size`]).
        expected: usize,
        /// The size of the image given.
        given: usize,
    },
    /// The ROM image is larger than the 2 GiB that the core can map.
    RomTooLarge {
        /// The size of the image given.
        given: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BootRomSize { model, expected, given } => write!(
                f,
                "the boot ROM of {model:?} is {expected} bytes, and the image given is {given}"
            ),
            Error::RomTooLarge { given } => {
                write!(f, "the ROM image is {given} bytes, more than the {MAX_ROM_SIZE} that fit")
            }
        }
    }
}

impl std::error::Error for Error {}

/// The largest ROM image: rounded up to a power of two, its size still fits
/// SameBoy's 32-bit `rom_size`.
const MAX_ROM_SIZE: usize = 0x8000_0000;

fn check_boot_rom(model: Model, boot_rom: &[u8]) -> Result<(), Error> {
    if boot_rom.len() != model.boot_rom_size() {
        return Err(Error::BootRomSize {
            model,
            expected: model.boot_rom_size(),
            given: boot_rom.len(),
        });
    }
    Ok(())
}

/// A Game Boy or Game Boy Color, with or without a cartridge. A clone is a copy that goes on by
/// itself.
#[derive(Clone)]
pub struct GameBoy {
    gb: Box<Gb>,
    model: Model,
    /// The CRC-32 of the ROM as loaded, which names the game in a savestate.
    game: u32,
}

impl GameBoy {
    /// A console of this model, turned on, that runs `boot_rom` first. `seed`
    /// decides what its RAM holds at power on: the same seed gives the same
    /// console. Without a cartridge it shows what the boot ROM does without one.
    pub fn new(model: Model, boot_rom: &[u8], seed: u64) -> Result<GameBoy, Error> {
        check_boot_rom(model, boot_rom)?;
        let mut gb = Box::new(Gb::init(model.internal()));
        gb.load_boot_rom_from_buffer(boot_rom);
        gb.random_seed(seed);
        gb.reset();
        let game = gb.get_rom_crc32();
        Ok(GameBoy { gb, model, game })
    }

    /// The model.
    pub fn model(&self) -> Model {
        self.model
    }

    /// Turns the console into another model, with that model's boot ROM, and
    /// turns it on again. The cartridge and its battery RAM stay.
    pub fn switch_model(&mut self, model: Model, boot_rom: &[u8]) -> Result<(), Error> {
        check_boot_rom(model, boot_rom)?;
        self.gb.load_boot_rom_from_buffer(boot_rom);
        self.gb.switch_model_and_reset(model.internal());
        self.model = model;
        Ok(())
    }

    /// Puts in the cartridge whose ROM image this is, and turns the console on
    /// again. The cartridge's mapper, RAM, battery and clock are those that its
    /// header names. Its battery RAM starts empty: load a save with
    /// [`GameBoy::load_battery`].
    pub fn load_rom(&mut self, rom: &[u8]) -> Result<(), Error> {
        if rom.len() > MAX_ROM_SIZE {
            return Err(Error::RomTooLarge { given: rom.len() });
        }
        self.gb.load_rom_from_buffer(rom);
        self.gb.reset();
        self.game = self.gb.get_rom_crc32();
        Ok(())
    }

    /// Turns the console off and on again. The cartridge, its battery RAM and
    /// its clock stay.
    pub fn reset(&mut self) {
        self.gb.reset();
    }

    /// Runs the console to the end of its next frame, with these buttons held
    /// (bits of [`button`]). The picture and the sound of the frame are then in
    /// [`GameBoy::frame`] and [`GameBoy::samples`].
    pub fn run_frame(&mut self, buttons: u8) {
        self.gb.apu_output.samples.clear();
        self.gb.set_key_mask(buttons);
        self.gb.run_frame();
    }

    /// The picture: [`SCREEN_WIDTH`] × [`SCREEN_HEIGHT`] pixels, row by row from
    /// the top left. Each pixel is red in its low byte, then green, blue and
    /// 0xFF, so its `to_le_bytes` are RGBA.
    pub fn frame(&self) -> &[u32] {
        self.gb.get_pixels_output()
    }

    /// The frames per second, about 59.73: the console's clock divided by the
    /// cycles of a frame. [`GameBoy::frame_rate_fraction`] has it exactly.
    pub fn frame_rate(&self) -> f64 {
        self.gb.get_clock_rate() as f64 / LCDC_PERIOD as f64
    }

    /// The frames per second as a fraction: (numerator, denominator).
    pub fn frame_rate_fraction(&self) -> (u32, u32) {
        (self.gb.get_clock_rate(), LCDC_PERIOD)
    }

    /// Sets the samples per second of the sound. At 0, the default, the console
    /// makes no sound.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.gb.set_sample_rate(sample_rate);
    }

    /// The samples per second of the sound.
    pub fn sample_rate(&self) -> u32 {
        self.gb.apu_output.sample_rate
    }

    /// The sound of the last frame: stereo samples as `[left, right]`, at
    /// [`GameBoy::sample_rate`].
    pub fn samples(&self) -> impl ExactSizeIterator<Item = [i16; 2]> + '_ {
        self.gb.apu_output.samples.iter().copied()
    }

    /// The sound of the last frame as interleaved stereo PCM (`[left, right, ...]`),
    /// at [`GameBoy::sample_rate`].
    pub fn samples_pcm(&self) -> &[i16] {
        self.gb.apu_output.samples.as_flattened()
    }

    /// Whether the cartridge has a rumble motor: an MBC5 with one, or a TPP1
    /// whose header says that it has one.
    pub fn has_rumble(&self) -> bool {
        self.gb.cartridge_type.has_rumble
            && (self.gb.cartridge_type.mbc_type != mbc::MbcType::Tpp1
                || self.gb.rom.get(0x153).is_some_and(|features| features & 1 != 0))
    }

    /// Whether [`GameBoy::rumble`] follows the cartridge's motor. Off at first.
    /// It changes nothing that the console does: only what it reports.
    pub fn set_rumble(&mut self, on: bool) {
        self.gb.set_rumble_mode(if on {
            rumble::RumbleMode::CartridgeOnly
        } else {
            rumble::RumbleMode::Disabled
        });
    }

    /// How strongly the cartridge's motor ran in the last frame, from 0 to 1:
    /// the share of the time that the game had it on, as SameBoy measures it.
    /// 0 while [`GameBoy::set_rumble`] is off.
    pub fn rumble(&self) -> f32 {
        self.gb.rumble_amplitude as f32
    }

    /// Sets how the Game Boy Color's colours are shown. The monochrome models'
    /// shades are set with [`GameBoy::set_dmg_palette`].
    pub fn set_color_correction(&mut self, mode: ColorCorrection) {
        self.gb.set_color_correction_mode(mode.internal());
    }

    /// Sets the colours of a game made for the monochrome models on the Color: one of [`CHOICES`],
    /// which the console offers for buttons held at power on, or `None` for those that the boot
    /// program gives the game by its header. They are seen at once; a game for the Color, and the
    /// monochrome models, keep their own.
    pub fn set_monochrome_colours(&mut self, colours: Option<&Colours>) {
        let choice = colours.map(|c| [c.background, c.objects[0], c.objects[1]]);
        self.gb.set_compatibility_choice(choice);
    }

    /// Sets the shades of the monochrome models' screen.
    pub fn set_dmg_palette(&mut self, palette: DmgPalette) {
        self.gb.set_palette(Some(palette.internal()));
    }

    /// Sets the audio high-pass filter mode.
    pub fn set_highpass_filter(&mut self, mode: HighpassFilter) {
        self.gb.set_highpass_filter_mode(mode.internal());
    }

    /// Advances a cartridge's real-time clock (MBC3, HuC-3, or TPP1) to `unix_secs`
    /// when `unix_secs` is ahead of the clock's last recorded second.
    ///
    /// If the clock has not yet been initialized from a battery save (still at the
    /// default epoch), anchors its timestamp to `unix_secs` without fast-forwarding
    /// decades of empty days.
    pub fn sync_rtc_to_unix_time(&mut self, unix_secs: u64) {
        let has_rtc =
            self.gb.cartridge_type.has_rtc || self.gb.cartridge_type.mbc_type == mbc::MbcType::Huc3;
        if !has_rtc || unix_secs <= self.gb.last_rtc_second {
            return;
        }
        if self.gb.last_rtc_second == gb::RTC_EPOCH {
            self.gb.last_rtc_second = unix_secs;
            return;
        }
        let delta = unix_secs - self.gb.last_rtc_second;
        if delta < 100 * 365 * 86_400 {
            self.gb.rtc_set_time(unix_secs);
        }
    }

    /// Live mutable view of the console's contiguous work RAM (8 KiB on DMG/MGB,
    /// 32 KiB on CGB/AGB).
    pub fn work_ram_mut(&mut self) -> &mut [u8] {
        let size = (self.gb.ram_size as usize).min(self.gb.ram.len());
        &mut self.gb.ram[..size]
    }

    /// The size of the cartridge's battery save, in bytes, or 0 if it keeps
    /// nothing.
    pub fn battery_size(&self) -> usize {
        self.gb.save_battery_size() as usize
    }

    /// The cartridge's battery save: its RAM, then its clock if it has one, in
    /// the layout that SameBoy and other emulators read. Empty if it keeps
    /// nothing.
    pub fn save_battery(&self) -> Vec<u8> {
        let mut save = vec![0; self.battery_size()];
        self.gb.save_battery_to_buffer(&mut save);
        save
    }

    /// Loads a battery save into the cartridge. A save that is too short fills
    /// what it has; a clock that is missing starts again, and tells the game so.
    pub fn load_battery(&mut self, save: &[u8]) {
        self.gb.load_battery_from_buffer(save);
    }

    /// Whether the game has written to its battery RAM since
    /// [`GameBoy::clear_battery_dirty`].
    pub fn battery_dirty(&self) -> bool {
        self.gb.get_battery_dirty()
    }

    /// Forgets the writes that [`GameBoy::battery_dirty`] tells of, after the
    /// save has been kept.
    pub fn clear_battery_dirty(&mut self) {
        self.gb.clear_battery_dirty();
    }

    /// **A savestate:** all that changes as the console runs, so that a console
    /// with the same game and model that loads it goes on as this one does. It has
    /// the cartridge's battery RAM, and nothing of the game's ROM, which it names
    /// by its CRC-32. Save it between two frames.
    pub fn save_state(&mut self) -> Vec<u8> {
        let mut io = StateIo::save();
        self.gb.state(&mut io, self.game, self.model.internal());
        state::seal(io.into_bytes())
    }

    /// **Goes on from a savestate** that [`GameBoy::save_state`] made, of this
    /// game on this model, by this build or an older one. The cartridge's battery
    /// RAM becomes the state's. A state that cannot be used changes nothing.
    ///
    /// # Errors
    /// Why it cannot be used, in words for the player: another game's, another
    /// model's, from a newer build, or damaged.
    pub fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let body = state::unseal(state)?;
        let sizes = state::Sizes::of(&self.gb);
        let mut before = StateIo::save();
        self.gb.state(&mut before, self.game, self.model.internal());
        let before = before.into_bytes();
        let loaded = self.load_body(body.to_vec()).and_then(|()| self.gb.check_loaded(&sizes));
        if let Err(why) = loaded {
            // What was saved before is put back: a state of the console itself
            // always loads.
            let put_back = self.load_body(before);
            debug_assert_eq!(put_back, Ok(()));
            return Err(why);
        }
        self.gb.after_load();
        Ok(())
    }

    /// Loads every section but the sum into the console, as they are.
    fn load_body(&mut self, body: Vec<u8>) -> Result<(), String> {
        let mut io = StateIo::load(body);
        self.gb.state(&mut io, self.game, self.model.internal());
        io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
    }

    /// Runs one step of the CPU, an instruction or an interrupt's entry, with these buttons held,
    /// and gives how long it took, in the units of [`Snapshot::clock`]. For developer tools: a
    /// step can end in the middle of a frame, and its sound is not kept.
    pub fn step(&mut self, buttons: u8) -> u32 {
        self.gb.set_key_mask(buttons);
        self.gb.apu_output.samples.clear();
        self.gb.run()
    }

    /// The time since power on, in the units of [`Snapshot::clock`].
    pub fn clock(&self) -> u64 {
        self.gb.step_clock
    }

    /// Whether the boot ROM is still mapped: until its write to `$FF50`, after which the game
    /// runs from `$0100`.
    pub fn boot_rom_mapped(&self) -> bool {
        !self.gb.boot_rom_finished
    }

    /// What the console is now, for developer tools.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot::of(&self.gb)
    }

    /// From now on, and until [`GameBoy::take_boot_writes`], notes each write of the CPU while
    /// the boot ROM is mapped, for developer tools.
    pub fn note_boot_writes(&mut self) {
        self.gb.boot_writes.get_or_insert_with(Vec::new);
    }

    /// The writes noted since [`GameBoy::note_boot_writes`], which stops noting them: when, in
    /// the units of [`Snapshot::clock`], where and what.
    pub fn take_boot_writes(&mut self) -> Vec<(u64, u16, u8)> {
        self.gb.boot_writes.take().unwrap_or_default()
    }

    /// For developer tools: what one memory holds.
    pub fn memory(&self, memory: Memory) -> &[u8] {
        match memory {
            Memory::Video => &self.gb.vram,
            Memory::Object => &self.gb.oam,
            Memory::Work => &self.gb.ram,
            Memory::High => &self.gb.hram,
        }
    }

    /// For developer tools: puts `from`'s contents of one memory into this console's, to see what
    /// a difference there does to the game.
    pub fn copy_memory(&mut self, memory: Memory, from: &GameBoy) {
        self.copy_bytes(memory, from, 0..usize::MAX);
    }

    /// For developer tools: puts `from`'s bytes at these offsets of one memory into this console's.
    pub fn copy_bytes(&mut self, memory: Memory, from: &GameBoy, offsets: core::ops::Range<usize>) {
        let (to, from) = (&mut self.gb, &from.gb);
        let (to, from): (&mut [u8], &[u8]) = match memory {
            Memory::Video => (&mut to.vram, &from.vram),
            Memory::Object => (&mut to.oam, &from.oam),
            Memory::Work => (&mut to.ram, &from.ram),
            Memory::High => (&mut to.hram, &from.hram),
        };
        let end = offsets.end.min(to.len()).min(from.len());
        let start = offsets.start.min(end);
        to[start..end].copy_from_slice(&from[start..end]);
    }

    /// A hash of the console's memory: work RAM, high RAM, video RAM, OAM and the
    /// cartridge's RAM. For tools that compare two builds frame by frame.
    pub fn memory_hash(&self) -> u64 {
        let gb = &self.gb;
        [&gb.ram[..], &gb.hram[..], &gb.vram[..], &gb.oam[..], &gb.mbc_ram[..]]
            .iter()
            .fold(FNV_START, |hash, part| fnv(hash, part))
    }

    /// A hash of every field of SameBoy's saved sections, which a savestate keeps
    /// with the rest. Slow, and only for tools that compare two builds frame by
    /// frame.
    pub fn state_hash(&self) -> u64 {
        let mut text = String::new();
        self.gb.write_saved_fields(&mut text);
        fnv(FNV_START, text.as_bytes())
    }
}

/// FNV-1a, for the hashes that tools compare.
const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monochrome_boot_roms_are_256_bytes_and_colour_ones_2304() {
        assert_eq!(Model::DmgB.boot_rom_size(), 256);
        assert_eq!(Model::Mgb.boot_rom_size(), 256);
        assert_eq!(Model::Cgb0.boot_rom_size(), 2304);
        assert_eq!(Model::CgbE.boot_rom_size(), 2304);
        assert_eq!(Model::GbpA.boot_rom_size(), 2304);
    }

    #[test]
    fn a_boot_rom_of_the_wrong_size_is_refused() {
        let refused = GameBoy::new(Model::CgbE, &[0; 256], 0).err();
        assert_eq!(
            refused,
            Some(Error::BootRomSize { model: Model::CgbE, expected: 2304, given: 256 })
        );
    }

    #[test]
    fn every_public_model_is_its_sameboy_model() {
        let models = [
            Model::DmgB,
            Model::Mgb,
            Model::Cgb0,
            Model::CgbA,
            Model::CgbB,
            Model::CgbC,
            Model::CgbD,
            Model::CgbE,
            Model::AgbA,
            Model::GbpA,
        ];
        for model in models {
            assert_eq!(model.is_color(), model.internal() >= model::Model::Cgb0);
            assert_eq!(format!("{model:?}"), format!("{:?}", model.internal()));
        }
    }

    /// A cartridge of this type whose program writes `bank` to $4000 for ever.
    fn writes_to_4000(cartridge_type: u8, bank: u8) -> Vec<u8> {
        let mut rom = vec![0; 0x8000];
        // LD A,bank; LD ($4000),A; JR to the LD ($4000),A
        rom[0x100..0x107].copy_from_slice(&[0x3E, bank, 0xEA, 0x00, 0x40, 0x18, 0xFB]);
        rom[0x147] = cartridge_type;
        rom
    }

    #[test]
    fn a_rumble_cartridge_reports_its_motor_only_while_rumble_is_on() {
        // MBC5 with rumble ($1C): bit 3 of what is written at $4000 runs the motor.
        let mut gb = GameBoy::new(Model::DmgB, boot::for_model(Model::DmgB), 0).unwrap();
        gb.load_rom(&writes_to_4000(0x1C, 0x08)).unwrap();
        assert!(gb.has_rumble());
        for _ in 0..80 {
            gb.run_frame(0);
        }
        assert_eq!(gb.rumble(), 0.0, "off until it is turned on");
        gb.set_rumble(true);
        gb.run_frame(0);
        gb.run_frame(0);
        assert!(gb.rumble() > 0.9, "{}", gb.rumble());

        gb.load_rom(&writes_to_4000(0x1C, 0x00)).unwrap();
        gb.set_rumble(true);
        for _ in 0..80 {
            gb.run_frame(0);
        }
        assert_eq!(gb.rumble(), 0.0, "the motor is off");

        gb.load_rom(&writes_to_4000(0x19, 0x08)).unwrap();
        assert!(!gb.has_rumble(), "an MBC5 without a motor");
    }

    #[test]
    fn a_custom_palette_keeps_its_colours_in_order() {
        let palette =
            DmgPalette::Custom([[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]]);
        let colors = palette.internal().colors;
        assert_eq!(colors[0], Color { r: 1, g: 2, b: 3 });
        assert_eq!(colors[4], Color { r: 13, g: 14, b: 15 });
    }
}

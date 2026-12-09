//! Savestates, with forge's `forge-state`: what a state keeps, in which sections,
//! and the checks that make a loaded state one that the core can run.
//!
//! SameBoy's `save_state.c` is not ported. Its sections are kept: each of
//! [`SAVED_SECTIONS`] is a section of its own, with the fields that `gb_struct!` lists
//! for it, in their order. SameBoy dumps them as memory; here each field is written
//! by its type, little-endian, with forge's [`Stateful`], so that a state is the
//! same on every machine. After them come what SameBoy's states also have (the
//! RAMs) and what it keeps outside its sections but a console needs to go on the
//! same: the picture, the sound's running filters, and the fields of the `unsaved`
//! section that change as the console runs ([`UNSAVED`] says of each field why it
//! is kept or not). A state starts with the game's CRC-32 and the model, and ends
//! with a hash of what is before it, so that a state of another game or model, or
//! a damaged one, is refused before anything is loaded.
//!
//! **Versions.** Each section has its own ([`SECTIONS`]), and the test
//! `the_layout_of_each_section_is_recorded` records each section's layout. When a
//! section's fields change, it takes the next version, and its body reads the
//! older ones too: the body is given the version that a state was saved with.
//!
//! **Checks.** A state is loaded into the console, then [`Gb::check_loaded`]
//! checks every value that could make the core index out of bounds, divide by
//! zero, overflow or run a very long loop, against what the console itself can
//! hold; if anything is wrong, the state saved before the load is put back.

use forge_state::{StateIo, Stateful, state_enum, state_struct};

use crate::apu::{
    Apu, ApuOutput, BandLimited, DacDelay, DoubleSample, EnvelopeClock, NoiseChannel, Sample,
    SquareChannel, StereoI32, WaveChannel,
};
use crate::display::{FIFO_LENGTH, Fifo, FifoItem, LINES, VblankType, WIDTH};
use crate::gb::{Gb, IO_LCDC, LCDC_ENABLE, RtcTime, SAVED_SECTIONS, Section};
use crate::mbc::{Huc1, Huc3, Mbc1, Mbc2, Mbc3, Mbc5, Mbc7, Mmm01, Tpp1};
use crate::model::Model;
use crate::timing::{ActiveBatch, WaitPass};

/// Every section of a state, in order: its tag and the version that this build
/// writes (and the newest that it reads). SameBoy's sections come first, under
/// their names.
pub(crate) const SECTIONS: [([u8; 4], u32); 14] = [
    (*b"GAME", 1),
    (*b"CORE", 1),
    (*b"DMA ", 1),
    (*b"MBC ", 1),
    (*b"HRAM", 1),
    (*b"TIME", 1),
    (*b"APU ", 1),
    (*b"RTC ", 1),
    (*b"VIDE", 1),
    (*b"MEM ", 1),
    (*b"MORE", 1),
    (*b"SND ", 1),
    (*b"PICT", 1),
    (*b"SUM ", 1),
];

/// The tag of SameBoy's section `section` in [`SECTIONS`].
const fn tag(section: Section) -> [u8; 4] {
    match section {
        Section::core_state => *b"CORE",
        Section::dma => *b"DMA ",
        Section::mbc => *b"MBC ",
        Section::hram => *b"HRAM",
        Section::timing => *b"TIME",
        Section::apu => *b"APU ",
        Section::rtc => *b"RTC ",
        Section::video => *b"VIDE",
        Section::unsaved => *b"    ",
    }
}

/// The version of the section `tag` in [`SECTIONS`].
const fn version(tag: [u8; 4]) -> u32 {
    let mut i = 0;
    while i < SECTIONS.len() {
        let (t, v) = SECTIONS[i];
        if t[0] == tag[0] && t[1] == tag[1] && t[2] == tag[2] && t[3] == tag[3] {
            return v;
        }
        i += 1;
    }
    panic!("a tag that is not in SECTIONS")
}

/// What a field of the `unsaved` section is to a savestate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Saved, in the section with this tag.
    In([u8; 4]),
    /// The cartridge or the boot ROM: the console has it from its game and its
    /// model, and a state is only loaded into the same ones.
    Game,
    /// A setting of the core's user, or what is made from one.
    Setting,
    /// Made again from what is saved when a state is loaded.
    Rebuilt,
    /// Set again before it is read: by each `run`, each `run_frame` or the
    /// core's user.
    PerCall,
}

/// Each field of the `unsaved` section, in order, and whether a state keeps it.
/// A test checks that this is every field of `Gb::UNSAVED_FIELDS`, so a field
/// that is added there is decided on here.
pub(crate) const UNSAVED: &[(&str, Kept)] = &[
    ("rom", Kept::Game),
    ("rom_size", Kept::Game),
    ("cartridge_type", Kept::Game),
    ("mbc1_wiring", Kept::Game),
    ("is_mbc30", Kept::Game),
    ("pending_cycles", Kept::In(*b"MORE")),
    ("ram", Kept::In(*b"MEM ")),
    ("vram", Kept::In(*b"MEM ")),
    ("mbc_ram", Kept::In(*b"MEM ")),
    ("screen", Kept::In(*b"PICT")),
    // From the palettes' data (CGB) or the shades (DMG).
    ("background_palettes_rgb", Kept::Rebuilt),
    ("object_palettes_rgb", Kept::Rebuilt),
    ("dmg_palette", Kept::Setting),
    ("color_correction_mode", Kept::Setting),
    ("light_temperature", Kept::Setting),
    // The buttons held before, which a press is told from.
    ("keys", Kept::In(*b"MORE")),
    ("use_faux_analog", Kept::Setting),
    ("faux_analog_inputs", Kept::PerCall),
    ("faux_analog_ticks", Kept::In(*b"MORE")),
    ("accelerometer_x", Kept::PerCall),
    ("accelerometer_y", Kept::PerCall),
    ("objects_disabled", Kept::Setting),
    ("background_disabled", Kept::Setting),
    ("joyp_accessed", Kept::In(*b"MORE")),
    ("illegal_inputs_allowed", Kept::Setting),
    ("no_bouncing_emulation", Kept::Setting),
    ("joypad_is_stable", Kept::In(*b"MORE")),
    ("inputs_changed", Kept::In(*b"MORE")),
    ("cycles_since_last_sync", Kept::In(*b"MORE")),
    ("rtc_second_length", Kept::Setting),
    ("clock_rate", Kept::Setting),
    ("unmultiplied_clock_rate", Kept::Setting),
    ("data_bus_decay", Kept::Setting),
    // Its running state is in SND; the rest are settings, and `samples` is
    // emptied by each `run_frame`.
    ("apu_output", Kept::In(*b"SND ")),
    ("log_messages", Kept::PerCall),
    ("vblank_type", Kept::In(*b"MORE")),
    ("infrared_output", Kept::In(*b"MORE")),
    ("camera_image", Kept::PerCall),
    ("rumble_amplitude", Kept::In(*b"MORE")),
    ("boot_rom_type", Kept::Game),
    ("disable_rendering", Kept::Setting),
    ("boot_rom", Kept::Game),
    ("vblank_just_occured", Kept::PerCall),
    ("cycles_since_run", Kept::PerCall),
    ("clock_multiplier", Kept::Setting),
    ("rumble_mode", Kept::Setting),
    ("rumble_on_cycles", Kept::In(*b"MORE")),
    ("rumble_off_cycles", Kept::In(*b"MORE")),
    // What the game wrote since the front end last kept the battery: the front
    // end keeps it again after a load.
    ("battery_dirty", Kept::PerCall),
    ("wx_just_changed", Kept::In(*b"MORE")),
    ("tile_sel_glitch", Kept::In(*b"MORE")),
    ("disable_oam_corruption", Kept::In(*b"MORE")),
    ("in_dma_read", Kept::In(*b"MORE")),
    ("hdma_in_progress", Kept::In(*b"MORE")),
    ("returned_open_bus", Kept::In(*b"MORE")),
    ("addr_for_hdma_conflict", Kept::In(*b"MORE")),
    ("during_div_write", Kept::In(*b"MORE")),
    // Only for passing loops that wait at once, which leaves every field as
    // running each pass does: a loaded console starts it again (timing.rs).
    ("wait_pass", Kept::Rebuilt),
    // Only for batching consecutive 4-cycle M-cycles in quiet stretches; always
    // flushed at frame boundaries (timing.rs).
    ("active_batch", Kept::Rebuilt),
    // What the RAM holds after the next reset comes from it.
    ("random_seed", Kept::In(*b"MORE")),
    ("random_enabled", Kept::Setting),
    ("camera_noise_seed", Kept::In(*b"MORE")),
    // What the boot program left in the palettes, which the colours go back to at
    // Auto: from the run, so in the state.
    ("compatibility_palettes", Kept::In(*b"MORE")),
    // The player's choice of colours, which the front end sets.
    ("compatibility_choice", Kept::Setting),
    // For developer tools only, and noted again when they ask.
    ("boot_writes", Kept::PerCall),
    ("step_clock", Kept::In(*b"MORE")),
];

// The types of the fields, as forge's Stateful: every field is named, so that one
// that is added does not compile until it is saved here.

state_enum!(Model { DmgB, Mgb, Cgb0, CgbA, CgbB, CgbC, CgbD, CgbE, AgbA, GbpA });
state_enum!(VblankType { NormalFrame, LcdOff, Artificial, Repeat });

/// [`state_struct!`] for SameBoy's structs with bit fields: `name: bits` loads only
/// a value that fits in its bits, as C keeps it.
macro_rules! state_bits {
    ($t:ident { $($f:ident $(: $bits:literal)?),* $(,)? }) => {
        impl Stateful for $t {
            fn state(&mut self, io: &mut StateIo) {
                let Self { $($f),* } = self;
                $(
                    Stateful::state($f, io);
                    $(
                        if io.loading() && u32::from(*$f) >> $bits != 0 {
                            io.fail(concat!(
                                stringify!($t), ".", stringify!($f), " has more than ",
                                stringify!($bits), " bits"
                            ));
                        }
                    )?
                )*
            }
        }
    };
}

state_bits!(Mbc1 { bank_low: 5, bank_high: 2, mode: 1 });
state_bits!(Mbc2 { rom_bank: 4 });
state_bits!(Mbc3 { rom_bank, ram_bank: 3, rtc_mapped });
state_bits!(Mbc5 { rom_bank_low, rom_bank_high: 1, ram_bank: 4 });
state_bits!(Mbc7 {
    x_latch,
    y_latch,
    rom_bank,
    latch_ready,
    eeprom_do,
    eeprom_di,
    eeprom_clk,
    eeprom_cs,
    eeprom_command: 11,
    read_bits,
    argument_bits_left: 5,
    secondary_ram_enable,
    eeprom_write_enabled,
});
state_bits!(Mmm01 {
    rom_bank_low: 5,
    rom_bank_mid: 2,
    mbc1_mode,
    rom_bank_mask: 4,
    rom_bank_high: 2,
    ram_bank_low: 2,
    ram_bank_high: 2,
    ram_bank_mask: 2,
    locked,
    mbc1_mode_disable,
    multiplex_mode,
});
state_bits!(Huc1 { bank_low: 6, bank_high: 3, ir_mode });
state_bits!(Huc3 {
    rom_bank: 7,
    ram_bank: 4,
    mode: 4,
    minutes,
    days,
    alarm_minutes,
    alarm_days,
    access_index,
    alarm_enabled,
    read,
    access_flags,
});
state_struct!(Tpp1 { rom_bank, ram_bank, mode });
state_struct!(RtcTime { data });

state_struct!(EnvelopeClock { locked, clock, should_lock });
state_struct!(SquareChannel {
    pulse_length,
    current_volume,
    volume_countdown,
    current_sample_index,
    sample_surpressed,
    sample_countdown,
    sample_length,
    length_enabled,
    envelope_clock,
    delay,
    did_tick,
    just_reloaded,
});
state_struct!(WaveChannel {
    enable,
    pulse_length,
    shift,
    sample_length,
    length_enabled,
    sample_countdown,
    current_sample_index,
    current_sample_byte,
    wave_form_just_read,
    pulsed,
    bugged_read_countdown,
});
state_struct!(NoiseChannel {
    pulse_length,
    current_volume,
    volume_countdown,
    lfsr,
    narrow,
    counter_countdown,
    counter,
    length_enabled,
    alignment,
    current_lfsr_sample,
    did_step_counter,
    countdown_reloaded,
    dmg_delayed_start,
    envelope_clock,
});
state_struct!(Apu {
    global_enable,
    apu_cycles,
    samples,
    is_active,
    div_divider,
    lf_div,
    square_sweep_countdown,
    square_sweep_calculate_countdown,
    square_sweep_calculate_countdown_reload_timer,
    sweep_length_addend,
    shadow_sweep_sample_length,
    unshifted_sweep,
    square_sweep_instant_calculation_done,
    channel_1_restart_hold,
    channel1_completed_addend,
    square_channels,
    wave_channel,
    noise_channel,
    skip_div_event,
    pcm_mask,
    pending_envelope_tick,
    noise_counter_active,
    noise_background_counter_active,
    lfsr_stepped_in_narrow,
    lfsr_bit_7_before_step,
    noise_started_with_dac_disabled,
    noise_feedback_latch,
    square_clock_active,
    square_duty_output,
});

state_struct!(FifoItem { pixel, palette, priority, bg_priority });
state_struct!(Fifo { fifo, read_end, size });

state_struct!(Sample { left, right });
state_struct!(StereoI32 { left, right });
state_struct!(DoubleSample { left, right });
state_struct!(DacDelay { multiplier, enabled });
state_struct!(BandLimited { buffer, output, pos, input, last_output, silence_detection });

/// The running state of the sound's output: the filters and where the next sample
/// falls. Its settings are the core user's, and are not saved.
struct Sound<'a>(&'a mut ApuOutput);

impl Stateful for Sound<'_> {
    fn state(&mut self, io: &mut StateIo) {
        let ApuOutput {
            sample_rate: _,
            sample_cycles,
            max_cycles_per_sample: _,
            cycles_since_render,
            sample_fraction,
            quick_fraction_multiply_cache: _,
            band_limited,
            dac_discharge,
            dac_delay,
            dac_delay_pos,
            channel_muted: _,
            edge_triggered,
            highpass_mode: _,
            highpass_rate: _,
            highpass_diff,
            samples: _,
            interference_volume: _,
            interference_highpass,
            square_sweep_disable_stepping: _,
            rand_seed,
        } = self.0;
        io.io(sample_cycles);
        io.io(cycles_since_render);
        io.io(sample_fraction);
        io.io(band_limited);
        io.io(dac_discharge);
        io.io(dac_delay);
        io.io(dac_delay_pos);
        io.io(edge_triggered);
        io.io(highpass_diff);
        io.io(interference_highpass);
        io.io(rand_seed);
    }
}

impl Gb {
    /// Saves the console, or loads it from `io`: every section of [`SECTIONS`] but
    /// the last. `game` is the CRC-32 of the game in the console and `model` its
    /// model, which the console's user keeps (a damaged state may have changed
    /// `self.model`); a state of another game or model fails `io` at once.
    pub(crate) fn state(&mut self, io: &mut StateIo, game: u32, model: Model) {
        io.section(*b"GAME", version(*b"GAME"), |io, _| {
            let (mut its_game, mut its_model) = (game, model);
            io.io(&mut its_game);
            io.io(&mut its_model);
            if io.loading() && io.failed().is_none() {
                if its_game != game {
                    io.fail("this savestate is another game's");
                } else if its_model != model {
                    io.fail(format!(
                        "this savestate is of {}, and the console is {}: \
                         change the Model setting",
                        model_name(its_model),
                        model_name(model),
                    ));
                }
            }
        });
        for &section in SAVED_SECTIONS {
            let tag = tag(section);
            io.section(tag, version(tag), |io, _| self.section_state(section, io));
        }
        io.section(*b"MEM ", version(*b"MEM "), |io, _| {
            io.blob(&mut self.ram);
            io.blob(&mut self.vram);
            io.blob(&mut self.mbc_ram);
        });
        io.section(*b"MORE", version(*b"MORE"), |io, _| {
            io.io(&mut self.pending_cycles);
            io.io(&mut self.keys);
            io.io(&mut self.faux_analog_ticks);
            io.io(&mut self.joyp_accessed);
            io.io(&mut self.joypad_is_stable);
            io.io(&mut self.inputs_changed);
            io.io(&mut self.cycles_since_last_sync);
            io.io(&mut self.vblank_type);
            io.io(&mut self.infrared_output);
            io.io(&mut self.rumble_amplitude);
            io.io(&mut self.rumble_on_cycles);
            io.io(&mut self.rumble_off_cycles);
            io.io(&mut self.wx_just_changed);
            io.io(&mut self.tile_sel_glitch);
            io.io(&mut self.disable_oam_corruption);
            io.io(&mut self.in_dma_read);
            io.io(&mut self.hdma_in_progress);
            io.io(&mut self.returned_open_bus);
            io.io(&mut self.addr_for_hdma_conflict);
            io.io(&mut self.during_div_write);
            io.io(&mut self.random_seed);
            io.io(&mut self.camera_noise_seed);
            io.io(&mut self.apu_output.square_sweep_disable_stepping);
            let mut kept = self.compatibility_palettes.is_some();
            let (background, objects) =
                self.compatibility_palettes.unwrap_or(([0; 0x40], [0; 0x40]));
            let (mut background, mut objects) = (background.to_vec(), objects.to_vec());
            io.io(&mut kept);
            io.blob(&mut background);
            io.blob(&mut objects);
            if io.loading() {
                match (<[u8; 0x40]>::try_from(background), <[u8; 0x40]>::try_from(objects)) {
                    (Ok(background), Ok(objects)) => {
                        self.compatibility_palettes = kept.then_some((background, objects));
                    }
                    _ => io.fail("the boot program's palettes are not 64 bytes each"),
                }
            }
            io.io(&mut self.step_clock);
        });
        io.section(*b"SND ", version(*b"SND "), |io, _| {
            // The filters' state means something only at the same sample rate. At
            // another, the console's own goes on, as when the rate is changed.
            let rate = self.apu_output.sample_rate;
            let mut its_rate = rate;
            io.io(&mut its_rate);
            let mut other = self.apu_output.clone();
            let output = if its_rate == rate { &mut self.apu_output } else { &mut other };
            io.io(&mut Sound(output));
            if io.loading() && !sound_is_whole(&self.apu, output, its_rate, self.clock_rate) {
                io.fail("the savestate is damaged: the sound's cycles are out of range");
            }
        });
        io.section(*b"PICT", version(*b"PICT"), |io, _| {
            let mut bytes: Vec<u8> = self.screen.iter().flat_map(|dot| dot.to_le_bytes()).collect();
            io.blob(&mut bytes);
            if io.loading() {
                if bytes.len() == self.screen.len() * 4 {
                    for (dot, bytes) in self.screen.iter_mut().zip(bytes.as_chunks().0) {
                        *dot = u32::from_le_bytes(*bytes);
                    }
                } else {
                    io.fail("the picture is not the screen's size");
                }
            }
        });
    }

    /// What is made again from a state that was loaded: the colours of the
    /// palettes (as SameBoy's `sanitize_state` does), and the CPU's pass of a
    /// loop, which starts again.
    pub(crate) fn after_load(&mut self) {
        for i in 0..32u8 {
            self.palette_changed(false, i * 2);
            self.palette_changed(true, i * 2);
        }
        self.wait_pass = WaitPass::NEW;
        self.active_batch = ActiveBatch::NEW;
        // The colours of a game for the monochrome models are the player's choice
        // now, which is a setting, and not the one that the state was saved with.
        self.show_compatibility_palettes();
    }

    /// Checks a state that was loaded into this console, which had `before`'s
    /// sizes: an error says which value is out of its range. Every value that the
    /// core uses to index, as a size, or to count down in a loop, is checked
    /// against what this console holds. The sections' own checks (the game, the
    /// model, the bit fields, the picture's size) are done while loading.
    pub(crate) fn check_loaded(&self, before: &Sizes) -> Result<(), String> {
        let wrong = |what: &str| Err(format!("the savestate is damaged: {what} is out of range"));
        let cgb = self.is_cgb();
        if Sizes::of(self) != *before {
            return wrong("the model or the size of a memory");
        }
        if self.screen.len() != (WIDTH * LINES) as usize {
            return wrong("the picture");
        }
        // core_state
        if (self.cgb_ram_bank as u32 + 1) * 0x1000 > self.ram_size {
            return wrong("the WRAM bank");
        }
        if self.cgb_mode && !cgb {
            return wrong("CGB mode");
        }
        // timing: SameBoy's sanitize_state bounds these, as larger ones take long.
        if self.display_cycles.unsigned_abs() > 0x80000 || self.div_cycles.unsigned_abs() > 0x8000 {
            return wrong("a unit's cycles");
        }
        // video
        if self.cgb_vram_bank && self.vram_size != 0x4000 {
            return wrong("the VRAM bank");
        }
        for fifo in [&self.bg_fifo, &self.oam_fifo] {
            if fifo.read_end as usize >= FIFO_LENGTH
                || fifo.size as usize > FIFO_LENGTH
                || fifo.fifo.iter().any(|item| item.pixel > 3 || item.palette > 7)
            {
                return wrong("a pixel FIFO");
            }
        }
        if self.n_visible_objs > 10
            || self.orig_n_visible_objs > 10
            || self.visible_objs.iter().any(|&object| object >= 40)
        {
            return wrong("the objects of the line");
        }
        // The picture is written at `lcd_x + current_line * WIDTH` on the lines that
        // are shown, and the display counts lines up to 153.
        let shown = LINE_LABELS.contains(&self.display_state);
        if self.current_line > 153 || shown && self.current_line as u32 >= LINES {
            return wrong("the line");
        }
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0
            && !shown
            && self.cycles_for_line != 0
        {
            return wrong("the cycles of the line");
        }
        // VRAM is read at these: SameBoy's sanitize_state masks the first two.
        if self.last_tile_index_address >= 0x2000
            || u32::from(self.last_tile_data_address) >= self.vram_size
            || u32::from(self.object_low_line_address) + 1 >= self.vram_size
            || self.vram_size != 0x4000 && self.current_tile_attributes & 8 != 0
        {
            return wrong("a VRAM address");
        }
        // HDMA writes both VRAM banks, which only the Color has.
        if (self.hdma_on || self.hdma_on_hblank) && self.vram_size != 0x4000 {
            return wrong("HDMA");
        }
        // apu: the frequencies are 11 bits (NRx3 and NRx4), and the cycles that the
        // sound leaves for later are fewer than a sample's at the lowest rate
        // (`max_cycles_per_sample` is at most 0x400), with room to spare.
        let apu = &self.apu;
        if apu.square_channels.iter().any(|square| square.sample_length > 0x7FF)
            || apu.wave_channel.sample_length > 0x7FF
        {
            return wrong("a frequency");
        }
        // timing and mbc: counted down by subtracting; at most what is set
        // (cpu.rs's speed switch, camera.rs's longest exposure).
        if !(0..=0x20008).contains(&self.speed_switch_halt_countdown)
            || !(0..=129792 + 2048 + 0xFFFF * 64 + 4).contains(&self.camera_countdown)
        {
            return wrong("a countdown");
        }
        // The sound's rings.
        let output = &self.apu_output;
        if output.band_limited.iter().any(|band| band.pos as usize >= band.buffer.len())
            || output.dac_delay_pos as usize >= output.dac_delay.len()
        {
            return wrong("the sound's filters");
        }
        Ok(())
    }
}

/// Whether the sound's cycles are as a console at `rate` leaves them between two
/// frames. The sound runs before the cycles that wait and those since its last
/// sample reach a sample's (`apu_has_to_run`), and renders a sample when its
/// fraction passes one, so the fraction is below two. More would put samples in
/// wrong places, and fail SameBoy's assertion that the fraction stays below four.
fn sound_is_whole(apu: &Apu, output: &ApuOutput, rate: u32, clock_rate: u32) -> bool {
    // `set_sample_rate`'s `max_cycles_per_sample` at that rate.
    let max = if rate == 0 { 0x400 } else { u64::from(clock_rate).div_ceil(2 * u64::from(rate)) };
    let since_sample = if rate == 0 { 0 } else { output.cycles_since_render };
    u64::from(apu.apu_cycles) + u64::from(since_sample) <= max + 1
        && output.sample_fraction < 3 << 28
}

/// The labels of `display_run` (SameBoy's `GB_STATE`s and batch points) in its
/// loop over the lines that are shown, 0 to 143, from each of which it draws on
/// the line, and 9, where a line that is cut short ends and the next is drawn.
/// From the others, the display is off, waits to start line 0, or is in vblank,
/// and `cycles_for_line` is 0 while it is on (an abort of mode 3 would end a line
/// that is not shown, and draw on the next).
const LINE_LABELS: [i32; 28] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 20, 21, 22, 27, 28, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41,
    42, 43,
];

/// The model and the sizes of the console's memories, which a state must have too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sizes {
    model: Model,
    ram: (u32, usize),
    vram: (u32, usize),
    mbc_ram: (u32, usize),
}

impl Sizes {
    /// The console's.
    pub(crate) fn of(gb: &Gb) -> Sizes {
        Sizes {
            model: gb.model,
            ram: (gb.ram_size, gb.ram.len()),
            vram: (gb.vram_size, gb.vram.len()),
            mbc_ram: (gb.mbc_ram_size, gb.mbc_ram.len()),
        }
    }
}

/// A model's name, for a player.
fn model_name(model: Model) -> &'static str {
    match model {
        Model::DmgB => "a Game Boy",
        Model::Mgb => "a Game Boy Pocket",
        Model::AgbA | Model::GbpA => "a Game Boy Advance",
        _ => "a Game Boy Color",
    }
}

/// FNV-1a, which finds damage in a state.
pub(crate) fn sum(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3))
}

/// The length of the last section, `SUM `: its tag, version and length, then the sum.
pub(crate) const SUM_LENGTH: usize = 16 + 8;

/// Adds the `SUM ` section to a state.
pub(crate) fn seal(mut state: Vec<u8>) -> Vec<u8> {
    let mut io = StateIo::save();
    let mut hash = sum(&state);
    io.section(*b"SUM ", version(*b"SUM "), |io, _| io.io(&mut hash));
    state.extend_from_slice(&io.into_bytes());
    state
}

/// The state without its `SUM ` section, if it has every section in order and is
/// whole.
pub(crate) fn unseal(state: &[u8]) -> Result<&[u8], String> {
    let tags =
        forge_state::check(state).map_err(|why| format!("the savestate is damaged: {why}"))?;
    if tags.first() != Some(b"GAME") {
        return Err("this is not a savestate of gbemu".into());
    }
    let order: Vec<[u8; 4]> = SECTIONS.iter().map(|&(tag, _)| tag).collect();
    if tags != order {
        return Err("the savestate is damaged: its sections are not gbemu's".into());
    }
    let (body, last) = state.split_at(state.len() - SUM_LENGTH);
    let mut io = StateIo::load(last.to_vec());
    let mut hash = 0u64;
    io.section(*b"SUM ", version(*b"SUM "), |io, _| io.io(&mut hash));
    if let Some(why) = io.failed() {
        return Err(format!("the savestate cannot be read: {why}"));
    }
    if hash != sum(body) {
        return Err("the savestate is damaged".into());
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GameBoy, Model as PublicModel, boot};

    /// A cartridge of this type whose program reads and writes its RAM, banks and
    /// registers in a loop, so that a damaged state meets the mapper's code.
    fn cartridge(cartridge_type: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp $0150
        rom[0x143] = 0x80; // Made for the Color too.
        rom[0x147] = cartridge_type;
        rom[0x148] = 1; // 64 KiB
        rom[0x149] = 3; // 32 KiB of RAM
        if cartridge_type == 0xBC {
            // TPP1: its magic, 8 KiB of RAM, and a battery, a clock and rumble.
            rom[0x149..0x14B].copy_from_slice(&[0xC1, 0x65]);
            rom[0x152] = 1;
            rom[0x153] = 0x0F;
        }
        #[rustfmt::skip]
        let program = [
            0x3E, 0x0A, 0xEA, 0x00, 0x00, // ld a,$0A; ld ($0000),a: RAM on
            0x04, 0x78,                   // inc b; ld a,b
            0xEA, 0x00, 0x40,             // ld ($4000),a: RAM bank, clock register
            0xEA, 0x00, 0x20,             // ld ($2000),a: ROM bank
            0xEA, 0x00, 0x60,             // ld ($6000),a: mode, latch
            0xFA, 0x00, 0xA0,             // ld a,($A000)
            0xEA, 0x01, 0xA0,             // ld ($A001),a
            0xFA, 0x00, 0x40,             // ld a,($4000)
            0xF0, 0x41, 0xF0, 0x26,       // ldh a,(STAT); ldh a,(NR52)
            0xE0, 0x80,                   // ldh ($80),a
            0xC3, 0x50, 0x01,             // jp $0150
        ];
        rom[0x150..0x150 + program.len()].copy_from_slice(&program);
        rom
    }

    /// The cartridges that the tests run: no mapper, MBC1, MBC2, MBC3 with a
    /// clock, MMM01, MBC5, MBC5 with rumble, MBC7, the camera, HuC3, HuC1 and TPP1.
    const CARTRIDGES: [u8; 12] =
        [0x00, 0x03, 0x06, 0x10, 0x0D, 0x1B, 0x1E, 0x22, 0xFC, 0xFE, 0xFF, 0xBC];

    fn console(model: PublicModel, rom: &[u8]) -> GameBoy {
        let mut gb = GameBoy::new(model, boot::for_model(model), 1).expect("a console");
        gb.load_rom(rom).expect("a cartridge");
        gb.set_sample_rate(48_000);
        gb
    }

    /// A console with this cartridge, past its boot program and into the game's.
    fn running(model: PublicModel, cartridge_type: u8) -> GameBoy {
        let mut gb = console(model, &cartridge(cartridge_type));
        for frame in 0..60 {
            gb.run_frame(if frame % 7 == 0 { crate::button::START } else { 0 });
        }
        gb
    }

    /// Where each section of a state is: its tag and the range of its body.
    fn sections(body: &[u8]) -> Vec<([u8; 4], core::ops::Range<usize>)> {
        let mut at = 0;
        let mut all = Vec::new();
        while at < body.len() {
            let tag = body[at..at + 4].try_into().unwrap();
            let len = u64::from_le_bytes(body[at + 8..at + 16].try_into().unwrap()) as usize;
            all.push((tag, at + 16..at + 16 + len));
            at += 16 + len;
        }
        all
    }

    /// When this fails, the layout of a section changed: give it the next version
    /// in SECTIONS, read the older one in its body, and record the new layout here.
    #[test]
    fn the_layout_of_each_section_is_recorded() {
        let mut gb = running(PublicModel::CgbE, 0x1B);
        let mut io = StateIo::probe();
        gb.gb.state(&mut io, 0, Model::CgbE);
        let mut found: Vec<(String, u64)> = io
            .shape()
            .split_inclusive('}')
            .map(|shape| (shape[..4].to_owned(), sum(shape.as_bytes())))
            .collect();
        let mut io = StateIo::probe();
        io.section(*b"SUM ", version(*b"SUM "), |io, _| io.io(&mut 0u64));
        found.push(("SUM ".to_owned(), sum(io.shape().as_bytes())));
        let recorded: [(&str, u64); 14] = [
            ("GAME", 806063375313293),
            ("CORE", 14739686304550082426),
            ("DMA ", 1129765856698923847),
            ("MBC ", 11972852583520104110),
            ("HRAM", 106730895894401403),
            ("TIME", 12590649115251887517),
            ("APU ", 11520312239035206976),
            ("RTC ", 13138129918043096334),
            ("VIDE", 11028458207525072048),
            ("MEM ", 778007284096454906),
            ("MORE", 17522480648927604950),
            ("SND ", 6316903408578227822),
            ("PICT", 5712371039588368273),
            ("SUM ", 14882890877704582421),
        ];
        let recorded: Vec<(String, u64)> =
            recorded.iter().map(|&(tag, hash)| (tag.to_owned(), hash)).collect();
        assert_eq!(found, recorded, "the layouts are now {found:?}");
        let versions: Vec<u32> = SECTIONS.iter().map(|&(_, version)| version).collect();
        assert_eq!(versions, [1; 14], "a section has a new version: record its layout here");
    }

    #[test]
    fn every_field_of_the_unsaved_section_is_decided_on() {
        let decided: Vec<&str> = UNSAVED.iter().map(|&(name, _)| name).collect();
        assert_eq!(decided, Gb::UNSAVED_FIELDS);
        for &(name, kept) in UNSAVED {
            if let Kept::In(tag) = kept {
                assert!(SECTIONS.iter().any(|&(t, _)| t == tag), "{name}");
            }
        }
    }

    #[test]
    fn a_loaded_state_saves_the_same_and_runs_on_as_the_console_that_saved_it() {
        for model in [PublicModel::DmgB, PublicModel::CgbE] {
            for cartridge_type in CARTRIDGES {
                let mut old = running(model, cartridge_type);
                let state = old.save_state();
                let mut new = console(model, &cartridge(cartridge_type));
                new.run_frame(0);
                new.load_state(&state).expect("its own state");
                assert!(new.save_state() == state, "{model:?} {cartridge_type:02x}");
                for frame in 0..30 {
                    let buttons = (frame * 37 % 256) as u8;
                    old.run_frame(buttons);
                    new.run_frame(buttons);
                    assert!(old.frame() == new.frame(), "{model:?} {cartridge_type:02x}");
                    assert!(old.samples().eq(new.samples()), "{model:?} {cartridge_type:02x}");
                    assert_eq!(old.state_hash(), new.state_hash());
                }
                assert!(old.save_state() == new.save_state(), "{model:?} {cartridge_type:02x}");
            }
        }
    }

    #[test]
    fn a_state_keeps_the_battery_ram_and_puts_it_back() {
        let mut gb = running(PublicModel::DmgB, 0x03);
        gb.load_battery(&vec![0x5A; 0x8000]);
        let state = gb.save_state();
        gb.load_battery(&vec![0xA5; 0x8000]);
        gb.load_state(&state).unwrap();
        assert_eq!(gb.save_battery(), vec![0x5A; 0x8000]);
    }

    /// Refuses `state` and leaves the console as it was, and says why.
    fn refused(gb: &mut GameBoy, state: &[u8]) -> String {
        let before = gb.save_state();
        let why = gb.load_state(state).expect_err("a state that cannot be used");
        assert!(gb.save_state() == before, "a refused state changed the console: {why}");
        why
    }

    #[test]
    fn a_state_of_another_game_or_model_is_refused_and_changes_nothing() {
        let state = running(PublicModel::DmgB, 0x03).save_state();
        let mut other_game = running(PublicModel::DmgB, 0x1B);
        assert_eq!(refused(&mut other_game, &state), "this savestate is another game's");
        let mut other_model = running(PublicModel::CgbE, 0x03);
        assert!(refused(&mut other_model, &state).contains("Model setting"));
        assert!(refused(&mut other_model, b"not a state").contains("damaged"));
    }

    #[test]
    fn a_damaged_cut_or_newer_state_is_refused_and_changes_nothing() {
        let mut gb = running(PublicModel::CgbE, 0x10);
        let state = gb.save_state();
        gb.run_frame(0);
        for at in (0..state.len()).step_by(97).chain(state.len() - 30..state.len()) {
            let mut damaged = state.clone();
            damaged[at] ^= 0x10;
            refused(&mut gb, &damaged);
        }
        for length in (0..state.len()).step_by(1009) {
            refused(&mut gb, &state[..length]);
        }
        // A section of a newer version: this build cannot know what it holds.
        let mut body = unseal(&state).unwrap().to_vec();
        let (_, video) = sections(&body).into_iter().find(|(tag, _)| tag == b"VIDE").unwrap();
        body[video.start - 12] = 2;
        assert!(refused(&mut gb, &seal(body)).contains("version 2"));
    }

    #[test]
    fn a_state_whose_model_is_changed_inside_is_refused_and_the_console_keeps_its_own() {
        let mut gb = running(PublicModel::CgbE, 0x1B);
        let state = gb.save_state();
        let mut body = unseal(&state).unwrap().to_vec();
        let (_, core) = sections(&body).into_iter().find(|(tag, _)| tag == b"CORE").unwrap();
        let (_, names) = fields(&mut gb).into_iter().find(|(tag, _)| tag == b"CORE").unwrap();
        let at = core.start + names.iter().position(|&name| name == "model").unwrap();
        // CgbA, which has the same memories as the CgbE.
        body[at] = 3;
        refused(&mut gb, &seal(body));
        assert_eq!(gb.gb.model, Model::CgbE);
    }

    /// The field of SameBoy's sections that has each byte of a section, by tag: its
    /// name for each byte.
    fn fields(gb: &mut GameBoy) -> Vec<([u8; 4], Vec<&'static str>)> {
        SAVED_SECTIONS
            .iter()
            .map(|&section| {
                let names = gb.gb.section_fields(section).into_iter();
                (super::tag(section), names.flat_map(|(name, size)| vec![name; size]).collect())
            })
            .collect()
    }

    /// Fields that are only memory, which the core never takes as an index, a size
    /// or a count: a damaged state may hold anything there.
    const MEMORY: [&str; 5] =
        ["hram", "oam", "extra_oam", "background_palettes_data", "object_palettes_data"];

    /// Loads states with one byte changed into a console, and runs a frame of each
    /// that is taken. The sum is left off, as a damaged state that it
    /// would refuse is what is tested, and the console is cloned again after each
    /// state instead of loading the one from before. Gives each change that made
    /// the core panic: its section, its place in it (and the field of SameBoy's),
    /// and the value.
    fn damage(
        model: PublicModel,
        cartridge_type: u8,
        value: impl Fn(usize, u8) -> u8,
    ) -> Vec<String> {
        let saved = running(model, cartridge_type);
        let sizes = Sizes::of(&saved.gb);
        let body = unseal(&saved.clone().save_state()).unwrap().to_vec();
        let mut gb = saved.clone();
        let fields = fields(&mut gb);
        let mut panicked = Vec::new();
        let mut damaged = body.clone();
        for (tag, range) in sections(&body) {
            let names = fields.iter().find(|(t, _)| *t == tag).map(|(_, names)| names);
            for at in range.clone() {
                let place = at - range.start;
                let field = names.and_then(|names| names.get(place)).copied().unwrap_or("");
                if MEMORY.contains(&field) {
                    continue;
                }
                // The RAMs and the picture can hold anything; so can the samples
                // in the sound's filters (the 1024 bytes of buffer of each channel).
                let samples = place >= 16 && (place - 16) % 1045 < 1024 && place < 16 + 4 * 1045;
                if (tag == *b"MEM " || tag == *b"PICT") && place >= 8 || tag == *b"SND " && samples
                {
                    continue;
                }
                let value = value(at, body[at]);
                if value != body[at] {
                    damaged[at] = value;
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let loaded = gb.load_body(damaged.clone());
                        if loaded.and_then(|()| gb.gb.check_loaded(&sizes)).is_ok() {
                            gb.gb.after_load();
                            gb.run_frame(0x91);
                        }
                    }));
                    if ran.is_err() {
                        panicked.push(format!(
                            "{} {place} {field} = {value:#04x} ({model:?} {cartridge_type:02x})",
                            String::from_utf8_lossy(&tag),
                        ));
                    }
                    gb = saved.clone();
                    damaged[at] = body[at];
                }
            }
        }
        panicked
    }

    /// On every cartridge, half of them on each kind of console, each byte once,
    /// with its value turning from one cartridge to the next: about 17,000 states.
    #[test]
    fn a_state_with_any_byte_changed_never_makes_the_core_panic() {
        let mut panicked = Vec::new();
        for (i, cartridge_type) in CARTRIDGES.into_iter().enumerate() {
            let model = if i % 2 == 0 { PublicModel::DmgB } else { PublicModel::CgbE };
            let value =
                |at: usize, byte: u8| [0xFF, 0x80, 0x7F, 0x00, 0x41, byte ^ 0x01][(at + i) % 6];
            panicked.extend(damage(model, cartridge_type, value));
        }
        assert!(panicked.is_empty(), "{} panics: {panicked:#?}", panicked.len());
    }
}

//! The audio processing unit: the four channels, their registers and glitches,
//! and the mixing, filtering and resampling of their output.
//!
//! Ported from SameBoy's `Core/apu.c` and `Core/apu.h` (MIT). Left out: audio
//! recording (WAV, AIFF and VGM files) and the Super Game Boy's intro. The
//! sample callback became [`ApuOutput::samples`].

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/apu.c. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

use std::sync::LazyLock;

use crate::gb::*;
use crate::model::Model;

/// `GB_BAND_LIMITED_WIDTH`.
pub(crate) const BAND_LIMITED_WIDTH: usize = 64;
/// `GB_BAND_LIMITED_PHASES`.
pub(crate) const BAND_LIMITED_PHASES: usize = 256;
/// `GB_QUICK_MULTIPLY_COUNT`.
pub(crate) const QUICK_MULTIPLY_COUNT: usize = 64;
/// `GB_BAND_LIMITED_ONE`: fixed point value equal to 1.
pub(crate) const BAND_LIMITED_ONE: i32 = 0x10000;

/// `DAC_DECAY_SPEED`. Speed = 1 / Length (in seconds).
pub(crate) const DAC_DECAY_SPEED: u32 = 20000;
/// `DAC_ATTACK_SPEED`.
pub(crate) const DAC_ATTACK_SPEED: u32 = 20000;

/// `MAX_CH_AMP`. Divides nicely and never overflows with 4 channels and 8 (1-8)
/// volume levels.
pub(crate) const MAX_CH_AMP: u32 = 0xFF0;
/// `CH_STEP`.
pub(crate) const CH_STEP: u32 = MAX_CH_AMP / 0xF / 8;

/// `GB_channel_t`: an index into the per-channel arrays.
pub(crate) type Channel = usize;
/// `GB_SQUARE_1`.
pub(crate) const SQUARE_1: Channel = 0;
/// `GB_SQUARE_2`.
pub(crate) const SQUARE_2: Channel = 1;
/// `GB_WAVE`.
pub(crate) const WAVE: Channel = 2;
/// `GB_NOISE`.
pub(crate) const NOISE: Channel = 3;
/// `GB_N_CHANNELS`.
pub(crate) const N_CHANNELS: usize = 4;

// The values of `Apu::skip_div_event`.
/// `GB_SKIP_DIV_EVENT_INACTIVE`.
pub(crate) const SKIP_DIV_EVENT_INACTIVE: u8 = 0;
/// `GB_SKIP_DIV_EVENT_SKIPPED`.
pub(crate) const SKIP_DIV_EVENT_SKIPPED: u8 = 1;
/// `GB_SKIP_DIV_EVENT_SKIP`.
pub(crate) const SKIP_DIV_EVENT_SKIP: u8 = 2;

/// `GB_sample_t`. SameBoy compares two samples through the union's `packed`
/// member; here they are compared with `==`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sample {
    /// Left.
    pub(crate) left: i16,
    /// Right.
    pub(crate) right: i16,
}

/// `GB_double_sample_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DoubleSample {
    /// Left.
    pub(crate) left: f64,
    /// Right.
    pub(crate) right: f64,
}

/// `GB_envelope_clock_t` (1-bit fields; the padding is left out).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EnvelopeClock {
    /// Represents FYNO's output on channel 4.
    pub(crate) locked: bool,
    /// Represents FOSY on channel 4.
    pub(crate) clock: bool,
    /// Represents FYNO's input on channel 4.
    pub(crate) should_lock: bool,
}

/// One of `GB_apu_t::square_channels`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SquareChannel {
    /// Reloaded from NRX1 (xorred), in 256Hz DIV ticks.
    pub(crate) pulse_length: u16,
    /// Reloaded from NRX2.
    pub(crate) current_volume: u8,
    /// Reloaded from NRX2.
    pub(crate) volume_countdown: u8,
    /// `current_sample_index`.
    pub(crate) current_sample_index: u8,
    /// `sample_surpressed`.
    pub(crate) sample_surpressed: bool,
    /// In APU ticks (Reloaded from sample_length, xorred $7FF).
    pub(crate) sample_countdown: u16,
    /// From NRX3, NRX4, in APU ticks.
    pub(crate) sample_length: u16,
    /// NRX4.
    pub(crate) length_enabled: bool,
    /// `envelope_clock`.
    pub(crate) envelope_clock: EnvelopeClock,
    /// Hack for CGB D/E phantom step due to how sample_countdown is implemented in SameBoy.
    pub(crate) delay: u8,
    /// 1-bit field.
    pub(crate) did_tick: bool,
    /// 1-bit field.
    pub(crate) just_reloaded: bool,
}

/// `GB_apu_t::wave_channel`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WaveChannel {
    /// NR30.
    pub(crate) enable: bool,
    /// Reloaded from NR31 (xorred), in 256Hz DIV ticks.
    pub(crate) pulse_length: u16,
    /// NR32.
    pub(crate) shift: u8,
    /// NR33, NR34, in APU ticks.
    pub(crate) sample_length: u16,
    /// NR34.
    pub(crate) length_enabled: bool,
    /// In APU ticks (Reloaded from sample_length, xorred $7FF).
    pub(crate) sample_countdown: u16,
    /// `current_sample_index`.
    pub(crate) current_sample_index: u8,
    /// Current sample byte.
    pub(crate) current_sample_byte: u8,
    /// `wave_form_just_read`.
    pub(crate) wave_form_just_read: bool,
    /// `pulsed`.
    pub(crate) pulsed: bool,
    /// `bugged_read_countdown`.
    pub(crate) bugged_read_countdown: u8,
}

/// `GB_apu_t::noise_channel`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NoiseChannel {
    /// Reloaded from NR41 (xorred), in 256Hz DIV ticks.
    pub(crate) pulse_length: u16,
    /// Reloaded from NR42.
    pub(crate) current_volume: u8,
    /// Reloaded from NR42.
    pub(crate) volume_countdown: u8,
    /// `lfsr`.
    pub(crate) lfsr: u16,
    /// `narrow`.
    pub(crate) narrow: bool,
    /// Counts from 0-7 to 0 to tick counter (Scaled from 512KHz to 2MHz).
    pub(crate) counter_countdown: u8,
    /// A bit from this 14-bit register ticks LFSR.
    pub(crate) counter: u16,
    /// NR44.
    pub(crate) length_enabled: bool,
    /// If (NR43 & 7) != 0, samples are aligned to 512KHz clock instead of
    /// 1MHz. This variable keeps track of the alignment.
    pub(crate) alignment: u8,
    /// `current_lfsr_sample`.
    pub(crate) current_lfsr_sample: bool,
    /// `did_step_counter`.
    pub(crate) did_step_counter: bool,
    /// `countdown_reloaded`.
    pub(crate) countdown_reloaded: bool,
    /// `dmg_delayed_start`.
    pub(crate) dmg_delayed_start: u8,
    /// `envelope_clock`.
    pub(crate) envelope_clock: EnvelopeClock,
}

/// `GB_apu_t`: the APU's state, which save states keep. APU ticks are 2MHz,
/// triggered by an internal APU clock. `apu_cycles_in_2mhz` is left out: it is
/// for SameBoy's 0.16.x save states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Apu {
    /// `global_enable`.
    pub(crate) global_enable: bool,
    /// `apu_cycles`.
    pub(crate) apu_cycles: u16,
    /// `samples`.
    pub(crate) samples: [u8; N_CHANNELS],
    /// `is_active`.
    pub(crate) is_active: [bool; N_CHANNELS],
    /// The DIV register ticks the APU at 512Hz, but is then divided once more to
    /// generate 128Hz and 64Hz clocks.
    pub(crate) div_divider: u8,
    /// The APU runs in 2MHz, but channels 1, 2 and 4 run in 1MHZ so we divide
    /// need to divide the signal.
    pub(crate) lf_div: u8,
    /// In 128Hz.
    pub(crate) square_sweep_countdown: u8,
    /// In 1 MHz.
    pub(crate) square_sweep_calculate_countdown: u8,
    /// In 1 Mhz, for glitches related to reloading square_sweep_calculate_countdown.
    pub(crate) square_sweep_calculate_countdown_reload_timer: u8,
    /// `sweep_length_addend`.
    pub(crate) sweep_length_addend: u16,
    /// `shadow_sweep_sample_length`.
    pub(crate) shadow_sweep_sample_length: u16,
    /// `unshifted_sweep`.
    pub(crate) unshifted_sweep: bool,
    /// `square_sweep_instant_calculation_done`.
    pub(crate) square_sweep_instant_calculation_done: bool,
    /// `channel_1_restart_hold`.
    pub(crate) channel_1_restart_hold: u8,
    /// `channel1_completed_addend`.
    pub(crate) channel1_completed_addend: u16,
    /// `square_channels`.
    pub(crate) square_channels: [SquareChannel; 2],
    /// `wave_channel`.
    pub(crate) wave_channel: WaveChannel,
    /// `noise_channel`.
    pub(crate) noise_channel: NoiseChannel,
    /// One of the `SKIP_DIV_EVENT_*` values.
    pub(crate) skip_div_event: u8,
    /// For CGB-0 to CGB-C PCM read glitch.
    pub(crate) pcm_mask: [u8; 2],
    /// `pending_envelope_tick`.
    pub(crate) pending_envelope_tick: bool,
    /// `noise_counter_active`.
    pub(crate) noise_counter_active: bool,
    /// `noise_background_counter_active`.
    pub(crate) noise_background_counter_active: bool,
    /// `lfsr_stepped_in_narrow`.
    pub(crate) lfsr_stepped_in_narrow: bool,
    /// Used by some corruptions.
    pub(crate) lfsr_bit_7_before_step: bool,
    /// `noise_started_with_dac_disabled`.
    pub(crate) noise_started_with_dac_disabled: bool,
    /// DMG JOTO, clocked opposite the shift stages.
    pub(crate) noise_feedback_latch: bool,
    /// DMG pulse frequency gates survive length/sweep expiry until DAC or APU off.
    pub(crate) square_clock_active: [bool; 2],
    /// DMG DUWO/DOME hold the duty bit independently of the envelope volume.
    pub(crate) square_duty_output: [bool; 2],
}

/// `GB_highpass_mode_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HighpassMode {
    /// Do not apply any filter, keep DC offset.
    #[default]
    Off,
    /// Apply a highpass filter similar to the one used on hardware.
    Accurate,
    /// Remove DC Offset without affecting the waveform.
    RemoveDcOffset,
}

/// The `{int32_t left, right}` of `GB_band_limited_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StereoI32 {
    /// Left.
    pub(crate) left: i32,
    /// Right.
    pub(crate) right: i32,
}

/// `GB_band_limited_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BandLimited {
    /// `buffer`.
    pub(crate) buffer: [StereoI32; BAND_LIMITED_WIDTH * 2],
    /// `output`.
    pub(crate) output: StereoI32,
    /// `pos`.
    pub(crate) pos: u8,
    /// `input`.
    pub(crate) input: Sample,
    /// `last_output`.
    pub(crate) last_output: Sample,
    /// `unsigned`.
    pub(crate) silence_detection: u32,
}

impl Default for BandLimited {
    fn default() -> Self {
        Self {
            buffer: [StereoI32::default(); BAND_LIMITED_WIDTH * 2],
            output: StereoI32::default(),
            pos: 0,
            input: Sample::default(),
            last_output: Sample::default(),
            silence_detection: 0,
        }
    }
}

/// One of `GB_apu_output_t::dac_delay`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DacDelay {
    /// `multiplier`.
    pub(crate) multiplier: [u8; N_CHANNELS],
    /// `enabled`.
    pub(crate) enabled: u8,
}

/// `GB_apu_output_t`: how the APU's output is made into samples; not in save
/// states. Left out: the audio recording fields (`output_file`, `output_format`,
/// `output_error`, `vgm_*`). The sample callback became `samples`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ApuOutput {
    /// `unsigned`.
    pub(crate) sample_rate: u32,
    /// Counts by sample_rate until it reaches the clock frequency.
    pub(crate) sample_cycles: u32,
    /// `unsigned`.
    pub(crate) max_cycles_per_sample: u32,
    /// `cycles_since_render`.
    pub(crate) cycles_since_render: u32,
    /// Counter in 1 / sample_rate, in 4.28 fixed format.
    pub(crate) sample_fraction: u32,
    /// `quick_fraction_multiply_cache`.
    pub(crate) quick_fraction_multiply_cache: [u32; QUICK_MULTIPLY_COUNT],
    /// `band_limited`.
    pub(crate) band_limited: [BandLimited; N_CHANNELS],
    /// `dac_discharge`.
    pub(crate) dac_discharge: [f64; N_CHANNELS],
    /// `dac_delay`.
    pub(crate) dac_delay: [DacDelay; BAND_LIMITED_WIDTH / 2],
    /// `dac_delay_pos`.
    pub(crate) dac_delay_pos: u8,
    /// `channel_muted`.
    pub(crate) channel_muted: [bool; N_CHANNELS],
    /// `edge_triggered`.
    pub(crate) edge_triggered: [bool; N_CHANNELS],
    /// `highpass_mode`.
    pub(crate) highpass_mode: HighpassMode,
    /// `highpass_rate`.
    pub(crate) highpass_rate: f64,
    /// `highpass_diff`.
    pub(crate) highpass_diff: DoubleSample,
    /// Was the sample callback: every sample that `render` made, in order,
    /// until the front end takes them.
    pub(crate) samples: Vec<Sample>,
    /// `interference_volume`.
    pub(crate) interference_volume: f64,
    /// `interference_highpass`.
    pub(crate) interference_highpass: f64,
    /// Not output related, but it's temp state so it is here.
    pub(crate) square_sweep_disable_stepping: bool,
}

impl Default for ApuOutput {
    fn default() -> Self {
        Self {
            sample_rate: 0,
            sample_cycles: 0,
            max_cycles_per_sample: 0,
            cycles_since_render: 0,
            sample_fraction: 0,
            quick_fraction_multiply_cache: [0; QUICK_MULTIPLY_COUNT],
            band_limited: [BandLimited::default(); N_CHANNELS],
            dac_discharge: [0.0; N_CHANNELS],
            dac_delay: [DacDelay::default(); BAND_LIMITED_WIDTH / 2],
            dac_delay_pos: 0,
            channel_muted: [false; N_CHANNELS],
            edge_triggered: [false; N_CHANNELS],
            highpass_mode: HighpassMode::Off,
            highpass_rate: 0.0,
            highpass_diff: DoubleSample::default(),
            samples: Vec::new(),
            interference_volume: 0.0,
            interference_highpass: 0.0,
            square_sweep_disable_stepping: false,
        }
    }
}

/// The type of `band_limited_steps[GB_BAND_LIMITED_PHASES][GB_BAND_LIMITED_WIDTH]`.
pub(crate) type BandLimitedSteps = [[i32; BAND_LIMITED_WIDTH]; BAND_LIMITED_PHASES];

/// `band_limited_steps`, which SameBoy fills in a constructor before `main`; here
/// `band_limited_init` makes it on first use.
pub(crate) static BAND_LIMITED_STEPS: LazyLock<Box<BandLimitedSteps>> =
    LazyLock::new(band_limited_init);

// apu.c
impl Gb {
    fn sample_fraction_multiply(&mut self, multiplier: u32) -> u32 {
        todo!("port apu.c: sample_fraction_multiply")
    }

    pub(crate) fn apu_is_dac_enabled(&mut self, index: Channel) -> bool {
        todo!("port apu.c: GB_apu_is_DAC_enabled")
    }

    fn agb_bias_for_channel(&mut self, index: Channel) -> u8 {
        todo!("port apu.c: agb_bias_for_channel")
    }

    fn update_sample_internal(
        &mut self,
        index: Channel,
        value: i8,
        cycles_offset: u32,
        force_update: bool,
    ) {
        todo!("port apu.c: update_sample_internal")
    }

    fn update_sample(&mut self, index: Channel, value: i8, cycles_offset: u32) {
        todo!("port apu.c: update_sample")
    }

    fn interference(&mut self) -> i32 {
        todo!("port apu.c: interference")
    }

    fn render(&mut self) {
        todo!(
            "port apu.c: render (the sample callback is self.apu_output.samples.push; Left out: SGB intro, audio recording)"
        )
    }

    fn update_square_sample(&mut self, index: Channel, cycles: u32) {
        todo!("port apu.c: update_square_sample")
    }

    fn update_wave_sample(&mut self, cycles: u32) {
        todo!("port apu.c: update_wave_sample")
    }

    fn tick_square_envelope(&mut self, index: Channel) {
        todo!("port apu.c: tick_square_envelope")
    }

    fn tick_noise_envelope(&mut self) {
        todo!("port apu.c: tick_noise_envelope")
    }

    fn sweep_calculation_done(&mut self, cycles: u32) {
        todo!("port apu.c: sweep_calculation_done")
    }

    fn trigger_sweep_calculation(&mut self) {
        todo!("port apu.c: trigger_sweep_calculation")
    }

    pub(crate) fn apu_delayed_envelope_tick(&mut self) {
        todo!("port apu.c: GB_apu_delayed_envelope_tick")
    }

    pub(crate) fn apu_div_event(&mut self) {
        todo!("port apu.c: GB_apu_div_event")
    }

    pub(crate) fn apu_div_secondary_event(&mut self) {
        todo!("port apu.c: GB_apu_div_secondary_event")
    }

    fn update_lfsr(&mut self, cycles_offset: u32) {
        todo!("port apu.c: update_lfsr")
    }

    fn lfsr_feedback(&mut self) -> bool {
        todo!("port apu.c: lfsr_feedback")
    }

    fn shift_lfsr_with_feedback(&mut self, cycles_offset: u32, new_high_bit: bool) {
        todo!("port apu.c: shift_lfsr_with_feedback")
    }

    fn step_lfsr(&mut self, cycles_offset: u32) {
        todo!("port apu.c: step_lfsr")
    }

    fn clock_lfsr(&mut self, cycles_offset: u32) {
        todo!("port apu.c: clock_lfsr")
    }

    fn read_wave_sample_bus(&mut self) -> u8 {
        todo!("port apu.c: read_wave_sample_bus")
    }

    pub(crate) fn apu_run(&mut self, force: bool) {
        todo!("port apu.c: GB_apu_run")
    }

    pub(crate) fn apu_init(&mut self) {
        todo!("port apu.c: GB_apu_init")
    }

    pub(crate) fn apu_read(&mut self, reg: u8) -> u8 {
        todo!("port apu.c: GB_apu_read")
    }

    fn nr10_write_glitch(&mut self, value: u8) {
        todo!("port apu.c: nr10_write_glitch")
    }

    fn prepare_noise_start(&mut self) {
        todo!("port apu.c: prepare_noise_start")
    }

    fn nr43_write(&mut self, new: u8) {
        todo!("port apu.c: nr43_write")
    }

    pub(crate) fn apu_write(&mut self, reg: u8, value: u8) {
        todo!("port apu.c: GB_apu_write")
    }

    pub(crate) fn set_sample_rate(&mut self, sample_rate: u32) {
        todo!("port apu.c: GB_set_sample_rate")
    }

    pub(crate) fn set_sample_rate_by_clocks(&mut self, cycles_per_sample: f64) {
        todo!("port apu.c: GB_set_sample_rate_by_clocks")
    }

    pub(crate) fn get_sample_rate(&mut self) -> u32 {
        todo!("port apu.c: GB_get_sample_rate")
    }

    pub(crate) fn set_highpass_filter_mode(&mut self, mode: HighpassMode) {
        todo!("port apu.c: GB_set_highpass_filter_mode")
    }

    pub(crate) fn set_interference_volume(&mut self, volume: f64) {
        todo!("port apu.c: GB_set_interference_volume")
    }

    pub(crate) fn set_channel_muted(&mut self, channel: Channel, muted: bool) {
        todo!("port apu.c: GB_set_channel_muted")
    }

    pub(crate) fn is_channel_muted(&mut self, channel: Channel) -> bool {
        todo!("port apu.c: GB_is_channel_muted")
    }

    pub(crate) fn get_channel_volume(&mut self, channel: Channel) -> u8 {
        todo!("port apu.c: GB_get_channel_volume")
    }

    pub(crate) fn get_channel_amplitude(&mut self, channel: Channel) -> u8 {
        todo!("port apu.c: GB_get_channel_amplitude")
    }

    pub(crate) fn get_channel_period(&mut self, channel: Channel) -> u16 {
        todo!("port apu.c: GB_get_channel_period")
    }

    pub(crate) fn get_apu_wave_table(&self, wave_table: &mut [u8; 0x10]) {
        todo!("port apu.c: GB_get_apu_wave_table")
    }

    pub(crate) fn get_channel_edge_triggered(&mut self, channel: Channel) -> bool {
        todo!("port apu.c: GB_get_channel_edge_triggered")
    }
}

fn band_limited_init() -> Box<BandLimitedSteps> {
    todo!(
        "port apu.c: band_limited_init (was a constructor filling a static table; BAND_LIMITED_STEPS calls it once)"
    )
}

fn band_limited_update(band_limited: &mut BandLimited, input: &Sample, phase: u32) {
    todo!("port apu.c: band_limited_update")
}

fn band_limited_update_unfiltered(band_limited: &mut BandLimited, input: &Sample, delay: u32) {
    todo!("port apu.c: band_limited_update_unfiltered")
}

fn band_limited_read(band_limited: &mut BandLimited, output: &mut Sample, multiplier: u32) {
    todo!("port apu.c: band_limited_read")
}

fn smooth(x: f64) -> f64 {
    todo!("port apu.c: smooth")
}

fn set_envelope_clock(clock: &mut EnvelopeClock, value: bool, direction: bool, volume: u8) {
    todo!("port apu.c: set_envelope_clock")
}

fn _nrx2_glitch(
    volume: &mut u8,
    value: u8,
    old_value: u8,
    countdown: &mut u8,
    lock: &mut EnvelopeClock,
) {
    todo!("port apu.c: _nrx2_glitch")
}

fn nrx2_glitch(
    model: Model,
    volume: &mut u8,
    value: u8,
    old_value: u8,
    countdown: &mut u8,
    lock: &mut EnvelopeClock,
) {
    todo!(
        "port apu.c: nrx2_glitch (gb replaced by gb->model, the only field it reads, so callers can pass &mut fields of gb)"
    )
}

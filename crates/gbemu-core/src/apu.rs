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
    /// Was the sample callback: every sample that `render` made, in order
    /// as `[left, right]`, until the front end takes them.
    pub(crate) samples: Vec<[i16; 2]>,
    /// `interference_volume`.
    pub(crate) interference_volume: f64,
    /// `interference_highpass`.
    pub(crate) interference_highpass: f64,
    /// Not output related, but it's temp state so it is here.
    pub(crate) square_sweep_disable_stepping: bool,
    /// The seed of the interference noise's `rand`, which was the C library's.
    pub(crate) rand_seed: u32,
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
            rand_seed: 0,
        }
    }
}

/// The type of `band_limited_steps[GB_BAND_LIMITED_PHASES][GB_BAND_LIMITED_WIDTH]`.
pub(crate) type BandLimitedSteps = [[i32; BAND_LIMITED_WIDTH]; BAND_LIMITED_PHASES];

/// `band_limited_steps`, which SameBoy fills in a constructor before `main`; here
/// `band_limited_init` makes it on first use.
pub(crate) static BAND_LIMITED_STEPS: LazyLock<Box<BandLimitedSteps>> =
    LazyLock::new(band_limited_init);

/// `duties`: the output of each step of the four duty cycles.
const DUTIES: [u8; 32] = [
    0, 0, 0, 0, 0, 0, 0, 1, //
    1, 0, 0, 0, 0, 0, 0, 1, //
    1, 0, 0, 0, 0, 1, 1, 1, //
    0, 1, 1, 1, 1, 1, 1, 0, //
];

#[cfg(test)]
thread_local! {
    /// Tests set this to run the sound as SameBoy does, without the shortcuts
    /// that leave the same result, to compare the two.
    static EXACT_SOUND: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// Whether the sound may take its shortcuts (`noise_steps_at_edges` and the like),
/// which leave every field and sample as SameBoy's code does. Tests can turn
/// them off to check that.
#[inline(always)]
fn sound_shortcuts() -> bool {
    #[cfg(test)]
    return !EXACT_SOUND.with(|exact| exact.get());
    #[cfg(not(test))]
    true
}

// apu.c
impl Gb {
    fn sample_fraction_multiply(&self, multiplier: u32) -> u32 {
        if multiplier == 0 {
            return 0;
        }
        if multiplier < QUICK_MULTIPLY_COUNT as u32 + 1 {
            return self.apu_output.quick_fraction_multiply_cache[(multiplier - 1) as usize];
        }
        self.apu_output.quick_fraction_multiply_cache[0].wrapping_mul(multiplier)
    }

    /// `GB_apu_is_DAC_enabled`.
    pub(crate) fn apu_is_dac_enabled(&self, index: Channel) -> bool {
        if self.model > Model::CgbE {
            /* On the AGB, mixing is done digitally, so there are no per-channel
            DACs. Instead, all channels are summed digital regardless of
            whatever the DAC state would be on a CGB or earlier model. */
            return true;
        }

        match index {
            SQUARE_1 => self.io_registers[IO_NR12 as usize] & 0xF8 != 0,
            SQUARE_2 => self.io_registers[IO_NR22 as usize] & 0xF8 != 0,
            WAVE => self.apu.wave_channel.enable,
            NOISE => self.io_registers[IO_NR42 as usize] & 0xF8 != 0,
            _ => unreachable!(),
        }
    }

    fn agb_bias_for_channel(&self, index: Channel) -> u8 {
        if !self.apu.is_active[index] {
            return 0;
        }

        match index {
            SQUARE_1 => self.apu.square_channels[SQUARE_1].current_volume,
            SQUARE_2 => self.apu.square_channels[SQUARE_2].current_volume,
            WAVE => 0,
            NOISE => self.apu.noise_channel.current_volume,
            _ => unreachable!(),
        }
    }

    /// The phase that `update_sample_internal` gives `band_limited_update`.
    fn band_limited_phase(&self, cycles_offset: u32) -> u32 {
        ((self
            .apu_output
            .sample_fraction
            .wrapping_add(self.sample_fraction_multiply(cycles_offset))
            >> 8)
            .wrapping_mul(BAND_LIMITED_PHASES as u32))
            >> 20
    }

    fn update_sample_internal(
        &mut self,
        index: Channel,
        mut value: i8,
        cycles_offset: u32,
        force_update: bool,
    ) {
        if self.model > Model::CgbE {
            /* On the AGB, because no analog mixing is done, the behavior of NR51 is a bit different.
            A channel that is not connected to a terminal is idenitcal to a connected channel
            playing PCM sample 0. */
            self.apu.samples[index] = value as u8;

            if self.apu_output.sample_rate != 0 {
                let nr50 = self.io_registers[IO_NR50 as usize];
                let right_volume = (nr50 & 7) as i32 + 1;
                let left_volume = ((nr50 >> 4) & 7) as i32 + 1;
                let mut silence: i8 = 0;
                if index == WAVE {
                    /* For some reason, channel 3 is inverted on the AGB, and has a different "silence" value */
                    value ^= 0xF;
                    silence = 7 * 2;
                }

                let bias = self.agb_bias_for_channel(index) as i32;

                let nr51 = self.io_registers[IO_NR51 as usize];
                let left = nr51 & (0x10 << index) != 0;
                let right = nr51 & (1 << index) != 0;

                // The products are unsigned in C; their low 16 bits are the same.
                let mut output = Sample {
                    left: ((0xF - if left { value as i32 * 2 + bias } else { silence as i32 })
                        * left_volume) as i16,
                    right: ((0xF - if right { value as i32 * 2 + bias } else { silence as i32 })
                        * right_volume) as i16,
                };

                if self.apu_output.channel_muted[index] {
                    output.left = 0;
                    output.right = 0;
                }

                if self.apu_output.max_cycles_per_sample == 1 {
                    band_limited_update_unfiltered(
                        &mut self.apu_output.band_limited[index],
                        &output,
                        cycles_offset,
                    );
                } else {
                    let phase = self.band_limited_phase(cycles_offset);
                    band_limited_update(&mut self.apu_output.band_limited[index], &output, phase);
                }
            }

            return;
        }

        if !force_update && value == 0 && self.apu.samples[index] == 0 {
            return;
        }

        if !self.apu_is_dac_enabled(index) {
            value = self.apu.samples[index] as i8;
        } else {
            self.apu.samples[index] = value as u8;
        }

        if self.apu_output.sample_rate != 0 {
            let nr50 = self.io_registers[IO_NR50 as usize];
            let nr51 = self.io_registers[IO_NR51 as usize];
            let mut right_volume: i32 = 0;
            if nr51 & (1 << index) != 0 {
                right_volume = (nr50 & 7) as i32 + 1;
            }
            let mut left_volume: i32 = 0;
            if nr51 & (0x10 << index) != 0 {
                left_volume = ((nr50 >> 4) & 7) as i32 + 1;
            }
            let mut output = Sample { left: 0, right: 0 };
            if !self.apu_output.channel_muted[index] {
                output = Sample {
                    left: ((0xF - value as i32 * 2) * left_volume) as i16,
                    right: ((0xF - value as i32 * 2) * right_volume) as i16,
                };
            }
            if self.apu_output.max_cycles_per_sample == 1 {
                band_limited_update_unfiltered(
                    &mut self.apu_output.band_limited[index],
                    &output,
                    cycles_offset,
                );
            } else {
                let phase = self.band_limited_phase(cycles_offset);
                band_limited_update(&mut self.apu_output.band_limited[index], &output, phase);
            }
        }
    }

    fn update_sample(&mut self, index: Channel, value: i8, cycles_offset: u32) {
        self.update_sample_internal(index, value, cycles_offset, false);
    }

    fn interference(&mut self) -> i32 {
        /* These aren't scientifically measured, but based on ear based on several recordings */
        const MAX: i32 = MAX_CH_AMP as i32;
        let mut ret: i32 = 0;
        if self.halted {
            if self.model <= Model::CgbE {
                ret -= MAX / 5;
            } else {
                ret -= MAX / 12;
            }
        }
        if self.io_registers[IO_LCDC as usize] & LCDC_ENABLE != 0 {
            ret += MAX / 7;
            if (self.io_registers[IO_STAT as usize] & 3) == 3 && self.model <= Model::CgbE {
                ret += MAX / 14;
            } else if (self.io_registers[IO_STAT as usize] & 3) == 1 {
                ret -= MAX / 7;
            }
        }

        if self.apu.global_enable {
            ret += MAX / 10;
        }

        if self.is_cgb()
            && self.model <= Model::CgbE
            && (self.io_registers[IO_RP as usize] & 1) != 0
        {
            ret += MAX / 10;
        }

        if !self.is_cgb() {
            ret /= 4;
        }

        // SameBoy calls the C library's rand(); see rand below.
        ret += rand(&mut self.apu_output.rand_seed) % (MAX / 12);

        ret
    }

    fn render(&mut self) {
        let mut output = Sample { left: 0, right: 0 };
        let mut enabled_dacs: u8 = 0;
        /* TODO: only measured on one DMG (CPU revision unconfirmed);
        DAC timing is assumed shared by all pre-CGB models. */
        let delay_dac = !self.is_cgb() && self.apu_output.max_cycles_per_sample != 1;

        for i in 0..N_CHANNELS {
            let dac_enabled = self.apu_is_dac_enabled(i);

            let mut multiplier: u32 = if self.model <= Model::CgbE {
                // Not in SameBoy: a DAC that is fully charged and on, or fully
                // discharged and off, stays so. The step that SameBoy adds or takes
                // is at least 20000 / 2^32 (infinite at a sample rate of 0), far
                // more than half of 1.0's last bit, so it would pass 1.0 or 0.0 and
                // be set back, with the multiplier CH_STEP or 0.
                let level = self.apu_output.dac_discharge[i];
                if sound_shortcuts() && dac_enabled && level == 1.0 {
                    CH_STEP
                } else if sound_shortcuts() && !dac_enabled && level == 0.0 {
                    0
                } else if !dac_enabled {
                    self.apu_output.dac_discharge[i] -=
                        (DAC_DECAY_SPEED as f64) / self.apu_output.sample_rate as f64;
                    if self.apu_output.dac_discharge[i] < 0.0 {
                        self.apu_output.dac_discharge[i] = 0.0;
                        0
                    } else {
                        ((CH_STEP as f64) * smooth(self.apu_output.dac_discharge[i])) as u32
                    }
                } else {
                    self.apu_output.dac_discharge[i] +=
                        (DAC_ATTACK_SPEED as f64) / self.apu_output.sample_rate as f64;
                    if self.apu_output.dac_discharge[i] > 1.0 {
                        self.apu_output.dac_discharge[i] = 1.0;
                        CH_STEP
                    } else {
                        ((CH_STEP as f64) * smooth(self.apu_output.dac_discharge[i])) as u32
                    }
                }
            } else {
                CH_STEP
            };

            enabled_dacs |= (dac_enabled as u8) << i;

            if delay_dac {
                /* DAC gain is applied after synthesis. Match the filter's midpoint
                delay so enabling a DAC cannot precede its digital waveform. */
                let pos = self.apu_output.dac_delay_pos as usize;
                let delayed = self.apu_output.dac_delay[pos].multiplier[i];
                self.apu_output.dac_delay[pos].multiplier[i] = multiplier as u8;
                multiplier = delayed as u32;
            }
            let mut channel_output = Sample::default();
            band_limited_read(
                &mut self.apu_output.band_limited[i],
                &mut channel_output,
                multiplier,
            );

            output.left = output.left.wrapping_add(channel_output.left);
            output.right = output.right.wrapping_add(channel_output.right);
        }
        if delay_dac {
            let pos = self.apu_output.dac_delay_pos as usize;
            core::mem::swap(&mut self.apu_output.dac_delay[pos].enabled, &mut enabled_dacs);
            self.apu_output.dac_delay_pos =
                ((self.apu_output.dac_delay_pos as usize + 1) % (BAND_LIMITED_WIDTH / 2)) as u8;
        }
        self.apu_output.cycles_since_render = 0;
        if self.apu_output.sample_fraction < (1 << 28) {
            self.apu_output.sample_fraction = 0;
        } else {
            self.apu_output.sample_fraction -= 1 << 28;
        }

        // Left out: the Super Game Boy's intro animation, which mutes the output.

        let mut filtered_output = Sample { left: 0, right: 0 };
        /* On pre-CGB models, the last DAC disconnects the mixer without waiting for discharge.
        Apply the same synthesis delay to connection and gain, then hold the
        coupling capacitor while disconnected.
        TODO: only measured on one DMG (CPU revision unconfirmed);
        assumed shared by all pre-CGB models. */
        if self.is_cgb() || enabled_dacs != 0 {
            filtered_output = if self.apu_output.highpass_mode != HighpassMode::Off {
                Sample {
                    left: output
                        .left
                        .wrapping_sub(self.apu_output.highpass_diff.left as i32 as i16),
                    right: output
                        .right
                        .wrapping_sub(self.apu_output.highpass_diff.right as i32 as i16),
                }
            } else {
                output
            };

            match self.apu_output.highpass_mode {
                HighpassMode::Off => {
                    self.apu_output.highpass_diff = DoubleSample { left: 0.0, right: 0.0 };
                }
                HighpassMode::Accurate => {
                    let rate = self.apu_output.highpass_rate;
                    let diff = self.apu_output.highpass_diff;
                    self.apu_output.highpass_diff = DoubleSample {
                        left: output.left as f64 - (output.left as f64 - diff.left) * rate,
                        right: output.right as f64 - (output.right as f64 - diff.right) * rate,
                    };
                }
                HighpassMode::RemoveDcOffset => {
                    let nr50 = self.io_registers[IO_NR50 as usize];
                    let mut mask = self.io_registers[IO_NR51 as usize] as u32;
                    let mut left_volume: u32 = 0;
                    let mut right_volume: u32 = 0;
                    for i in (0..N_CHANNELS).rev() {
                        if enabled_dacs & (1 << i) != 0 {
                            if mask & 1 != 0 {
                                left_volume += ((nr50 & 7) as u32 + 1) * CH_STEP * 0xF;
                            }
                            if mask & 0x10 != 0 {
                                right_volume += (((nr50 >> 4) & 7) as u32 + 1) * CH_STEP * 0xF;
                            }
                        }
                        mask >>= 1;
                    }
                    let rate = self.apu_output.highpass_rate;
                    let diff = self.apu_output.highpass_diff;
                    self.apu_output.highpass_diff = DoubleSample {
                        left: left_volume as f64 * (1.0 - rate) + diff.left * rate,
                        right: right_volume as f64 * (1.0 - rate) + diff.right * rate,
                    };
                }
            }
        }

        if self.apu_output.interference_volume != 0.0 {
            let mut interference_bias = self.interference();
            let interference_sample =
                (interference_bias as f64 - self.apu_output.interference_highpass) as i32 as i16;
            self.apu_output.interference_highpass = self.apu_output.interference_highpass
                * self.apu_output.highpass_rate
                + (1.0 - self.apu_output.highpass_rate) * interference_sample as f64;
            interference_bias =
                (interference_bias as f64 * self.apu_output.interference_volume) as i32;

            filtered_output.left =
                (filtered_output.left as i32 + interference_bias).clamp(-0x8000, 0x7FFF) as i16;
            filtered_output.right =
                (filtered_output.right as i32 + interference_bias).clamp(-0x8000, 0x7FFF) as i16;
        }
        self.apu_output.samples.push([filtered_output.left, filtered_output.right]);
        // Left out: audio recording.
    }

    fn update_square_sample(&mut self, index: Channel, cycles: u32) {
        if self.apu.square_channels[index].sample_surpressed {
            if self.model > Model::CgbE {
                self.update_sample(index, self.apu.samples[index] as i8, 0);
            }
            return;
        }

        let duty =
            self.io_registers[if index == SQUARE_1 { IO_NR11 } else { IO_NR21 } as usize] >> 6;
        /* DUWO/DOME sample duty on the frequency clock, not envelope writes or
        retriggers. Volume still changes immediately against the retained bit.
        TODO: only measured on one DMG (CPU revision unconfirmed);
        assumed shared by all pre-CGB models. */
        let output = if !self.is_cgb() {
            self.apu.square_duty_output[index]
        } else {
            DUTIES[(self.apu.square_channels[index].current_sample_index + duty * 8) as usize] != 0
        };
        self.update_sample(
            index,
            if output { self.apu.square_channels[index].current_volume as i8 } else { 0 },
            cycles,
        );
    }

    fn update_wave_sample(&mut self, cycles: u32) {
        let wave = &self.apu.wave_channel;
        let value = if wave.current_sample_index & 1 != 0 {
            (wave.current_sample_byte & 0xF) >> wave.shift
        } else {
            (wave.current_sample_byte >> 4) >> wave.shift
        };
        self.update_sample(WAVE, value as i8, cycles);
    }

    fn tick_square_envelope(&mut self, index: Channel) {
        set_envelope_clock(&mut self.apu.square_channels[index].envelope_clock, false, false, 0);
        if self.apu.square_channels[index].envelope_clock.locked {
            return;
        }
        let nrx2 = self.io_registers[if index == SQUARE_1 { IO_NR12 } else { IO_NR22 } as usize];

        if nrx2 & 7 == 0 {
            return;
        }
        if self.cgb_double_speed {
            if index == SQUARE_1 {
                self.apu.pcm_mask[0] &= self.apu.square_channels[SQUARE_1].current_volume | 0xF1;
            } else {
                /* Note: CGB-0 behavior is instance specific and non-deterministic. Emulated behavior follows my CGB-0,
                except that my CGB-0 sometimes yields "1" for 8->7 and 4->3 transitions. */
                let mask: u32 = if self.model == Model::Cgb0 {
                    if self.apu.square_channels[SQUARE_2].current_volume == 1
                        && (self.io_registers[IO_NR22 as usize] & 8) != 0
                    {
                        0x1F
                    } else {
                        0x3F
                    }
                } else {
                    0x3F
                };
                self.apu.pcm_mask[0] &=
                    (((self.apu.square_channels[SQUARE_2].current_volume as u32) << 4) | mask)
                        as u8;
            }
        }

        set_envelope_clock(&mut self.apu.square_channels[index].envelope_clock, false, false, 0);

        let channel = &mut self.apu.square_channels[index];
        if nrx2 & 8 != 0 {
            channel.current_volume = channel.current_volume.wrapping_add(1);
        } else {
            channel.current_volume = channel.current_volume.wrapping_sub(1);
        }

        if self.apu.is_active[index] {
            self.update_square_sample(index, 0);
        }
    }

    fn tick_noise_envelope(&mut self) {
        set_envelope_clock(&mut self.apu.noise_channel.envelope_clock, false, false, 0);
        if self.apu.noise_channel.envelope_clock.locked {
            return;
        }

        let nr42 = self.io_registers[IO_NR42 as usize];
        if nr42 & 7 == 0 {
            return;
        }

        if self.cgb_double_speed {
            self.apu.pcm_mask[1] &=
                (((self.apu.noise_channel.current_volume as u32) << 4) | 0x1F) as u8;
        }

        let channel = &mut self.apu.noise_channel;
        if nr42 & 8 != 0 {
            channel.current_volume = channel.current_volume.wrapping_add(1);
        } else {
            channel.current_volume = channel.current_volume.wrapping_sub(1);
        }

        if self.apu.is_active[NOISE] {
            self.update_sample(
                NOISE,
                if self.apu.noise_channel.lfsr & 1 != 0 {
                    self.apu.noise_channel.current_volume as i8
                } else {
                    0
                },
                0,
            );
        }
    }

    fn sweep_calculation_done(&mut self, cycles: u32) {
        /* APU bug: sweep frequency is checked after adding the sweep delta twice */
        if self.apu.channel_1_restart_hold == 0 {
            self.apu.shadow_sweep_sample_length = self.apu.square_channels[SQUARE_1].sample_length;
        }
        if self.io_registers[IO_NR10 as usize] & 8 != 0 {
            self.apu.sweep_length_addend ^= 0x7FF;
        }
        if self.apu.shadow_sweep_sample_length as u32 + self.apu.sweep_length_addend as u32 > 0x7FF
            && self.io_registers[IO_NR10 as usize] & 8 == 0
        {
            self.apu.is_active[SQUARE_1] = false;
            // Unsigned in C: a negative offset wraps.
            let offset =
                (self.apu.square_sweep_calculate_countdown as u32 * 2).wrapping_sub(cycles);
            self.update_sample(SQUARE_1, 0, offset);
        }
        self.apu.channel1_completed_addend = self.apu.sweep_length_addend;
    }

    fn trigger_sweep_calculation(&mut self) {
        let nr10 = self.io_registers[IO_NR10 as usize];
        if (nr10 & 0x70) != 0 && self.apu.square_sweep_countdown == 7 {
            if nr10 & 0x07 != 0 {
                self.apu.square_channels[SQUARE_1].sample_length = self
                    .apu
                    .sweep_length_addend
                    .wrapping_add(self.apu.shadow_sweep_sample_length)
                    .wrapping_add((nr10 & 0x8 != 0) as u16);
                self.apu.square_channels[SQUARE_1].sample_length &= 0x7FF;
            }
            if self.apu.channel_1_restart_hold == 0 {
                self.apu.sweep_length_addend = self.apu.square_channels[SQUARE_1].sample_length;
                self.apu.sweep_length_addend >>= nr10 & 7;
            }

            /* Recalculation and overflow check only occurs after a delay */
            self.apu.square_sweep_calculate_countdown = nr10 & 0x7;
            // TODO: this is a hack because DIV write timing is inaccurate. Will probably break on odd mode.
            self.apu.square_sweep_calculate_countdown_reload_timer = 1 + self.apu.lf_div;
            if !self.cgb_double_speed && self.during_div_write {
                self.apu.square_sweep_calculate_countdown_reload_timer = 1;
            }
            self.apu.unshifted_sweep = nr10 & 0x7 == 0;
            self.apu.square_sweep_countdown = ((nr10 >> 4) & 7) ^ 7;
            if self.apu.square_sweep_calculate_countdown == 0 {
                self.apu.square_sweep_instant_calculation_done = true;
            }
        }
    }

    /// `GB_apu_delayed_envelope_tick`.
    pub(crate) fn apu_delayed_envelope_tick(&mut self) {
        self.apu.pending_envelope_tick = false;
        if !self.apu.global_enable {
            return;
        }

        self.apu_run(true);
        self.apu.pcm_mask = [0xFF, 0xFF];

        for i in SQUARE_1..=SQUARE_2 {
            if self.apu.square_channels[i].envelope_clock.clock {
                self.tick_square_envelope(i);
            }
        }

        if self.apu.noise_channel.envelope_clock.clock {
            self.tick_noise_envelope();
        }
    }

    /// `GB_apu_div_event`: the DIV-APU event (512 Hz).
    pub(crate) fn apu_div_event(&mut self) {
        self.apu_run(true);
        self.apu.pcm_mask = [0xFF, 0xFF];

        if !self.apu.global_enable {
            return;
        }
        if self.apu.skip_div_event == SKIP_DIV_EVENT_SKIP {
            self.apu.skip_div_event = SKIP_DIV_EVENT_SKIPPED;
            return;
        }
        if self.apu.skip_div_event == SKIP_DIV_EVENT_SKIPPED {
            self.apu.skip_div_event = SKIP_DIV_EVENT_INACTIVE;
        } else {
            self.apu.div_divider = self.apu.div_divider.wrapping_add(1);
        }

        if (self.apu.div_divider & 7) == 7 {
            for channel in &mut self.apu.square_channels {
                if !channel.envelope_clock.clock {
                    channel.volume_countdown = channel.volume_countdown.wrapping_sub(1);
                    channel.volume_countdown &= 7;
                }
            }
            let channel = &mut self.apu.noise_channel;
            if !channel.envelope_clock.clock {
                channel.volume_countdown = channel.volume_countdown.wrapping_sub(1);
                channel.volume_countdown &= 7;
            }
        }

        if self.cgb_double_speed && (self.model == Model::CgbD || self.model == Model::CgbE) {
            self.apu.pending_envelope_tick = true;
        } else {
            for i in SQUARE_1..=SQUARE_2 {
                if self.apu.square_channels[i].envelope_clock.clock {
                    self.tick_square_envelope(i);
                }
            }

            if self.apu.noise_channel.envelope_clock.clock {
                self.tick_noise_envelope();
            }
        }

        if (self.apu.div_divider & 1) == 1 {
            for i in SQUARE_1..=SQUARE_2 {
                let channel = &mut self.apu.square_channels[i];
                if channel.length_enabled && channel.pulse_length != 0 {
                    channel.pulse_length -= 1;
                    if channel.pulse_length == 0 {
                        self.apu.is_active[i] = false;
                        self.update_sample(i, 0, 0);
                    }
                }
            }

            if self.apu.wave_channel.length_enabled && self.apu.wave_channel.pulse_length != 0 {
                self.apu.wave_channel.pulse_length -= 1;
                if self.apu.wave_channel.pulse_length == 0 {
                    if self.apu.is_active[WAVE] && self.model > Model::CgbE {
                        if self.apu.wave_channel.sample_countdown == 0 {
                            let offset =
                                ((self.apu.wave_channel.current_sample_index + 1) & 0xF) >> 1;
                            self.apu.wave_channel.current_sample_byte =
                                self.io_registers[(IO_WAV_START + offset) as usize];
                        } else if self.apu.wave_channel.sample_countdown == 9 {
                            // TODO: wtf?
                            self.apu.wave_channel.current_sample_byte =
                                self.io_registers[IO_WAV_START as usize];
                        }
                    }
                    self.apu.is_active[WAVE] = false;
                    self.update_sample(WAVE, 0, 0);
                }
            }

            if self.apu.noise_channel.length_enabled && self.apu.noise_channel.pulse_length != 0 {
                self.apu.noise_channel.pulse_length -= 1;
                if self.apu.noise_channel.pulse_length == 0 {
                    self.apu.is_active[NOISE] = false;
                    self.update_sample(NOISE, 0, 0);
                }
            }
        }

        if (self.apu.div_divider & 3) == 3 {
            self.apu.square_sweep_countdown = self.apu.square_sweep_countdown.wrapping_add(1);
            self.apu.square_sweep_countdown &= 7;
            self.trigger_sweep_calculation();
        }
    }

    /// `GB_apu_div_secondary_event`: the DIV-APU bit's rising edge, which reloads
    /// the envelopes.
    pub(crate) fn apu_div_secondary_event(&mut self) {
        self.apu_run(true);
        self.apu.pcm_mask = [0xFF, 0xFF];

        if !self.apu.global_enable {
            return;
        }
        for i in SQUARE_1..=SQUARE_2 {
            let nrx2 = self.io_registers[if i == SQUARE_1 { IO_NR12 } else { IO_NR22 } as usize];
            if self.apu.is_active[i] && self.apu.square_channels[i].volume_countdown == 0 {
                let channel = &mut self.apu.square_channels[i];
                channel.volume_countdown = nrx2 & 7;
                set_envelope_clock(
                    &mut channel.envelope_clock,
                    channel.volume_countdown != 0,
                    nrx2 & 8 != 0,
                    channel.current_volume,
                );
            }
        }

        if self.apu.is_active[NOISE] && self.apu.noise_channel.volume_countdown == 0 {
            let nr42 = self.io_registers[IO_NR42 as usize];
            let channel = &mut self.apu.noise_channel;
            channel.volume_countdown = nr42 & 7;
            set_envelope_clock(
                &mut channel.envelope_clock,
                channel.volume_countdown != 0,
                nr42 & 8 != 0,
                channel.current_volume,
            );
        }
    }

    fn update_lfsr(&mut self, cycles_offset: u32) {
        self.apu.noise_channel.current_lfsr_sample = self.apu.noise_channel.lfsr & 1 != 0;
        if self.apu.is_active[NOISE] {
            self.update_sample(
                NOISE,
                if self.apu.noise_channel.current_lfsr_sample {
                    self.apu.noise_channel.current_volume as i8
                } else {
                    0
                },
                cycles_offset,
            );
        }
    }

    fn lfsr_feedback(&self) -> bool {
        (self.apu.noise_channel.lfsr ^ (self.apu.noise_channel.lfsr >> 1) ^ 1) & 1 != 0
    }

    fn shift_lfsr_with_feedback(&mut self, cycles_offset: u32, new_high_bit: bool) {
        self.apu.lfsr_bit_7_before_step = self.apu.noise_channel.lfsr & 0x80 != 0;
        let high_bit_mask: u16 = if self.apu.noise_channel.narrow { 0x4040 } else { 0x4000 };
        self.apu.noise_channel.lfsr >>= 1;

        if new_high_bit {
            self.apu.noise_channel.lfsr |= high_bit_mask;
        } else {
            /* This code is not redundent, it's relevant when switching LFSR widths */
            self.apu.noise_channel.lfsr &= !high_bit_mask;
        }

        self.update_lfsr(cycles_offset);
        self.apu.lfsr_stepped_in_narrow = self.apu.noise_channel.narrow;
    }

    fn step_lfsr(&mut self, cycles_offset: u32) {
        /* Some NR43 corruptions model partial/subcycle shifts, rather than a normal
        clock edge. Retain their instantaneous-feedback approximation. */
        let feedback = self.lfsr_feedback();
        self.shift_lfsr_with_feedback(cycles_offset, feedback);
    }

    fn clock_lfsr(&mut self, cycles_offset: u32) {
        /* TODO: only measured on one DMG (CPU revision unconfirmed); feedback latching,
        including its reset and NR43 edges, is assumed shared by all pre-CGB models. */
        let feedback =
            if !self.is_cgb() { self.apu.noise_feedback_latch } else { self.lfsr_feedback() };
        self.shift_lfsr_with_feedback(cycles_offset, feedback);
    }

    /// Not in SameBoy: whether the LFSR's clocks in `apu_run` can leave out
    /// `update_lfsr`'s `update_sample`: before the AGB, with `current_volume` 0
    /// and `samples[NOISE]` 0, it is given 0 and returns at once, and nothing in
    /// the counter's steps changes either value.
    fn noise_is_silent(&self) -> bool {
        self.model <= Model::CgbE
            && self.apu.noise_channel.current_volume == 0
            && self.apu.samples[NOISE] == 0
    }

    /// Not in SameBoy: `apu_run`'s loop over the noise counter's steps for
    /// `cycles` cycles, returning the cycles that the loop leaves (fewer than the
    /// counter's countdown), with only the steps where the LFSR acts visited.
    ///
    /// Why the result is the same: the loop runs a step each time its countdown
    /// (the first, then `divisor` each) fits in the cycles left, so their number
    /// and what is left are a division, and step k is `countdown + (k - 1) *
    /// divisor` cycles in. A step adds 1 to the counter (14 bits) and sets
    /// `did_step_counter`, so the steps together add their number. The rest
    /// happens only while the channel is on, and only where the bit at `mask`
    /// changes, which is when the counter before masking reaches a multiple of
    /// `mask` (never for bits 14 and 15, which the counter does not have). Those
    /// steps are visited in order and do what the loop does: a falling bit
    /// latches the feedback on a DMG, and a rising one clears `pcm_mask`'s noise
    /// half on the last cycle while `samples[NOISE]` is 0, and clocks the LFSR.
    /// Nothing the loop reads changes in between: NR43, the channel's being on,
    /// the model and the speed. When `noise_is_silent`, the clock leaves out its
    /// `update_sample`, which would change nothing.
    fn noise_steps_at_edges(&mut self, cycles: u16, divisor: u8) -> u16 {
        let countdown = self.apu.noise_channel.counter_countdown as u32;
        let cycles = cycles as u32;
        if cycles < countdown {
            return cycles as u16;
        }
        let divisor = divisor as u32;
        let steps = 1 + (cycles - countdown) / divisor;
        let cycles_left = (cycles - countdown) % divisor;
        let start = self.apu.noise_channel.counter as u32;
        let mask: u32 = 1 << (self.io_registers[IO_NR43 as usize] >> 4);
        if self.apu.is_active[NOISE] && mask < 0x4000 {
            let dmg = !self.is_cgb();
            let silent = self.noise_is_silent();
            // The first step whose counter is a multiple of mask, then every mask-th.
            let mut step = mask - (start & (mask - 1));
            if silent && !self.apu.noise_channel.narrow && step <= steps {
                let edges = (steps - step) / mask + 1;
                let last = step + (edges - 1) * mask;
                self.noise_edges_silently_wide(start + step, edges, mask);
                if (start + last) & mask != 0
                    && last == steps
                    && cycles_left == 0
                    && !self.cgb_double_speed
                {
                    self.apu.pcm_mask[1] &= 0x0F;
                }
                step = steps + 1;
            }
            while step <= steps {
                if (start + step) & mask != 0 {
                    if step == steps
                        && cycles_left == 0
                        && self.apu.samples[NOISE] == 0
                        && !self.cgb_double_speed
                    {
                        self.apu.pcm_mask[1] &= 0x0F;
                    }
                    if silent {
                        let feedback =
                            if dmg { self.apu.noise_feedback_latch } else { self.lfsr_feedback() };
                        self.shift_lfsr_silently(feedback);
                    } else {
                        self.clock_lfsr(countdown + (step - 1) * divisor);
                    }
                } else if dmg {
                    self.apu.noise_feedback_latch = self.lfsr_feedback();
                }
                step += mask;
            }
        }
        self.apu.noise_channel.counter = ((start + steps) & 0x3FFF) as u16;
        self.apu.noise_channel.did_step_counter = true;
        self.apu.noise_channel.counter_countdown = divisor as u8;
        cycles_left as u16
    }

    /// Not in SameBoy: the LFSR's clocks and the DMG's latches at `edges` edges
    /// of the noise counter's bit `mask`, the first where the counter reaches
    /// `first` (before masking), when `noise_is_silent` and the LFSR is 15 bits
    /// wide, as `noise_steps_at_edges` would make them one at a time.
    ///
    /// Why the result is the same: edges alternate between rising (a clock) and
    /// falling (a DMG's latch of the feedback). On a DMG every clock but a first
    /// one before any falling edge takes the feedback of the LFSR as it is, as
    /// every clock on a CGB does, so all but that one are `wide_lfsr_clocks`.
    /// The latch is left with the feedback at the last falling edge: of the final
    /// LFSR if the last edge falls, else of the one before the last clock. The
    /// fields that a clock only sets are set as the last clock sets them.
    fn noise_edges_silently_wide(&mut self, first: u32, edges: u32, mask: u32) {
        let first_rises = first & mask != 0;
        let mut clocks = if first_rises { edges.div_ceil(2) } else { edges / 2 };
        if clocks == 0 {
            // One falling edge.
            if !self.is_cgb() {
                self.apu.noise_feedback_latch = self.lfsr_feedback();
            }
            return;
        }
        let last_rises = first_rises == (edges % 2 == 1);
        let feedback = |lfsr: u16| (lfsr ^ (lfsr >> 1) ^ 1) & 1 != 0;
        let dmg = !self.is_cgb();
        let mut lfsr = self.apu.noise_channel.lfsr;
        if dmg && first_rises {
            let latch = self.apu.noise_feedback_latch;
            lfsr = (lfsr >> 1) & !0x4000 | if latch { 0x4000 } else { 0 };
            clocks -= 1;
        }
        let mut before_last = self.apu.noise_channel.lfsr;
        if clocks != 0 {
            before_last = wide_lfsr_clocks(lfsr, clocks - 1);
            lfsr = wide_lfsr_clocks(before_last, 1);
        }
        if dmg && (edges > 1 || !first_rises) {
            self.apu.noise_feedback_latch = feedback(if last_rises { before_last } else { lfsr });
        }
        self.apu.noise_channel.lfsr = lfsr;
        self.apu.lfsr_bit_7_before_step = before_last & 0x80 != 0;
        self.apu.noise_channel.current_lfsr_sample = lfsr & 1 != 0;
        self.apu.lfsr_stepped_in_narrow = false;
    }

    /// Not in SameBoy: `shift_lfsr_with_feedback` without `update_lfsr`'s
    /// `update_sample`, for `noise_steps_at_edges` when `noise_is_silent`.
    fn shift_lfsr_silently(&mut self, new_high_bit: bool) {
        self.apu.lfsr_bit_7_before_step = self.apu.noise_channel.lfsr & 0x80 != 0;
        let noise = &mut self.apu.noise_channel;
        let high_bit_mask: u16 = if noise.narrow { 0x4040 } else { 0x4000 };
        noise.lfsr >>= 1;
        if new_high_bit {
            noise.lfsr |= high_bit_mask;
        } else {
            noise.lfsr &= !high_bit_mask;
        }
        noise.current_lfsr_sample = noise.lfsr & 1 != 0;
        self.apu.lfsr_stepped_in_narrow = noise.narrow;
    }

    fn read_wave_sample_bus(&self) -> u8 {
        /* Model the inactive DMG wave bus as pulled high. The held sample changes
        on a sample clock, not immediately on length expiry or retrigger.
        Preserve the existing pending-read behavior if its gate has stopped. */
        if !self.is_cgb()
            && !self.apu.is_active[WAVE]
            && self.apu.wave_channel.enable
            && self.apu.wave_channel.pulsed
        {
            return 0xFF;
        }
        self.io_registers[IO_WAV_START as usize + (self.address_bus & 0xF) as usize]
    }

    /// Runs the cycles that `apu_run(false)` left in `apu.apu_cycles` while the
    /// wave channel plays, where SameBoy runs them at once.
    ///
    /// SameBoy's `GB_apu_run` runs at every step while the wave channel is on and
    /// pulsed. When it is not playing (on a CGB-E or older), each read of a
    /// sample takes the byte at the CPU's address bus, and one that falls on the
    /// end of a run waits for the next run, so the steps matter; that stays.
    /// While it plays, its fetches read wave RAM at their own index, and one run
    /// of a+b cycles does what a run of a and then one of b do, as long as nothing
    /// renders in between and nothing outside the APU changes what it reads:
    /// - Every count (sample countdowns, `lf_div`, the noise counter, the noise
    ///   channel's alignment) moves by the same total, and each tick falls on the
    ///   same cycle whether a run ends before it or not. Flags that a tick sets
    ///   and a write clears (`did_tick`, `did_step_counter`) are set either way.
    /// - The phase of each sample is `sample_fraction` plus
    ///   `sample_fraction_multiply(offset)`, and that is linear in the cycles
    ///   (`quick_fraction_multiply_cache[i]` is `[0] * (i + 1)`, wrapping), so it
    ///   is the same whether the cycles before it were run or are in the offset.
    ///   Each channel has its own `band_limited`, so the order between channels
    ///   does not matter.
    /// - `wave_form_just_read`, `just_reloaded`, `countdown_reloaded` and the bits
    ///   that a run clears in `pcm_mask` say only whether a tick fell on the
    ///   last cycle of the last run. That run ends now in both ways: `pcm_mask`
    ///   is set again at each `advance_cycles`, and everything that reads these
    ///   runs the APU first.
    /// - The other conditions of `apu_run` stay: a render, a run longer than
    ///   `max_cycles_per_sample`, the sweep and channel 1's restart hold, a read
    ///   bugged by a step, and the DMG's delayed start of channel 4 (which splits
    ///   the run and can render at its own time) still run at the same steps as
    ///   SameBoy, with the cycles that waited, so renders fall where they did.
    ///
    /// What can see the APU, or change what it reads, runs it first: reads and
    /// writes of NR10 to the end of wave RAM (`apu_read`, `apu_write`), PCM12
    /// and PCM34, the DIV-APU events (and so writes of DIV), and the envelope
    /// tick. What remains is called here: the end of each frame (`run_frame`),
    /// after which the state and the samples are seen, and STOP on a DMG, where
    /// `apu_run` stops stepping the channels while `stopped` is set. Nothing else
    /// that a run reads changes between steps: NR50, NR51 and the DACs are
    /// written through `apu_write`, the model only at a reset, and
    /// `cgb_double_speed` only decides a bit of `pcm_mask` for a tick on the last
    /// cycle, which is now in both ways.
    ///
    /// Cycles wait only while `enable` and `pulsed` hold (they change only in
    /// `apu_write`, after a run), and SameBoy leaves no cycles waiting then, so
    /// this runs exactly the cycles that it would have run.
    pub(crate) fn apu_catch_up_wave(&mut self) {
        if self.apu.apu_cycles != 0
            && self.model <= Model::CgbE
            && self.apu.wave_channel.enable
            && self.apu.wave_channel.pulsed
        {
            self.apu_run(true);
        }
    }

    /// Whether `apu_run(false)` runs `cycles` now: SameBoy's conditions in
    /// `GB_apu_run`. SameBoy also runs at once while the wave channel plays; here
    /// that waits for `apu_catch_up_wave`.
    #[inline(always)]
    fn apu_has_to_run(&self, cycles: u16, clock_rate: u32) -> bool {
        ((cycles as u32).wrapping_add(self.apu_output.cycles_since_render)
            >= self.apu_output.max_cycles_per_sample)
            || (self.apu_output.sample_cycles >= clock_rate)
            || self.apu_runs_every_call()
    }

    /// Not in SameBoy: the part of `apu_has_to_run` that does not depend on the
    /// time. While it holds, `apu_run(false)` runs at every call (the halted
    /// fast path in `timing.rs` takes no step then).
    #[inline(always)]
    pub(crate) fn apu_runs_every_call(&self) -> bool {
        (self.apu.square_sweep_calculate_countdown != 0
            || self.apu.channel_1_restart_hold != 0
            || self.apu.square_sweep_calculate_countdown_reload_timer != 0)
            || (self.model <= Model::CgbE
                && (self.apu.wave_channel.bugged_read_countdown != 0
                    || (self.apu.wave_channel.enable
                        && self.apu.wave_channel.pulsed
                        && (!self.apu.is_active[WAVE]
                            || self.apu.noise_channel.dmg_delayed_start != 0))))
    }

    /// `GB_apu_run(gb, false)`, with its first test where it is called, so that
    /// a step that leaves the cycles waiting costs no call.
    #[inline(always)]
    pub(crate) fn apu_run_if_needed(&mut self) {
        if self.apu_has_to_run(self.apu.apu_cycles, self.get_clock_rate()) {
            self.apu_run(false);
        }
    }

    /// `GB_apu_run`: runs the APU for the cycles in `apu.apu_cycles`. Unless
    /// `force` is set, it waits until something has to be done.
    #[inline(never)]
    pub(crate) fn apu_run(&mut self, force: bool) {
        let clock_rate = self.get_clock_rate();
        let orig_force = force;
        let mut force = force;
        let mut cycles: u16;

        // restart:
        loop {
            cycles = self.apu.apu_cycles;

            if force || self.apu_has_to_run(cycles, clock_rate) {
                force = true;
            }
            if !force {
                return;
            }

            let mut restart = false;
            /* Force renders to never be more than max_cycles_per_sample apart by spliting runs. */
            while (cycles as u32).wrapping_add(self.apu_output.cycles_since_render)
                > self.apu_output.max_cycles_per_sample
            {
                /* We're already past max_cycles_per_sample. This can happen when changing clock rates, etc.
                Let this sample render normally. */
                if self.apu_output.cycles_since_render > self.apu_output.max_cycles_per_sample {
                    break;
                }

                self.apu.apu_cycles = self
                    .apu_output
                    .max_cycles_per_sample
                    .wrapping_sub(self.apu_output.cycles_since_render)
                    as u16;

                if self.apu.apu_cycles != 0 {
                    // Run for just enough cycles to reach max_cycles_per_sample
                    cycles = cycles.wrapping_sub(self.apu.apu_cycles);
                    self.apu_run(true);
                    // Re-evaluate force if needed
                    if !orig_force {
                        force = false;
                        self.apu.apu_cycles = cycles;
                        restart = true;
                        break;
                    }
                    // Check if we need another batch
                    continue;
                }

                // Render if needed
                if self.apu_output.sample_cycles >= clock_rate {
                    self.apu_output.sample_cycles -= clock_rate;
                    self.render();
                }
                break;
            }
            if !restart {
                break;
            }
        }

        self.apu.apu_cycles = 0;
        if cycles == 0 {
            /* This can happen in pre-CGB stop mode */
            while self.apu_output.sample_cycles >= clock_rate {
                self.apu_output.sample_cycles -= clock_rate;
                self.render();
            }
            return;
        }

        if self.apu.wave_channel.bugged_read_countdown != 0 {
            let mut cycles_left = cycles;
            while cycles_left != 0 {
                cycles_left -= 1;
                self.apu.wave_channel.bugged_read_countdown =
                    self.apu.wave_channel.bugged_read_countdown.wrapping_sub(1);
                if self.apu.wave_channel.bugged_read_countdown == 0 {
                    self.apu.wave_channel.current_sample_byte = self.read_wave_sample_bus();
                    if self.apu.is_active[WAVE] {
                        self.update_wave_sample(0);
                    }
                    break;
                }
            }
        }

        let mut start_ch4 = false;
        if !self.stopped || self.is_cgb() {
            let delayed_start = self.apu.noise_channel.dmg_delayed_start;
            if delayed_start != 0 {
                if delayed_start as u16 == cycles {
                    self.apu.noise_channel.dmg_delayed_start = 0;
                    start_ch4 = true;
                } else if delayed_start as u16 > cycles {
                    self.apu.noise_channel.dmg_delayed_start -= cycles as u8;
                } else {
                    /* Split it into two */
                    cycles -= delayed_start as u16;
                    self.apu.apu_cycles = delayed_start as u16;
                    self.apu_run(true);
                }
            }
            /* To align the square signal to 1MHz */
            self.apu.lf_div ^= (cycles & 1) as u8;
            self.apu.noise_channel.alignment =
                self.apu.noise_channel.alignment.wrapping_add(cycles as u8);

            let mut sweep_cycles: u32 = cycles as u32 / 2;
            if (cycles & 1) != 0 && self.apu.lf_div == 0 {
                sweep_cycles += 1;
            }

            if self.apu.square_sweep_calculate_countdown_reload_timer as u32 > sweep_cycles {
                self.apu.square_sweep_calculate_countdown_reload_timer -= sweep_cycles as u8;
                sweep_cycles = 0;
            } else {
                if self.apu.square_sweep_calculate_countdown_reload_timer != 0
                    && self.apu.square_sweep_calculate_countdown == 0
                    && self.apu.square_sweep_instant_calculation_done
                {
                    self.sweep_calculation_done(cycles as u32);
                }
                self.apu.square_sweep_instant_calculation_done = false;
                sweep_cycles -= self.apu.square_sweep_calculate_countdown_reload_timer as u32;
                self.apu.square_sweep_calculate_countdown_reload_timer = 0;
            }

            if self.apu.square_sweep_calculate_countdown != 0
                && ((self.io_registers[IO_NR10 as usize] & 7) != 0 || self.apu.unshifted_sweep)
            {
                // Calculation is paused if the lower bits are 0
                if self.apu.square_sweep_calculate_countdown as u32 > sweep_cycles {
                    self.apu.square_sweep_calculate_countdown -= sweep_cycles as u8;
                } else {
                    self.apu.square_sweep_calculate_countdown = 0;
                    self.sweep_calculation_done(cycles as u32);
                }
            }

            if self.apu.channel_1_restart_hold != 0 {
                if self.apu.channel_1_restart_hold as u16 > cycles {
                    self.apu.channel_1_restart_hold -= cycles as u8;
                } else {
                    self.apu.channel_1_restart_hold = 0;
                }
            }

            for i in SQUARE_1..=SQUARE_2 {
                /* On pre-CGB models, length/sweep expiry gates output, not the frequency
                clock. GEXU/BUTA keep the duty sequencer running until DAC off.
                TODO: only measured on one DMG (CPU revision unconfirmed);
                assumed shared by all pre-CGB models. */
                if self.apu.is_active[i] || (!self.is_cgb() && self.apu.square_clock_active[i]) {
                    let mut cycles_left: u16 = cycles;
                    let channel = &mut self.apu.square_channels[i];
                    if channel.delay != 0 {
                        if (channel.delay as u16) < cycles_left {
                            channel.delay = 0;
                        } else {
                            channel.delay -= cycles_left as u8;
                        }
                    }
                    while cycles_left > self.apu.square_channels[i].sample_countdown {
                        let channel = &mut self.apu.square_channels[i];
                        cycles_left -= channel.sample_countdown + 1;
                        channel.sample_countdown = (channel.sample_length ^ 0x7FF) * 2 + 1;
                        channel.current_sample_index = channel.current_sample_index.wrapping_add(1);
                        channel.current_sample_index &= 0x7;
                        let duty = self.io_registers
                            [if i == SQUARE_1 { IO_NR11 } else { IO_NR21 } as usize]
                            >> 6;
                        self.apu.square_duty_output[i] =
                            DUTIES[(self.apu.square_channels[i].current_sample_index + duty * 8)
                                as usize]
                                != 0;
                        self.apu.square_channels[i].sample_surpressed = false;
                        if cycles_left == 0 && self.apu.samples[i] == 0 {
                            self.apu.pcm_mask[0] &= if i == SQUARE_1 { 0xF0 } else { 0x0F };
                        }
                        self.apu.square_channels[i].did_tick = true;
                        if self.apu.is_active[i] {
                            self.update_square_sample(i, (cycles - cycles_left) as u32);
                        }

                        let edge_sample_index: u8 = [7, 7, 5, 1][duty as usize];
                        if self.apu.square_channels[i].current_sample_index == edge_sample_index {
                            self.apu_output.edge_triggered[i] = true;
                        }
                    }
                    let channel = &mut self.apu.square_channels[i];
                    channel.just_reloaded = cycles_left == 0;
                    if cycles_left != 0 {
                        channel.sample_countdown -= cycles_left;
                    }
                }
            }

            self.apu.wave_channel.wave_form_just_read = false;
            if self.apu.is_active[WAVE] {
                let mut cycles_left: u16 = cycles;
                while cycles_left > self.apu.wave_channel.sample_countdown {
                    let wave = &mut self.apu.wave_channel;
                    cycles_left -= wave.sample_countdown + 1;
                    wave.sample_countdown = wave.sample_length ^ 0x7FF;
                    wave.current_sample_index = wave.current_sample_index.wrapping_add(1);
                    wave.current_sample_index &= 0x1F;
                    wave.current_sample_byte = self.io_registers
                        [IO_WAV_START as usize + (wave.current_sample_index >> 1) as usize];
                    self.update_wave_sample((cycles - cycles_left) as u32);
                    self.apu.wave_channel.wave_form_just_read = true;
                    if self.apu.wave_channel.current_sample_index == 0 {
                        self.apu_output.edge_triggered[WAVE] = true;
                    }
                }
                if cycles_left != 0 {
                    self.apu.wave_channel.sample_countdown -= cycles_left;
                    self.apu.wave_channel.wave_form_just_read = false;
                }
            } else if self.apu.wave_channel.enable
                && self.apu.wave_channel.pulsed
                && self.model <= Model::CgbE
            {
                let mut cycles_left: u16 = cycles;
                while cycles_left > self.apu.wave_channel.sample_countdown {
                    cycles_left -= self.apu.wave_channel.sample_countdown + 1;
                    self.apu.wave_channel.sample_countdown =
                        self.apu.wave_channel.sample_length ^ 0x7FF;
                    if cycles_left != 0 {
                        self.apu.wave_channel.current_sample_byte = self.read_wave_sample_bus();
                    } else {
                        self.apu.wave_channel.bugged_read_countdown = 1;
                    }
                }
                if cycles_left != 0 {
                    self.apu.wave_channel.sample_countdown -= cycles_left;
                }
                if self.apu.wave_channel.sample_countdown == 0 {
                    self.apu.wave_channel.bugged_read_countdown = 2;
                }
            }

            // TODO: verify these conditions one a DMG somehow
            if self.apu.noise_counter_active || self.apu.noise_background_counter_active {
                let mut cycles_left: u16 = cycles;
                let nr43 = self.io_registers[IO_NR43 as usize];
                let mut divisor: u8 = (nr43 & 0x07) << 2;
                if divisor == 0 {
                    divisor = 2;
                }
                if self.apu.noise_channel.counter_countdown == 0 {
                    self.apu.noise_channel.counter_countdown = divisor;
                }
                if sound_shortcuts() {
                    cycles_left = self.noise_steps_at_edges(cycles, divisor);
                }
                // This while doesn't get an unlikely because the noise channel steps frequently enough
                while cycles_left >= self.apu.noise_channel.counter_countdown as u16 {
                    cycles_left -= self.apu.noise_channel.counter_countdown as u16;
                    self.apu.noise_channel.counter_countdown = divisor;
                    let mask: u16 = 1 << (self.io_registers[IO_NR43 as usize] >> 4);
                    let old_bit = self.apu.noise_channel.counter & mask != 0;
                    self.apu.noise_channel.counter = self.apu.noise_channel.counter.wrapping_add(1);
                    self.apu.noise_channel.counter &= 0x3FFF;
                    self.apu.noise_channel.did_step_counter = true;
                    let new_bit = self.apu.noise_channel.counter & mask != 0;

                    /* DMG's JOTO feedback latch clocks on the falling edge; the
                    shift stages clock on the rising edge. Reset clears both, so
                    a rising edge before the first falling edge shifts in zero. */
                    if !self.is_cgb() && old_bit && !new_bit && self.apu.is_active[NOISE] {
                        self.apu.noise_feedback_latch = self.lfsr_feedback();
                    }

                    /* Step LFSR */
                    if new_bit && !old_bit && self.apu.is_active[NOISE] {
                        if cycles_left == 0
                            && self.apu.samples[NOISE] == 0
                            && !self.cgb_double_speed
                        {
                            self.apu.pcm_mask[1] &= 0x0F;
                        }
                        self.clock_lfsr((cycles - cycles_left) as u32);
                    }
                }
                if cycles_left != 0 {
                    if self.apu.noise_counter_active || self.apu.noise_background_counter_active {
                        self.apu.noise_channel.counter_countdown = self
                            .apu
                            .noise_channel
                            .counter_countdown
                            .wrapping_sub(cycles_left as u8);
                        self.apu.noise_channel.countdown_reloaded = false;
                    }
                } else {
                    self.apu.noise_channel.countdown_reloaded = true;
                    self.apu_output.edge_triggered[NOISE] = true;
                }
            }
        }

        if self.apu_output.sample_rate != 0 {
            self.apu_output.cycles_since_render =
                self.apu_output.cycles_since_render.wrapping_add(cycles as u32);
            self.apu_output.sample_fraction = self
                .apu_output
                .sample_fraction
                .wrapping_add(self.sample_fraction_multiply(cycles as u32));
            debug_assert!(self.apu_output.sample_fraction < (4 << 28));

            if self.apu_output.sample_cycles >= clock_rate {
                self.apu_output.sample_cycles -= clock_rate;
                self.render();
            }
        }
        if start_ch4 {
            self.apu_write(IO_NR44, self.io_registers[IO_NR44 as usize] | 0x80);
        }
    }

    /// `GB_apu_init`: the APU as turning it on leaves it.
    pub(crate) fn apu_init(&mut self) {
        self.apu = Apu::default();
        // Left out: apu_cycles_in_2mhz, which is for SameBoy's 0.16.x save states.
        self.apu.lf_div = 1;
        self.apu.wave_channel.shift = 4;
        /* APU glitch: When turning the APU on while DIV's bit 4 (or 5 in double speed mode) is on,
        the first DIV/APU event is skipped. */
        if self.div_counter & (if self.cgb_double_speed { 0x2000 } else { 0x1000 }) != 0 {
            self.apu.skip_div_event = SKIP_DIV_EVENT_SKIP;
            self.apu.div_divider = 1;
        }
        // -1 in C.
        self.apu.square_channels[SQUARE_1].sample_countdown = 0xFFFF;
        self.apu.square_channels[SQUARE_2].sample_countdown = 0xFFFF;
    }

    /// `GB_apu_read`: a read of NR10 to the end of wave RAM (the low byte of the
    /// address).
    pub(crate) fn apu_read(&mut self, reg: u8) -> u8 {
        let mut reg = reg;
        self.apu_run(true);
        if reg == IO_NR52 {
            let mut value: u8 = 0;
            for active in self.apu.is_active {
                value >>= 1;
                if active {
                    value |= 0x8;
                }
            }
            if self.apu.global_enable {
                value |= 0x80;
            }
            value |= 0x70;
            return value;
        }

        const READ_MASK: [u8; (IO_WAV_END - IO_NR10 + 1) as usize] = [
            /* NRX0  NRX1  NRX2  NRX3  NRX4 */
            0x80, 0x3F, 0x00, 0xFF, 0xBF, // NR1X
            0xFF, 0x3F, 0x00, 0xFF, 0xBF, // NR2X
            0x7F, 0xFF, 0x9F, 0xFF, 0xBF, // NR3X
            0xFF, 0xFF, 0x00, 0x00, 0xBF, // NR4X
            0x00, 0x00, 0x70, 0xFF, 0xFF, // NR5X
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, // Unused
            // Wave RAM
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];

        if (IO_WAV_START..=IO_WAV_END).contains(&reg) && self.apu.is_active[WAVE] {
            if !self.is_cgb() && !self.apu.wave_channel.wave_form_just_read {
                return 0xFF;
            }
            if self.model > Model::CgbE {
                return 0xFF;
            }
            reg = IO_WAV_START + self.apu.wave_channel.current_sample_index / 2;
        }

        self.io_registers[reg as usize] | READ_MASK[(reg - IO_NR10) as usize]
    }

    fn nr10_write_glitch(&mut self, value: u8) {
        // TODO: Check all of these in APU odd mode
        if self.model <= Model::CgbC {
            if self.apu.square_sweep_calculate_countdown_reload_timer == 1 && self.apu.lf_div == 0 {
                if self.cgb_double_speed {
                    /* This is some instance-specific data corruption. It might also be affect by revision.
                    At least for my CGB-0 (haven't tested any other CGB-0s), the '3' case is non-deterministic. */
                    const CORRUPTION: [u8; 8] = [7, 7, 5, 7, 3, 3, 5, 7]; // Two of my CGB-Cs, CGB-A
                    // const CORRUPTION: [u8; 8] = [7, 7, 1, 3, 3, 3, 5, 7]; // My other CGB-C, Coffee Bat's CGB-C
                    // const CORRUPTION: [u8; 8] = [7, 1, 1, 3, 3, 5, 5, 7]; // My CGB-B
                    // const CORRUPTION: [u8; 8] = [7, 7, 1, *, 3, 3, 5, 7]; // My CGB-0

                    // const CORRUPTION: [u8; 8] = [7, 5, 1, 3, 3, 1, 5, 7]; // PinoBatch's CGB-B
                    // const CORRUPTION: [u8; 8] = [7, 5, 1, 3, 3, *, 5, 7]; // GenericHeroGuy CGB-C

                    // TODO: How does this affect actual frequency calculation?

                    self.apu.square_sweep_calculate_countdown =
                        CORRUPTION[(self.apu.square_sweep_calculate_countdown & 7) as usize];
                    /* TODO: the value of 1 needs special handling, but it doesn't occur with the instance I'm emulating here */
                }
            } else if self.apu.square_sweep_calculate_countdown_reload_timer > 1 {
                if self.cgb_double_speed {
                    // TODO: How does this affect actual frequency calculation?
                    self.apu.square_sweep_calculate_countdown = value & 7;
                }
            } else if self.apu.square_sweep_calculate_countdown != 0 {
                // No clue why 1 is a special case here
                let mut should_zombie_step = false;
                if self.io_registers[IO_NR10 as usize] & 7 == 0 {
                    should_zombie_step = (self.apu.lf_div ^ self.cgb_double_speed as u8) != 0;
                } else if self.cgb_double_speed && self.apu.square_sweep_calculate_countdown == 1 {
                    should_zombie_step = true;
                }

                if should_zombie_step {
                    self.apu.square_sweep_calculate_countdown -= 1;
                    if self.apu.square_sweep_calculate_countdown <= 1 {
                        self.apu.square_sweep_calculate_countdown = 0;
                        self.sweep_calculation_done(0);
                    }
                }
            }
        } else {
            if self.apu.square_sweep_calculate_countdown_reload_timer == 2 {
                // Countdown just reloaded, re-reload it
                self.apu.square_sweep_calculate_countdown = value & 0x7;
                if self.apu.square_sweep_calculate_countdown == 0 {
                    self.apu.square_sweep_calculate_countdown_reload_timer = 0;
                } else {
                    // TODO: How does this affect actual frequency calculation?
                }
            }
            if (value & 7) != 0
                && (self.io_registers[IO_NR10 as usize] & 7) == 0
                && self.apu.lf_div == 0
                && self.apu.square_sweep_calculate_countdown > 1
            {
                // TODO: Another odd glitch? Ditto
                self.apu.square_sweep_calculate_countdown -= 1;
                if self.apu.square_sweep_calculate_countdown == 0 {
                    self.sweep_calculation_done(0);
                }
            }
        }
    }

    // SameBoy's branches are kept as they are, some with the same body.
    #[allow(clippy::if_same_then_else)]
    fn prepare_noise_start(&mut self) {
        if !self.is_cgb() {
            self.apu.noise_feedback_latch = false;
        }
        /*
        TODO: When restarting a channel right after starting it, before it has the chance to tick the counter, things
        behave differently. Only certain behaviors of this edge case are emulated.
        */

        /*
        TODO: Restarting a channel in double speed mode under CGB-C and older is not accurate if the divisor is 0 or 1.
              Specifically in the 0 case, the initial LFSR value seems to be deterministic, but dependant on various
              parameters. It is neither 0 or the equaly unexplained 0x0055.
        */
        self.apu.noise_counter_active = self.io_registers[IO_NR42 as usize] & 0xF8 != 0; // Resets on APU off and DAC disable
        let was_started_with_dac_disabled = self.apu.noise_started_with_dac_disabled;
        self.apu.noise_started_with_dac_disabled = !self.apu.noise_counter_active;
        let mut divisor: u8 = self.io_registers[IO_NR43 as usize] & 0x07;
        let was_background_counting = self.apu.noise_background_counter_active;
        self.apu.noise_background_counter_active = true;
        let mut instant_step = false;
        let mut div_1_glitch = false;
        let active = self.apu.is_active[NOISE];
        let double_speed = self.cgb_double_speed;
        let model = self.model;
        let nr43 = self.io_registers[IO_NR43 as usize];

        let noise = &mut self.apu.noise_channel;
        if divisor > 1 && noise.counter_countdown == 1 {
            noise.counter = noise.counter.wrapping_add(1);
            noise.counter &= 0x3FFF;
        } else if divisor > 1
            && noise.counter_countdown == 2
            && active
            && model <= Model::CgbC
            && double_speed
        {
            noise.counter = noise.counter.wrapping_add(1);
            noise.counter &= 0x3FFF;
        } else if noise.counter_countdown == 2 && (noise.alignment & 3) == 0 && active {
            if divisor == 0 {
                divisor = 8;
            } else if divisor == 1 {
                if !noise.did_step_counter {
                    div_1_glitch = true;
                }

                let mask: u16 = 1 << (nr43 >> 4);
                let old_bit = noise.counter & mask != 0;
                noise.counter = noise.counter.wrapping_add(1);
                noise.counter &= 0x3FFF;
                let new_bit = noise.counter & mask != 0;

                if new_bit && !old_bit {
                    instant_step = true;
                }
            }
        }
        noise.counter_countdown = if divisor == 0 { 6 } else { divisor * 4 + 6 };
        if noise.alignment & 1 != 0 {
            if divisor == 0 {
                if model <= Model::CgbC {
                    noise.counter_countdown = noise.counter_countdown.wrapping_add(1);
                } else if was_background_counting {
                    noise.counter_countdown = noise.counter_countdown.wrapping_sub(1);
                } else {
                    noise.counter_countdown = noise.counter_countdown.wrapping_add(1);
                }
            } else if noise.alignment & 2 != 0 {
                if divisor == 1 && !active {
                    noise.counter_countdown = noise.counter_countdown.wrapping_add(1);
                } else {
                    noise.counter_countdown = noise.counter_countdown.wrapping_sub(3);
                }
            } else {
                noise.counter_countdown = noise.counter_countdown.wrapping_sub(1);
                if divisor == 1 && active {
                    noise.counter_countdown = noise.counter_countdown.wrapping_sub(4);
                }
            }
        } else if divisor != 0 {
            if noise.alignment & 2 != 0 {
                if double_speed && model <= Model::CgbC && divisor == 1 {
                    noise.counter_countdown = noise.counter_countdown.wrapping_add(2);
                } else {
                    noise.counter_countdown = noise.counter_countdown.wrapping_sub(2);
                }
            } else if divisor > 1 && (!double_speed || model > Model::CgbC) {
                noise.counter_countdown = noise.counter_countdown.wrapping_sub(4);
            }
            /* TODO: This quirk seems way too specific */
            else if divisor == 1 && active && (nr43 & 0xf0) == 0 {
                noise.counter_countdown = noise.counter_countdown.wrapping_sub(4);
            }
        } else if double_speed && model <= Model::CgbC {
            noise.counter_countdown = noise.counter_countdown.wrapping_add(2);
        }

        /* Background counting glitches */
        /* TODO: Double speed mode not tested */
        if divisor > 1 {
            if !self.apu.noise_counter_active && (noise.alignment & 3) == 0 {
                noise.counter_countdown = noise.counter_countdown.wrapping_add(4);
            }
        } else if was_background_counting && !active && (noise.alignment & 3) == 0 {
            if divisor == 0 {
                if was_started_with_dac_disabled {
                    // TODO: Why is it different?
                    noise.counter_countdown = noise.counter_countdown.wrapping_add(28);
                }
            } else {
                noise.counter_countdown = noise.counter_countdown.wrapping_sub(4);
            }
        }

        /* TODO: This is weird, is the clock going out of sync? */
        if divisor == 0
            && model <= Model::CgbC
            && was_background_counting
            && !active
            && double_speed
        {
            noise.counter_countdown = noise.counter_countdown.wrapping_sub(1);
        }
        if div_1_glitch {
            noise.counter_countdown = noise.counter_countdown.wrapping_sub(4);
        }

        if divisor == 0 && active && (noise.alignment & 3) == 3 {
            /* TODO: I have no clue where this number comes from, but this number is confirmed for this edge case even for
            side LFSR, despite being seemingly arbitrary. */
            noise.lfsr = 0x0055;
        } else {
            noise.lfsr = 0;
        }
        if instant_step {
            self.step_lfsr(0);
        }
    }

    fn nr43_write(&mut self, new: u8) {
        /*
            NR43 writes cause glitch signals to the LFSR. They are often non-deterministic, and
            they're revision and instance specific.  This implementation is trying to emulate a
            simplified and deterministic "variant" of specific instances of revisions I own.

            For more details:
            https://github.com/LIJI32/SameBoy/issues/397#issuecomment-3733625631
        */

        /*
            TODO: Non-determinism aside, this is currently only 100% accurate in CGB-E mode, where
            my specific CGB-E is currently emulated.  My CGB-D, under rare cases, samples a second
            intermediate value,  and this is not  currently emulated.  AGB revisions are extremely
            glitchy, and are hard to research.

            Due to FF-write glitches in pre-CGB-D revisions, all writes (even no-change writes) go
            through 3 intermediate values by definition. Also, the effective counter value used is
            ORed with the next (or previous, timing needs to be verified) value.
        */
        let old_narrow = self.apu.noise_channel.narrow;
        self.apu.noise_channel.narrow = new & 8 != 0;
        let old = self.io_registers[IO_NR43 as usize];
        self.io_registers[IO_NR43 as usize] = new;

        if (old & 0xF0) == (new & 0xF0) {
            return;
        }

        let mut effective_counter: u16 = self.apu.noise_channel.counter;
        if self.model <= Model::CgbC && self.apu.noise_channel.countdown_reloaded {
            effective_counter |= effective_counter.wrapping_sub(1) & 0x3FFF;
        }
        let old_bit = (effective_counter >> (old >> 4)) & 1 != 0;

        let mut glitch_value: u8 = (old & 0x7F) | (new & 0x80);
        let mut glitch_bit = (effective_counter >> (glitch_value >> 4)) & 1 != 0;
        let new_bit = (effective_counter >> (new >> 4)) & 1 != 0;
        let mut force_glitch = false;

        /* The selector follows old -> glitch -> new (including the pre-CGB-D FF
        write). Capture feedback in clock order around the existing mutations.
        Subcycle corruption/extra-step paths below remain approximations. */
        if !self.is_cgb() && old_bit && !glitch_bit {
            self.apu.noise_feedback_latch = self.lfsr_feedback();
        }

        if self.model == Model::CgbD
            && new_bit
            && glitch_bit
            && old_bit
            && ((old ^ new) & 0x70) != 0
        {
            force_glitch = true;
        }

        if self.model > Model::CgbE {
            /* AGB behavior is very glitchy and incosistent. It can have 2 intermediate values for
            NR43, and sometimes even 3, and the pattern isn't very consistent. This is a *very*
            rough approximation of the behavior.

            Due to having so up to 3 intermediate value, glitch behavior is complicated to look
            into, so currently CGB-E behavior is arbitrarily used if a glitch occurs. */

            let glitch_value2: u8;
            if new >= 0x80 && old >= 0x80 {
                glitch_value = (old & 0xCF) | (new & 0x30);
                glitch_value2 = (old & 0x8F) | (new & 0x70);
            } else {
                glitch_value = (old & 0xDF) | (new & 0x20);
                glitch_value2 = (old & 0xCF) | (new & 0x30);
            }
            glitch_bit = (self.apu.noise_channel.counter >> (glitch_value >> 4)) & 1 != 0;
            let glitch_bit2 = (self.apu.noise_channel.counter >> (glitch_value2 >> 4)) & 1 != 0;
            if glitch_bit != glitch_bit2 {
                if new_bit == old_bit {
                    glitch_bit = !new_bit;
                } else if !glitch_bit && old_bit {
                    force_glitch = true;
                }
            }
        }

        /* Step LFSR */

        if (old_bit == new_bit && new_bit != glitch_bit) || force_glitch {
            /* Glitching write.  Has two categories,  both have  non-deterministic
            variants. These are the most common variants of the two categories,
            which are deterministic. */
            if new_bit {
                /* Category 1 */
                if self.model >= Model::CgbE {
                    if new & 0x80 == 0 {
                        self.step_lfsr(0);
                    } else {
                        /* Only happens under this odd condition */
                        let t1: u8 = (old >> 4) & 7;
                        let t2: u8 = (new >> 4) & 7;

                        if (t1 ^ 7) + t2 > 7 || ((t1 ^ 7) & t2) != 0 {
                            /* Copy bit 8 to bit 7 */
                            let lfsr = &mut self.apu.noise_channel.lfsr;
                            *lfsr &= !0x80;
                            *lfsr |= (*lfsr >> 1) & 0x80;

                            /* All specific cases have non-deterministic behaviors involved */
                            if (t1 == 0 || t1 == 4) && t2 == 3 {
                                *lfsr &= (*lfsr >> 1) | 0x545;
                                self.update_lfsr(0);
                            } else if t1 == 2 && t2 == 3 {
                                let mut mask: u16 = 0x555;
                                if (*lfsr & 0xC) == 0xC {
                                    mask |= 8;
                                }
                                if (*lfsr & 0xC00) == 0xC00 {
                                    mask |= 0x800;
                                }

                                *lfsr &= (*lfsr >> 1) | mask;
                                self.update_lfsr(0);
                            }
                            if !self.apu.noise_channel.narrow
                                && old_narrow
                                && self.apu.lfsr_stepped_in_narrow
                            {
                                /* TODO: Behaves weirder in non-deterministic t1 == 0/4 scenarios? */
                                if self.apu.lfsr_bit_7_before_step {
                                    self.apu.noise_channel.lfsr |= 0x40;
                                } else {
                                    self.apu.noise_channel.lfsr &= !0x40;
                                }
                            }
                            self.apu.noise_channel.lfsr |=
                                if self.apu.noise_channel.narrow { 0x4040 } else { 0x4000 };
                            /* TODO: verify */
                            self.apu.lfsr_stepped_in_narrow = self.apu.noise_channel.narrow;
                        }
                    }
                } else if self.model == Model::CgbD {
                    // Octal indexes, as SameBoy's designated initializers have them.
                    const GLITCH_MAP_L2H: [u8; 8 * 8] = [
                        0x00, 0x01, 0x01, 0x21, 0x02, 0x21, 0, 0, // 000
                        0x03, 0x00, 0x21, 0x01, 0x04, 0x04, 0, 0, // 010
                        0x05, 0x01, 0x00, 0x01, 0x04, 0x21, 0, 0, // 020
                        0x03, 0x05, 0x05, 0x00, 0x01, 0x01, 0, 0, // 030
                        0x05, 0x01, 0x01, 0x21, 0x00, 0x01, 0, 0, // 040
                        0x05, 0x05, 0x21, 0x01, 0x05, 0x00, 0, 0, // 050
                        0x05, 0x01, 0x05, 0x01, 0x05, 0x01, 0, 0, // 060
                        0x03, 0x05, 0x05, 0x05, 0x05, 0x05, 0, 0, // 070
                    ];

                    /* The following transitions are a bit non-deterministic (except under forced glitched):
                    1 -> c, 2 -> c, 3 -> c, 3 -> d */

                    const GLITCH_MAP_H2L: [u8; 8 * 8] = [
                        0x00, 0x27, 0x26, 0x37, 0x21, 0x38, 0x01, 0x01, // 000
                        0x01, 0x00, 0x38, 0x21, 0x21, 0x21, 0x01, 0x01, // 010
                        0x01, 0x27, 0x00, 0x28, 0x21, 0x38, 0x01, 0x01, // 020
                        0x01, 0x02, 0x01, 0x00, 0x31, 0x21, 0x01, 0x01, // 030
                        0x06, 0x28, 0x28, 0x38, 0x00, 0x27, 0x01, 0x01, // 040
                        0x01, 0x03, 0x38, 0x21, 0x01, 0x00, 0x01, 0x01, // 050
                        0, 0, 0, 0, 0, 0, 0, 0, // 060
                        0, 0, 0, 0, 0, 0, 0, 0, // 070
                    ];
                    /* The following transitions are a bit non-deterministic (except under forced glitched):
                    8 -> 5, 2 -> 9, a -> 3, c -> 3 */

                    let glitch_map =
                        if old & 0x80 != 0 { &GLITCH_MAP_H2L } else { &GLITCH_MAP_L2H };

                    let mut glitch: u32 =
                        glitch_map[(((old & 0x70) >> 1) | ((new & 0x70) >> 4)) as usize] as u32;
                    if force_glitch {
                        if (new ^ old) & 0x80 == 0 {
                            glitch = if glitch & 0x20 != 0 { 5 } else { 0 };
                        } else if new & 0x80 == 0 {
                            glitch = if glitch & 0x10 != 0 { 5 } else { 0 };
                        } else if (glitch & 0xF) == 1 || (glitch & 0xF) == 4 {
                            glitch = 5;
                        } else {
                            glitch = 0;
                        }
                    } else {
                        glitch &= 0xF;
                    }
                    let old_lfsr: u16 = self.apu.noise_channel.lfsr;
                    let lfsr_mask: u16 =
                        if self.apu.noise_channel.narrow { 0x4040 } else { 0x4000 };
                    // SameBoy's switch falls through from 6 and 4 (into 2 when the
                    // condition holds) to 1 and 8, and on to 5.
                    match glitch {
                        6 | 4 | 2 | 1 | 8 | 5 => {
                            // case 6: Like 2, but conditional
                            // case 4: Like 2, but conditional
                            // case 2: And bit 1 with bit 0 before doing glitch 1
                            let and_bit_1 = match glitch {
                                6 | 4 => {
                                    (self.apu.noise_channel.lfsr
                                        & if glitch == 4 { 0x60 } else { 0x40 })
                                        != 0x40 // Todo check wide mode
                                }
                                2 => true,
                                _ => false,
                            };
                            if and_bit_1 && self.apu.noise_channel.lfsr & 1 == 0 {
                                self.apu.noise_channel.lfsr &= !2;
                            }
                            // case 1: Step and set the LFSR bit
                            // case 8: Step and set the LFSR bit conditionally
                            if glitch != 5 {
                                self.step_lfsr(0);
                            }
                            // case 5: Just set LFSR
                            if (glitch != 8) || (old_lfsr & 3) != 2 {
                                self.apu.noise_channel.lfsr |= lfsr_mask;
                            } else {
                                self.apu.noise_channel.lfsr |= old_lfsr & lfsr_mask;
                            }
                        }

                        7 => {
                            // Step and OR the LFSR bit with its old value
                            self.step_lfsr(0);
                            self.apu.noise_channel.lfsr |= old_lfsr & lfsr_mask;
                        }

                        3 => {
                            // A bit of a mess
                            self.step_lfsr(0);
                            self.apu.noise_channel.lfsr &= old_lfsr;
                            self.apu.noise_channel.lfsr |= old_lfsr & 1;
                            self.apu.noise_channel.lfsr |= lfsr_mask;
                            self.update_lfsr(0);
                        }

                        _ => {}
                    }
                }
            } else {
                /* Category 2 */
                if self.model >= Model::CgbE {
                    // Octal indexes, as SameBoy's designated initializers have them.
                    const GLITCH_MAP: [u8; 8 * 8] = [
                        /* 8  9  A  B  C  D */
                        0, 0, 4, 2, 2, 2, 0, 0, // 0
                        0, 0, 2, 4, 2, 2, 0, 0, // 1
                        1, 2, 0, 1, 5, 3, 0, 0, // 2
                        0, 0, 0, 0, 2, 2, 0, 0, // 3
                        0, 2, 2, 2, 0, 0, 0, 0, // 4
                        6, 0, 2, 2, 0, 0, 0, 0, // 5
                        0, 0, 0, 0, 0, 0, 0, 0, // 6
                        0, 0, 0, 0, 0, 0, 0, 0, // 7
                    ];

                    /* The following transitions are a bit non-deterministic:
                    2 -> 8, 0 -> A, 2 -> C */

                    let glitch: u32 = if new & 0x80 != 0 {
                        GLITCH_MAP[(((old & 0x70) >> 1) | ((new & 0x70) >> 4)) as usize] as u32
                    } else {
                        0
                    };
                    match glitch {
                        1 | 6 => {
                            /* 1: Step, followed by bit 1 &= bit 0 */
                            /* 6: Variant of type 1: LFSR bit - 1 glitched by LFSR bit, LFSR bit - 2, and bit 0 */
                            self.step_lfsr(0);
                            let narrow = self.apu.noise_channel.narrow;
                            let lfsr = &mut self.apu.noise_channel.lfsr;
                            if glitch == 6 {
                                /* TODO: Verify wide mode */
                                if (narrow && ((*lfsr & 0x71) == 0x20)) || (*lfsr & 0x71) == 0x61 {
                                    *lfsr &= !0x20;
                                }
                                if (*lfsr & 0x7001) == 0x2000 || (*lfsr & 0x7001) == 0x6001 {
                                    *lfsr &= !0x2000;
                                }
                            }
                            if (*lfsr & 0x3) == 2 {
                                *lfsr &= !2;
                            }
                        }
                        2 => {
                            /* Step, bitwise AND with previous, except for bit 0 */
                            let prev: u16 = self.apu.noise_channel.lfsr;
                            self.step_lfsr(0);
                            self.apu.noise_channel.lfsr &= prev | 1;
                        }

                        5 | 3 => {
                            if glitch == 5 {
                                /* Non deterministic variant of type 3:
                                The LFSR is unset if bit 0 & 1 are 0b10.
                                Bit 3 is complex and non-deterministic (TODO: wide mode) */
                                let narrow = self.apu.noise_channel.narrow;
                                let lfsr = &mut self.apu.noise_channel.lfsr;
                                if (*lfsr & 0x3) == 2 {
                                    *lfsr &= if narrow { !0x4040 } else { !0x4000 };
                                }

                                if (*lfsr & 0x19) == 8 {
                                    *lfsr &= !8;
                                }
                            }

                            /* 3: No step, bit 0 = bit 1, some other bits have AND glitches with next*/
                            let lfsr = &mut self.apu.noise_channel.lfsr;
                            *lfsr &= !1;
                            *lfsr |= (*lfsr >> 1) & 1;

                            self.update_lfsr(0);
                            /* TODO: verify */
                            self.apu.lfsr_stepped_in_narrow = self.apu.noise_channel.narrow;
                        }

                        4 => {
                            /* Step, bit 1 &= bit 0, LFSR bit -1 &= LFSR bit */
                            let prev: u16 = self.apu.noise_channel.lfsr;
                            self.step_lfsr(0);
                            self.apu.noise_channel.lfsr &= prev
                                | if self.apu.noise_channel.narrow { !0x2022 } else { !0x2002 };
                        }

                        _ => {
                            /* No glitch, plain step*/
                            self.step_lfsr(0);
                        }
                    }
                } else {
                    self.clock_lfsr(0);
                }
            }
        } else if !old_bit && new_bit {
            if self.model <= Model::CgbC {
                let previous_narrow = self.apu.noise_channel.narrow;
                self.apu.noise_channel.narrow = true;
                self.clock_lfsr(0);
                self.apu.noise_channel.narrow = previous_narrow;
                if (new & 0xf0) <= 0x20 && glitch_bit && (effective_counter & 8) == 0 {
                    // No clue why that specific bit is tested
                    // Non-deterministic, not fully tested for revision differences and wide mode
                    // Step twice?
                    self.step_lfsr(0);
                    let narrow = self.apu.noise_channel.narrow;
                    let lfsr = &mut self.apu.noise_channel.lfsr;
                    *lfsr &= !(if narrow { 0x4040 } else { 0x4000 });
                    *lfsr |= (*lfsr & if narrow { 0x2020 } else { 0x2000 }) << 1;
                }
            } else {
                self.step_lfsr(0);
            }
        } else if self.model <= Model::CgbC
            && (new & 0xf0) <= 0x20
            && !glitch_bit
            && !new_bit
            && !old_bit
            && (effective_counter & 8) != 0
        {
            // No clue why that specific bit is tested
            // Step twice?
            self.step_lfsr(0);
        }
        if !self.is_cgb() && glitch_bit && !new_bit {
            self.apu.noise_feedback_latch = self.lfsr_feedback();
        }
    }

    /// `GB_apu_write`: a write to NR10 to the end of wave RAM (the low byte of
    /// the address).
    pub(crate) fn apu_write(&mut self, reg: u8, value: u8) {
        let mut reg = reg;
        let mut value = value;
        self.apu_run(true);
        if !self.apu.global_enable
            && reg != IO_NR52
            && reg < IO_WAV_START
            && (self.is_cgb()
                || (reg != IO_NR11 && reg != IO_NR21 && reg != IO_NR31 && reg != IO_NR41))
        {
            return;
        }

        if (IO_WAV_START..=IO_WAV_END).contains(&reg) && self.apu.is_active[WAVE] {
            if (!self.is_cgb() && !self.apu.wave_channel.wave_form_just_read)
                || self.model > Model::CgbE
            {
                return;
            }
            reg = IO_WAV_START + self.apu.wave_channel.current_sample_index / 2;
        }

        let mut reconnect_dac = false;
        if !self.is_cgb() && (reg == IO_NR12 || reg == IO_NR22 || reg == IO_NR30 || reg == IO_NR42)
        {
            reconnect_dac = true;
            for i in 0..N_CHANNELS {
                reconnect_dac &= !self.apu_is_dac_enabled(i);
            }
        }

        /* Todo: this can and should be rewritten with a function table. */
        match reg {
            /* Globals */
            IO_NR50 | IO_NR51 => {
                self.io_registers[reg as usize] = value;
                /* These registers affect the output of all 4 channels (but not the output of the PCM registers).*/
                /* We call update_samples with the current value so the APU output is updated with the new outputs */
                for i in (0..N_CHANNELS).rev() {
                    /* A disabled DAC retains its sample during discharge. Do not
                    overwrite that value to invalidate the mixer output. */
                    self.update_sample_internal(i, self.apu.samples[i] as i8, 0, true);
                }
            }
            IO_NR52 => {
                // uint8_t in SameBoy: the wave channel's 0x100 is kept as 0.
                let old_pulse_lengths: [u8; 4] = [
                    self.apu.square_channels[0].pulse_length as u8,
                    self.apu.square_channels[1].pulse_length as u8,
                    self.apu.wave_channel.pulse_length as u8,
                    self.apu.noise_channel.pulse_length as u8,
                ];
                if (value & 0x80) != 0 && !self.apu.global_enable {
                    self.apu_init();
                    self.apu.global_enable = true;
                } else if (value & 0x80) == 0 && self.apu.global_enable {
                    for i in (0..N_CHANNELS).rev() {
                        self.update_sample(i, 0, 0);
                    }
                    self.apu = Apu::default();
                    self.io_registers[IO_NR10 as usize..IO_WAV_START as usize].fill(0);
                    self.apu.global_enable = false;
                    // Left out: apu_cycles_in_2mhz.
                }

                if !self.is_cgb() && (value & 0x80) != 0 {
                    self.apu.square_channels[0].pulse_length = old_pulse_lengths[0] as u16;
                    self.apu.square_channels[1].pulse_length = old_pulse_lengths[1] as u16;
                    self.apu.wave_channel.pulse_length = old_pulse_lengths[2] as u16;
                    self.apu.noise_channel.pulse_length = old_pulse_lengths[3] as u16;
                }
            }

            /* Square channels */
            IO_NR10 => {
                if self.apu.square_sweep_calculate_countdown != 0
                    || self.apu.square_sweep_calculate_countdown_reload_timer != 0
                {
                    self.nr10_write_glitch(value);
                }
                let mut old_negate = self.io_registers[IO_NR10 as usize] & 8 != 0;
                self.io_registers[IO_NR10 as usize] = value;
                if self.model <= Model::CgbC {
                    old_negate = true;
                }
                if self.apu.shadow_sweep_sample_length as u32
                    + self.apu.channel1_completed_addend as u32
                    + old_negate as u32
                    > 0x7FF
                    && (value & 8) == 0
                {
                    self.apu.is_active[SQUARE_1] = false;
                    self.update_sample(SQUARE_1, 0, 0);
                }
                self.trigger_sweep_calculation();
            }

            IO_NR11 | IO_NR21 => {
                let index = if reg == IO_NR21 { SQUARE_2 } else { SQUARE_1 };
                self.apu.square_channels[index].pulse_length = 0x40 - (value & 0x3F) as u16;
                if !self.apu.global_enable {
                    value &= 0x3F;
                }
            }

            IO_NR12 | IO_NR22 => {
                let index = if reg == IO_NR22 { SQUARE_2 } else { SQUARE_1 };
                if (value & 0xF8) == 0 {
                    /* This disables the DAC */
                    self.io_registers[reg as usize] = value;
                    self.apu.is_active[index] = false;
                    self.apu.square_clock_active[index] = false;
                    self.update_sample(index, 0, 0);
                } else if self.apu.is_active[index] {
                    let old_value = self.io_registers[reg as usize];
                    let channel = &mut self.apu.square_channels[index];
                    nrx2_glitch(
                        self.model,
                        &mut channel.current_volume,
                        value,
                        old_value,
                        &mut channel.volume_countdown,
                        &mut channel.envelope_clock,
                    );
                    self.update_square_sample(index, 0);
                }
            }

            IO_NR13 | IO_NR23 => {
                let index = if reg == IO_NR23 { SQUARE_2 } else { SQUARE_1 };
                let channel = &mut self.apu.square_channels[index];
                channel.sample_length &= !0xFF;
                channel.sample_length |= value as u16 & 0xFF;
                if channel.just_reloaded {
                    channel.sample_countdown = (channel.sample_length ^ 0x7FF) * 2 + 1;
                }
            }

            IO_NR14 | IO_NR24 => {
                let index = if reg == IO_NR24 { SQUARE_2 } else { SQUARE_1 };
                let nrx2_reg = if index == SQUARE_1 { IO_NR12 } else { IO_NR22 } as usize;
                let model = self.model;
                let was_active = self.apu.is_active[index];
                /* TODO: When the sample length changes right before being updated from ≥$700 to <$700, the countdown
                should change to the old length, but the current sample should not change. Because our write
                timing isn't accurate to the T-cycle, we hack around it by stepping the sample index backwards. */
                if (value & 0x80) == 0
                    && self.apu.is_active[index]
                    && (self.io_registers[reg as usize] & 0x7) == 7
                    && (value & 7) != 7
                {
                    /* On an AGB, as well as on CGB C and earlier (TODO: Tested: 0, B and C), it behaves slightly different on
                    double speed. */
                    let channel = &mut self.apu.square_channels[index];
                    if (model == Model::CgbE
                        || model == Model::CgbD
                        || channel.sample_countdown & 1 != 0)
                        && channel.did_tick
                        && channel.sample_countdown >> 1 == (channel.sample_length ^ 0x7FF)
                    {
                        channel.current_sample_index = channel.current_sample_index.wrapping_sub(1);
                        channel.current_sample_index &= 7;
                        channel.sample_surpressed = false;
                    }
                }

                let lf_div = self.apu.lf_div;
                let cgb_double_speed = self.cgb_double_speed;
                let channel = &mut self.apu.square_channels[index];
                let old_sample_length = channel.sample_length;
                channel.sample_length &= 0xFF;
                channel.sample_length |= ((value & 7) as u16) << 8;
                if channel.just_reloaded {
                    channel.sample_countdown = (channel.sample_length ^ 0x7FF) * 2 + 1;
                }
                if (value & 0x80) != 0 {
                    self.apu.square_clock_active[index] = (self.io_registers[nrx2_reg] & 0xF8) != 0;
                    /* Current sample index remains unchanged when restarting channels 1 or 2. It is only reset by
                    turning the APU off. */
                    let channel = &mut self.apu.square_channels[index];
                    channel.envelope_clock.locked = false;
                    channel.envelope_clock.clock = false;
                    channel.did_tick = false;
                    let mut force_unsurpressed = false;
                    if !self.apu.is_active[index] {
                        if (model == Model::CgbE || model == Model::CgbD)
                            && (value & 4) == 0
                            && (((channel.sample_countdown as i32 - channel.delay as i32) / 2)
                                & 0x400)
                                == 0
                        {
                            channel.current_sample_index =
                                channel.current_sample_index.wrapping_add(1);
                            channel.current_sample_index &= 0x7;
                            force_unsurpressed = true;
                        }
                        channel.delay = (6 + lf_div as i32
                            * if model < Model::CgbD && cgb_double_speed { 1 } else { -1 })
                            as u8;
                        channel.sample_countdown =
                            (channel.sample_length ^ 0x7FF) * 2 + channel.delay as u16;
                    } else {
                        let mut extra_delay: u32 = 0;
                        if model == Model::CgbE || model == Model::CgbD {
                            if !channel.just_reloaded
                                && (value & 4) == 0
                                && (((channel.sample_countdown as i32 - 1 - channel.delay as i32)
                                    / 2)
                                    & 0x400)
                                    == 0
                            {
                                channel.current_sample_index =
                                    channel.current_sample_index.wrapping_add(1);
                                channel.current_sample_index &= 0x7;
                                channel.sample_surpressed = false;
                            }
                            /* Todo: verify with the schematics what's going on in here */
                            else if channel.sample_length == 0x7FF
                                && old_sample_length != 0x7FF
                                && channel.sample_surpressed
                            {
                                extra_delay += 2;
                            }
                        }
                        /* Timing quirk: if already active, sound starts 2 (2MHz) ticks earlier.*/
                        channel.delay = (4 - lf_div as u32 + extra_delay) as u8;
                        channel.sample_countdown =
                            (channel.sample_length ^ 0x7FF) * 2 + channel.delay as u16;
                    }
                    channel.current_volume = self.io_registers[nrx2_reg] >> 4;
                    /* The volume changes caused by NRx4 sound start takes effect instantly (i.e. the effect the previously
                    started sound). The playback itself is not instant which is why we don't update the sample for other
                    cases. */
                    if self.apu.is_active[index] {
                        self.update_square_sample(index, 0);
                    }

                    self.apu.square_channels[index].volume_countdown =
                        self.io_registers[nrx2_reg] & 7;

                    if (self.io_registers[nrx2_reg] & 0xF8) != 0 && !self.apu.is_active[index] {
                        self.apu.is_active[index] = true;
                        self.update_sample(index, 0, 0);
                        self.apu.square_channels[index].sample_surpressed = !force_unsurpressed;
                    }
                    let channel = &mut self.apu.square_channels[index];
                    if channel.pulse_length == 0 {
                        channel.pulse_length = 0x40;
                        channel.length_enabled = false;
                    }

                    if index == SQUARE_1 {
                        let nr10 = self.io_registers[IO_NR10 as usize];
                        self.apu.square_sweep_instant_calculation_done = false;
                        self.apu.shadow_sweep_sample_length = 0;
                        self.apu.channel1_completed_addend = 0;
                        if nr10 & 7 != 0 {
                            /* APU bug: if shift is nonzero, overflow check also occurs on trigger */
                            self.apu.square_sweep_calculate_countdown = nr10 & 0x7;
                            if (lf_div ^ !cgb_double_speed as u8) != 0 && model <= Model::CgbC {
                                self.apu.square_sweep_calculate_countdown_reload_timer = 3;
                            } else {
                                self.apu.square_sweep_calculate_countdown_reload_timer = 2;
                            }
                            self.apu.unshifted_sweep = false;
                            if !was_active {
                                self.apu.square_sweep_calculate_countdown_reload_timer += 1;
                            }
                            self.apu.sweep_length_addend =
                                self.apu.square_channels[SQUARE_1].sample_length;
                            self.apu.sweep_length_addend >>= nr10 & 7;
                        } else {
                            self.apu.sweep_length_addend = 0;
                        }
                        self.apu.channel_1_restart_hold =
                            2 - lf_div + (self.is_cgb() && model != Model::CgbD) as u8 * 2;
                        self.apu.square_sweep_countdown = ((nr10 >> 4) & 7) ^ 7;
                    }
                }

                /* APU glitch - if length is enabled while the DIV-divider's LSB is 1, tick the length once. */
                if ((value & 0x40) != 0 || (self.is_cgb() && model <= Model::CgbB)) // Current value is irrelevant on CGB-B and older
                    && !self.apu.square_channels[index].length_enabled
                    && (self.apu.div_divider & 1) != 0
                    && self.apu.square_channels[index].pulse_length != 0
                {
                    self.apu.square_channels[index].pulse_length -= 1;
                    if self.apu.square_channels[index].pulse_length == 0 {
                        if (value & 0x80) != 0 {
                            self.apu.square_channels[index].pulse_length = 0x3F;
                        } else {
                            self.apu.is_active[index] = false;
                            self.update_sample(index, 0, 0);
                        }
                    }
                }
                self.apu.square_channels[index].length_enabled = (value & 0x40) != 0;
            }

            /* Wave channel */
            IO_NR30 => {
                self.apu.wave_channel.enable = (value & 0x80) != 0;
                if !self.apu.wave_channel.enable {
                    self.apu.wave_channel.pulsed = false;
                    if self.apu.is_active[WAVE] {
                        // Todo: I assume this happens on pre-CGB models; test this with an audible test
                        if self.apu.wave_channel.sample_countdown == 0 && self.model <= Model::CgbE
                        {
                            self.apu.wave_channel.current_sample_byte = self.io_registers
                                [IO_WAV_START as usize + (self.pc() & 0xF) as usize];
                        } else if self.apu.wave_channel.wave_form_just_read
                            && self.model <= Model::CgbC
                        {
                            self.apu.wave_channel.current_sample_byte =
                                self.io_registers[(IO_WAV_START + (IO_NR30 & 0xF)) as usize];
                        }
                    }
                    self.apu.is_active[WAVE] = false;
                    self.update_sample(WAVE, 0, 0);
                }
            }
            IO_NR31 => {
                self.apu.wave_channel.pulse_length = 0x100 - value as u16;
            }
            IO_NR32 => {
                self.apu.wave_channel.shift = [4, 0, 1, 2][((value >> 5) & 3) as usize];
                if self.apu.is_active[WAVE] {
                    self.update_wave_sample(0);
                }
            }
            IO_NR33 => {
                self.apu.wave_channel.sample_length &= !0xFF;
                self.apu.wave_channel.sample_length |= value as u16 & 0xFF;
                if self.apu.wave_channel.bugged_read_countdown == 1 {
                    // Just reloaded countdown
                    /* TODO: not verified with a test ROM yet */
                    self.apu.wave_channel.sample_countdown =
                        self.apu.wave_channel.sample_length ^ 0x7FF;
                }
            }
            IO_NR34 => {
                self.apu.wave_channel.sample_length &= 0xFF;
                self.apu.wave_channel.sample_length |= ((value & 7) as u16) << 8;
                if (value & 0x80) != 0 {
                    self.apu.wave_channel.pulsed = true;
                    /* DMG bug: wave RAM gets corrupted if the channel is retriggerred 1 cycle before the APU
                    reads from it. */
                    if !self.is_cgb()
                        && self.apu.is_active[WAVE]
                        && self.apu.wave_channel.sample_countdown == 0
                    {
                        let offset = (((self.apu.wave_channel.current_sample_index + 1) >> 1) & 0xF)
                            as usize;
                        let wav = IO_WAV_START as usize;

                        /* This glitch varies between models and even specific instances:
                        DMG-B:     Both plain block copy and source-byte corruption have been observed.
                        MGB, SGB2: Most instances behave non-deterministically, a few behave as emulated.

                        The majority variant was measured on DMG and confirmed on MGB.
                        Assume the remaining pre-CGB models share it; individual units may differ.
                        For MGB emulation, I emulate my Game Boy Light, which happens to be deterministic.

                        Additionally, I believe DMGs, including those we behave differently than emulated,
                        are all deterministic. */
                        if offset < 4 && self.model != Model::Mgb {
                            self.io_registers[wav] = self.io_registers[wav + offset];
                        } else {
                            /* Retriggering also changes the first source byte, before copying the block.
                            Physical RAM readbacks cover all eight input combinations and all three
                            nonzero source blocks. Equal-time NOP and delayed DAC-off controls retain
                            this behavior. The operands follow the existing read address/timing model;
                            this does not claim an internal SRAM mechanism or apply to every instance. */
                            let a = self.io_registers[wav];
                            let b = self.io_registers[wav + (offset & !3)];
                            let c = self.io_registers[wav + offset];
                            self.io_registers[wav + (offset & !3)] = (a & b) | (a & c) | (b & c);
                            self.io_registers
                                .copy_within(wav + (offset & !3)..wav + (offset & !3) + 4, wav);
                        }
                    }
                    self.apu.wave_channel.current_sample_index = 0;
                    if self.apu.is_active[WAVE] && self.apu.wave_channel.sample_countdown == 0 {
                        self.apu.wave_channel.current_sample_byte =
                            self.io_registers[IO_WAV_START as usize];
                    }
                    if self.apu.wave_channel.enable {
                        self.apu.is_active[WAVE] = true;
                        self.update_sample(
                            WAVE,
                            ((self.apu.wave_channel.current_sample_byte >> 4)
                                >> self.apu.wave_channel.shift) as i8,
                            0,
                        );
                    }
                    self.apu.wave_channel.sample_countdown =
                        (self.apu.wave_channel.sample_length ^ 0x7FF) + 3;
                    if self.apu.wave_channel.pulse_length == 0 {
                        self.apu.wave_channel.pulse_length = 0x100;
                        self.apu.wave_channel.length_enabled = false;
                    }
                    /* Note that we don't change the sample just yet! This was verified on hardware. */
                }

                /* APU glitch - if length is enabled while the DIV-divider's LSB is 1, tick the length once. */
                if ((value & 0x40) != 0 || (self.is_cgb() && self.model <= Model::CgbB)) // Current value is irrelevant on CGB-B and older
                    && !self.apu.wave_channel.length_enabled
                    && (self.apu.div_divider & 1) != 0
                    && self.apu.wave_channel.pulse_length != 0
                {
                    self.apu.wave_channel.pulse_length -= 1;
                    if self.apu.wave_channel.pulse_length == 0 {
                        if (value & 0x80) != 0 {
                            self.apu.wave_channel.pulse_length = 0xFF;
                        } else {
                            self.apu.is_active[WAVE] = false;
                            self.update_sample(WAVE, 0, 0);
                        }
                    }
                }
                self.apu.wave_channel.length_enabled = (value & 0x40) != 0;
            }

            /* Noise Channel */
            IO_NR41 => {
                self.apu.noise_channel.pulse_length = 0x40 - (value & 0x3F) as u16;
            }

            IO_NR42 => {
                if (value & 0xF8) == 0 {
                    /* This disables the DAC */
                    if self.apu.is_active[NOISE] && self.io_registers[IO_NR43 as usize] & 7 != 0 {
                        if self.apu.noise_channel.counter_countdown <= 2 {
                            // Not masked to 14 bits in SameBoy.
                            self.apu.noise_channel.counter =
                                self.apu.noise_channel.counter.wrapping_add(1);
                        }
                        self.apu.noise_background_counter_active = false;
                    }
                    /* DMG retains its phase but stops counting even after length
                    expiry. Only a trigger, not DAC enable, restarts this gate. */
                    if !self.is_cgb() {
                        self.apu.noise_background_counter_active = false;
                    }

                    self.io_registers[reg as usize] = value;
                    self.apu.is_active[NOISE] = false;
                    self.update_sample(NOISE, 0, 0);
                    self.apu.noise_counter_active = false;
                } else if self.apu.is_active[NOISE] {
                    let old_value = self.io_registers[reg as usize];
                    let channel = &mut self.apu.noise_channel;
                    nrx2_glitch(
                        self.model,
                        &mut channel.current_volume,
                        value,
                        old_value,
                        &mut channel.volume_countdown,
                        &mut channel.envelope_clock,
                    );
                    self.update_sample(
                        NOISE,
                        if self.apu.noise_channel.current_lfsr_sample {
                            self.apu.noise_channel.current_volume as i8
                        } else {
                            0
                        },
                        0,
                    );
                }
            }

            IO_NR43 => {
                if self.apu.noise_channel.countdown_reloaded {
                    let mut divisor: u8 = (value & 0x07) << 2;
                    if divisor == 0 {
                        divisor = 2;
                    }
                    let alignment = (self.apu.noise_channel.alignment & 3) as usize;
                    if self.model > Model::CgbC {
                        self.apu.noise_channel.counter_countdown =
                            divisor + if divisor == 2 { 0 } else { [2, 1, 0, 3][alignment] };
                    } else {
                        self.apu.noise_channel.counter_countdown =
                            divisor + if divisor == 2 { 0 } else { [2, 1, 4, 3][alignment] };
                    }
                }
                if self.model <= Model::CgbC {
                    /* TODO: CGB≤C (and DMG) have various unemulated quirks when you write to NR43 just as the counter reloads */
                    if self.apu.noise_channel.countdown_reloaded {
                        let nr43 = self.io_registers[IO_NR43 as usize];
                        let counter = self.apu.noise_channel.counter;
                        let old_bit = (counter >> (nr43 >> 4)) & 1 != 0;
                        let glitch_bit = (counter >> 7) & 1 != 0;
                        let new_bit = (counter >> (value >> 4)) & 1 != 0;

                        if !old_bit && new_bit && glitch_bit {
                            let previous_counter: u16 = counter.wrapping_sub(1) & 0x3FFF;
                            let old_bit = (previous_counter >> (nr43 >> 4)) & 1 != 0;
                            let glitch_bit = (previous_counter >> 7) & 1 != 0;
                            let new_bit = (previous_counter >> (value >> 4)) & 1 != 0;
                            if old_bit && !new_bit && glitch_bit {
                                self.step_lfsr(0);
                            }
                        }
                    }
                    self.nr43_write(0xff);
                }
                self.nr43_write(value);
            }

            IO_NR44 => {
                if (value & 0x80) != 0 {
                    self.apu.noise_channel.envelope_clock.locked = false;
                    self.apu.noise_channel.envelope_clock.clock = false;
                    if !self.is_cgb() && (self.apu.noise_channel.alignment & 3) != 0 {
                        self.apu.noise_channel.dmg_delayed_start = 6;
                    } else {
                        self.apu.noise_channel.lfsr = 0;
                        self.prepare_noise_start();

                        let nr42 = self.io_registers[IO_NR42 as usize];
                        let noise = &mut self.apu.noise_channel;
                        noise.current_volume = nr42 >> 4;
                        noise.current_lfsr_sample = false;
                        noise.volume_countdown = nr42 & 7;
                        noise.did_step_counter = (noise.alignment & 3) == 2;

                        if nr42 & 0xF8 != 0 {
                            self.apu.is_active[NOISE] = true;
                            self.update_sample(NOISE, 0, 0);
                        }

                        let noise = &mut self.apu.noise_channel;
                        if noise.pulse_length == 0 {
                            noise.pulse_length = 0x40;
                            noise.length_enabled = false;
                        }
                    }
                }

                /* APU glitch - if length is enabled while the DIV-divider's LSB is 1, tick the length once. */
                if (value & 0x40) != 0
                    && !self.apu.noise_channel.length_enabled
                    && (self.apu.div_divider & 1) != 0
                    && self.apu.noise_channel.pulse_length != 0
                {
                    self.apu.noise_channel.pulse_length -= 1;
                    if self.apu.noise_channel.pulse_length == 0 {
                        if (value & 0x80) != 0 {
                            self.apu.noise_channel.pulse_length = 0x3F;
                        } else {
                            self.apu.is_active[NOISE] = false;
                            self.update_sample(NOISE, 0, 0);
                        }
                    }
                }
                self.apu.noise_channel.length_enabled = (value & 0x40) != 0;
            }
            _ => {}
        }
        self.io_registers[reg as usize] = value;
        if reconnect_dac {
            /* Reconnect the full DAC level to the held coupling capacitor. Starting
            an attack ramp against its old charge creates a false negative pulse.
            TODO: only measured on one DMG (CPU revision unconfirmed);
            assumed shared by all pre-CGB models. */
            for i in 0..N_CHANNELS {
                if self.apu_is_dac_enabled(i) {
                    self.apu_output.dac_discharge[i] = 1.0;
                }
            }
        }
    }

    /// `GB_set_sample_rate`: makes `sample_rate` samples a second, or none if it
    /// is 0.
    pub(crate) fn set_sample_rate(&mut self, sample_rate: u32) {
        // Left out: GB_ASSERT_NOT_RUNNING_OTHER_THREAD.
        self.apu_output.sample_rate = sample_rate;
        if sample_rate != 0 {
            let clock_rate = self.get_clock_rate() as f64;
            self.apu_output.highpass_rate = libm::pow(0.999958, clock_rate / sample_rate as f64);
            self.apu_output.max_cycles_per_sample =
                libm::ceil(clock_rate / 2.0 / sample_rate as f64) as u32;
            self.apu_output.quick_fraction_multiply_cache[0] =
                libm::round(sample_rate as f64 * 2.0 / clock_rate * (1u32 << 28) as f64) as u32;
            for i in 1..QUICK_MULTIPLY_COUNT {
                self.apu_output.quick_fraction_multiply_cache[i] =
                    self.apu_output.quick_fraction_multiply_cache[0].wrapping_mul(i as u32 + 1);
            }
        } else {
            self.apu_output.max_cycles_per_sample = 0x400;
        }
    }

    /// `GB_set_sample_rate_by_clocks`: one sample every `cycles_per_sample`
    /// cycles, in 8 MHz units.
    pub(crate) fn set_sample_rate_by_clocks(&mut self, cycles_per_sample: f64) {
        // Left out: GB_ASSERT_NOT_RUNNING_OTHER_THREAD.
        if cycles_per_sample == 0.0 {
            self.set_sample_rate(0);
            return;
        }
        let clock_rate = self.get_clock_rate() as f64;
        self.apu_output.sample_rate = (clock_rate / cycles_per_sample * 2.0) as u32;
        self.apu_output.highpass_rate = libm::pow(0.999958, cycles_per_sample);
        self.apu_output.max_cycles_per_sample = libm::ceil(cycles_per_sample / 4.0) as u32;

        self.apu_output.quick_fraction_multiply_cache[0] = libm::round(
            self.apu_output.sample_rate as f64 * 2.0 / clock_rate * (1u32 << 28) as f64,
        ) as u32;
        for i in 1..QUICK_MULTIPLY_COUNT {
            self.apu_output.quick_fraction_multiply_cache[i] =
                self.apu_output.quick_fraction_multiply_cache[0].wrapping_mul(i as u32 + 1);
        }
    }

    /// `GB_get_sample_rate`.
    pub(crate) fn get_sample_rate(&self) -> u32 {
        self.apu_output.sample_rate
    }

    /// `GB_set_highpass_filter_mode`.
    pub(crate) fn set_highpass_filter_mode(&mut self, mode: HighpassMode) {
        self.apu_output.highpass_mode = mode;
    }

    /// `GB_set_interference_volume`.
    pub(crate) fn set_interference_volume(&mut self, volume: f64) {
        self.apu_output.interference_volume = volume;
    }

    /// `GB_set_channel_muted`.
    pub(crate) fn set_channel_muted(&mut self, channel: Channel, muted: bool) {
        debug_assert!(channel < N_CHANNELS);
        self.apu_output.channel_muted[channel] = muted;
    }

    /// `GB_is_channel_muted`.
    pub(crate) fn is_channel_muted(&self, channel: Channel) -> bool {
        self.apu_output.channel_muted[channel]
    }

    /// `GB_get_channel_volume`. Note: this intentionally does not check to see if
    /// the channel is muted.
    pub(crate) fn get_channel_volume(&self, channel: Channel) -> u8 {
        match channel {
            SQUARE_1 | SQUARE_2 => self.apu.square_channels[channel].current_volume,
            WAVE => [0xF, 8, 4, 0, 0][self.apu.wave_channel.shift as usize],
            NOISE => self.apu.noise_channel.current_volume,
            _ => 0,
        }
    }

    /// `GB_get_channel_amplitude`.
    pub(crate) fn get_channel_amplitude(&self, channel: Channel) -> u8 {
        if self.apu.is_active[channel] { self.apu.samples[channel] } else { 0 }
    }

    /// `GB_get_channel_period`.
    pub(crate) fn get_channel_period(&self, channel: Channel) -> u16 {
        match channel {
            SQUARE_1 | SQUARE_2 => self.apu.square_channels[channel].sample_length,
            WAVE => self.apu.wave_channel.sample_length,
            NOISE => {
                let nr43 = self.io_registers[IO_NR43 as usize];
                (((nr43 & 7) as u32) << (nr43 >> 4)) as u16
            }
            _ => 0,
        }
    }

    /// `GB_get_apu_wave_table`: the 32 samples of wave RAM, one per byte.
    pub(crate) fn get_apu_wave_table(&self, wave_table: &mut [u8; 0x20]) {
        for i in IO_WAV_START..=IO_WAV_END {
            let n = (i - IO_WAV_START) as usize;
            wave_table[2 * n] = self.io_registers[i as usize] >> 4;
            wave_table[2 * n + 1] = self.io_registers[i as usize] & 0xF;
        }
    }

    /// `GB_get_channel_edge_triggered`: whether the channel's waveform started
    /// again since the last call.
    pub(crate) fn get_channel_edge_triggered(&mut self, channel: Channel) -> bool {
        let edge_triggered = self.apu_output.edge_triggered[channel];
        self.apu_output.edge_triggered[channel] = false;
        edge_triggered
    }
}

/// Band limited synthesis loosely based on: http://www.slack.net/~ant/bl-synth/
fn band_limited_init() -> Box<BandLimitedSteps> {
    const MASTER_SIZE: usize = BAND_LIMITED_WIDTH * BAND_LIMITED_PHASES;
    let mut master = vec![0.0f64; MASTER_SIZE];
    let mut steps: Box<BandLimitedSteps> = Box::new([[0; BAND_LIMITED_WIDTH]; BAND_LIMITED_PHASES]);

    let lowpass: f64 = 15.0 / 16.0; // 1.0 means using Nyquist as the exact cutoff
    let to_angle: f64 = core::f64::consts::PI / BAND_LIMITED_PHASES as f64 * lowpass;
    let mut sum: f64 = 0.0;
    for (i, m) in master.iter_mut().enumerate() {
        // Exact Blackman window
        let a0: f64 = 7938.0 / 18608.0;
        let a1: f64 = 9240.0 / 18608.0;
        let a2: f64 = 1430.0 / 18608.0;
        let window_angle: f64 = (2.0 * core::f64::consts::PI * i as f64) / (MASTER_SIZE as f64);
        let window: f64 = a0 - a1 * libm::cos(window_angle) + a2 * libm::cos(2.0 * window_angle);

        let angle: f64 = (i as i32 - MASTER_SIZE as i32 / 2) as f64 * to_angle;
        *m = (if angle == 0.0 { 1.0 } else { libm::sin(angle) / angle }) * window;
        sum += *m;
    }

    for m in master.iter_mut() {
        *m /= sum;
    }

    for (phase, row) in steps.iter_mut().enumerate() {
        let mut error: i32 = BAND_LIMITED_ONE;
        for (i, step) in row.iter_mut().enumerate() {
            let mut sum: f64 = 0.0;
            for j in 0..BAND_LIMITED_PHASES {
                let index = (i * BAND_LIMITED_PHASES + j) as i32 - phase as i32;
                if index >= 0 {
                    sum += master[index as usize];
                }
            }
            let cur = (sum * BAND_LIMITED_ONE as f64) as i32;
            error -= cur;
            *step = cur;
        }

        // Make sure the deltas sum to 1.0
        row[BAND_LIMITED_WIDTH / 2] += error;
    }
    steps
}

fn band_limited_update(band_limited: &mut BandLimited, input: &Sample, phase: u32) {
    if *input == band_limited.input {
        return;
    }
    let delay = phase / BAND_LIMITED_PHASES as u32;
    let phase = (phase & (BAND_LIMITED_PHASES as u32 - 1)) as usize;

    let delta = StereoI32 {
        left: input.left as i32 - band_limited.input.left as i32,
        right: input.right as i32 - band_limited.input.right as i32,
    };
    band_limited.input = *input;

    let steps = &BAND_LIMITED_STEPS[phase];
    let len = band_limited.buffer.len();
    let start = ((band_limited.pos as u32).wrapping_add(delay) as usize) & (len - 1);
    let dl = delta.left;
    let dr = delta.right;
    let first = (len - start).min(steps.len());
    for (slot, &step) in band_limited.buffer[start..start + first].iter_mut().zip(&steps[..first]) {
        slot.left += dl * step;
        slot.right += dr * step;
    }
    if first < steps.len() {
        let rest = steps.len() - first;
        for (slot, &step) in band_limited.buffer[..rest].iter_mut().zip(&steps[first..]) {
            slot.left += dl * step;
            slot.right += dr * step;
        }
    }
}

fn band_limited_update_unfiltered(band_limited: &mut BandLimited, input: &Sample, delay: u32) {
    if *input == band_limited.input {
        return;
    }

    let delta = StereoI32 {
        left: input.left as i32 - band_limited.input.left as i32,
        right: input.right as i32 - band_limited.input.right as i32,
    };
    band_limited.input = *input;

    let len = band_limited.buffer.len() as u32;
    let offset = ((band_limited.pos as u32).wrapping_add(delay) & (len - 1)) as usize;
    band_limited.buffer[offset].left += delta.left * BAND_LIMITED_ONE;
    band_limited.buffer[offset].right += delta.right * BAND_LIMITED_ONE;
}

#[inline(always)]
fn band_limited_read(band_limited: &mut BandLimited, output: &mut Sample, multiplier: u32) {
    let len_mask = band_limited.buffer.len() - 1;
    let pos = band_limited.pos as usize & len_mask;
    band_limited.output.left += band_limited.buffer[pos].left;
    band_limited.output.right += band_limited.buffer[pos].right;

    band_limited.buffer[pos] = StereoI32 { left: 0, right: 0 };
    band_limited.pos = ((pos + 1) & len_mask) as u8;

    // In C the int32_t is converted to the uint32_t multiplier's type, so this
    // is an unsigned product and division; the low 16 bits are kept.
    output.left = ((band_limited.output.left as u32).wrapping_mul(multiplier)
        / BAND_LIMITED_ONE as u32) as i16;
    output.right = ((band_limited.output.right as u32).wrapping_mul(multiplier)
        / BAND_LIMITED_ONE as u32) as i16;

    /* This hueristic will mute the channel if it's only playing an amplitude of 1 or 2 units, usually
    caused by rounding errors when the channel is playing a single frequency above Nyquist. */

    let diff = (output.left as i32 - band_limited.last_output.left as i32).unsigned_abs();
    if diff > 4 {
        band_limited.silence_detection = 0;
        band_limited.last_output = *output;
        return;
    }

    let diff = (output.right as i32 - band_limited.last_output.right as i32).unsigned_abs();
    if diff > 4 {
        band_limited.silence_detection = 0;
        band_limited.last_output = *output;
        return;
    }

    if band_limited.silence_detection == 4000 {
        *output = band_limited.last_output;
    } else {
        band_limited.silence_detection += 1;
    }
}

/// Not in SameBoy: `clocks` clocks of a 15-bit-wide LFSR that each take the
/// feedback of the LFSR as it is (`lfsr_feedback`), 14 at a time. In n <= 14
/// clocks, clock j (from 0) reads bits 0 and 1 after j shifts, which are bits j
/// and j + 1 as they were, as no new bit has come down that far; its new bit
/// goes in at bit 14 and moves down to bit 15 - n + j. Bit 15 is gone after the
/// first clock.
fn wide_lfsr_clocks(mut lfsr: u16, mut clocks: u32) -> u16 {
    while clocks != 0 {
        let n = clocks.min(14);
        let new_bits = !(lfsr ^ (lfsr >> 1)) & ((1 << n) - 1);
        lfsr = ((lfsr & 0x7FFF) >> n) | (new_bits << (15 - n));
        clocks -= n;
    }
    lfsr
}

fn smooth(x: f64) -> f64 {
    3.0 * x * x - 2.0 * x * x * x
}

/// SameBoy's interference noise calls the C library's `rand()`, which depends on
/// the platform and is seeded outside the console. This is the C standard's
/// example `rand` (`RAND_MAX` 32767) on a seed kept in [`ApuOutput::rand_seed`],
/// so the noise is the same on every machine.
fn rand(seed: &mut u32) -> i32 {
    *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
    ((*seed / 65536) % 32768) as i32
}

fn set_envelope_clock(clock: &mut EnvelopeClock, value: bool, direction: bool, volume: u8) {
    if clock.clock == value {
        return;
    }
    if value {
        clock.clock = true;
        clock.should_lock = (volume == 0xF && direction) || (volume == 0x0 && !direction);
    } else {
        clock.clock = false;
        clock.locked |= clock.should_lock;
    }
}

fn _nrx2_glitch(
    volume: &mut u8,
    value: u8,
    old_value: u8,
    countdown: &mut u8,
    lock: &mut EnvelopeClock,
) {
    if lock.clock {
        *countdown = value & 7;
    }
    let mut should_tick = (value & 7) != 0 && (old_value & 7) == 0 && !lock.locked;
    let should_invert = ((value & 8) ^ (old_value & 8)) != 0;

    if (value & 0xF) == 8 && (old_value & 0xF) == 8 && !lock.locked {
        should_tick = true;
    }

    if should_invert {
        // The weird and over-the-top way clocks for this counter are connected cause
        // some weird ways for it to invert
        if value & 8 != 0 {
            if (old_value & 7) == 0 && !lock.locked {
                *volume ^= 0xF;
            } else {
                *volume = 0xEu8.wrapping_sub(*volume);
                *volume &= 0xF;
            }
            should_tick = false; // Somehow prevents ticking?
        } else {
            *volume = 0x10u8.wrapping_sub(*volume);
            *volume &= 0xF;
        }
    }
    if should_tick {
        if value & 8 != 0 {
            *volume = volume.wrapping_add(1);
        } else {
            *volume = volume.wrapping_sub(1);
        }
        *volume &= 0xF;
    } else if (value & 7) == 0 && lock.clock {
        set_envelope_clock(lock, false, false, 0);
    }
}

/// `nrx2_glitch`, with `gb` replaced by `gb->model`, the only field it reads, so
/// that callers can pass `&mut` fields of `gb`.
fn nrx2_glitch(
    model: Model,
    volume: &mut u8,
    value: u8,
    old_value: u8,
    countdown: &mut u8,
    lock: &mut EnvelopeClock,
) {
    /* Note: on pre-CGB models *some* of these are non-deterministic. Specifically,
    $x0 writes seem to be  non-deterministic while  $x8 always work as expected.
    TODO: Might be useful  to find which cases are  non-deterministic, and allow
    the debugger to issue  warnings when they're used.  I suspect writes to/from
    $xF are guaranteed to be deterministic. */
    if model <= Model::CgbC {
        _nrx2_glitch(volume, 0xFF, old_value, countdown, lock);
        _nrx2_glitch(volume, value, 0xFF, countdown, lock);
    } else {
        _nrx2_glitch(volume, value, old_value, countdown, lock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A console with its clock set, as `GB_init` leaves it, making `sample_rate`
    /// samples a second.
    fn console(model: Model, sample_rate: u32) -> Gb {
        let mut gb = Gb::zeroed();
        gb.model = model;
        gb.clock_multiplier = 1.0;
        gb.unmultiplied_clock_rate = CPU_FREQUENCY;
        gb.clock_rate = CPU_FREQUENCY;
        gb.apu_output.max_cycles_per_sample = 0x400;
        gb.set_sample_rate(sample_rate);
        gb
    }

    /// What timing.c's `timers_run` and `GB_set_internal_div_counter` do for the
    /// APU every 4 clocks at single speed, followed by `GB_advance_cycles`'s
    /// `GB_apu_run(gb, false)`.
    fn run(gb: &mut Gb, clocks: u32) {
        for _ in 0..clocks / 4 {
            let old = gb.div_counter;
            let new = old.wrapping_add(4);
            if old & !new & 0x1000 != 0 {
                gb.apu_div_event();
            } else if !old & new & 0x1000 != 0 {
                gb.apu_div_secondary_event();
            }
            gb.div_counter = new;
            gb.apu.apu_cycles += 2;
            gb.apu_output.sample_cycles += (gb.apu_output.sample_rate << 1) << 1;
            if gb.apu.pending_envelope_tick {
                gb.apu_delayed_envelope_tick();
            }
            gb.apu_run(false);
        }
    }

    /// Turns the sound on and plays a square wave on channel 1, at full volume
    /// on both sides.
    fn play_square(gb: &mut Gb) {
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR50, 0x77);
        gb.apu_write(IO_NR51, 0xFF);
        gb.apu_write(IO_NR11, 0x80);
        gb.apu_write(IO_NR12, 0xF0);
        gb.apu_write(IO_NR13, 0x00);
        gb.apu_write(IO_NR14, 0x87);
    }

    #[test]
    fn band_limited_steps_add_up_to_one_in_every_phase() {
        for row in BAND_LIMITED_STEPS.iter() {
            assert_eq!(row.iter().sum::<i32>(), BAND_LIMITED_ONE);
        }
    }

    #[test]
    fn band_limited_steps_are_the_table_that_sameboys_formula_makes_with_a_c_math_library() {
        // FNV-1a over every step's four little-endian bytes. The value is what
        // SameBoy's band_limited_init gives when compiled with GCC and glibc's
        // libm on x86-64.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for row in BAND_LIMITED_STEPS.iter() {
            for step in row {
                for byte in step.to_le_bytes() {
                    hash ^= byte as u64;
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        assert_eq!(hash, 0x4902_9468_e6f5_0e8e);
        assert_eq!(BAND_LIMITED_STEPS[0][32], 38583);
        assert_eq!(BAND_LIMITED_STEPS[128][31], 7525);
    }

    #[test]
    fn a_negative_level_is_read_rounded_down_as_sameboys_unsigned_product_does() {
        let mut band_limited = BandLimited::default();
        band_limited.buffer[0].left = -0x10001;
        band_limited.buffer[0].right = 0x10001;
        let mut output = Sample::default();
        band_limited_read(&mut band_limited, &mut output, 1);
        assert_eq!(output, Sample { left: -2, right: 1 });
        assert_eq!(band_limited.pos, 1);
    }

    #[test]
    fn nr52_reads_0x70_when_the_sound_is_off() {
        let mut gb = console(Model::DmgB, 0);
        assert_eq!(gb.apu_read(IO_NR52), 0x70);
    }

    #[test]
    fn a_triggered_square_channel_shows_in_nr52_until_its_length_runs_out() {
        let mut gb = console(Model::CgbE, 0);
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR11, 0x3E); // A length of 2.
        gb.apu_write(IO_NR12, 0xF0);
        gb.apu_write(IO_NR14, 0xC0);
        assert_eq!(gb.apu_read(IO_NR52), 0xF1);
        // The length is clocked at 256 Hz, every other DIV-APU event.
        run(&mut gb, CPU_FREQUENCY / 256 * 3);
        assert_eq!(gb.apu_read(IO_NR52), 0xF0);
    }

    #[test]
    fn turning_the_sound_off_clears_its_registers_but_not_wave_ram() {
        let mut gb = console(Model::CgbE, 0);
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR50, 0x77);
        gb.apu_write(IO_WAV_START, 0x5A);
        gb.apu_write(IO_NR52, 0x00);
        assert_eq!(gb.io_registers[IO_NR50 as usize], 0);
        assert_eq!(gb.io_registers[IO_WAV_START as usize], 0x5A);
        assert!(!gb.apu.global_enable);
    }

    #[test]
    fn a_dmg_takes_length_writes_while_the_sound_is_off_and_a_cgb_does_not() {
        let mut dmg = console(Model::DmgB, 0);
        dmg.apu_write(IO_NR11, 0xC1);
        assert_eq!(dmg.apu.square_channels[SQUARE_1].pulse_length, 0x3F);
        assert_eq!(dmg.io_registers[IO_NR11 as usize], 0x01);

        let mut cgb = console(Model::CgbE, 0);
        cgb.apu_write(IO_NR11, 0xC1);
        assert_eq!(cgb.apu.square_channels[SQUARE_1].pulse_length, 0);
    }

    #[test]
    fn a_dmg_reads_wave_ram_as_0xff_while_the_wave_channel_plays_between_its_reads() {
        let mut gb = console(Model::DmgB, 0);
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR30, 0x80);
        gb.apu_write(IO_NR34, 0x80);
        assert!(gb.apu.is_active[WAVE]);
        assert!(!gb.apu.wave_channel.wave_form_just_read);
        assert_eq!(gb.apu_read(IO_WAV_START), 0xFF);
    }

    #[test]
    fn retriggering_a_dmg_wave_channel_just_before_it_reads_copies_the_byte_it_reads() {
        let mut gb = console(Model::DmgB, 0);
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR30, 0x80);
        for i in 0..16 {
            gb.io_registers[(IO_WAV_START + i) as usize] = i * 0x11;
        }
        gb.apu.is_active[WAVE] = true;
        gb.apu.wave_channel.sample_countdown = 0;
        gb.apu.wave_channel.current_sample_index = 1; // Byte 1 is read next.
        gb.apu_write(IO_NR34, 0x80);
        assert_eq!(gb.io_registers[IO_WAV_START as usize], 0x11);
        assert_eq!(gb.io_registers[IO_WAV_START as usize + 1], 0x11);
    }

    #[test]
    fn retriggering_a_dmg_wave_channel_past_byte_3_copies_a_block_with_its_first_byte_changed() {
        let mut gb = console(Model::DmgB, 0);
        gb.apu_write(IO_NR52, 0x80);
        gb.apu_write(IO_NR30, 0x80);
        let wave: [u8; 16] = [
            0xF0, 0x01, 0x02, 0x03, 0x3C, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D,
            0x0E, 0x0F,
        ];
        gb.io_registers[IO_WAV_START as usize..=IO_WAV_END as usize].copy_from_slice(&wave);
        gb.apu.is_active[WAVE] = true;
        gb.apu.wave_channel.sample_countdown = 0;
        gb.apu.wave_channel.current_sample_index = 9; // Byte 5 is read next.
        gb.apu_write(IO_NR34, 0x80);
        // Byte 4 becomes the majority of bytes 0, 4 and 5, then bytes 4-7 are
        // copied to 0-3.
        let (a, b, c) = (wave[0], wave[4], wave[5]);
        let majority = (a & b) | (a & c) | (b & c);
        assert_eq!(majority, 0x34);
        assert_eq!(
            gb.io_registers[IO_WAV_START as usize..IO_WAV_START as usize + 8],
            [majority, 0x05, 0x06, 0x07, majority, 0x05, 0x06, 0x07]
        );
    }

    #[test]
    fn zombie_mode_on_a_cgb_e_ticks_the_volume_when_8_is_written_over_8() {
        let mut volume = 5;
        let mut countdown = 0;
        let mut lock = EnvelopeClock::default();
        nrx2_glitch(Model::CgbE, &mut volume, 0x08, 0x08, &mut countdown, &mut lock);
        assert_eq!(volume, 6);
    }

    #[test]
    fn zombie_mode_on_a_cgb_c_and_older_goes_through_0xff_first() {
        let mut lock = EnvelopeClock::default();
        let (mut volume, mut countdown) = (5, 0);
        nrx2_glitch(Model::CgbE, &mut volume, 0x10, 0x18, &mut countdown, &mut lock);
        assert_eq!(volume, 11);
        let (mut volume, mut countdown) = (5, 0);
        nrx2_glitch(Model::CgbC, &mut volume, 0x10, 0x18, &mut countdown, &mut lock);
        assert_eq!(volume, 10);
        let (mut volume, mut countdown) = (5, 0);
        nrx2_glitch(Model::DmgB, &mut volume, 0x10, 0x18, &mut countdown, &mut lock);
        assert_eq!(volume, 10);
    }

    #[test]
    fn an_envelope_that_reaches_its_end_locks() {
        let mut clock = EnvelopeClock::default();
        set_envelope_clock(&mut clock, true, true, 0xF);
        assert!(clock.clock && clock.should_lock && !clock.locked);
        set_envelope_clock(&mut clock, false, false, 0);
        assert!(!clock.clock && clock.locked);
    }

    #[test]
    fn a_square_wave_makes_as_many_samples_as_the_rate_asks_for() {
        for model in [Model::DmgB, Model::CgbE, Model::AgbA] {
            let mut gb = console(model, 48000);
            play_square(&mut gb);
            run(&mut gb, CPU_FREQUENCY / 10);
            let samples = &gb.apu_output.samples;
            assert!((4799..=4801).contains(&samples.len()), "{model:?}: {}", samples.len());
            let lowest = samples.iter().map(|s| s[0]).min().unwrap();
            let highest = samples.iter().map(|s| s[0]).max().unwrap();
            assert!(highest - lowest > 100, "{model:?}: {lowest} to {highest}");
            assert!(samples.iter().all(|s| s[0] == s[1]), "{model:?}");
        }
    }

    /// One `GB_advance_cycles` of `ticks` times 4 clocks at single speed, as
    /// `run` does them. `exact` runs the APU as SameBoy does, at every step while
    /// the wave channel is on and pulsed; otherwise the cycles wait for
    /// `apu_catch_up_wave` or for something else that runs the APU.
    fn advance(gb: &mut Gb, ticks: u32, exact: bool) {
        gb.apu.pcm_mask = [0xFF, 0xFF];
        for _ in 0..ticks {
            let old = gb.div_counter;
            let new = old.wrapping_add(4);
            if old & !new & 0x1000 != 0 {
                gb.apu_div_event();
            } else if !old & new & 0x1000 != 0 {
                gb.apu_div_secondary_event();
            }
            gb.div_counter = new;
            gb.apu.apu_cycles += 2;
            gb.apu_output.sample_cycles += (gb.apu_output.sample_rate << 1) << 1;
            if gb.apu.pending_envelope_tick {
                gb.apu_delayed_envelope_tick();
            }
        }
        let wave_on = gb.apu.wave_channel.enable && gb.apu.wave_channel.pulsed;
        gb.apu_run(exact && wave_on && gb.model <= Model::CgbE);
    }

    #[test]
    fn a_playing_wave_channel_that_runs_later_leaves_what_running_at_every_step_does() {
        for (round, model) in [Model::DmgB, Model::CgbC, Model::CgbE, Model::DmgB, Model::CgbE]
            .into_iter()
            .enumerate()
        {
            let mut seed = 0x9E37_79B9u32.wrapping_mul(round as u32 + 1);
            let mut next = move |below: u32| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed % below
            };
            let rate = [48000, 44100, 32768][round % 3];
            let mut lazy = console(model, rate);
            lazy.set_highpass_filter_mode(HighpassMode::Accurate);
            lazy.apu_write(IO_NR52, 0x80);
            for reg in IO_WAV_START..=IO_WAV_END {
                lazy.io_registers[reg as usize] = next(256) as u8;
            }
            let mut exact = lazy.clone();
            let both = |lazy: &mut Gb, exact: &mut Gb, reg: u8, value: u8| {
                lazy.apu_write(reg, value);
                exact.apu_write(reg, value);
            };
            both(&mut lazy, &mut exact, IO_NR50, 0x77);
            both(&mut lazy, &mut exact, IO_NR51, next(256) as u8);
            both(&mut lazy, &mut exact, IO_NR11, 0x80);
            both(&mut lazy, &mut exact, IO_NR12, 0xF3);
            both(&mut lazy, &mut exact, IO_NR14, 0x87);
            both(&mut lazy, &mut exact, IO_NR42, 0xA3);
            both(&mut lazy, &mut exact, IO_NR43, 0x25);
            both(&mut lazy, &mut exact, IO_NR44, 0x80);
            let (mut waited, mut stopped_by_length) = (0, 0);
            for _ in 0..200_000 {
                match next(100_000) {
                    // Retrigger the wave channel, often with a length that runs out.
                    0 => both(&mut lazy, &mut exact, IO_NR30, 0),
                    1..=10 => {
                        both(&mut lazy, &mut exact, IO_NR30, 0x80);
                        both(&mut lazy, &mut exact, IO_NR31, 0xFC | next(4) as u8);
                        both(&mut lazy, &mut exact, IO_NR32, 0x20 << next(3));
                        both(&mut lazy, &mut exact, IO_NR33, next(256) as u8);
                        let length = if next(3) == 0 { 0 } else { 0x40 };
                        both(&mut lazy, &mut exact, IO_NR34, 0x80 | length | next(8) as u8);
                    }
                    11..=100 => {
                        let reg = IO_WAV_START + next(16) as u8;
                        both(&mut lazy, &mut exact, reg, next(256) as u8);
                    }
                    101..=250 => {
                        let reg =
                            [IO_WAV_START + next(16) as u8, IO_NR52, IO_NR51][next(3) as usize];
                        assert_eq!(lazy.apu_read(reg), exact.apu_read(reg), "{model:?} {reg:02x}");
                    }
                    251..=275 => both(&mut lazy, &mut exact, IO_NR51, next(256) as u8),
                    276..=300 => both(&mut lazy, &mut exact, IO_NR13, next(256) as u8),
                    301..=400 => {
                        // PCM12 and PCM34 run the APU and read pcm_mask.
                        lazy.apu_run(true);
                        exact.apu_run(true);
                        assert_eq!(lazy.apu, exact.apu, "{model:?}");
                    }
                    401..=420 => both(&mut lazy, &mut exact, IO_NR44, 0x80),
                    _ => {
                        // The CPU's address bus, which a wave channel that does not play reads.
                        let bus = 0xFF00 | next(256) as u16;
                        lazy.address_bus = bus;
                        exact.address_bus = bus;
                        let ticks = 1 + next(3);
                        advance(&mut lazy, ticks, false);
                        advance(&mut exact, ticks, true);
                        if lazy.apu.apu_cycles != exact.apu.apu_cycles {
                            waited += 1;
                        }
                        let wave = &exact.apu.wave_channel;
                        if wave.enable && wave.pulsed && !exact.apu.is_active[WAVE] {
                            stopped_by_length += 1;
                        }
                    }
                }
            }
            lazy.apu_catch_up_wave();
            assert!(waited > 10_000, "{model:?}: the wave channel rarely played");
            assert!(stopped_by_length > 10_000, "{model:?}: its length rarely ran out");
            assert_eq!(lazy.apu, exact.apu, "{model:?}");
            assert_eq!(lazy.apu_output, exact.apu_output, "{model:?}");
            assert_eq!(lazy.io_registers, exact.io_registers, "{model:?}");
        }
    }

    #[test]
    fn a_dmg_that_stops_while_its_wave_channel_plays_runs_the_cycles_before_stop_first() {
        let mut lazy = console(Model::DmgB, 48000);
        lazy.apu_write(IO_NR52, 0x80);
        lazy.apu_write(IO_NR50, 0x77);
        lazy.apu_write(IO_NR51, 0xFF);
        for reg in IO_WAV_START..=IO_WAV_END {
            lazy.io_registers[reg as usize] = reg.wrapping_mul(0x37);
        }
        lazy.apu_write(IO_NR30, 0x80);
        lazy.apu_write(IO_NR32, 0x20);
        lazy.apu_write(IO_NR33, 0xF0);
        lazy.apu_write(IO_NR34, 0x87);
        let mut exact = lazy.clone();
        for _ in 0..3 {
            advance(&mut lazy, 1, false);
            advance(&mut exact, 1, true);
        }
        assert_ne!(lazy.apu.apu_cycles, 0);
        for gb in [&mut lazy, &mut exact] {
            gb.enter_stop_mode();
            // What `timers_run` and `GB_advance_cycles` do for the APU while a DMG
            // is stopped: no APU cycles, but the samples go on.
            for _ in 0..100 {
                gb.apu.pcm_mask = [0xFF, 0xFF];
                gb.apu_output.sample_cycles += (gb.apu_output.sample_rate << 1) << 1;
                gb.apu_run(false);
            }
        }
        lazy.apu_catch_up_wave();
        assert_eq!(lazy.apu, exact.apu);
        assert_eq!(lazy.apu_output, exact.apu_output);
    }

    #[test]
    fn a_muted_channel_makes_silence() {
        let mut gb = console(Model::CgbE, 48000);
        gb.set_channel_muted(SQUARE_1, true);
        assert!(gb.is_channel_muted(SQUARE_1));
        play_square(&mut gb);
        run(&mut gb, CPU_FREQUENCY / 10);
        assert!(gb.apu_output.samples.iter().all(|s| *s == [0, 0]));
    }

    #[test]
    fn two_consoles_given_the_same_writes_make_the_same_samples() {
        let make = || {
            let mut gb = console(Model::CgbE, 44100);
            gb.set_highpass_filter_mode(HighpassMode::Accurate);
            gb.set_interference_volume(0.5);
            play_square(&mut gb);
            gb.apu_write(IO_NR42, 0xA3);
            gb.apu_write(IO_NR43, 0x25);
            gb.apu_write(IO_NR44, 0x80);
            run(&mut gb, CPU_FREQUENCY / 20);
            gb.apu_output.samples
        };
        let first = make();
        assert!(!first.is_empty());
        assert_eq!(first, make());
    }

    #[test]
    fn the_remove_dc_offset_filter_brings_a_steady_level_near_zero() {
        let level = |mode| {
            let mut gb = console(Model::CgbE, 48000);
            gb.set_highpass_filter_mode(mode);
            gb.apu_write(IO_NR52, 0x80);
            gb.apu_write(IO_NR50, 0x77);
            gb.apu_write(IO_NR51, 0xFF);
            // DACs on and silent: every channel outputs its level for sample 0.
            gb.apu_write(IO_NR12, 0xF0);
            gb.apu_write(IO_NR22, 0xF0);
            gb.apu_write(IO_NR30, 0x80);
            gb.apu_write(IO_NR42, 0xF0);
            run(&mut gb, CPU_FREQUENCY);
            gb.apu_output.samples.last().unwrap()[0]
        };
        assert!(level(HighpassMode::Off) > 16000);
        // Not exactly zero: the silence heuristic of band_limited_read holds the
        // level each channel had near the end of its DAC's attack.
        assert!(level(HighpassMode::RemoveDcOffset).abs() < 16);
    }

    #[test]
    fn the_wave_table_has_two_samples_in_every_byte_high_nibble_first() {
        let mut gb = console(Model::CgbE, 0);
        gb.io_registers[IO_WAV_START as usize] = 0x12;
        gb.io_registers[IO_WAV_END as usize] = 0xEF;
        let mut table = [0; 0x20];
        gb.get_apu_wave_table(&mut table);
        assert_eq!(table[..2], [1, 2]);
        assert_eq!(table[30..], [0xE, 0xF]);
    }

    #[test]
    fn the_sample_rate_sets_the_cycles_between_samples() {
        let mut gb = console(Model::DmgB, 48000);
        assert_eq!(gb.get_sample_rate(), 48000);
        assert_eq!(gb.apu_output.max_cycles_per_sample, 44);
        assert_eq!(
            gb.apu_output.quick_fraction_multiply_cache[1],
            gb.apu_output.quick_fraction_multiply_cache[0] * 2
        );
        gb.set_sample_rate(0);
        assert_eq!(gb.apu_output.max_cycles_per_sample, 0x400);
    }

    /// Runs `f` as SameBoy's code does, without the sound's shortcuts.
    fn exactly<R>(f: impl FnOnce() -> R) -> R {
        EXACT_SOUND.with(|exact| exact.set(true));
        let result = f();
        EXACT_SOUND.with(|exact| exact.set(false));
        result
    }

    /// A xorshift that gives numbers below `below`, the same each time.
    fn numbers(seed: u32) -> impl FnMut(u32) -> u32 {
        let mut seed = seed;
        move |below: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % below
        }
    }

    fn assert_same_sound(fast: &Gb, exact: &Gb, what: &str) {
        assert_eq!(fast.apu, exact.apu, "{what}");
        assert_eq!(fast.apu_output, exact.apu_output, "{what}");
        assert_eq!(fast.io_registers, exact.io_registers, "{what}");
    }

    #[test]
    fn many_wide_lfsr_clocks_at_once_are_what_one_at_a_time_makes() {
        let mut next = numbers(0x1234_5678);
        for _ in 0..100_000 {
            let mut gb = console(Model::CgbE, 48000);
            let start = next(0x10000) as u16;
            let clocks = next(40);
            gb.apu.noise_channel.lfsr = start;
            for _ in 0..clocks {
                let feedback = gb.lfsr_feedback();
                gb.shift_lfsr_silently(feedback);
            }
            assert_eq!(
                wide_lfsr_clocks(start, clocks),
                gb.apu.noise_channel.lfsr,
                "{start:04x} {clocks}"
            );
        }
    }

    #[test]
    fn the_noise_counters_steps_taken_at_their_edges_leave_what_every_step_does() {
        let mut next = numbers(0x2545_F491);
        let models = [Model::DmgB, Model::Mgb, Model::CgbC, Model::CgbE, Model::AgbA];
        // Off, on and silent, on and sounding.
        let mut kinds = [0; 3];
        for round in 0..100_000 {
            let model = models[next(5) as usize];
            let mut fast = console(model, [48000, 44100, 32768][next(3) as usize]);
            fast.apu_write(IO_NR52, 0x80);
            fast.io_registers[IO_NR42 as usize] = next(256) as u8;
            fast.io_registers[IO_NR43 as usize] = next(256) as u8;
            fast.apu.is_active[NOISE] = next(2) == 0;
            fast.apu.samples[NOISE] = if next(2) == 0 { 0 } else { next(16) as u8 };
            fast.apu.noise_counter_active = next(2) == 0;
            fast.apu.noise_background_counter_active = next(4) != 0;
            fast.apu.noise_feedback_latch = next(2) == 0;
            fast.apu.pcm_mask = [0xFF, 0xFF];
            fast.cgb_double_speed = model >= Model::Cgb0 && next(2) == 0;
            let noise = &mut fast.apu.noise_channel;
            noise.current_volume = if next(2) == 0 { 0 } else { next(16) as u8 };
            noise.counter = next(0x4000) as u16;
            noise.counter_countdown = next(64) as u8;
            noise.lfsr = next(0x10000) as u16;
            noise.narrow = next(2) == 0;
            noise.current_lfsr_sample = next(2) == 0;
            noise.did_step_counter = next(2) == 0;
            let most = [4, 50, 400][next(3) as usize];
            fast.apu.apu_cycles = 1 + next(most) as u16;
            // The time that the cycles give the samples, as in `run`.
            fast.apu_output.sample_cycles =
                fast.apu.apu_cycles as u32 * 2 * fast.apu_output.sample_rate;
            if fast.apu.noise_counter_active || fast.apu.noise_background_counter_active {
                kinds[match (fast.apu.is_active[NOISE], fast.noise_is_silent()) {
                    (false, _) => 0,
                    (true, true) => 1,
                    (true, false) => 2,
                }] += 1;
            }
            let mut exact = fast.clone();
            fast.apu_run(true);
            exactly(|| exact.apu_run(true));
            assert_same_sound(&fast, &exact, &format!("round {round}, {model:?}"));
        }
        assert!(kinds.iter().all(|&kind| kind > 5_000), "{kinds:?}");
    }

    #[test]
    fn notes_that_fade_out_and_dacs_that_switch_make_what_every_step_makes() {
        for (round, model) in
            [Model::DmgB, Model::CgbC, Model::CgbE, Model::AgbA, Model::Mgb].into_iter().enumerate()
        {
            let mut next = numbers(0x9E37_79B9u32.wrapping_mul(round as u32 + 1));
            let mut fast = console(model, [48000, 44100, 32768][round % 3]);
            fast.set_highpass_filter_mode(HighpassMode::Accurate);
            let mut exact = fast.clone();
            let both = |fast: &mut Gb, exact: &mut Gb, reg: u8, value: u8| {
                fast.apu_write(reg, value);
                exactly(|| exact.apu_write(reg, value));
            };
            both(&mut fast, &mut exact, IO_NR52, 0x80);
            both(&mut fast, &mut exact, IO_NR50, 0x77);
            both(&mut fast, &mut exact, IO_NR51, 0xFF);
            let mut kinds = [0; 3];
            for step in 0..300_000 {
                if step % 1000 == 0 {
                    assert_same_sound(&fast, &exact, &format!("{model:?}, step {step}"));
                    fast.apu_output.samples.clear();
                    exact.apu_output.samples.clear();
                }
                match next(100_000) {
                    // A note that fades out, sometimes with a length that runs out.
                    0..=4 => {
                        both(&mut fast, &mut exact, IO_NR41, next(64) as u8);
                        let envelope = (next(16) << 4) as u8 | (1 + next(3) as u8);
                        both(&mut fast, &mut exact, IO_NR42, envelope);
                        both(&mut fast, &mut exact, IO_NR43, next(256) as u8);
                        let length = if next(2) == 0 { 0x40 } else { 0 };
                        both(&mut fast, &mut exact, IO_NR44, 0x80 | length);
                    }
                    5..=40 => both(&mut fast, &mut exact, IO_NR43, next(256) as u8),
                    41 => both(&mut fast, &mut exact, IO_NR42, next(256) as u8),
                    46 => both(&mut fast, &mut exact, IO_NR52, 0),
                    47..=50 => both(&mut fast, &mut exact, IO_NR52, 0x80),
                    51..=60 => both(&mut fast, &mut exact, IO_NR51, next(256) as u8),
                    // The other channels' DACs, which render's shortcut for a
                    // settled DAC follows.
                    61..=64 => {
                        let [volume, trigger] =
                            [[IO_NR12, IO_NR14], [IO_NR22, IO_NR24]][next(2) as usize];
                        both(
                            &mut fast,
                            &mut exact,
                            volume,
                            [0, 0x08, 0xF0, 0x93][next(4) as usize],
                        );
                        both(&mut fast, &mut exact, trigger, 0x80 | next(8) as u8);
                    }
                    65..=66 => both(&mut fast, &mut exact, IO_NR30, (next(2) << 7) as u8),
                    67 => {
                        both(&mut fast, &mut exact, IO_NR32, 0x20);
                        both(&mut fast, &mut exact, IO_NR34, 0x80 | next(8) as u8);
                    }
                    68..=200 => {
                        let reg = [IO_NR52, IO_NR43, IO_NR42][next(3) as usize];
                        assert_eq!(fast.apu_read(reg), exactly(|| exact.apu_read(reg)));
                    }
                    _ => {
                        let ticks = 1 + next(20);
                        if fast.apu.noise_background_counter_active {
                            kinds[match (fast.apu.is_active[NOISE], fast.noise_is_silent()) {
                                (false, _) => 0,
                                (true, true) => 1,
                                (true, false) => 2,
                            }] += 1;
                        }
                        advance(&mut fast, ticks, false);
                        exactly(|| advance(&mut exact, ticks, false));
                    }
                }
            }
            // The AGB's noise is never silent in noise_is_silent's sense.
            let silent = if model == Model::AgbA { 0 } else { 10_000 };
            assert!(
                kinds[0] > 3_000 && kinds[1] >= silent && kinds[2] > 10_000,
                "{model:?}: {kinds:?}"
            );
            assert_same_sound(&fast, &exact, &format!("{model:?}"));
        }
    }

    #[test]
    fn band_limited_update_split_ring_matches_per_tap_modulo() {
        let len = BAND_LIMITED_WIDTH * 2;
        for pos in 0..len {
            for delay in [0u32, 1, 31, 63, 64, 127] {
                let phase =
                    delay * BAND_LIMITED_PHASES as u32 + ((pos * 7) % BAND_LIMITED_PHASES) as u32;
                let input =
                    Sample { left: (pos as i16) * 17 - 900, right: 500 - (pos as i16) * 13 };

                let mut fast = BandLimited { pos: pos as u8, ..BandLimited::default() };
                let mut ref_bl = fast;

                band_limited_update(&mut fast, &input, phase);

                // Reference per-tap modulo implementation.
                let ref_delay = phase / BAND_LIMITED_PHASES as u32;
                let ref_phase = (phase & (BAND_LIMITED_PHASES as u32 - 1)) as usize;
                let dl = input.left as i32 - ref_bl.input.left as i32;
                let dr = input.right as i32 - ref_bl.input.right as i32;
                ref_bl.input = input;
                for (i, step) in BAND_LIMITED_STEPS[ref_phase].iter().enumerate() {
                    let off = ((i as u32).wrapping_add(ref_bl.pos as u32).wrapping_add(ref_delay)
                        & (len as u32 - 1)) as usize;
                    ref_bl.buffer[off].left += dl * step;
                    ref_bl.buffer[off].right += dr * step;
                }

                assert_eq!(fast.input, ref_bl.input);
                assert_eq!(fast.buffer, ref_bl.buffer, "mismatch at pos={pos}, delay={delay}");
            }
        }
    }
}

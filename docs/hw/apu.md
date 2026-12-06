# Sound

The APU has four channels: two square waves (the first with a sweep), a wave channel that plays 32
samples of 4 bits from wave RAM, and noise. Each has a DAC, and a mixer puts them on the left, the
right or both. `crates/gbemu-core/src/apu.rs` has it, ported from SameBoy's `apu.c`, with the
glitches of each model.

## The channels

| Channel | Registers | What it has |
|---|---|---|
| 1, square | NR10-NR14 | a duty of 12.5, 25, 50 or 75%, a length counter, an envelope, and a sweep of its frequency |
| 2, square | NR21-NR24 | the same without the sweep |
| 3, wave | NR30-NR34, wave RAM at $FF30-$FF3F | 32 samples of 4 bits, a length counter, and a volume of 0, 25, 50 or 100% |
| 4, noise | NR41-NR44 | a 15-bit or 7-bit LFSR, a length counter and an envelope |

NR50 sets the volume of the left and the right, NR51 which channel goes to which side, and NR52
turns the sound on and off and shows which channels are playing. Turning the sound off clears its
registers but not wave RAM; the monochrome models still take writes of the lengths then, and the
Color does not. NR50's bits for the cartridge's own sound (VIN) are not used: no cartridge that
gbemu has makes sound.

## The frame sequencer

**The APU's slow steps come from DIV.** Each time DIV's bit 12 falls (bit 13 in double speed), 512
times a second, the APU counts a step:

- each second step, the length counters count down, and a channel whose length runs out stops
  (256 times a second);
- each fourth step, the sweep of channel 1 (128 times a second);
- each eighth step, the envelopes (64 times a second).

A write to DIV clears it, which counts a step at once when bit 12 was set, as on the console. The glitches of
the envelopes (the "zombie mode" writes to NRx2), of the sweep, and of lengths that are written while
a channel plays, are SameBoy's, for each model.

## The wave channel

While the channel plays, a read or a write of wave RAM goes to the byte that the channel is
reading, whatever its address. On the monochrome models that works only in the cycle in which the
channel reads it: otherwise a read gives $FF and a write is lost. On the Game Boy Advance, a read
always gives $FF and a write is always lost. On the monochrome models,
starting the channel again just before it reads a sample copies bytes of wave RAM, as the console
does. In some cases, such as on the Color up to revision E while the channel is on but not playing, a
sample that the channel reads is the byte of wave RAM at the address that the processor is using. These are SameBoy's, and tests in `apu.rs` check them.

## Registers

On the Color, **PCM12** ($FF76) and **PCM34** ($FF77) show what the four channels put out: channel 1
and 2 in PCM12, 3 and 4 in PCM34, 4 bits each. The monochrome models read $FF there.

## The output

**The channels are mixed as the console's DACs and mixer do,** and then sampled band-limited: each
change of a channel's level is a step through a table of 64 points in 256 phases, so that the rate
that the front end asks for has no aliasing. A DAC that is turned on or off fades in or out rather
than jumping. The table and the fades are made with `libm`, so that every machine makes the same
samples.

- **The rate** is the front end's: the app asks for 48,000 stereo samples of 16 bits a second.
- **No high-pass filter** is applied: the console's own is SameBoy's choice "off" by default, and the
  core keeps that, so its output keeps the offset that the DACs give.
- **Interference noise,** which SameBoy can add as an option, is off.

## What runs late

As in SameBoy, the APU does not run at every cycle: its cycles are counted, and it runs when a sample
is due, when a register of it is read or written, at each step of the frame sequencer, or at the
end of a frame. gbemu also lets the cycles wait while the wave channel plays, where SameBoy runs it at
every step, and runs them before anything can see the APU ([Performance](../performance.md)).

## What is not emulated

- Sound from the cartridge (VIN), which no cartridge that gbemu has uses.
- Recording to a file, which is the front end's.
- The Super Game Boy's sound.

## Where the facts are from

All of it is SameBoy's. Its author measured the glitches on consoles of each model, and some are
marked in its comments as measured on one console only, such as the delay of the DACs on the
monochrome models. [Pan Docs](https://gbdev.io/pandocs/) (CC0) describes the APU for readers
("Audio", "Audio Registers", "Audio details").

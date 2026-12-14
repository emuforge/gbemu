# Game Boy and Game Boy Color games, from SameBoy, in Rust

gbemu plays games for the Game Boy, the Game Boy Pocket and the Game Boy Color (as well as Game Boy
Advance and Game Boy Player modes), from `.gb`, `.gbc` and `.sgb` files or a `.zip` with one in it.
`Auto` runs Color-capable cartridges on the Game Boy Color and monochrome cartridges on the Game
Boy, or you can pick any supported model in settings. [Status](status.md) says what is implemented
today, and [Using gbemu](using.md) covers controls, settings, and platforms.

## Where it comes from

gbemu is a port to Rust of [SameBoy](https://github.com/LIJI32/SameBoy) 1.0.5, by **Lior Halphon**
and its contributors, under the MIT license. The processor, the memory and its DMAs, the picture,
the sound, the timer, the cartridges' chips, the buttons, the Pocket Camera and rumble come from it,
line by line, with SameBoy's timing for each access. It rests on the research that SameBoy's author
did on the consoles themselves, for which we are grateful.

Our built-in boot programs rest on [Pan Docs](https://gbdev.io/pandocs/), by the **gbdev
community**, and on the tests of **Joonas Javanainen**'s
[Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite), which run on the consoles: the
registers and the hardware that our boot programs leave pass its tests of them. **Matt Currie**'s
[dmg-acid2](https://github.com/mattcurrie/dmg-acid2) and
[cgb-acid2](https://github.com/mattcurrie/cgb-acid2) draw their pictures right, and the processor
passes all 500,000 cases of the [SingleStepTests](https://github.com/SingleStepTests/sm83)
project's sm83 set. Thanks to all of them. [The credits](../ATTRIBUTION.md) say what was ported,
from which commit, and what else helped.

## What we added

- **Built-in boot programs written from hardware tests and hand-off observations.** gbemu's Game
  Boy and Game Boy Color boot programs start games immediately with no logo animation or startup
  chime, while leaving registers, I/O state, timing, and Color palettes for monochrome games
  matched to the console hand-off state without locking out cartridges with non-standard headers
  ([the boot programs](hw/boot.md)).
- **Much less work for each frame, with the same output.** Each part of the console is left alone
  until something could see what it does, halted states, wait loops, and quiet M-cycle stretches
  are batched, and lines are drawn in spans. Across ten benchmark titles, a frame of the core takes
  0.40 of the time that it took in the baseline port, while every frame's memory, picture, sound,
  and savestate stay identical to the bit. That measures the core alone on one computer, not the
  full app ([Performance](performance.md)).
- **Pure safe Rust and deterministic output.** There is no `unsafe` in the core, the core reads no
  host clock, its random numbers come from an explicit seed, and floating-point math uses `libm`
  for identical results across machines.
- **Portable versioned savestates and default-built extras.** All console state is serialized
  through 14 range-checked `forge-state` sections ([Savestates](savestates.md)), and the app adds
  optional custom `.pal` monochrome palettes, LCD frame blending and dark filter, audio
  interference hum, and artificial rumble for non-rumble cartridges ([Using gbemu](using.md)).

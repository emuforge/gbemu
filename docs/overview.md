# Game Boy and Game Boy Color games, from SameBoy, in Rust

gbemu plays games for the Game Boy, the Game Boy Pocket and the Game Boy Color, from their `.gb`,
`.gbc` and `.sgb` files or a `.zip` with one in it. A game for the Color is played on the Color, and
the others on the Game Boy, or on the Color when the player chooses it. **A game is all that it
needs:** the program that the console runs before the game is gbemu's own. [Status](status.md) says
how far along it is.

## Where it comes from

gbemu is a port to Rust of [SameBoy](https://github.com/LIJI32/SameBoy) 1.0.5, by **Lior Halphon**
and its contributors, under the MIT license. The processor, the memory and its DMAs, the picture,
the sound, the timer, the cartridges' chips, the buttons, the Pocket Camera and rumble come from it,
line by line, with SameBoy's timing for each access. It rests on the research that SameBoy's author
did on the consoles themselves, for which we are grateful.

The boot programs rest on [Pan Docs](https://gbdev.io/pandocs/), by the **gbdev community**, and on
the tests of **Joonas Javanainen**'s [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite),
which run on the consoles: the registers and the hardware that our boot programs leave pass its
tests of them. **Matt Currie**'s [dmg-acid2](https://github.com/mattcurrie/dmg-acid2) and
[cgb-acid2](https://github.com/mattcurrie/cgb-acid2) draw their pictures right, and the processor
passes all 500,000 cases of the [SingleStepTests](https://github.com/SingleStepTests/sm83) project's
sm83 set. Thanks to all of them. [The credits](../ATTRIBUTION.md) say what was ported, from which
commit, and what else helped.

## What we added

- **Its own boot programs.** On the Game Boy, emulators usually ask the player for the console's
  boot ROM, or bring one of their own. gbemu's are written by us, from what the console is seen to
  do: they start the game at once, with no logo and no sound, and leave the registers, the
  hardware and its timing as Nintendo's leaves them where it hands over to the game. Watched in
  3,115 games on the Color and 1,730 on the Game Boy, every field that was compared is the same,
  but for memory that the original keeps for itself and its logo ([the boot programs](hw/boot.md)). On the Color, a game made for
  the monochrome models gets the colours that the console's own boot program chooses for it, found
  by watching that program from a developer's own console where it hands over to the game, and never
  by reading it. They do not lock out a game whose header is wrong ([the boot programs](hw/boot.md)).
- **Much less work for each frame, with the same output.** Each part of the console is left alone
  until something could see what it does, a halted processor and loops that only wait are passed in
  one go, and lines are drawn faster. Over ten games, a frame of the core takes 0.40 of the time that
  it took in the port before this work, and every frame's memory, picture, sound and state stayed the
  same to the bit. That
  is the core's own time on one computer, and not all of the app's: the picture and the sound still
  have to reach the screen and the speakers. [Performance](performance.md) explains each change, and
  how it was checked.
- **Only safe Rust,** with no `unsafe` in the core, and the same output on every machine: the core
  reads no clock, its random numbers come from a seed, and its colours and sound are computed with
  the same floating point everywhere.

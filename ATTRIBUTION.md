# Attribution

gbemu is a port, and so a derived work, of the project below. Its authors did the
research that this emulator rests on. They have no part in gbemu: please report
its problems here, and not to them.

## The base

- **Project:** [SameBoy](https://github.com/LIJI32/SameBoy)
- **Authors:** Lior Halphon, with the contributors its history names
- **License:** the Expat (MIT) license, for all of SameBoy but its `iOS` and `HexFiend`
  folders (its `LICENSE`, read at the commit below). The files that are ported, in `Core/`,
  carry no other notice. MIT allows a port under any license that keeps its notice, and so
  gbemu is **MPL-2.0 AND MIT**: the files that are ported from SameBoy keep its notice, and
  the license of the whole is MPL-2.0 (`COPYING`).
- **Commit:** `ea667ad79aa28409f034b1fd6da7304e1844750d` (tag `v1.0.5`)
- **What is ported:** from `Core/`, the processor (`sm83_cpu.c`), memory (`memory.c`), the
  picture (`display.c`), the sound (`apu.c`), timing (`timing.c`), the cartridges' chips
  (`mbc.c`), the buttons (`joypad.c`), the Pocket Camera (`camera.c`), rumble (`rumble.c`),
  its random numbers (`random.c`) and the machine that holds them (`gb.c`, `gb.h`, `model.h`).
  Each ported file says which of SameBoy's it is from.
- **What is not ported:** its debugger, cheats, rewind (forge has rewind), savestate format,
  front ends, borders, the Super Game Boy (a SNES cartridge), the Game Boy Printer and the
  WorkBoy, and **its boot ROMs** (`BootROMs/`): gbemu has its own (below), and the boot ROMs'
  files were not read.

SameBoy's notice, which its license asks to keep:

```
Copyright (c) 2015-2026 Lior Halphon

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## The boot programs

The console's own boot ROMs are not needed, shipped or used in a test. gbemu's own boot
programs (`crates/gbemu-core/src/boot/`) are written by us, from:

- [Pan Docs](https://gbdev.io/pandocs/) (CC0), by the gbdev community: "Power-Up Sequence"
  and "The Cartridge Header", for what the console is like when a game starts. Pan Docs says
  that its tables of that state come from disassemblies of the boot ROMs and were confirmed
  with Mooneye's tests; gbemu takes the values as the tests check them, and not its account
  of the original's code.
- [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite) (MIT), by Joonas
  Javanainen: its `boot_regs`, `boot_hwio` and `boot_div` tests, which run on the consoles,
  decide the values and the timing at the hand-off.
- What the originals are seen to leave where they hand over to the game, watched from a
  developer's own consoles' boot ROMs, in the developer program
  ([how](https://github.com/emuforge/harness/blob/main/guides/firmware.md)), over the retail games
  of No-Intro's Game Boy and Game Boy Color sets: the registers, the hardware's state and its
  timing, and on the Color the colours for monochrome games and the 12 that a player can choose.
  They were never disassembled or traced inside. None of their bytes are in this repository but
  values that their hand-off shows: the colours in the Color's palette memory
  (`crates/gbemu-core/src/boot/compatibility.inc` and `crates/gbemu-core/src/choices.rs`, made by
  `tools/compatibility.py` from the observations), and wave memory's pattern of `$00` and `$FF`.
  Their logo, sound and the variables they keep are not copied. Which byte of the title the Color
  tells games of one title sum apart by is what an agent knew of the original from its training,
  which the observations bear out but cannot single out. Watching cannot rule out that the original
  does something else for a header that no watched game has. `docs/hw/boot.md` says what each part
  rests on.

## Others

| What | By | License | Used for |
|---|---|---|---|
| [Pan Docs](https://github.com/gbdev/pandocs), at `e57f18d` | the gbdev community | CC0 | facts about the hardware, and the boot programs |
| [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite), build `mts-20260714-0944-31510e1` | Joonas Javanainen | MIT | test programs, run from outside this repository |
| [dmg-acid2](https://github.com/mattcurrie/dmg-acid2) `v1.0` and [cgb-acid2](https://github.com/mattcurrie/cgb-acid2) `v1.1` | Matt Currie | MIT | test programs for the picture |
| [SingleStepTests' sm83 set](https://github.com/SingleStepTests/sm83), at `f9c30210245dd691661db39f5ace022c465ecc2f` | the SingleStepTests project | MIT | 500,000 cases that test the processor, read from outside this repository (`CHIP_TESTS`) |
| [rgbds](https://github.com/gbdev/rgbds) | its authors | MIT | assembles the boot programs (`tools/boot.sh`); not part of a build |
| [No-Intro](https://no-intro.org) | the No-Intro project | none stated | the names of the releases in the lab's list (`apps/gbemu-lab/games.tsv`), as in its sets; the hashes are of a person's own files, and nothing else of it is used |

This software is based in part on the work of the Independent JPEG Group (through the
`jpeg-encoder` crate, which writes screenshots).

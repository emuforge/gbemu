# Status

What works today, and what does not. `ROADMAP.md` says what comes next. What games do on gbemu is in
[its compatibility database](https://emuforge.org/emulators/gbemu/compatibility/), and not here.

## The console

| Part | State |
|---|---|
| Processor | SameBoy's SM83, access by access, with HALT, STOP, the speed switch and the HALT bug. It passes SingleStepTests' 500,000 cases ([the processor](hw/cpu.md)) |
| Memory | the whole map, both speeds, the Color's banks, OAM DMA and HDMA with their conflicts, and what each model's RAM holds at power on ([memory](hw/memory.md)) |
| Picture | SameBoy's PPU, dot by dot with the pixel FIFOs, and lines drawn at once where nothing could change them. dmg-acid2 and cgb-acid2 draw their faces right ([the picture](hw/ppu.md)) |
| Sound | SameBoy's APU, with each model's glitches, sampled band-limited ([sound](hw/apu.md)) |
| Timer, serial port, infrared | all of them, with no cable or other console plugged in ([timer, serial port and infrared](hw/timer-and-serial.md)) |
| Buttons | the matrix, its delays and bouncing ([the buttons](hw/joypad.md)) |
| Cartridges | no mapper, MBC1 (and its multicarts), MBC2, MBC3 and MBC30 with their clock, MBC5 with rumble, MBC7, MMM01, HuC1, HuC3, TPP1 and the Pocket Camera, and battery saves in SameBoy's layout ([cartridges](hw/cartridges.md)) |
| Boot programs | our own, for the monochrome models and the Color, with the Color's colours for monochrome games taken from watching the console's own. Mooneye's tests of the registers and hardware at the hand-off pass ([the boot programs](hw/boot.md)) |
| Models | the core has SameBoy's: the Game Boy, the Pocket, the Color's revisions 0 to E, the Advance and the Game Boy Player. The app offers the Game Boy and the Color (revision E) |
| Savestates | all of the console, in forge's `forge-state` |

## The app

The app is forge's `forge-app` with gbemu's core: the window, sound, gamepads, the menu, savestates,
rewind, fast forward, screenshots and button mapping are forge's
([cores and front ends](https://github.com/emuforge/harness/blob/main/guides/frontends.md)). It reads
`.gb`, `.gbc` and `.sgb` files, and `.zip` files with one in them. Its settings:

- **Model:** Auto (the Color for a game that says it is made for it, the Game Boy for the others),
  Game Boy or Game Boy Color. It takes effect at the next reset.
- **Game Boy screen:** the shades of the monochrome models: olive green, greyscale, the Game Boy
  Pocket's or the Game Boy Light's.
- **Color screen:** the [colour correction](hw/ppu.md#colours), "Modern, balanced" at first.
- **Game Boy games on the Color:** the colours of a game for the monochrome models played on the
  Color: Auto (those that the console's own boot program chooses for it), or one of the twelve that
  the console offers by buttons held at power on ([the player's choice](hw/boot.md#the-players-choice)).

Battery saves are written when the game has written to its RAM. `apps/gbemu-libretro` is the libretro
core, one line over the app's core with forge's adapter, and each release publishes it for Linux.
`apps/gbemu-lab` is the lab, with one list of Game Boy and Game Boy Color games
([Development](development.md#the-lab)).

## Compared with the base

gbemu and SameBoy 1.0.5, both started from gbemu's own boot programs, with the same RAM at power
on, colour correction off and the same random buttons for 5,000 frames:

- drew the same pictures at frames 300, 900, 1,800, 3,000 and 5,000 in 16 games, 8 for the Game Boy
  and 8 for the Color: 80 of 80;
- had the same work RAM, high RAM, video memory, object memory, PC and SP after every frame in 21
  games: those 16, and five that show nothing in the lab, which show nothing on SameBoy either from
  the same RAM at power on ([how](development.md#comparing-with-the-base)).

**Not compared yet:** the sound, cartridges with a clock, and the whole library.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1, 2 | the C API is not built for gbemu. `--core` and the libretro core are forge's, and have not been tried in a front end with gbemu. The libretro core is published for Linux only |
| 4 | button mapping is forge-app's, and has not been tried with a gamepad by a person |
| 7 | determinism is by design (no clock, no host's random numbers, `libm` for floating point), and the lab's `steady` runs whole games twice from power on and from a savestate, and compares them. It has not been run over the whole library |
| 8 | no speed standard yet, and the app is not measured in use |
| 9 | the comparison with SameBoy covers pictures in 16 games and memory in 21, and not yet sound or the whole library ([above](#compared-with-the-base)). The app was tested on a hidden screen with real keys for the menu, the savestate keys, a state loaded after a restart, damaged states and another game's, and the Rumble setting; not yet for every row of the basics, remapped buttons or gamepads |

## Known gaps

- **Not there:** a link cable and another console, the Game Boy Printer, infrared between two
  consoles, and the Super Game Boy's borders and colours.
- **Not given by a front end:** a picture for the Pocket Camera (its sensor sees noise), a tilt for
  the MBC7 (it reads level), and moving a cartridge's clock on to the host's
  time (it counts only while the console runs).
- **The boot programs:** at the hand-off, high RAM (`$FF80-$FFEF`) is not left as the original
  leaves it with its own variables, and video memory is left empty where the original leaves its
  logo. Some games read what is left there before they write it, and their pictures then differ
  from those with the original
  ([the boot programs](hw/boot.md)). The Pocket's, the Color's revision 0 and the Advance's own
  boot programs were not watched, and those models get ours as they are.
- **The PPU's odd mode**, after a switch to normal speed with the screen on, is not emulated, as in
  SameBoy.
- The Bandai TAMA5 and MBC6 cartridges are not supported.

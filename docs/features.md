# Features

gbemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the Game Boy's and the Game Boy Color's hardware.
**State** is *done*, *planned*, *to be surveyed*, or *not for this console* with the reason.

## The base

The app is forge's `forge-app`, so most of the base is forge's, and the same as in every emuforge app.
It has not been tested with gbemu as a player sees it yet ([Status](status.md#commandments-not-kept-yet)).

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, C API and libretro | started: standalone and `--core` from forge-app, and the libretro core as a second library (`apps/gbemu-libretro`), from forge's adapter. The C API is not built |
| A game from its file on the command line, and the base's options | done, from forge-app: `.gb`, `.gbc`, `.sgb`, and `.zip` with one of them |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | done, from forge-app. Reset turns the console off and on, as it has no reset button |
| Window and fullscreen, aspect ratio, VSync, frame rate on screen, screenshots | done, from forge-app |
| Sound and volume | done, from forge-app, at 48,000 samples a second |
| Gamepads on every port, plugged in at any time, and the keyboard | done, from forge-app: one controller, the console's own |
| Standard button mapping, with every control able to be mapped again | done, from forge-app ([the buttons](hw/joypad.md#in-the-app)) |
| The console's own saves | done: battery RAM and the cartridge's clock, in the layout that SameBoy reads ([cartridges](hw/cartridges.md#battery-saves)) |
| Ten savestate slots for each game, with pictures, and starting from a state | done: forge-app's slots, with the core's savestates |
| Settings kept between runs, and changed while a game runs | done, from forge-app. The model waits for a reset; the screens' colours change at once |
| Rewind and fast forward, from forge | done |
| Rumble, with a setting to turn it off | done: a cartridge with a motor rumbles the gamepad, with forge-app's Rumble setting |
| 3D picture options | not for this console: it draws in 2D |
| Widescreen | not for this console: it has no setting of its own for it |
| Disc speed | not for this console: it has no drive |
| A choice of CPU | not for this console: there is one way to run its processor |
| Host performance profile | not for this console: it needs little of the machine |

## The console's hardware

| Hardware | State |
|---|---|
| Files: `.gb`, `.gbc` and `.sgb`, the ROM as it is | done |
| Regions | not for this console: the Game Boy and the Color are the same in every region |
| The Game Boy, the Game Boy Pocket and the Game Boy Color | done; the core also has each revision of the Color, the Game Boy Advance and the Game Boy Player, which the app does not offer |
| Our own boot programs, so that a game is all that is needed | done ([the boot programs](hw/boot.md)) |
| The Color's colours for games made for the monochrome models | done: those that the console's own boot program chooses, from watching it |
| The screens' colours: the monochrome models' shades, and the Color's colour correction | done ([the picture](hw/ppu.md#colours)) |
| Cartridges without a mapper, MBC1 and its multicarts, MBC2, MBC3 and MBC30, MBC5, MMM01, HuC1, HuC3, TPP1 | done ([cartridges](hw/cartridges.md)) |
| Cartridges' clocks (MBC3, HuC3, TPP1) | done, in the console's own time |
| MBC7's EEPROM | done |
| MBC7's tilt sensor | planned: the core has it, and a front end cannot tilt it yet, so it reads level |
| The Pocket Camera | started: its chip is there, and a front end cannot give it a picture yet, so its sensor sees noise |
| Bandai TAMA5 | to be surveyed |
| MBC6 (flash memory) | to be surveyed |
| Link cable: another console, and the Game Boy Printer | planned |
| Infrared between two consoles | planned |
| The Super Game Boy (a cartridge for the SNES, with borders and colours) | to be surveyed: SameBoy's was not ported |

## Extras

Everything else is an
[extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
an optional crate that plugs in. The plug points that gbemu has are named here.
There are none yet. The core gives its picture as RGBA pixels and its sound as samples, which is where
a filter or a shader would start. Playing back movies to test the core is the lab's work.

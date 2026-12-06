# Roadmap

Where gbemu is going, in order. `docs/status.md` says where it is.

1. **More of the comparison with the base:** SameBoy and gbemu already draw the same pictures in 16
   games. Next are the sound, memory frame by frame, cartridges with a clock, and the whole library
   ([how](https://github.com/emuforge/harness/blob/main/guides/playbooks/compare-with-base.md)).
2. **The rest of the Color's hand-off,** from watching the console's own boot program: DIV, LY and
   STAT, so that `boot_div-cgbABCDE` passes ([the boot programs](docs/hw/boot.md#not-matched-yet)).
3. **The first full sweep, and its results,** once an owner says so: the lab runs every game in its
   list, and the results go to the compatibility database.
4. **The app tested as a player sees it,** the C API, and `--core` and the libretro core tried in
   front ends.
5. **What a front end gives the console:** rumble to the gamepad, a picture for the Pocket Camera, a
   tilt for the MBC7, and a cartridge's clock moved on to the host's time, through emuforge's
   interface for cores.
6. **Movies as tests:** tool-assisted movies of Game Boy and Color games, played back in the lab,
   and games run to their end ([movies](https://github.com/emuforge/harness/blob/main/guides/movies.md)).
7. **The link cable,** with another console and the Game Boy Printer, and infrared between two
   consoles.
8. **A speed standard,** measured automatically with limits, and the app measured in use, from the
   core to the screen. More speed where it is still spent: lines that a game reads STAT or LY in, drawn
   dot by dot ([Performance](docs/performance.md#looking-for-more)).

It is complete when it keeps all of
[the commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md).
`docs/status.md` lists those it does not keep yet.

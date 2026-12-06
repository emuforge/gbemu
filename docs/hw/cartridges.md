# Cartridges and game files

A cartridge has the game's ROM, and often a mapper (an MBC) that switches banks of it into the
processor's addresses, RAM with a battery for saves, and sometimes a clock, a rumble motor, a
camera or a tilt sensor. `crates/gbemu-core/src/mbc.rs` chooses the mapper from the header, and
`memory.rs` has the mappers' registers, both ported from SameBoy's `mbc.c` and `memory.c`.

## Game files

A game is its ROM, byte for byte, with no header added: `.gb` for games made for the monochrome
models and `.gbc` for games for the Color. The app also opens `.sgb`, which is a Game Boy game that
has extras for the Super Game Boy (it runs as a Game Boy game), and a `.zip` with one of these in it.
The core takes the bytes, and rounds the ROM up to a power of two banks of 16 KiB, at least 32 KiB,
filling the rest with $FF.

## The header

The header, at $0100-$014F, tells the console and the core about the cartridge:

| Address | What | What gbemu does with it |
|---|---|---|
| $0100-$0103 | where the game starts | the boot program hands over to it |
| $0104-$0133 | Nintendo's logo | nothing is checked. A second copy of it further in the ROM is how the core recognises a multicart (below) |
| $0134-$0143 | the title | on the Color, the boot program uses it for a monochrome game ([the boot programs](boot.md)) |
| $0143 | the Color flag | bit 7 set: a game for the Color. The app's Model setting, at Auto, then plays it on the Color, and the boot program passes the byte to KEY0 |
| $0147 | the cartridge's type | the mapper, and whether there is RAM, a battery, a clock or rumble (below) |
| $0148 | the ROM's size | not used: the file's size is |
| $0149 | the RAM's size | 2, 8, 32, 64 or 128 KiB |
| $014D-$014F | checksums | not checked: every game is started |

**When the header is wrong, the core corrects it as SameBoy does,** and logs a warning: a cartridge
without a mapper whose ROM is larger than 32 KiB gets an MBC3, and one whose type has no RAM but whose
RAM size is not 0 gets the type with RAM. A type that is not supported runs as a cartridge without a
mapper, and logs that.

## Mappers

| Type ($0147) | Mapper | What it has |
|---|---|---|
| $00, $08, $09 | none | 32 KiB of ROM, and RAM with $08 and $09 |
| $01-$03 | MBC1 | up to 2 MiB of ROM and 32 KiB of RAM, with a mode that moves the high bits of the bank to bank 0 and to the RAM. Multicarts of 4 games (MBC1M) are recognised when the logo is again at $40104, and wired as they are |
| $05, $06 | MBC2 | up to 256 KiB of ROM, and 512 half-bytes of RAM in the chip (the high half of each byte reads 1) |
| $0B-$0D | MMM01 | a multicart: its menu is the ROM's last 32 KiB, and it locks to a game, which then sees its own banks |
| $0F-$13 | MBC3 | up to 2 MiB of ROM and 32 KiB of RAM, with a clock on $0F and $10. A ROM over 2 MiB or RAM over 32 KiB makes it an MBC30, with up to 4 MiB and 64 KiB |
| $19-$1E | MBC5 | up to 8 MiB of ROM and 128 KiB of RAM; with rumble on $1C-$1E |
| $22 | MBC7 | a tilt sensor, and an EEPROM of 256 bytes for saves |
| $FC | Pocket Camera | the camera's sensor and its registers, and RAM |
| $FE | HuC3 | a clock with an alarm, and infrared |
| $FF | HuC1 | infrared |
| $BC, with $C1 and $65 at $0149 and $014A | TPP1 | a 16-bit ROM bank, RAM, a clock and rumble of three strengths, which the header's bytes at $0152 and $0153 describe |
| $20 | MBC6 | not supported: it runs without a mapper |
| $FD | Bandai TAMA5 | not supported: it runs without a mapper |

A mapper's registers are written in the ROM's addresses ($0000-$7FFF). Writing $0A to the first of
them turns the RAM on, on most mappers, and with it off, a read of the RAM gives what was last on
the bus.

## Clocks

| Mapper | The clock | How a game reads it |
|---|---|---|
| MBC3 | seconds, minutes, hours, 9 bits of days, a halt bit and a carry | a write to $6000-$7FFF copies it into latched registers, which are seen at $A000 after a write of $08-$0C to $4000 |
| HuC3 | minutes and days, and an alarm | through commands in its RAM's addresses |
| TPP1 | seconds, minutes, hours, the day of the week and weeks | latched, and set, through its mode register |

**They count the console's own time** ([how](timer-and-serial.md#a-cartridges-clock)): no time passes
while the console is off, so a game's clock goes on from where its save left it, also with a save
from another emulator. The core has no way yet for a front end to move a clock on.

## Battery saves

A save is the cartridge's RAM, and then its clock, in the layout that SameBoy reads and writes:
the MBC3's clock as 48 bytes (the layout that VisualBoyAdvance made, which other emulators read
too), the HuC3's as 17 and the TPP1's as 20. A save of 44 bytes for the clock, and SameBoy's older
one of 13, are read too. A cartridge without a battery saves nothing. A save that is too short
fills what it has. When the clock is missing, its day counter's carry is set, which tells the game
to set the clock again. The app writes the save when the game has written to its RAM.

## Rumble, the camera and the tilt sensor

- **Rumble.** On the MBC5's rumble cartridges, bit 3 of the RAM bank turns the motor on and off,
  and the TPP1 has three strengths. While the app's Rumble setting is on, the core gives the share
  of each frame that the motor ran (`GameBoy::rumble`, as SameBoy measures it), and the gamepad
  rumbles that strongly. Games without a motor do not rumble.
- **The Pocket Camera.** Its chip takes a picture when the game asks, in the time that the real one
  takes, and processes it as the camera's chip does: exposure, gain, edges and dithering, then tiles
  in its RAM. The camera only counts while the processor runs, as it uses the console's clock. The
  core has no picture to give it, so the sensor sees noise, as SameBoy's does without a camera. Only
  what the Game Boy Camera's own program uses of the chip is there.
- **The tilt sensor** (MBC7). The game latches the sensor's X and Y. The front end does not give a
  tilt, so the sensor always reads level. The EEPROM is emulated bit by bit, as the game talks to it.

## Where the facts are from

All of it is SameBoy's. Its table of types comes from the gbdev wiki's "The Cartridge Header" (now
in [Pan Docs](https://gbdev.io/pandocs/), CC0), and the wiring of MBC1 multicarts from a thread on
the nesdev forums, both named in its comments. Pan Docs describes each mapper for readers ("MBCs").

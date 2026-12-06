# The boot programs

At power-on, the Game Boy runs a program inside its CPU, the boot ROM, before the game. It
draws the logo from the cartridge's header, plays the start-up sound, checks the header and
hands over to the game at `$0100`. On the Color, it also chooses colours for games made for
the monochrome models. Mapped at `$0000-$00FF` (and on the Color also `$0200-$08FF`), it is
unmapped by a write to `$FF50`, the last instruction it runs.

**gbemu never needs Nintendo's.** It has its own, which goes straight into the game: **no logo,
no animation and no start-up sound.** What it is to match, as exactly as can be found by watching
the original ([how](https://github.com/emuforge/harness/blob/main/guides/firmware.md)), is the
state the game finds at `$0100`: the registers, the hardware, and on the Color its compatibility
mode and the colours it chooses for monochrome games. The player's choice of those colours, which
the original takes from buttons held during its animation, is a setting in the menu. **It does
not lock out games:** where the original stops at a header whose logo or checksum is wrong, ours
starts the game. It is in `crates/gbemu-core/src/boot/`:

| File | For | Size |
|---|---|---|
| `dmg.asm` | the monochrome Game Boy | 256 bytes |
| `cgb.asm` | the Game Boy Color | 2,304 bytes: `$0000-$00FF` and `$0200-$08FF` |
| `registers.inc` | what both share | |

`tools/boot.sh` assembles them with [rgbds](https://github.com/gbdev/rgbds) to `dmg.bin` and
`cgb.bin`, which are committed, so that building gbemu does not need rgbds. The core runs
them as the console runs its own: from `$0000`, until the write to `$FF50`.

## What they do

Both clear video memory, turn the sound on, turn the screen on, wait, and hand over with
the registers that the original leaves. A game starts after about 0.8 seconds of a blank
screen (the original takes over two), which is the time that the sound needs (below).

- **Sound.** Channel 1 is started at period `$7FF` (131 kHz, not heard) with NR12 = `$F3`,
  and the program waits 45 frames, until its envelope has taken the volume to 0. So NR52
  reads `$F1` and PCM12 `$00` at the hand-off, as on the console. Writing NR12 while the
  channel runs would be quicker, but changes the volume differently on each model.
- **Monochrome Game Boy.** The hand-off is timed from line 57 of a frame after a VBlank, when
  DIV is cleared: the divider's counter, the screen's line and its place in the line, and the
  sound's frame sequencer step are the original's, in all 1,730 retail games of No-Intro's Game Boy
  set (watched as below). F has Z, C when the header's checksum byte is not 0, and H when its low
  four bits are not 0: in the 1,730 games, where H was set whenever the byte was not 0 before.
- **Color, with a game for the Color.** The header's byte at `$0143` goes to KEY0, and the
  background's palettes are all white.
- **Color, with a game for the monochrome models.** KEY0 = `$04` (the compatibility mode),
  OPRI = `$01`, and the compatibility palettes. B, H and L are what the original leaves (B is
  the sum of the title's bytes for Nintendo's games).

## What it rests on

- **Pan Docs** (CC0), "Power-Up Sequence": what the original does, in words, and the console's
  state at the hand-off. Pan Docs says its tables come from disassemblies of the boot ROMs,
  confirmed with Mooneye's tests; we take the values as the tests check them.
- **Mooneye's tests** (MIT), which run on the consoles. With these programs in SameBoy, the base,
  they pass:

  | Test | Model |
  |---|---|
  | `acceptance/boot_regs-dmgABC` | DMG |
  | `acceptance/boot_hwio-dmgABCmgb` | DMG |
  | `acceptance/boot_div-dmgABCmgb` | DMG |
  | `misc/boot_regs-cgb` | CGB |
  | `misc/boot_hwio-C` | CGB |

  The DMG's timing was found with them: DIV's phase passes at exactly 1,565 loops and 2 cycles
  from DIV's clearing, and the registers from 3 to at least 25 cycles more before it; 12 is
  in the middle. To see it again, assemble other values with `rgbasm -D TIMING_LOOPS=… -D
  TIMING_PAD=… -D TIMING_PRE=…` and run the three tests.

## Not matched yet

These are to be found by watching the original at its boundary, from a developer's own
console ([how](https://github.com/emuforge/harness/blob/main/guides/firmware.md)):

- **The colours for monochrome games on the Color.** The original chooses them from the
  header, and a player can choose one of 12 by holding buttons at start-up. Until they are
  observed, the program writes four greys: a placeholder.
- **What is in video memory at the hand-off.** The original leaves its logo there; ours leaves
  it empty, and that is meant: no game is known to need it.
- **DIV, LY and STAT on the Color.** The original's time depends on the header and on the
  player's buttons (Pan Docs), and `boot_div-cgbABCDE` does not pass yet.
The original's checks are not copied: it stops when the header's logo or checksum is wrong, and
ours starts every game.

# The boot programs

At power-on, the Game Boy runs a program inside its CPU, the boot ROM, before the game. It
draws the logo from the cartridge's header, plays the start-up sound, checks the header and
hands over to the game at `$0100`. On the Color, it also chooses colours for games made for
the monochrome models. Mapped at `$0000-$00FF` (and on the Color also `$0200-$08FF`), it is
unmapped by a write to `$FF50`, the last instruction it runs.

**gbemu never needs Nintendo's.** It has its own, which goes straight into the game: **no logo,
no animation and no start-up sound.** What it matches, as exactly as watching the original shows
it ([how](https://github.com/emuforge/harness/blob/main/guides/firmware.md)), is the state the
game finds at `$0100`: the registers, the hardware, its timing, and on the Color its compatibility
mode and the colours it chooses for monochrome games. The player's choice of those colours, which
the original takes from buttons held while it runs, is a setting. **It does not lock out games:** where the
original stops at a header whose logo or checksum is wrong, ours starts the game. It is in
`crates/gbemu-core/src/boot/`:

| File | For | Size |
|---|---|---|
| `dmg.asm` | the monochrome Game Boy | 256 bytes |
| `cgb.asm` | the Game Boy Color | 2,304 bytes: `$0000-$00FF` and `$0200-$08FF` |
| `registers.inc` | what both share | |
| `compatibility.inc` | the Color's table of colours and times, made by `tools/compatibility.py` | |

`tools/boot.sh` assembles them with [rgbds](https://github.com/gbdev/rgbds) to `dmg.bin` and
`cgb.bin`, which are committed, so that building gbemu does not need rgbds. The core runs
them as the console runs its own: from `$0000`, until the write to `$FF50`.

## How the original was watched

From a dump of a developer's own console's boot ROM, in the developer program behind its
`firmware` feature (`docs/development.md`, "Watching the original"):

```
gbemu-dev compare GAME --firmware DUMP
```

runs the original, then ours, from power on to the write to `$FF50`, and prints the original's
state there and each field where ours differs: the registers, every I/O register as the CPU reads
it, the palette memory, the divider's counter, the screen's line and its place in it, the sound's
frame sequencer step and channel volumes, wave memory, and which parts of video, object, work and
high memory were written or hold something (never what). It ran over the retail games of No-Intro's
Game Boy set (1,731 zips, of which one, a cheat cartridge, does not start on the original) and Game
Boy Color set (1,385), with forge's `tools/firmware.py run`, 8 at a time. "In every game watched"
below means these: 1,730 on the Game Boy, and on the Color 3,115 (1,725 for the monochrome models
and 1,390 for the Color).

**What ours leaves differs from the original's only in memory that the original writes for
itself,** in every game watched, on both consoles:

- **Its logo in video memory** (`$8010-$819F`, and in two games a map at `$9900-$992F`). Ours
  leaves video memory empty: the logo is not ours to draw, and gbemu has none.
- **Its own variables and stack in high memory** (`$FF80-$FFAF` and `$FFF2-$FFFD` on the Color,
  `$FFFA-$FFFD` on the Game Boy), and **4 KiB of work memory** at `$D000-$DFFF` on the Color. What
  it leaves there is its own; ours leaves those bytes as they were at power on.

**What those differences do to games:** `gbemu-dev compare GAME --firmware DUMP --follow 600` puts
our high, work or video memory into the original's state at the hand-off, and runs it beside the
original's own for 600 frames without buttons. Over 2,351 games on the Color (all 1,731 of the Game
Boy set, and 620 of the Color set):

- **Work memory:** no game went on otherwise.
- **Video memory** (the logo): 8 games show a different picture, among them The Chessmaster, Paperboy,
  Hudson Hawk and Boxxle. That stays: the logo is not ours.
- **High memory, `$FF80-$FFEF`:** 24 games show a different picture within the 600 frames, among
  them Alien vs Predator (from frame 7), Balloon Kid (62), QIX, Palamedes and Battle Pingpong, and 131
  more go on otherwise in memory only. They read what the original leaves there before they write
  it. What that is has not been watched (only which bytes were written): it is the next thing to look
  at, as values that games read, under the rules for those. The stack at `$FFF0-$FFFE` changes no game.

The pictures agree too. Of 40 monochrome games chosen at random (30 of them Nintendo's), on the
Color, 39 showed the same picture with ours as with the original 120, 600 and 1,200 frames after
the hand-off (`gbemu-dev shot GAME --from-handoff --at 120,600,1200`, with and without
`--firmware`). The Chessmaster (Europe) shows what the original left in video memory for its first
seconds, and is the same at 600 and 1,200.

## The Game Boy

`dmg.asm` clears video memory, turns the sound and the screen on, waits, and hands over.

- **Registers.** A = `$01`, BC = `$0013`, DE = `$00D8`, HL = `$014D`, SP = `$FFFE` (Pan Docs,
  "Console state after boot ROM hand-off", and Mooneye's `boot_regs-dmgABC`). F has Z, C when
  the header's checksum byte is not 0, and H when its low four bits are not 0, in every game watched
  (Pan Docs has H whenever the byte is not 0: 94 games show otherwise).
- **Sound.** Channel 1 is started at period `$7FF` (131 kHz, not heard) with NR12 = `$F3`,
  and the program waits until its envelope has taken the volume to 0. So NR52 reads `$F1` and
  the volume is 0 at the hand-off, as in every game watched. Writing NR12 while the channel runs
  would be quicker, but changes the volume differently on each model.
- **Time.** The hand-off is timed from line 57 of a frame after a VBlank, when DIV is cleared:
  the divider's counter, the screen's line and its place in the line, and the sound's frame
  sequencer step are the original's in every game watched. The original's time does not depend on
  the game. A game starts after about 0.8 seconds of a blank screen (the original takes over two).

## The Color

`cgb.asm` does the same, but on the Color what the original leaves depends on the header: on its
byte at `$0143`, on the licensee, and for Nintendo's games on the title. In every game watched:

| | A game for the Color (`$0143` has bit 7) | A game for the monochrome models |
|---|---|---|
| KEY0 | the byte at `$0143` | `$04`, the compatibility mode |
| OPRI | as at power on | `$01`, objects drawn by their X |
| AF, BC, DE, HL | `$1180`, `$0000`, `$FF56`, `$000D` | `$1180`, B as below and C = 0, `$0008`, `$007C` or `$991A` |
| JOYP | `$CF`, both rows selected | `$FF` |
| SVBK | `$F8` | `$FF` (not readable in this mode) |
| Palettes | the background's all white; the objects' first byte 0, OBPI `$C1` | below; BGPI `$C8`, OBPI `$D0` |
| Object memory | written, 0 | written, 0 |
| Wave memory | `$00` and `$FF` in turn | the same |
| Channel 1 | on (NR52 `$F1`), volume 0 | the same |
| IF, IE | `$E1`, `$00` | the same |

For a monochrome game, B is the sum of the title's 16 bytes when the game is Nintendo's and 0
otherwise, and HL is `$991A` when that sum is `$43` or `$58`: in every game watched, as Pan Docs,
"CPU registers", says. **Nintendo's games** are those whose header has licensee `$01`, or `$33`
and then "01" at `$0144`.

### The colours of a game for the monochrome models

Such a game's shades (BGP, OBP0 and OBP1) pick colours from the background's palette 0 and the
objects' palettes 0 and 1. The original writes those three, and white in the background's palettes
1 to 7, and leaves the objects' palettes 2 to 7 as they were. Which colours, as watched:

- **Every game whose licensee is not Nintendo's** gets the same: 1,570 games.
- **Nintendo's games** get colours by the sum of the title's 16 bytes: of the 155 watched, games
  with the same sum have the same colours, but in 14 sums. In each of those, the title's fourth
  byte tells the games apart.
- A Nintendo game whose sum is not in the table gets the colours of other licensees: 9 games
  watched, among them Wario Blast, Tetris Plus and Game Boy Camera.

`tools/compatibility.py make` reads the reports of the watched games and writes the table:
30 palettes of 4 colours, in 45 combinations, and 93 entries for Nintendo's monochrome games, one
for each title sum, or for each fourth byte in a sum where games differ. It says how well the
observations fit this rule, and fails when one does not. `cgb.asm` looks the header up in it.

**What is still a guess:**

- **Which byte of the title tells games of one sum apart.** In every sum where games differ, the
  fourth byte does, and so do the fifth, sixth and seventh. The table uses the fourth: what an agent
  knew of the original from its training, which the observations bear out but cannot single out. A
  Nintendo game whose sum and fourth byte are another's, but not its fifth to seventh, would show it.
- **Whether a sum with one title watched has its fourth byte checked.** The table gives such an
  entry to any fourth byte. A Nintendo game with that sum and another fourth byte would show it.
- **Titles that were not watched:** Nintendo's games outside these sets, and homebrew that names
  Nintendo as licensee. The original's table can have an entry for them; ours gives them the
  colours of other licensees.

### The player's choice

Holding buttons while the original runs gives a monochrome game other colours. Watched with
`gbemu-dev compare GAME --firmware DUMP --hold BUTTONS`, with each of the 256 sets of buttons held
from power on, in Tetris (a Nintendo game) and Bomberman GB (another licensee's): 12 sets give the same
colours in both games, which are not either game's own. The others give the game's own colours.
They are the core's `CHOICES` (`crates/gbemu-core/src/choices.rs`, made by `tools/compatibility.py`
from those runs), and the app's setting "Game Boy games on the Color": Auto, by the game, or one of
these, by our names for them. The core writes the choice in place of the boot program's colours at
the hand-off, and at once when it changes while a game runs; Auto brings back the boot program's.
With each of the 12, Tetris, Bomberman GB and Super Mario Land show the same picture 600 frames
after the hand-off as with the original and the buttons held (`gbemu-dev shot GAME --from-handoff
--colours NAME`, and `--hold BUTTONS --firmware DUMP`).

| Name | Buttons on the console | Background | Objects |
|---|---|---|---|
| Brown | Up | white, light brown, brown, black | the same |
| Red | Up and A | white, pink, dark red, black | green; blue |
| Dark brown | Up and B | cream, tan, olive, dark brown | brown |
| Blue | Left | white, light blue, blue, black | red; green |
| Dark blue | Left and A | white, lavender, dark blue, black | red; brown |
| Grey | Left and B | white, light grey, dark grey, black | the same |
| Pastel | Down | pale yellow, pink, light blue, black | the same |
| Yellow and red | Down and A | white, yellow, red, black | the same |
| Yellow and brown | Down and B | white, yellow, brown, black | blue; green |
| Green and orange | Right | white, green, orange, black | the same |
| Green and blue | Right and A | white, green, blue, black | red |
| Inverted | Right and B | black, teal, yellow, white | the same |

In the original, other directions held with these give one of them (Right over Left, Up over
Down), and its time at the hand-off changes with the buttons; ours keeps the time of the game.

### The time

The original's time at the hand-off depends on the header, and the divider's counter and the
screen's place are two values, which move apart from game to game. Other licensees than Nintendo
come in three times: by whether the licensee is `$33`, and whether the new licensee then starts
with "0". Nintendo's games come by the title's sum (and fourth byte, where it decides the colours),
with `$33` 8 M-cycles later than with `$01`. The table has both values for each entry, and 20
entries for the Color's own games whose time is not that of a title that is not found.

`cgb.asm` takes both from the table, and then:

1. waits for the vertical blank `FRAMES` + 1 times, from a screen turned on at the same time after
   power on in every game, which lets channel 1's envelope reach 0;
2. turns the screen off, waits V, and on again, so that the screen will be at the original's place;
3. waits two frames less V, and writes the divider: at the same time after power on in every game,
   so that the sound's frame sequencer has counted as far (only its step matters to the sound);
4. waits W, so that the divider's counter is the original's, and hands over.

`DIV_OFFSET`, `PPU_OFFSET` and `FRAMES` were found by comparing. In every game watched, the
divider's counter, the screen's line and place in it, and the sound's step are the original's, and
Mooneye's `boot_div-cgbABCDE`, `boot_regs-cgb` and `boot_hwio-C` pass. A game starts after about
0.8 seconds (the original takes about three).

Not watched: a game for the Color whose licensee is neither `$33` nor `$01`, which gets the time of
`$33` (a guess). Five multicarts (Mani 4 in 1, Taito Variety Pack) hand over one M-cycle earlier
with the original than other games of their licensee; ours gives them their licensee's time.

## What it rests on

- **Pan Docs** (CC0), "Power-Up Sequence" and "The Cartridge Header": what the original does, in
  words, and the console's state at the hand-off. Pan Docs says its tables come from
  disassemblies of the boot ROMs, confirmed with Mooneye's tests; we take the values as the tests
  and the observations show them.
- **Mooneye's tests** (MIT), which run on the consoles. With these programs, they pass:

  | Test | Model |
  |---|---|
  | `acceptance/boot_regs-dmgABC` | DMG |
  | `acceptance/boot_hwio-dmgABCmgb` | DMG |
  | `acceptance/boot_div-dmgABCmgb` | DMG |
  | `misc/boot_regs-cgb` | CGB |
  | `misc/boot_hwio-C` | CGB |
  | `misc/boot_div-cgbABCDE` | CGB |

- **The original, watched at its boundary,** from developers' own dumps of the two boot ROMs, as
  above. It was never disassembled or traced inside, and none of its bytes are in this repository
  but values that its hand-off shows: the colours in palette memory, and wave memory's pattern.
  Its logo and the variables it keeps are not copied.

The original's checks are not copied: it stops when the header's logo or checksum is wrong, and
ours starts every game.

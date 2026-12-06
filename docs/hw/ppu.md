# The picture

The PPU draws a picture of 160 by 144 pixels, line by line, from tiles in video memory: a
background, a window over it, and up to 40 objects (sprites). `crates/gbemu-core/src/display.rs`
has it, ported from SameBoy's `display.c`, and it is drawn dot by dot as the console draws it,
with the pixel FIFOs.

## Lines and dots

A line is 456 dots, and a frame 154 lines: 144 that are drawn and 10 of V-blank, which is 70,224
dots, about 59.73 frames a second. A dot is a cycle of the 4 MiHz crystal in both speeds.

## Modes

Each line that is drawn goes through three modes, which STAT's low bits show:

| Mode | What | Length | What the processor cannot use |
|---|---|---|---|
| 2 | the OAM search: which objects are on this line | 80 dots | OAM |
| 3 | drawing | from about 172 dots (Pan Docs), more for scrolling, objects and the window | OAM, video memory, and on the Color the palettes |
| 0 | H-blank | the rest of the 456 | nothing |
| 1 | V-blank, lines 144 to 153 | 10 lines | nothing |

What the processor cannot use reads $FF, and its writes there are lost. On the Color, a write to the
palettes while they are closed is lost, but the index still moves on. The edges of these times are
not those of STAT's bits: they open and close a few dots apart, by model and speed, as SameBoy has
measured them.

**LY** counts the lines. On line 153, it reads 153 for a few dots and then 0, earlier or later by
model. **LYC** is compared with it, and STAT's bit 2 says when they are equal.

## Interrupts

**V-blank** is raised at the start of line 144. **STAT** has four sources, each with a bit in STAT:
H-blank, V-blank, the OAM search, and LY = LYC. They are joined into one line, and the interrupt is
raised **only when that line rises**: when one source is already high, another does not raise it
again. The OAM source is raised one dot before STAT shows mode 2, except on line 0.

### An example: LY = LYC

A game sets LYC to 100, sets STAT's bit 6, and turns on the STAT interrupt in IE. On a monochrome
Game Boy, line 100 begins:

1. **Dot 0 of line 100.** The PPU checks whether the window starts on this line (WY).
2. **Dot 3.** LY becomes 100. The value that LYC is compared with is "none" for a dot, so STAT's
   bit 2 is cleared, as on the console. The OAM source of the STAT line is armed.
3. **Dot 4.** STAT shows mode 2. The comparison takes LY's value, 100, which equals LYC: STAT's
   bit 2 is set, and the LY = LYC source is high. If the STAT line was low, it rises, and bit 1 of
   IF is set. If the OAM source had already raised it (its bit in STAT set), nothing more happens.
4. **The processor** is in the middle of an instruction. Its cycles are given to the console access
   by access, so the PPU is at dot 4 exactly when that access happens. The instruction ends.
5. **At its next step,** the processor sees IE and IF. With IME set, it takes the interrupt: 5
   M-cycles, IF's bit 1 is cleared, IME is cleared, and it goes on at $0048. A halted processor
   wakes up.
6. **The handler reads STAT** to see why. The read makes the PPU catch up first, so the handler
   sees STAT as it is at that cycle, in mode 2 or 3 by now.

On the Color, the edges differ: on revision D and later, and in double speed, STAT's bit 2 keeps its
value through the dot where the comparison is "none", and on line 153 LY changes at other dots.

## Drawing a line

**The pixel FIFOs.** In mode 3, a fetcher reads the tile's number from the tile map, then the two
bytes of its row, and pushes 8 pixels into the background FIFO, two dots for each step. One pixel
goes out to the screen each dot. Scrolling by SCX's low 3 bits throws away the first pixels of the
line, which makes mode 3 longer.

**The window** starts when the line has reached WY in this frame and the pixel reaches WX − 7. The
fetcher then starts again from the window's tile map, which costs some dots. The window's own line
counter goes on only on lines where it was drawn. SameBoy's model of WX's edge cases (0, 166 and
167, and a write to WX while the line is drawn) is kept.

### Objects

The OAM search finds the first **10 objects** on the line, by their place in OAM. An object is 8
by 8 or 8 by 16 pixels (LCDC's bit 2). When the pixel reaches an object, the fetcher stops and reads
its row into the object FIFO, which costs dots. Where objects overlap:

- **The monochrome models,** and the Color in the compatibility mode, give the one with the smaller
  X the first place, and then the one first in OAM.
- **The Color in its own mode** gives the one first in OAM the first place. OPRI, which only the
  boot program can write, chooses between the two orders, and ours sets the monochrome order for
  games made for the monochrome models.

An object's pixel of colour 0 is transparent. An object with its priority bit set is behind the
background's colours 1 to 3. On the Color, the background's own priority bit can put it in front of
objects, and with LCDC's bit 0 clear, objects are always in front.

## A line drawn at once

**Most lines are drawn in one go,** as SameBoy does: when nothing can change while the line is drawn,
its length is known at its start, and the whole line is drawn when the PPU reaches its end or when the
processor looks at the PPU, whichever is first. A line is drawn dot by dot when:

- an OAM DMA or an HDMA is running, or the console is stopped;
- the window is on and at the screen's edges (WX below 7, 166 or 167), or, on a monochrome Game Boy,
  it has been reached this frame but is turned off, with WX below 167;
- there are objects or the window on the line, and an H-blank DMA, or a STAT interrupt at H-blank
  that IE lets through, could act during it.

The picture and every field of the PPU are the same either way: gbemu's tests draw lines both ways
from random video memory, OAM, scroll and window, and compare them ([Performance](../performance.md)).

## Colours

**The monochrome models** have four shades, which BGP, OBP0 and OBP1 choose for the background and
the two object palettes. The core gives them as colours from one of four screens: grey, the Game
Boy's green, the Game Boy Pocket's and the Game Boy Light's. Each has a fifth colour for a screen
that is off. The app calls them "Game Boy screen", and its default is the green.

**The Color** has 8 palettes for the background and 8 for objects, of 4 colours each, with 5 bits
of red, green and blue. A game writes them through BCPS and BCPD, and OCPS and OCPD, whose index can
move on by itself after each write. The background's attributes, in the second bank of video memory,
choose the palette, the bank of the tile, flipping and priority.

**A game for the monochrome models on the Color** is drawn through BGP, OBP0 and OBP1, and then
through the Color's palettes, which the boot program has filled ([the boot programs](boot.md)).

**Colour correction.** The Color's screen does not show its 15-bit colours as a modern screen
would. SameBoy's corrections are all there, and the app calls them "Color screen":

| In the app | What it does |
|---|---|
| Modern, balanced (the default) | the console's brightness curve, and some blue mixed into green |
| Modern, more contrast | the same, with more contrast |
| Modern, accurate | the colours as close to the console's as SameBoy measures them |
| As the game wrote it | each channel scaled from 5 bits to 8 |
| The console's curves | only the console's brightness curve |
| Less contrast | less contrast, as on the console's screen |
| Low contrast | even less |

The Game Boy Advance has its own curve, which the core uses for that model. The colours are made
with `libm`, so they are the same to the bit on every machine.

## What is not emulated

- **The PPU's odd mode**, which a switch from double speed to normal speed with the screen on would
  need. The core logs it, and goes on in the even mode.
- **The Super Game Boy's borders and colours.** It is a cartridge for the SNES, and SameBoy's code
  for it is not ported.

## Where the facts are from

All of it is SameBoy's, which rests on test programs that run on the consoles (Mooneye Test Suite,
dmg-acid2 and cgb-acid2 among them) and on its author's own measurements. Its comments that say a
timing is not verified are kept in the code. [Pan Docs](https://gbdev.io/pandocs/) (CC0) describes
the PPU for readers ("Rendering", "STAT", "Pixel FIFO", "Palettes"). dmg-acid2 and cgb-acid2, by
Matt Currie, draw their faces right on gbemu.

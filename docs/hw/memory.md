# Memory

The processor sees 64 KiB of addresses. `crates/gbemu-core/src/memory.rs` has what is at each one,
the I/O registers, and the two kinds of DMA, ported from SameBoy's `memory.c`.

## The memory map

| Address | What | Notes |
|---|---|---|
| $0000-$3FFF | the cartridge's ROM, bank 0 | some mappers can put another bank here ([cartridges](cartridges.md)) |
| $0000-$00FF, and $0200-$08FF on the Color | [the boot program](boot.md), over the ROM | until a write to $FF50. $0100-$01FF is always the cartridge's, so the boot program sees the header |
| $4000-$7FFF | the cartridge's ROM, the bank that the mapper chose | writes here go to the mapper's registers |
| $8000-$9FFF | video memory: 8 KiB, and on the Color two banks (VBK, $FF4F) | closed to the processor while the PPU draws ([the picture](ppu.md#modes)) |
| $A000-$BFFF | the cartridge's RAM, its clock, or the registers of its chips | with nothing there, or with the RAM off, a read gives what was last on the bus |
| $C000-$CFFF | work RAM, bank 0 | |
| $D000-$DFFF | work RAM: on the Color, bank 1 to 7 (SVBK, $FF70; 0 means 1) | 8 KiB in all on the monochrome models, 32 KiB on the Color |
| $E000-$FDFF | the same as $C000-$DDFF | |
| $FE00-$FE9F | OAM: 40 objects of 4 bytes | closed to the processor while the PPU searches it and draws, and during OAM DMA |
| $FEA0-$FEFF | not used | reads 0 on the monochrome models; on the Color, what each revision gives (bytes of its own on revisions 0 to D, the address's high nibble twice on E and the Advance) |
| $FF00-$FF7F | the I/O registers | below |
| $FF80-$FFFE | high RAM: 127 bytes | the only memory that OAM DMA never takes |
| $FFFF | IE | which interrupts are let through |

**What RAM holds at power on** is not zero on the console. Each model fills work RAM, high RAM,
OAM, wave RAM and the Color's palettes in its own way, which SameBoy models with random numbers
(for example, on the first monochrome Game Boy, bits that lean towards a pattern in each block).
gbemu draws them from the seed that the front end gives, so the same seed gives the same console.

**The bus remembers.** A read of the cartridge's RAM when it is off, or of an address with nothing
on it, gives the last byte that was on the main bus, which fades to $FF a few cycles later.

## The I/O registers

| Address | Registers | Page |
|---|---|---|
| $FF00 | JOYP | [the buttons](joypad.md) |
| $FF01-$FF02 | SB, SC | [the serial port](timer-and-serial.md#the-serial-port) |
| $FF04-$FF07 | DIV, TIMA, TMA, TAC | [the timer](timer-and-serial.md#the-timer) |
| $FF0F | IF | [the processor](cpu.md#interrupts) |
| $FF10-$FF26, $FF30-$FF3F | the sound, and wave RAM | [sound](apu.md) |
| $FF40-$FF4B | LCDC, STAT, SCY, SCX, LY, LYC, DMA, BGP, OBP0, OBP1, WY, WX | [the picture](ppu.md) |
| $FF4C | KEY0: on the Color, the mode, which only the boot program can write | [the boot programs](boot.md) |
| $FF4D | KEY1: on the Color, the speed, and the switch | [the processor](cpu.md#interrupts) |
| $FF4F | VBK: on the Color, the bank of video memory | |
| $FF50 | BANK: a write with bit 0 set takes the boot program away, for good | [the boot programs](boot.md) |
| $FF51-$FF55 | HDMA1 to HDMA5: on the Color | [below](#hdma) |
| $FF56 | RP: on the Color, the infrared port | [infrared](timer-and-serial.md#infrared) |
| $FF68-$FF6B | BCPS, BCPD, OCPS, OCPD: on the Color, the palettes | [the picture](ppu.md#colours) |
| $FF6C | OPRI: on the Color, which object comes first | [the picture](ppu.md#objects) |
| $FF70 | SVBK: on the Color, the bank of work RAM | |
| $FF72-$FF75 | four registers on the Color that keep what is written, but some bits, and do nothing else | |
| $FF76, $FF77 | PCM12, PCM34: on the Color, what the four channels put out | [sound](apu.md#registers) |

A register that a model does not have reads $FF. **On the Color in the compatibility mode** for
games made for the monochrome models (which the boot program chooses through KEY0), most of the
Color's registers act as if they were not there: VBK, SVBK, KEY1 and HDMA5 ignore writes, and the
palette data registers read $FF.

## OAM DMA

A write of $XX to DMA ($FF46) copies the 160 bytes at $XX00-$XX9F into OAM, one byte for each
M-cycle of the processor, after one M-cycle of warm-up. From $E000 up, the monochrome models copy
from work RAM, as the echo does; the Color copies $FF.

**The processor is not stopped,** but it shares buses with the DMA:

- On the monochrome models, the cartridge and work RAM are on one bus, and video memory on another.
  A read on the bus that the DMA uses gives the byte that the DMA is copying, and a write there
  goes where the DMA reads (on some models it also changes the byte in OAM).
- On the Color, work RAM has a bus of its own, so more of the processor's accesses get through.
- OAM reads $FF, and writes to it are lost.
- High RAM is never in the DMA's way. Games copy a small routine there that starts the DMA and
  waits.

While the DMA copies, the PPU's OAM search reads the bytes where the DMA is writing, and not the
objects that it looks for, and a line on which a DMA runs is drawn dot by dot. A write to DMA while it copies starts it again.

## HDMA

On the Color in its own mode, HDMA copies from ROM, the cartridge's RAM or work RAM into video
memory, in blocks of 16 bytes. HDMA1 and HDMA2 are the source, HDMA3 and HDMA4 the destination in
the bank that VBK chose, and a write to HDMA5 starts it with the number of blocks (1 to 128) in its
low 7 bits:

- **Bit 7 clear: a general DMA.** All the blocks are copied at once, at the processor's next
  instruction.
- **Bit 7 set: an H-blank DMA.** One block is copied each time the PPU enters H-blank. Writing
  HDMA5 with bit 7 clear while it runs stops it.

HDMA5 reads $FF when it is done, and while it runs, bit 7 clear and the blocks left, less one.
A source that is not ROM, the cartridge's RAM or work RAM copies the byte that was last on the bus.

**The processor does the copy.** Right after it reads the first byte of an instruction, if a copy
is due, it copies: 2 dots for each byte in either speed, with a few cycles before and after, while
the rest of the console runs on. The instruction runs after that. A halted processor copies nothing.
The H-blank DMA then waits for the processor to wake, and copies at once if it wakes in H-blank and
was halted outside it.

### An example: a block in H-blank

A game has written its source and destination, and then $83 to HDMA5: four blocks, one in each
H-blank. Here is one of them, on a Color in normal speed:

1. **The PPU draws the line** (mode 3). At its end, STAT's mode bits become 0, H-blank. If the game
   asked for it, the STAT interrupt is raised.
2. **Three dots later,** the PPU sees that an H-blank DMA is waiting and the processor is neither
   halted nor stopped, and marks a block as due.
3. **The processor finishes the instruction** that it is in. Its cycles are given to the console,
   access by access, so the PPU goes on through H-blank meanwhile.
4. **The processor reads the next instruction's first byte,** sees that a block is due, and copies
   it: 2 cycles, then for each of the 16 bytes a read of the source through the memory map (a
   mapper's bank applies, as for the processor), 2 cycles, and a write into video memory. The
   destination moves on by one each time. After the 16th byte, the count of blocks goes down by
   one, and the copy stops until the next H-blank. 2 more cycles end it.
5. **The instruction runs,** about 36 dots later than it would have without the copy. If an
   interrupt was raised meanwhile, it is taken at the next step.
6. **After the fourth block,** HDMA5 reads $FF.

In double speed, each byte takes 4 of the processor's cycles, which is the same 2 dots.

## Where the facts are from

The map, the registers and both DMAs are SameBoy's. Its timings rest on test programs that run on
the consoles and on its author's own consoles, and some are marked in its comments as measured on
one console only (the conflicts of HDMA with the processor's own accesses on the Color revision E,
for example). [Pan Docs](https://gbdev.io/pandocs/) (CC0) describes the map, the registers and
both DMAs for readers ("Memory Map", "OAM DMA Transfer", "LCD VRAM DMA Transfers").

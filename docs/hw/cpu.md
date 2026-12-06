# The processor

The Game Boy's processor is Sharp's SM83: eight 8-bit registers (A, F, B, C, D, E, H and L, which
pair up as AF, BC, DE and HL), a stack pointer and a program counter, and an instruction set that
is close to the Intel 8080's, with some of the Z80's. It runs at 4,194,304 Hz, and the Color can
switch it to twice that. `crates/gbemu-core/src/cpu.rs` has it, ported from SameBoy's
`sm83_cpu.c`.

## Timing

**Each access to memory happens at its own cycle.** An instruction takes 4 cycles (an M-cycle) for
each access, and some take more M-cycles without one. gbemu does not add an instruction's cycles at
its end: before each read or write, the rest of the console is first given the cycles up to that
access ([Architecture](../architecture.md#a-step)). So a game that reads STAT or LY in the middle
of an instruction sees the value of that very cycle.

**The CPU passes SingleStepTests' sm83 set:** 500,000 cases, 1,000 for each opcode, in which the
registers, the memory, the number of cycles, and every read and write in its order are compared.
The set is not in this repository ([Development](../development.md#test-programs)). Where SameBoy
does more than the set models (STOP, HALT and the writes below), SameBoy's behaviour is kept, and
the test says what it leaves out.

## Interrupts

There are five: V-blank (from the PPU), STAT (the PPU), the timer, the serial port and the joypad.
Each has a bit in IF ($FF0F), where it is raised, and one in IE ($FFFF), which lets it through.

- **The processor looks at IE and IF at the start of each step.** When one is pending and IME is
  set, it takes the one with the lowest bit, at $0040, $0048, $0050, $0058 or $0060.
- **Taking one takes 5 M-cycles:** three in which the processor keeps nothing that it reads, and
  two that push the program counter. If the push of the high byte lands on IE and clears the
  interrupt's bit, no interrupt is taken and the program counter becomes $0000, as on the console.
- **EI** sets IME after the next instruction. **DI** clears it at once. **RETI** returns and sets
  it.
- **HALT** stops the processor until an interrupt is pending, whether IME is set or not. With IME
  clear it then goes on after the HALT. With an interrupt already pending and IME clear, HALT does
  not stop, and the next byte is read twice (the HALT bug), on the Color too.
- **STOP** stops the processor and clears DIV, until a selected button is pressed. With KEY1's bit
  0 set on the Color, it switches the speed instead ([Architecture](../architecture.md#who-can-hold-up-whom)).
  Switching from double speed to normal speed with the screen on would need a mode of the PPU that
  is not emulated (SameBoy calls it the PPU's odd mode): the core logs it and goes on in the even
  mode.
- **An opcode that does not exist** ($D3, $DB, $DD, $E3, $E4, $EB, $EC, $ED, $F4, $FC and $FD)
  locks the processor up, as on the console: it clears IE and halts.

## Writes that meet the PPU

On the console, a write to some registers of the PPU lands while the PPU is in the middle of a
dot, and the PPU sees the old value, the new one, or a mix, for a cycle. SameBoy has a table of
these for each model, and the port keeps it: the write is split, and the PPU is run between its
parts.

| Register | Monochrome models | Color | Color, double speed |
|---|---|---|---|
| LCDC | the old value, with the new BG bit, for one cycle | a glitch of the tile data select bit | the old BG and screen enable bits for two cycles |
| STAT | $FF for one cycle (the STAT write bug) | the old LY=LYC interrupt bit for one cycle | the old H-blank interrupt bit for one cycle |
| BGP, OBP0, OBP1 | old OR new for one cycle | lands 1 or 2 cycles early, by revision | |
| SCX | lands 2 cycles early | | lands 2 cycles early |
| SCY | lands 1 cycle early | | |
| WX | a glitch for one cycle | lands a cycle late | |
| IF | the processor's value wins | the processor's value wins | the processor's value wins |
| LYC | | the processor's value wins | |
| NR10 | | | the sweep's step is held for a cycle, up to revision C |

## The OAM bug

On the monochrome models, while the PPU searches OAM (mode 2), an increment or decrement of a 16-bit
register that points into $FE00-$FEFF, and some reads and writes there, change a row of OAM. The
formulas for which bytes become what are SameBoy's (`bitwise_glitch` and the others in
`memory.rs`), and a test checks them. The Color has no OAM bug.

## Where the facts are from

The processor is SameBoy's, line by line. SameBoy rests on test programs that run on the consoles,
on its author's own measurements, and on documents such as [Pan Docs](https://gbdev.io/pandocs/)
(CC0), whose "CPU Instruction Set", "Interrupts" and "halt" pages describe the same behaviour for
readers. Where SameBoy's comments say that something is not verified, the comment is kept in the
code.

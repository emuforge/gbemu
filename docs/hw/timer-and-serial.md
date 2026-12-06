# Timer, serial port and infrared

`crates/gbemu-core/src/timing.rs` has the divider, the timer, the serial port's clock and the
infrared port, ported from SameBoy's `timing.c`, and `memory.rs` their registers.

## The divider

**DIV ($FF04) is the high byte of a 16-bit counter** that counts each cycle of the processor (in
steps of 4, once an M-cycle). So it counts 16,384 times a second in normal speed, and twice as fast
in double speed. A write to DIV clears the whole counter. The counter is where the console's other
slow clocks come from: each one watches a bit of it, and acts when that bit falls.

| Bit of the counter | Watched by |
|---|---|
| 9, 3, 5 or 7 | TIMA, by TAC's low bits |
| 12 (13 in double speed) | the APU's frame sequencer, 512 times a second ([sound](apu.md#the-frame-sequencer)) |
| 7 (2 on the Color's fast clock) | the serial port, when it makes the clock |

**Clearing DIV is a fall too:** a bit that was set falls, and what watches it acts at once. This is
how the console does it, and games and test programs can see it.

## The timer

| Register | What |
|---|---|
| TIMA ($FF05) | counts up at the rate that TAC chooses |
| TMA ($FF06) | what TIMA starts from again when it overflows |
| TAC ($FF07) | bit 2 turns it on; bits 0-1 choose 4,096, 262,144, 65,536 or 16,384 counts a second (normal speed) |

**An overflow, step by step:**

1. TIMA is $FF, and the bit of the counter that TAC watches falls: TIMA becomes $00. Inside, it is
   already TMA's value, but **for 4 cycles it reads $00.**
2. 4 cycles later, the timer interrupt's bit in IF is set, and TIMA reads TMA's value.
3. For the next 4 cycles, a write to TIMA is lost, and a write to TMA goes to TIMA too.

Turning the timer off, or choosing another bit, while the watched bit is set counts TIMA once, as
the console's logic does (Mooneye's `rapid_toggle` test shows it). SameBoy's comment says that the
Color may act otherwise, which was not tested, so the core does the same on every model.

## The serial port

SB ($FF01) holds the byte, and SC ($FF02) starts a transfer (bit 7) and chooses who makes the clock
(bit 0). On the Color in its own mode, bit 1 chooses the fast clock.

- **With the console's own clock,** a bit is shifted out and one in on every other fall of the
  counter's bit 7: 8,192 bits a second, or 262,144 on the fast clock (in normal speed). After 8
  bits, SC's bit 7 is cleared and the serial interrupt is raised.
- **No cable is plugged in.** What comes in is always 1, so a transfer with the console's own clock
  ends with $FF in SB. A transfer that waits for the other side's clock never ends.

## Infrared

The Color has an infrared LED and sensor (RP, $FF56). The HuC1 and HuC3 cartridges have their own.
The port is emulated as SameBoy has it: a sensor has to be on for a while before it sees anything,
and light that stays on stops being seen after a while. **Nothing else is out there:** the only light
that a sensor can see is the console's own LED or the cartridge's.

## A cartridge's clock

The MBC3, HuC3 and TPP1 cartridges have a clock. It counts **the console's own seconds**: one each
4,194,304 cycles of the crystal, the same in both speeds. The core never reads the host's clock, so
the same input always gives the same time, and no time passes while the console is off.
[Cartridges](cartridges.md#clocks) says what each clock has.

## What is not emulated

- **A link cable,** and so another console, the Game Boy Printer, or any other device on the serial
  port.
- **Infrared between two consoles,** or from a remote.

## Where the facts are from

All of it is SameBoy's, which rests on test programs that run on the consoles, such as Mooneye Test
Suite's timer tests. [Pan Docs](https://gbdev.io/pandocs/) (CC0) describes the same for readers
("Timer and Divider Registers", "Timer obscure behaviour", "Serial Data Transfer", "Infrared
Communication").

# The buttons

The Game Boy has a control pad and four buttons: A, B, Select and Start. They are wired as a matrix
of two rows of four, which a game reads through JOYP ($FF00). `crates/gbemu-core/src/joypad.rs` has
it, ported from SameBoy's `joypad.c`.

## JOYP

A game writes bits 4 and 5 to choose a row, and reads the four buttons of that row in bits 0 to 3,
where 0 means pressed:

| Bit 5 | Bit 4 | Row | Bits 0, 1, 2, 3 |
|---|---|---|---|
| 1 | 0 | the pad | right, left, up, down |
| 0 | 1 | the buttons | A, B, Select, Start |
| 0 | 0 | both | a bit is 0 when either of its two is pressed |
| 1 | 1 | none | all 1 |

- **The joypad interrupt** is raised when a bit of the chosen row goes from 1 to 0.
- **The rows take time to change** on the monochrome models: after a write that changes the row, the
  old row is read for a few cycles, by model, as SameBoy has measured it.
- **Opposite directions** (left and right, up and down) are never seen pressed together: many games
  do not expect it.
- **Buttons bounce,** as SameBoy emulates them: for a short time after a button is pressed or let
  go (longer for Start and Select), its bit can flicker. The Game Boy Advance bounces less, and the
  Game Boy Player not at all. The flicker comes from the console's own counters, so it is the
  same in every run.
- STOP ends when a bit of the chosen row is 0 ([the processor](cpu.md#interrupts)).

## How the core gets them

`run_frame` takes the buttons held for the whole frame, as 8 bits, and sets them at its start. A
game that reads JOYP many times in a frame sees the same buttons each time, except while they
bounce.

## In the app

The app maps the console's buttons onto [the standard layout](https://github.com/emuforge/harness/blob/main/guides/frontends.md#button-mapping):
A on the right face button and B on the bottom one, as on the console, Start and Select on the
gamepad's own, and the pad on the D-pad and the left stick. On the keyboard: the arrows or W, A, S
and D, X for A, Z for B, Enter for Start and Backspace for Select. Each can be mapped again in the
menu.

## Where the facts are from

SameBoy, which measured the matrix's delays and the bouncing on its author's consoles.
[Pan Docs](https://gbdev.io/pandocs/) (CC0) describes JOYP for readers ("Joypad Input").

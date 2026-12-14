# Architecture

A Game Boy has one processor, the SM83, and around it a picture unit (the PPU), a sound unit
(the APU), a timer, a serial port, the buttons and the cartridge. The PPU, the APU, the timer and
the serial port are on one chip with the processor. The Game Boy Color adds a second speed, more memory in banks, colour
palettes, a DMA for video memory and an infrared port. **None of the other parts runs by itself:**
each one is moved forward by the processor's memory accesses. This page says how, in which order,
and how the parts see each other. The pages about [the hardware](hw/README.md) say what each part
does.

gbemu is a port of SameBoy ([the credits](../ATTRIBUTION.md)), and the order and the timing here
are SameBoy's, access by access. Where gbemu runs something later than SameBoy does, the result is
the same to the bit ([Performance](performance.md)).

## The parts

| Part | What it is |
|---|---|
| `crates/gbemu-core` | the console: Game Boy, Pocket, Color, Advance, and Game Boy Player. It has no window, sound device, gamepad, host clock, or files, and `#![forbid(unsafe_code)]` |
| `apps/gbemu` | what the Game Boy is, for [forge](https://github.com/emuforge/forge)'s standalone app (`forge-app`), plus default-built optional extras (`palettes`, `lcd`, `audio_interference`, `rumble_plus`). Standalone, `--control`, `--core`, and `CORE` |
| `apps/gbemu-libretro` | the loadable native core: dual-exports libretro (`retro_*`) via `forge-libretro` and the emuforge C API (`emuforge_*` v0.2) via `forge-c`, with embedded icon, controller layout/SVG assets, and ROM header identification |
| `apps/gbemu-wasm` | the WebAssembly core: zero-import `forge-wasm` adapter over `gbemu::CORE` |
| `apps/gbemu-dev` | runs the core without a window, for developers ([Development](development.md)) |
| `apps/gbemu-lab` | the compatibility lab, on forge's `forge-sweep` |

A front end makes a `GameBoy` for a model, with a boot program (gbemu's own, from
`boot::for_model`) and a seed, loads the game's bytes with `load_rom`, and then calls `run_frame`
with the buttons held. After each frame, `frame` has the picture and `samples` the sound. **The same
model, seed, game and buttons give the same output on every machine:** the core reads no clock and
no file, its random numbers come from the seed, and its floating point comes from `libm`, which
gives the same bits everywhere.

Inside `gbemu-core`:

| File | What is in it |
|---|---|
| `gb.rs` | the console's state, turning it on, loading a game, battery saves, and a step and a frame |
| `cpu.rs` | [the processor](hw/cpu.md), and when within each instruction each access happens |
| `memory.rs` | [what is at each address](hw/memory.md), the I/O registers, OAM DMA and HDMA |
| `timing.rs` | moving every part forward, [the timer and the serial port](hw/timer-and-serial.md), infrared and a cartridge's clock |
| `display.rs` | [the picture](hw/ppu.md) |
| `apu.rs` | [the sound](hw/apu.md) |
| `mbc.rs`, `camera.rs`, `rumble.rs` | [cartridges](hw/cartridges.md): the header, the mappers, the Pocket Camera and rumble |
| `joypad.rs` | [the buttons](hw/joypad.md) |
| `boot.rs`, `boot/`, `choices.rs`, `compatibility.rs` | [our own boot programs](hw/boot.md) and the Color's monochrome palettes |
| `state.rs`, `snapshot.rs` | 14-section versioned `forge-state` savestates and validation ([Savestates](savestates.md)) |
| `model.rs`, `random.rs` | the models, and the console's random numbers |

## Clocks

**Everything is counted from one crystal of 4,194,304 Hz** (4 MiHz). A frame is 70,224 of its
cycles, so there are about 59.73 frames a second.

| Part | Its clock | Notes |
|---|---|---|
| The processor | 4 MiHz, or 8 MiHz in double speed (the Color only) | one access to memory takes 4 of its cycles (an M-cycle) |
| The PPU | 4 MiHz in both speeds: one dot a cycle | in double speed, the processor runs two cycles for each dot |
| DIV and the timer | the processor's clock | so in double speed they count twice as fast |
| The APU | 2 MiHz in both speeds | its length, sweep and envelope steps come from DIV, at 512 Hz in both speeds ([sound](hw/apu.md#the-frame-sequencer)) |
| OAM DMA | one byte for each M-cycle of the processor | twice as fast in double speed |
| HDMA | two dots for each byte, in both speeds | |
| The serial port | 8,192 bits a second, or 262,144 on the Color's fast clock | taken from bits of DIV, so twice as fast in double speed |
| A cartridge's clock (MBC3, HuC3, TPP1) | one second each 4,194,304 cycles of the crystal | the console's own time, not the host's |

Inside, the parts are moved in units of 8 MiHz, so that both speeds are whole numbers: a cycle of
the processor is 2 units in normal speed and 1 in double speed, and a dot is always 2.

## A step

**The processor leads.** A step is one call of `cpu_run`: one instruction, the start of an
interrupt, or a few cycles of a halted or stopped processor. **Its cycles are not given to the
others at once.** Each access to memory first gives every part the cycles since the access before,
and then happens. So when the processor reads a register, every part is exactly where it is at that
cycle of the instruction, and each read and write of an instruction happens at its own time. The
cycles after the last access are given at the end of the step.

**Giving the parts their cycles** (`advance_cycles`) moves them in this order:

1. **A speed switch** that is under way counts down, and changes the speed when it ends.
2. **DIV and the timer.** Each 4 cycles of the processor, DIV counts up. When a bit of it falls,
   TIMA may count, the serial port may shift a bit, and the APU gets its 512 Hz event. The APU's own
   cycles are counted here too.
3. **The Pocket Camera** counts down while it takes a picture.
4. **A processor that waits after a speed switch** counts down. While the switch freezes the
   console, the call ends here, and the parts below wait.
5. **The cycles become 8 MiHz units,** for everything below.
6. **The buttons:** the lines that the game selected, and buttons that bounce.
7. **The APU** runs, when it has to ([what runs late](#what-runs-late)).
8. **The PPU** runs.
9. **OAM DMA** copies its bytes.
10. **The infrared port** and **the cartridge's clock** count.

**HDMA is not in this list:** the processor runs it itself, right after it reads the first byte of
an instruction ([memory](hw/memory.md#hdma)).

## A frame

`run_frame` sets the buttons, then runs steps until the PPU has finished a frame, which is at the
start of line 144, when it raises the V-blank interrupt. While the screen is off, the PPU still ends
a frame each 70,224 cycles, with a blank picture. The first frame after the screen is turned on is
not shown, as on the console: it is blank, or on the Color the frame before is kept. The step in
which the frame ends is finished first, so a frame ends at the end of a step, a few dots after the
PPU's. Then the sound that waited is made ([what runs late](#what-runs-late)), and the frame's
picture and samples are ready.

## What each part can see

- **The processor sees everything** through the [memory map](hw/memory.md): the cartridge, the work
  RAM, the video memory and OAM, and each part's registers. A read or a write of a register of the
  PPU, or an access to video memory or OAM, makes the PPU catch up first. A read of the APU makes
  the APU catch up.
- **The PPU** reads video memory, OAM and its registers. It writes STAT and LY, and raises the
  V-blank and STAT interrupts in IF.
- **The APU** sees DIV, through the 512 Hz event. In some cases, on the monochrome models and the Color up
  to revision E, the wave channel reads wave RAM at the address that the processor is using, as the
  console's bus does ([sound](hw/apu.md#the-wave-channel)).
- **The timer** raises its interrupt, and the serial port its own. The buttons raise the joypad
  interrupt when a selected button is pressed.
- **The cartridge** sees only the reads and writes in its addresses: the processor's, OAM DMA's and
  HDMA's. Its clock counts the console's cycles. The Pocket Camera counts them only while the
  processor is neither halted nor stopped.

## Who can hold up whom

| Who | Holds up | How |
|---|---|---|
| PPU | processor | while it searches OAM and draws (modes 2 and 3), the processor's reads of OAM give $FF and its writes are lost; while it draws (mode 3), the same for video memory, and on the Color for the palettes. On the monochrome models, some accesses to OAM then change OAM (the OAM bug) |
| OAM DMA | processor | the processor runs on, but a read on the bus that the DMA uses gets the DMA's byte, and OAM reads $FF. High RAM is always safe ([memory](hw/memory.md#oam-dma)) |
| OAM DMA | PPU | while it copies, the PPU's OAM search sees what the DMA is writing |
| HDMA | processor | each block of 16 bytes is copied inside the processor's step, which does nothing else until it is done. A general DMA copies every block at once |
| PPU | HDMA | the H-blank DMA copies one block each time the PPU enters H-blank, and waits while the processor is halted or stopped |
| processor | itself | HALT stops it until an interrupt is pending in IE and IF. The rest of the console runs on |
| processor | the console | STOP stops it until a selected button is pressed. DIV is cleared and does not count. On the monochrome models, the PPU stops too |
| speed switch | processor, then everything | STOP with KEY1's bit 0 set switches the speed. The processor then waits 131,080 of its cycles unless an interrupt is pending, and the rest of the console is frozen for a few cycles around the switch |

The numbers of cycles are SameBoy's. Most rest on test programs that run on the consoles. SameBoy's
comments, kept in the code, say where a time is not verified.

## How they talk

| Between | Where | More |
|---|---|---|
| processor and cartridge | ROM, the cartridge's RAM, and the mapper's registers, which are written in the ROM's addresses | [Cartridges](hw/cartridges.md) |
| processor and PPU | video memory and OAM (when the PPU lets it), LCDC, STAT, SCY, SCX, LY, LYC, WY, WX and the palettes, and the V-blank and STAT interrupts. Writes to some of them land part of the way through the M-cycle, as the PPU sees them on the console | [The picture](hw/ppu.md), [the processor](hw/cpu.md#writes-that-meet-the-ppu) |
| processor and APU | the sound registers and wave RAM, and on the Color PCM12 and PCM34, which show the channels' outputs | [Sound](hw/apu.md) |
| processor and timer | DIV, TIMA, TMA and TAC, and the timer interrupt | [Timer and serial port](hw/timer-and-serial.md) |
| processor and serial port | SB and SC, and the serial interrupt | [Timer and serial port](hw/timer-and-serial.md#the-serial-port) |
| processor and buttons | JOYP, and the joypad interrupt | [The buttons](hw/joypad.md) |
| processor and OAM DMA | a write to DMA starts it, and it uses the processor's buses | [Memory](hw/memory.md#oam-dma) |
| processor and HDMA | HDMA1 to HDMA5. The processor does the copy | [Memory](hw/memory.md#hdma) |
| PPU and HDMA | the start of H-blank lets one block go | [Memory](hw/memory.md#an-example-a-block-in-h-blank) |
| PPU and OAM DMA | OAM, which the DMA writes while the PPU reads it | [Memory](hw/memory.md#oam-dma) |
| timer and APU | DIV's bit 12 (bit 13 in double speed) clocks the APU's lengths, sweep and envelopes | [Sound](hw/apu.md#the-frame-sequencer) |
| timer and serial port | DIV's bit 7 (bit 2 on the fast clock) clocks the serial port | [Timer and serial port](hw/timer-and-serial.md#the-serial-port) |
| processor and boot program | the boot program is seen over the cartridge's first bytes until a write to $FF50 | [The boot programs](hw/boot.md) |
| processor and infrared | RP on the Color, and the HuC1's and HuC3's own infrared | [Timer and serial port](hw/timer-and-serial.md#infrared) |

## What runs late

Some work is left until something could see it. **Nothing is ever run too late:** whatever could
see a part makes it catch up first.

- **The PPU postpones two things,** as SameBoy does: the OAM search, and a line that it can draw at
  once. It does them when the line has gone far enough, or at once when the processor touches one of
  its registers, video memory or OAM. A line that could change while it is drawn is drawn dot by dot
  ([the picture](hw/ppu.md#a-line-drawn-at-once)).
- **The APU waits** until a sample is due or something reads it, as SameBoy's does. In gbemu it also
  waits while the wave channel plays, and catches up before anything can see it and at the end of
  each frame.
- **A halted processor,** and **a loop that only waits,** are passed in one go when nothing can
  happen in that time: each part says how long it can be left alone, and is then moved all at once.

[Performance](performance.md) says why each of these is exact, and how that was checked.

## Pictures, sound and saves

- **The picture** is 160 by 144 pixels, each a `u32` that is red, green, blue and 255 in
  little-endian order. The Color's colours go through the colour correction that the player chose,
  and the monochrome models' four shades through the chosen screen ([the picture](hw/ppu.md#colours)).
- **The sound** is stereo samples of 16 bits, at the rate that the front end sets. The app takes
  48,000 a second.
- **Battery saves** are bytes: the cartridge's RAM, and after it the clock, in the layout that
  SameBoy and other emulators read ([cartridges](hw/cartridges.md#battery-saves)).
- **Savestates** use forge's `forge-state` across 14 versioned, range-checked sections ending with
  an FNV-1a `SUM ` section ([Savestates](savestates.md)).

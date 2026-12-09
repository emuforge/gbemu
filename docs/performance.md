# Performance

gbemu does as little as it can for each frame, **and what it puts out is the same to the
last bit** as SameBoy's code, ported line by line, puts out. It is not a trade of accuracy
for speed. Each shortcut is taken only while nothing could see it, and otherwise the exact
code runs. A shortcut that changes a byte of memory, a dot, a sample or a field of a
savestate is a fault, however fast it is.

It is all safe Rust (`#![forbid(unsafe_code)]`). No shortcut knows any game, and none needs
a special kind of CPU or a setting.

## The idea

SameBoy keeps every part in step all the time: each memory access of the CPU advances the
timers, the sound, the picture, DMA and the rest by a few cycles. Most of those steps change
nothing that anything can see. **Each part says how long it can be left alone, and is then
moved in one go.** That time can be too early, which only costs time. It is never too late:
what a game does can make it earlier, and then it is found again.

## What is done

| What | Why the result is the same |
|---|---|
| **The sound waits while the wave channel plays.** SameBoy runs the APU at every step then; here the cycles wait until something can see the sound | One run of a+b cycles does what a run of a and one of b do while nothing renders in between: every count moves by the same total, and each sample's phase is linear in the cycles. Everything that sees the APU runs it first (its registers, wave RAM, PCM12/34, the DIV-APU events), and so do the end of a frame and STOP. While the channel is on but not playing, its reads take the CPU's address bus, so it still runs at every step |
| **A halt is passed in one go.** While the CPU is halted with no interrupt pending, the number of 4-cycle steps in which nothing can act is found, and each part is moved by all of them at once | Each part gives the last cycle before it could act: the picture's next state or line end, the timer's next DIV-APU edge, TIMA overflow and serial edge, the clock's next second, the sound's next run. Anything unusual (speed switch, an unsteady joypad, infrared, a WY check) gives 0 steps. The step that reaches the bound runs the exact way |
| **A loop that waits is passed in one go.** When the CPU comes back in its program with its registers, flags, IME and the data bus as they were, after no write and no interrupt, the passes that fit before the same bound run at once | The pass read only memory that only the CPU changes (ROM, work and high RAM), or registers of the picture whose values are checked again at the pass's end. Anything else, an interrupt that can be taken, the joypad's interrupt or the end of a frame in the pass, and it is not passed |
| **Each call is cheaper.** The picture's state machine is not entered when it would only sleep or wait at a batch point; DMA, infrared and the clock return before their call when they have nothing to do | The same fields are changed in the same way: the conditions are those under which SameBoy's functions return at once |
| **The sprite search is one tight loop** while no OAM DMA runs and OAM is open to the picture | Then a read of OAM is the byte, and only the CPU changes either condition. Sleeps, the order of read and sleep, and the step at index 37 are SameBoy's |
| **A line that is drawn at once draws each tile's row as one run,** with the palettes looked up once a line and a table that spreads each tile byte's bits | Nothing else runs during the call. A run stops where SameBoy's check for the window would act. The fetcher's fields are SameBoy's |
| **The noise channel's counter is stepped from edge to edge,** and silent clocks of its 15-bit LFSR are made several at once | The counter only adds 1 a step, so a sum gives it; the LFSR only acts where the watched bit flips, and those steps are taken in order. Up to 14 clocks of a 15-bit LFSR are a shift and bits from the bits as they were |
| **A settled DAC is not stepped** | A DAC that is fully charged and on, or fully discharged and off, stays so: SameBoy's step always overshoots and is clamped back to the same value |
| **Active CPU quiet stretches defer peripheral ticks.** Inside `run_frame`, consecutive 4n-cycle M-cycles touching only ROM, work RAM and high RAM accumulate until the quiet bound (including dot-by-dot mode 3 before the line can finish, and joypad-IE sync before `LCDC_PERIOD / 3`) or any peripheral access, and are then applied in one batch | Every deferred M-cycle stays before any interrupt, APU render, timer overflow or PPU mode change. Open-bus decay is tracked to the last `Bus::Main` step and applied on flush; any I/O, VRAM, OAM, MBC or conflict access flushes first, with an adaptive cooldown so tight I/O-polling loops do not thrash budget refills |
| **Direct opcode dispatch and inline ROM/WRAM/HRAM paths.** `cpu_run_burst` loops over quiet instructions using a `match` jump table and inline fast paths for plain ROM, work RAM, high RAM, `timers_run`, and steady-state IR sensing, splitting slow peripheral/conflict handlers out of line | Every fast path checks the exact guards under which the full path only indexes ROM, RAM or HRAM, or leaves IR counts clamped at 0 or `IR_WARMUP_MAX` with no input |

## How it is known to be the same

- `gbemu-dev verify` hashes each frame's memory, picture, sound and the fields that a
  savestate keeps, and forge's `tools/builds.py compare` compares two builds frame by frame.
  Every change was compared with the port before any of them, on ten games (Game Boy and
  Color, MBC1, MBC3 and MBC5, double speed), 3,000 frames each of buttons that look random,
  and on every Mooneye test program on both models (230 runs): the same in all.
- **Comparing games does not show all of it,** as games use little of the console. So each
  shortcut has a test that runs the exact code beside it, on random states of the hardware
  where it can (the picture with random OAM, VRAM, scroll and window; the sound with random
  notes, writes and DAC switches), or steps a hand-made program exactly and checks that
  nothing could be seen before the time that was found. Faults put in on purpose made these
  tests fail.
- The test programs (Mooneye, dmg-acid2, cgb-acid2) and SingleStepTests' 500,000 cases of
  the CPU pass as before.

## The result

Time of the core for a frame, CPU time, 3,000 frames of random buttons, on the same
computer, the port before the shortcuts against now (`builds.py times`):

| Game | Before | Now |
|---|---|---|
| Super Mario Land | 778 µs | 227 µs |
| Link's Awakening DX | 1,087 µs | 336 µs |
| Super Mario Bros. Deluxe | 1,189 µs | 364 µs |
| Pokémon Red | 773 µs | 271 µs |
| Tetris | 650 µs | 251 µs |
| Kirby's Dream Land | 750 µs | 323 µs |
| Link's Awakening | 780 µs | 337 µs |
| Wario Land | 599 µs | 285 µs |
| Pokémon Crystal | 645 µs | 339 µs |
| Wario Land 3 | 1,297 µs | 835 µs |

Over the ten games, a frame takes 0.40 of the time it took: the geometric mean of the ten ratios,
which go from 0.29 to 0.64. The ten frames' times together take 0.42 of theirs.

## What was tried and is not here

| What | What happened |
|---|---|
| Halted steps run one by one inside a single call of the CPU | about 3%: each step still moved every part. The gain came from moving each part once |
| A `match` in place of the table of memory reads | fewer instructions, more cycles |
| The display's state machine in a function of its own | more instructions: two prologues for each call that runs it |
| Turning the state machine's `match` into direct jumps (LLVM's jump threading) | no change |
| Skipping a whole render of the sound when nothing changed | not built: each render still moves the buffers, the counters of silence and the DMG's DAC delay; at most about 2% |
| Lines that a read of STAT or LY makes slow (Wario Land 3) drawn at once | the picture and the fetcher's fields differ; it would need an exact model of where the slow path ends |

On this core, counts of instructions do not predict time: check each change in cycles too.

## Looking for more

- **Wario Land 3** reads STAT and LY during mode 3 on about 106 lines a frame, which makes
  those lines go dot by dot (130 instructions a dot).
- The parts could act while a loop that waits only reads memory: the picture through its
  states, the sound between its runs, stopping only where an interrupt can be taken.
- What is left in most games is real work: drawing lines and making samples.

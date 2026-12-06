# Development

You need the Rust toolchain that `rust-toolchain.toml` names.

```
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; before every push
tools/check.sh clippy   # only one of its parts: format, clippy, tests, licenses or markdown
```

`tools/check.sh` also needs two tools:

```
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

**Play a build** at once, with a game of your own:

```
cargo build --release -p gbemu
target/release/gbemu GAME.zip
```

The port's conventions, which every module follows, are in `crates/gbemu-core/PORTING.md`: read it
before changing the core. Rustdoc is not published; `cargo doc -p gbemu-core --open` builds it.

## gbemu-dev

`gbemu-dev` runs the core without a window. It only reads games.

```
cargo build --release -p gbemu-dev
gbemu-dev run GAME --frames 3000            # a line of JSON: the CPU time of a frame, and a hash of memory
gbemu-dev run GAME --random 3000            # the same, with buttons that look random
gbemu-dev shot GAME --at 60,600 --out /tmp/g    # pictures after those frames, as /tmp/g-60.ppm ...
gbemu-dev verify GAME --random 3000 --out /tmp/a.bin   # hashes of each frame's memory, picture, sound and state
gbemu-dev core GAME --random 3000 --out /tmp/a.bin     # one hash of memory and state for each frame
```

- `--model dmg`, `mgb`, `cgb` or `agb` chooses the console. Without it, a game whose header says that
  it is for the Color runs on the Color's revision E, and others on the Game Boy.
- `--press F:BUTTONS` holds buttons (`a`, `b`, `start`, `select`, `up`, `down`, `left`, `right`,
  joined with `+`) for 10 frames from frame F. It can be given more than once.
- `--random N` runs N frames with buttons that look random and are the same each time: Start now and
  then for the first 900 frames, then any buttons.

**Two builds are compared frame by frame** with forge's `tools/builds.py`, which runs `gbemu-dev
verify` on a list of games in each and says where they first differ, and times them with `builds.py
times`. [Performance](performance.md) says how this was used.

## Test programs

Test programs that are not ours are not in the repository. **SingleStepTests' sm83 set** (MIT), the
processor's 500,000 cases, is found through `CHIP_TESTS`, the folder that has it as `sm83/v1`, as for
forge's chips. Without it, its test says that it did not run, and passes. Run it in release:

```
CHIP_TESTS=FOLDER cargo test --release -p gbemu-core -- --nocapture sm83
```

It prints how many cases there were, and how many differ in state, in cycles and in accesses.

**Mooneye Test Suite, dmg-acid2 and cgb-acid2** are run as games, and their pictures looked at:

```
gbemu-dev shot boot_regs-dmgABC.gb --model dmg --frames 180 --out /tmp/t
gbemu-dev shot cgb-acid2.gbc --model cgb --frames 180 --out /tmp/t
```

A Mooneye test shows "Test OK", or its registers with what it asserts; an acid2 test shows a face,
which is to be the same as the reference picture in its repository.

## The boot programs

gbemu's boot programs are Game Boy assembly, in `crates/gbemu-core/src/boot/`
([what they do](hw/boot.md)). `tools/boot.sh` assembles them with
[rgbds](https://github.com/gbdev/rgbds) into `dmg.bin` and `cgb.bin`, which are committed: building
gbemu does not need rgbds, but changing a program does. Run `tools/boot.sh` after each change, and
commit the `.bin` files with the source. The tests in `boot.rs` check their sizes and the hand-off.

The DMG's timing at the hand-off can be tried with other values without editing the source:
`rgbasm -D TIMING_LOOPS=… -D TIMING_PAD=… -D TIMING_PRE=…`, then the Mooneye boot tests.

## Watching the original

For what our boot programs cannot find from documents and tests, the console's own boot program can
be watched at its boundary ([the harness's rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)):

- **Only from a dump of your own console.** None of its bytes are in this repository, in a test or
  in anything that is published.
- **Only in the developer program,** behind its `firmware` feature, which is off by default and is
  in no build that is published or measured (`cargo build --release -p gbemu-dev --features
  firmware`). Nothing that a player, the lab or CI runs has it.
- **Only at the boundary:** what the console is like when the boot program hands over to the game at
  $0100 (the registers, the hardware, the palettes), and what it writes. Nothing inside it is traced,
  and it is never disassembled.
- **No result comes from it.** What it shows becomes our own source in `boot/`, with a record of
  what was seen and how to see it again; the compatibility database's results always come from our
  own boot programs.

The comparison is forge's `forge-firmware`, as in the other emulators.

## The lab

`gbemu-lab` runs games without a window, each in its own process, with forge's `forge-sweep`, as the
labs of the other stepped consoles do. It only reads games, and runs only those in its list.

Its commands are forge's: `sweep`, `summary`, `vouch`, `pack`, `identify`, `notes` and `steady`
(`target/release/gbemu-lab --help` says what each takes). The harness runs it the same way
(`./harness sweep gbemu`).

- **A title** is the SHA-1 of the whole ROM file, release 0. Game Boy and Game Boy Color games are
  one list, `apps/gbemu-lab/games.tsv`, of retail games. A Color game whose name is also a Game Boy
  game's gets an id that ends in `-gbc`.
- `tools/choose-games.py` makes `games.tsv` from what `identify` prints.
- **The model** is chosen as the app's Model setting does at Auto (`gbemu::auto_model`): the Color
  for a game whose header says that it is made for it, the Game Boy for the others.
- **Start is the console's own Start button,** which the lab's buttons press.

## The libretro core and packages

`apps/gbemu-libretro` is one line over the app's core, with forge's `forge-libretro`. A release
publishes it by itself as `gbemu-<build>-x86_64-linux-libretro.zip`, beside the packages. The Linux
packages are made by forge's `release/`, from `packaging/linux/`; the Android app's icon is in
`packaging/android/`.

## Comparing with the base

gbemu is compared with SameBoy 1.0.5, built as a library, as the harness's
[compare-with-base](https://github.com/emuforge/harness/blob/main/guides/playbooks/compare-with-base.md)
says. Both start from gbemu's own boot programs, with seed 0 and colour correction off, and get
`gbemu-dev`'s `--random` buttons. Their pictures are compared at chosen frames.

## Savestates

A savestate has to make a console go on exactly as the one that saved it. `gbemu-dev reload GAME`
saves states along a run, loads each into a console that has run on or into a new one, and compares
every frame after it (picture, sound, memory and the whole state) with the run that never stopped.
Over many games, forge's `tools/builds.py reload` runs it for each:

```
python3 FORGE/tools/builds.py reload target/release/gbemu-dev CASES.json --jobs 8
```

A damaged state must never make the core panic: a test loads states with each byte changed, on every
kind of cartridge and both kinds of console, and runs a frame of each that is taken.

## This documentation

It is the Markdown in `docs/`, and emuforge.org makes the pages. The harness says
[how it is written](https://github.com/emuforge/harness/blob/main/guides/documentation.md). A change to
how the parts run or talk changes [Architecture](architecture.md) and the page in `hw/` in the same
piece of work.

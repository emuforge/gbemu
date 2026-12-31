# Development

You need the Rust toolchain that `rust-toolchain.toml` names.

```
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; before every push
tools/check.sh clippy   # only one of its parts: format, clippy, tests, bins, licenses or markdown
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

The console runs a boot ROM before the game. gbemu has its own (`docs/hw/boot.md`), which is to
leave the console as Nintendo's does when it hands over to the game at `$0100`. With a dump of
**your own** console's boot ROM, the developer program runs it in place of ours and shows that
state, without showing its bytes
([the harness's rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)). It is the
`firmware` feature of `gbemu-dev`, off by default and in no build that is published (not the app,
the lab or CI). Results never come from it: what it shows goes into our boot programs as source,
with the record of what was seen.

```
cargo build --release -p gbemu-dev --features firmware
gbemu-dev handoff GAME --firmware DUMP        # the original's state at the hand-off, as JSON
gbemu-dev compare GAME --firmware DUMP        # the original's and ours, field by field
gbemu-dev compare GAME --firmware DUMP --hold down+b   # with buttons held during the boot
gbemu-dev shot GAME --firmware DUMP --from-handoff --frames 600   # pictures after the hand-off
gbemu-dev shot GAME --colours Grey --from-handoff --frames 600    # ours, with a player's choice
```

**What matters to the game:** `compare --follow N` puts our high memory (all of it, then
`$FF80-$FFEF` and `$FFF0-$FFFE` by themselves), work or video memory, or all of them, into the
original's state at the hand-off, and runs each beside the original's own for N frames without
buttons. It says the first frame after which the game has gone on otherwise: in memory (a byte
differs that was the same at the start), and in its picture. Bytes that differ from the start and
still do are those that the game has not read or written.

`--firmware` names the dump by its SHA-1, when it is one of the known good dumps
(`apps/gbemu-dev/src/firmware.rs`), and runs a dump of 2,304 bytes on the Color and one of 256 on the
Game Boy. `handoff` without `--firmware` shows ours, in every build.

What is shown is where the boot ROM meets the game and the hardware: the CPU's registers, the I/O
registers as the CPU reads them, the palette memory, the divider's counter, the screen's line and its
place in it, the sound's frame sequencer and channel volumes, wave memory, and the time. Of video,
object, work and high memory it shows only which parts were written or hold something, never what:
the original's logo and its own variables are its own. Nothing inside it is logged: no instruction,
no address that it runs at, and none of its reads of itself. `--writes PATH` keeps its writes to the
I/O registers with their time. Keep all of this, and pictures of its logo, outside the repository.

**Over many games:** `tools/compatibility.py cases FOLDER` lists the retail games of a folder of
zips, and forge's `tools/firmware.py run` runs `compare` on each, 8 at a time, into a folder outside
the repository:

```
python3 tools/compatibility.py cases "GAME BOY FOLDER" > /tmp/gb.json
python3 FORGE/tools/firmware.py run target/release/gbemu-dev /tmp/gb.json /tmp/fw-gb --firmware DUMP --jobs 8
grep -h '^differs' /tmp/fw-gb/*.txt | sed 's/: original.*//' | sort | uniq -c
```

**The Color's table** of colours and times (`crates/gbemu-core/src/boot/compatibility.inc`) is made
from such reports, of both folders, and the 12 colour sets a player can choose
(`crates/gbemu-core/src/choices.rs`) from runs with each set of buttons held during the boot, in two
games whose own colours differ:

```
python3 tools/compatibility.py cases "GAME BOY COLOR FOLDER" > /tmp/gbc.json
python3 tools/compatibility.py cases "GAME BOY FOLDER" --hold --game "Tetris (World) (Rev 1).zip" \
    --game "Bomberman GB (USA, Europe) (SGB Enhanced).zip" > /tmp/hold.json
# firmware.py run as above, into /tmp/fw-gbc and /tmp/fw-hold
python3 tools/compatibility.py make /tmp/fw-gb /tmp/fw-gbc --holds /tmp/fw-hold
tools/boot.sh
```

`make` says how well the observations fit the rule (`docs/hw/boot.md`) and fails when one does not.
`cgb.asm`'s `DIV_OFFSET`, `PPU_OFFSET` and `FRAMES` are found by comparing again after a change to
its timing: assemble other values with `rgbasm -D`.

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

## The libretro, `forge-c`, and WebAssembly cores

`apps/gbemu-libretro` dual-exports both the libretro API (`retro_*`) via `forge-libretro` and the
emuforge C API (`emuforge_*`) via `forge-c`, with embedded icon, controller layout/SVG assets,
and ROM header identification:

```sh
cargo build --release -p gbemu -p gbemu-libretro
target/release/gbemu --install-libretro DIR
```

`apps/gbemu-wasm` builds the zero-import WebAssembly core for `wasm32-unknown-unknown`:

```sh
cargo build --release --target wasm32-unknown-unknown -p gbemu-wasm
```

For full multi-platform release packaging (Linux x86-64/arm64 glibc and musl, universal macOS,
iOS arm64, Windows x86-64, Android arm64, and WebAssembly), see [Releasing](releasing.md).

## Comparing with the base

gbemu is compared with SameBoy 1.0.5, built as a library, as the harness's
[compare-with-base](https://github.com/emuforge/harness/blob/main/guides/playbooks/compare-with-base.md)
says. Both start from gbemu's own boot programs, with the same RAM at power on (SameBoy's random
numbers seeded with 0 before its first reset, as `GameBoy::new` does with seed 0) and colour
correction off, and get `gbemu-dev`'s `--random` buttons. Their pictures are compared at chosen
frames, and hashes of their memories after every frame.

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
[how it is written](https://github.com/emuforge/harness/blob/main/guides/documentation.md), and
`forge-docs check .` (part of `tools/check.sh`) checks it. Release notes live in
[Releases](releases.md) and are updated on `main` before tagging a stable release
([Releasing](releasing.md)). A change to how the parts run or talk changes
[Architecture](architecture.md) and the page in `hw/` in the same piece of work.

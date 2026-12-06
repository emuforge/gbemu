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

## This documentation

It is the Markdown in `docs/`, and emuforge.org makes the pages. The harness says
[how it is written](https://github.com/emuforge/harness/blob/main/guides/documentation.md).

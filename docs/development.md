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

For a console that runs a program of its own (a BIOS, a boot ROM, a chip's firmware): with a dump of
**your own** console, the developer program runs it in place of ours and compares each call with ours
where it meets the game, without showing its bytes
([the harness's rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)). It is the
`firmware` feature, off by default and in no build that is published:

```
cargo build --release -p gbemu-dev --features firmware
gbemu-dev compare GAME --firmware DUMP --frames 2400
```

Over many games, forge's `tools/firmware.py` ranks the routines by how many games ours changes.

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
[how it is written](https://github.com/emuforge/harness/blob/main/guides/documentation.md).

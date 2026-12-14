# How it was made

gbemu is a pure safe-Rust (`#![forbid(unsafe_code)]`) port of
[SameBoy](https://github.com/LIJI32/SameBoy) 1.0.5 (MIT, by Lior Halphon and its contributors),
combined with clean-room Game Boy and Game Boy Color boot programs written by us from public
documentation, hardware test suites, and boundary observations of a developer's own consoles' boot
ROMs. Because gbemu replaces the console's boot ROMs, this page records what the owner decided,
what agents built, how every part was verified, and what that verification can and cannot show.
See [Attribution](../ATTRIBUTION.md), [The boot programs](hw/boot.md), and the harness's
[firmware policy](https://github.com/emuforge/harness/blob/main/guides/firmware.md).

## What the person decided, and what agents did

| Decided by the owner | Done by agents |
|---|---|
| Port SameBoy 1.0.5 (`Core/`) to safe Rust under **MPL-2.0 AND MIT**, keeping SameBoy's MIT notice on ported files | Ported the SM83 CPU, memory map, OAM DMA/HDMA, PPU, APU, timing, joypad, MBCs, Pocket Camera, rumble, and PRNG line by line into `crates/gbemu-core` with `#![forbid(unsafe_code)]` |
| **Do not read or port SameBoy's boot ROMs (`BootROMs/`):** write our own boot programs in Game Boy assembly (`dmg.asm`, `cgb.asm`) from Pan Docs, Mooneye tests, and boundary hand-off observations | Wrote `crates/gbemu-core/src/boot/`, `tools/boot.sh`, `tools/compatibility.py`, and the developer-only `--features firmware` watcher in `gbemu-dev` (never built into CI, apps, or releases) |
| **Keep SameBoy's bit-exact output while optimizing frame cost:** every shortcut must match the unoptimized port to the bit across memory, picture, sound, and state | Implemented deferred wave-channel APU stepping, halt and wait-loop skipping, batched scanline rendering, active quiet M-cycle batching, and direct opcode dispatch ([Performance](performance.md)) |
| **Unify apps, savestates, and releases on `forge`:** standalone app (`forge-app`), dual-export libretro + `forge-c` (`apps/gbemu-libretro`), zero-import WebAssembly (`apps/gbemu-wasm`), and `forge-state` savestates | Built the 14-section `forge-state` serializer with exhaustive `UNSAVED` tracking and corruption tests, wired default-built extras (`lcd`, `palettes`, `rumble_plus`, `audio_interference`), and enabled multi-platform CI releases |
| Select retail Game Boy and Game Boy Color lists for `apps/gbemu-lab/games.tsv` | Built `tools/choose-games.py` and `apps/gbemu-lab` on `forge-sweep` for sweeps, playtesting, and determinism checks |

## How it was built, in order

1. **Line-by-line core port (`crates/gbemu-core`):** Ported SameBoy 1.0.5's `Core/` modules into
   safe Rust (`cpu.rs`, `memory.rs`, `display.rs`, `apu.rs`, `timing.rs`, `mbc.rs`, `joypad.rs`,
   `camera.rs`, `rumble.rs`, `random.rs`, `gb.rs`, `model.rs`), replacing host-dependent floating
   point with deterministic `libm` and replacing host clocks/PRNG with explicit seeded state.
2. **Clean-room boot programs (`crates/gbemu-core/src/boot/`):** Wrote `dmg.asm` (256 bytes) and
   `cgb.asm` (2,304 bytes) assembled via `rgbds`, matching the documented and observed post-boot
   register, I/O, divider, PPU, APU, and Game Boy Color monochrome-palette hand-off state without
   displaying Nintendo's logo or playing its startup chime, and without reading or disassembling
   any original boot ROM bytes.
3. **Versioned savestates (`crates/gbemu-core/src/state.rs`):** Built a 14-section portable
   `forge-state` format preserving SameBoy's section grouping while adding explicit little-endian
   encoding, bit-field range checks, `check_loaded` invariant validation, `SUM ` integrity hashing,
   and layout-pinning probe tests.
4. **Bit-exact performance pass:** Profiled hot paths and added lazy/batched execution layers
   (`WaitPass`, `ActiveBatch`, deferred APU wave ticks, fast OAM search, batched scanline runs,
   direct opcode dispatch), verifying every change against the baseline port frame by frame.
5. **Apps, extras, and multi-platform releases:** Wired `apps/gbemu` on `forge-app` (160x144
   handheld aspect, 6 selectable models, custom `.pal` files, wall-clock/emulated RTC, rewind,
   hardware and artificial rumble, LCD blending/dark filter, audio hum), dual-export
   `apps/gbemu-libretro` (`retro_*` + `emuforge_*` v0.2), zero-import `apps/gbemu-wasm`, and
   shared `forge` CI release workflows across Linux (glibc + musl), macOS, iOS, Windows, Android,
   and WebAssembly.

## Verification methods

- **CPU instruction verification:** All 500,000 cases of SingleStepTests' `sm83` test set pass in
  register state, cycle counts, and bus accesses (`CHIP_TESTS`).
- **Hardware test ROMs:** Mooneye Test Suite (`boot_regs`, `boot_hwio`, `boot_div`, and other CPU,
  timer, OAM DMA, PPU, and MBC tests) plus Matt Currie's `dmg-acid2` and `cgb-acid2` picture tests.
- **Differential verification against SameBoy 1.0.5:** Built SameBoy 1.0.5 as a reference library,
  booted both from gbemu's boot programs with identical seeded power-on RAM and inputs, and
  verified bit-identical frames and per-frame memory hashes (`Development`,
  [Comparing with the base](development.md#comparing-with-the-base)).
- **Optimization equivalence (`builds.py`):** Every performance change was verified frame by frame
  with `gbemu-dev verify` (memory, picture, sound, and savestate hashes) against the baseline
  port, alongside randomized PPU/APU side-by-side unit tests comparing fast and exact paths.
- **Boot hand-off boundary checking:** `gbemu-dev compare --firmware` (local developer feature,
  never shipped) checked every hand-off register, I/O register, palette entry, divider, PPU, and
  APU field against a developer's own consoles' boot ROMs without logging or reading boot ROM code
  or data ([The boot programs](hw/boot.md)).
- **Savestate and corruption testing:** `the_layout_of_each_section_is_recorded` pins all 14
  section shapes, corruption tests mutate bytes across 12 cartridge types and models, and
  `gbemu-dev reload` / `gbemu-lab steady` verify bit-exact continuation after mid-run loads.

## What this can and cannot show

- **Derived work, not written from scratch:** The hardware core is a port of SameBoy 1.0.5 (MIT)
  and carries SameBoy's license notice on every ported module ([Attribution](../ATTRIBUTION.md)).
  Only the boot programs, savestate format, front-end glue, and optimization layers are original to
  gbemu.
- **Boot ROM boundary limits:** Watching a console's boot ROM at its `$0100` hand-off confirms
  register, palette, and timing state for watched cartridge headers, but cannot rule out different
  behavior on unseen header combinations, and intentionally omits Nintendo's logo from VRAM and
  boot-ROM internal variables from HRAM (`$FF80-$FFEF`).
- **Not every mode is tested in CI:** CI has no commercial game ROMs and no original boot ROMs;
  external test suites (`CHIP_TESTS`), Mooneye/acid2 ROMs, SameBoy differential checks, and full
  library sweeps run locally.
- **Automated tests do not replace human playtesting:** Passing unit tests, test ROMs, or short
  sweeps does not prove that a game plays cleanly to its ending. Per-game results live exclusively
  in the [compatibility database](https://emuforge.org/emulators/gbemu/compatibility/).

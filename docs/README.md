# gbemu

gbemu is a Game Boy, Game Boy Pocket, and Game Boy Color emulator core written in pure safe Rust,
ported from SameBoy 1.0.5, part of [emuforge](https://emuforge.org).

These pages are built from the `docs/` folder of [the repository](https://github.com/emuforge/gbemu)
at `main`. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/gbemu/compatibility/), never in these pages.

## Ecosystem

gbemu runs standalone and across the broader [emuforge](https://emuforge.org) ecosystem:

- **[emuforge frontend](https://emuforge.org/frontend/):** one multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads SHA-256-verified `forge-c` cores on demand and shares
  battery saves and savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** self-hosted server for your own game library with
  in-browser play, server streaming, cross-device save sync, and pairing with the emuforge app.
- **[wasmemu](https://emuforge.org/web/):** embeddable WebAssembly player (`<emuforge-player>`,
  `wasmemu-pack`) serving gbemu's `stable` and `nightly` browser cores at `wasmemu.emuforge.org`.

## Using and building

- **[Using gbemu](using.md)**: running games, controls, menu settings, custom monochrome palettes,
  default-built extras, saves, and platform notes.
- **[Status](status.md)**: what console subsystems and apps are implemented, commandments
  remaining, and known gaps.
- **[Features](features.md)**: emuforge base features, Game Boy / Game Boy Color hardware coverage,
  and optional extras.
- **[Development](development.md)**: building, `tools/check.sh`, `gbemu-dev`, `gbemu-lab`, test
  suites, boot program assembly, and base comparison.
- **[Releasing](releasing.md)**: CI workflows, published artifacts for each platform, and local
  release builds.
- **[Releases](releases.md)**: release notes for versioned releases.

## Design

- **[Architecture](architecture.md)**: crates, apps, clocks, step/frame order, subsystem
  interactions, and lazy catch-up.
- **[Performance](performance.md)**: bit-exact optimizations over the baseline port, equivalence
  verification, and measured timings.
- **[Savestates](savestates.md)**: `forge-state` file wrapper, 14 ordered sections, range checks,
  `SUM ` integrity hashing, and layout-pinning tests.
- **[How it was made](how-it-was-made.md)**: owner decisions, agent work, boot program methodology,
  and verification caveats.

## Hardware and formats

- **[The hardware](hw/README.md)**: dedicated reference pages for [the processor](hw/cpu.md),
  [memory](hw/memory.md), [the picture](hw/ppu.md), [sound](hw/apu.md),
  [timer, serial port and infrared](hw/timer-and-serial.md), [the buttons](hw/joypad.md),
  [cartridges and game files](hw/cartridges.md), and [the boot programs](hw/boot.md).

gbemu is a derived work of SameBoy 1.0.5 (MIT) licensed under `MPL-2.0 AND MIT`
([COPYING](../COPYING)). Full credits are in [Attribution](../ATTRIBUTION.md). No game, original
boot ROM, or other console data is included.

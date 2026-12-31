# Releases

Release notes for versioned releases of gbemu. For per-game test results and screenshots, see the
[compatibility database](https://emuforge.org/emulators/gbemu/compatibility/).

## 0.1.2

Shared `forge` runtime upgrade bringing the standalone mini-frontend pause menu, cross-platform
savestate handling, Android performance hints, and `wasmemu` WebAssembly runtime integration.

- **Shared mini-frontend pause menu:** standalone builds on desktop and mobile now use `forge-app`'s
  in-game pause overlay with 16-language localization (matching OS locale automatically), DPI-aware
  landscape and portrait layouts, savestate slot cards with thumbnails, and mouse, keyboard,
  gamepad, and touch navigation.
- **Cross-platform savestates:** `forge-state` and `forge-app` now support section peek/skip and
  `EMUFORG` auto-unpack for seamless savestate sharing across standalone, `emuforge` frontend,
  `emuserver`, and `wasmemu`.
- **Android performance hints:** enables `forge-app`'s Android ADPF `APerformanceHint` frame-pacing
  hints.
- **WebAssembly and `wasmemu`:** integrates `forge`'s shared `emuforge-worker.mjs` runtime, 180 ms
  audio ring-buffer latency cap, `soundRate` reporting on every audio packet, `wasmemu-ui.wasm`
  overlay support, and automatic publishing to `wasmemu.emuforge.org`'s `stable` channel.
- **Developer CLI and docs:** `gbemu-dev --help` now exits cleanly with status 0, `tools/check.sh`
  runs the `bins` verification step, and documentation covers the full emuforge ecosystem
  (`emuforge` frontend, `emuserver`, and `wasmemu`).

## 0.1.1

The same emulation as 0.1.0, with the newer shared app and core interface from `forge`.

- **Smaller downloads:** the Linux programs, libraries and AppImages have no debug information. CI keeps
  it apart, for reading crash reports.
- **Every button has a default key,** also one that a gamepad does not have.
- **For front ends:** core interface 0.3. A page is told the exact shape of the picture, so a game in a
  browser looks as it does in the app.
- **The app** looks at gamepads less often while there is none, which uses less of the processor.

## 0.1.0 - Alpha baseline

**Alpha baseline release.** gbemu 0.1.0 is the first versioned baseline for Game Boy, Game Boy
Pocket, and Game Boy Color emulation in pure safe Rust (`#![forbid(unsafe_code)]` across the core),
ported from SameBoy 1.0.5 (MIT) under `MPL-2.0 AND MIT`, paired with gbemu's own clean-room boot
programs.

### Supported hardware and file formats

- **Models:** Game Boy (DMG-B), Game Boy Pocket (MGB), Game Boy Color (revisions 0 through E;
  default CGB-E), Game Boy Advance (AGB-A), and Game Boy Player (GBP-A), all selectable in the
  app's Model setting alongside `Auto`.
- **File formats:** `.gb`, `.gbc`, and `.sgb` cartridge images, uncompressed or inside `.zip`
  archives.
- **CPU, memory, and DMA:** Cycle-accurate SM83 processor (including HALT, STOP, double-speed
  switch, and HALT bug), full DMG/CGB memory map, OAM DMA, and HDMA with hardware conflicts.
- **Video and audio:** Dot-accurate PPU with pixel FIFOs, seven CGB color-correction profiles, DMG
  shade presets, and band-limited stereo APU (48 kHz) with selectable high-pass filtering.
- **Cartridges:** ROM-only, MBC1 (including multicarts), MBC2, MBC3/MBC30 (with RTC), MBC5 (with
  rumble motor), MBC7 (with EEPROM), MMM01, HuC1, HuC3, TPP1, and Pocket Camera, with
  SameBoy-compatible battery save files and optional host Wall Clock RTC sync.
- **Built-in boot programs:** Clean-room Game Boy and Game Boy Color boot programs assembled from
  `crates/gbemu-core/src/boot/` that hand off directly to `$0100` with hardware-matched registers,
  I/O state, and Game Boy Color palettes for monochrome games (plus all 12 manual button-combo
  color choices exposed as a menu setting).

### Published platforms and packaging

Matches `.github/workflows/ci.yml` and [Releasing](releasing.md):

- **Linux (`x86_64` and `aarch64`, both glibc 2.28+ and musl/Alpine):** standalone `.AppImage` and
  `.tar.gz`, `gbemu-lab`, and dual-export libretro + `forge-c` core zips.
- **macOS (universal `arm64` + `x86_64`):** `gbemu.app` bundle and dual-export libretro + `forge-c`
  core zip.
- **iOS (`arm64`):** unsigned/ad-hoc `.ipa` for sideloading and `forge-c` / libretro core framework.
- **Windows (`x86_64`):** portable `.zip` with static MSVC CRT (`gbemu.exe` and
  `gbemu_libretro.dll`) plus standalone libretro core zip.
- **Android (`arm64`):** signed `.apk` and dual-export libretro + `forge-c` core zip.
- **WebAssembly (`wasm32`):** zero-import `gbemu.wasm` module with JS/TS bindings and native `.zip`
  / bare ROM loading.

### Core and app features

- Shared `forge-app` standalone overlay menu (160x144 handheld aspect by default), ten savestate
  slots with thumbnails, rewind, fast forward, hardware gamepad rumble, screenshots, customizable
  controls, `--control` socket, and `--core` mode.
- Versioned 14-section `forge-state` savestates with strict range validation, FNV-1a integrity
  sealing (`SUM `), and exposed work RAM (`system_ram`) for front-end tools.
- Dual-export `apps/gbemu-libretro` library exporting both `retro_*` and `emuforge_*` (v0.2) with
  embedded icon, controller layout/SVG assets, and ROM header identification.
- Default-built optional extras (zero cost when Off / default): extra DMG shade presets plus custom
  `.pal` files from `palettes/`, LCD frame blending and dark filter (`forge-extra-lcd`),
  deterministic LCD audio interference hum, and audio-driven artificial rumble for non-rumble
  cartridges.
- Bit-exact performance optimizations: deferred quiet M-cycle batching, direct opcode dispatch,
  halt and wait-loop skipping, batched scanline rendering, and deferred wave-channel APU stepping
  ([Performance](performance.md)).

### Known limitations

- Link cable, Game Boy Printer, two-console infrared, Super Game Boy borders/colors, MBC6 flash
  cartridges, and Bandai TAMA5 cartridges are not implemented.
- Front-end input hooks for Pocket Camera images (sensor reads noise) and MBC7 accelerometer tilt
  (sensor reads level) are not wired yet.
- Built-in boot programs intentionally leave Nintendo's logo out of VRAM and boot-ROM internal
  variables out of HRAM (`$FF80-$FFEF`), which can affect games that read uninitialized boot-ROM
  leftovers ([The boot programs](hw/boot.md)).
- The PPU's rare odd mode after a mid-screen switch to normal speed is not emulated (matching
  SameBoy 1.0.5).

### Documentation

- [Using gbemu](using.md)
- [Status](status.md)
- [Features](features.md)
- [Architecture](architecture.md)
- [Savestates](savestates.md)
- [How it was made](how-it-was-made.md)
- [Releasing](releasing.md)
- [Attribution](../ATTRIBUTION.md)
- [Compatibility database](https://emuforge.org/emulators/gbemu/compatibility/)

## 0.0.1

Initial pre-alpha milestone tagging `forge-c` v0.2 C API dual-export and Game Boy controller layout
assets in `apps/gbemu-libretro`, along with expanded model/RTC/high-pass settings, default-built
LCD/palette/hum/rumble extras, active quiet-cycle batching optimizations, WebAssembly core support,
and multi-platform CI releases.

# Status

What works today, and what does not, by part of the console and by app. [Roadmap](../ROADMAP.md)
says what comes next. What individual games do belongs in the
[compatibility database](https://emuforge.org/emulators/gbemu/compatibility/), never here.

## The console

| Part | State |
|---|---|
| Processor | SameBoy's SM83, access by access, with HALT, STOP, double-speed switch, and the HALT bug. Passes SingleStepTests' 500,000 cases ([the processor](hw/cpu.md)) |
| Memory | Full DMG/CGB memory map, both speeds, CGB RAM/VRAM banks, OAM DMA and HDMA with hardware conflicts, and model-specific power-on RAM patterns ([memory](hw/memory.md)) |
| Picture | SameBoy's PPU, dot by dot with pixel FIFOs and batched fast-path scanlines, DMG shade presets (plus custom `.pal` files), and seven CGB color-correction profiles. Passes dmg-acid2 and cgb-acid2 ([the picture](hw/ppu.md)) |
| Sound | SameBoy's band-limited stereo APU (48 kHz) with model-specific glitches and selectable high-pass filter (`Accurate`, `Remove DC`, `Off`; [sound](hw/apu.md)) |
| Timer, serial port, infrared | Implemented, with no link cable or second console attached ([timer, serial port and infrared](hw/timer-and-serial.md)) |
| Buttons | Joypad matrix, delays, and bounce emulation ([the buttons](hw/joypad.md)) |
| Cartridges | ROM-only, MBC1 (including multicarts), MBC2, MBC3 and MBC30 (with RTC), MBC5 (with rumble motor), MBC7 (with EEPROM), MMM01, HuC1, HuC3, TPP1, and Pocket Camera; SameBoy-compatible battery saves and optional host Wall Clock RTC sync ([cartridges](hw/cartridges.md)) |
| Boot programs | Built-in clean-room DMG and CGB boot programs matching documented and observed `$0100` hand-off state and Color monochrome palettes (plus all 12 manual palette choices). Passes Mooneye hand-off tests ([the boot programs](hw/boot.md)) |
| Models | Core implements DMG-B, MGB, CGB revisions 0 through E, AGB-A, and GBP-A; app offers Auto, Game Boy (DMG-B), Game Boy Color (CGB-E), Game Boy Pocket (MGB), Game Boy Advance (AGB-A), and Game Boy Player (GBP-A) |
| Savestates | Full console state across 14 versioned, range-checked `forge-state` sections with `SUM ` integrity hashing ([Savestates](savestates.md)) |

## The app

| App | Crate | State |
|---|---|---|
| Standalone app | `apps/gbemu` | Implemented on `forge-app`: Linux (x86-64/arm64, glibc/musl), macOS (universal), iOS (arm64), Windows (x86-64), Android (arm64); overlay menu (160x144 handheld default), 10 savestate slots, rewind, fast forward, hardware rumble, `--control`, `--core`, and default-built extras ([Using gbemu](using.md)) |
| Libretro and `forge-c` core | `apps/gbemu-libretro` | Implemented: single `cdylib` dual-exporting libretro (`retro_*`) and emuforge C API (`emuforge_*`) with embedded icon, controller layout/SVG assets, and ROM header identification |
| WebAssembly core | `apps/gbemu-wasm` | Implemented on `forge-wasm`: zero-import `wasm32` module with JS/TS bindings, `wasmemu` channel publishing, and native `.zip` / `.gb` / `.gbc` / `.sgb` loading |
| Developer CLI | `apps/gbemu-dev` | Implemented: headless `run`, `shot`, `verify`, `core`, `reload`, and `handoff` commands (plus developer-only `--features firmware` boundary comparison, never shipped in CI or releases) |
| Compatibility lab | `apps/gbemu-lab` | Implemented on `forge-sweep`: unattended sweeps, playtesting sessions (`play`), determinism/savestate checks (`steady`), and result packing |

## Commandments not kept yet

Against [emuforge's ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md):

| | Missing |
|---|---|
| 2. One binary | Standalone binaries and `apps/gbemu-libretro` dynamic libraries are packaged separately by forge's release scripts rather than as one single-file binary on every platform |
| 4. Controls | Full human gamepad playtest across remapped bindings and rumble cartridges is still ongoing |
| 7. Determinism | Determinism is enforced by design (no host clock in core, seeded RNG, `libm`) and checked with `gbemu-lab steady`, not yet as an automated CI gate |
| 8. A standard build and speed | No automated CI speed benchmark gate yet, and whole-app CPU usage in use has not been measured ([Performance](performance.md)) |
| 9. Tested in every mode | CI has no commercial game ROMs or external test suites (`CHIP_TESTS`), so base comparisons against SameBoy 1.0.5, Mooneye/acid2 ROMs, `--core`, and libretro front-end checks run locally rather than in CI |

## Known gaps

- **Unimplemented peripherals and add-ons:** link cable (two-console multiplayer), Game Boy
  Printer, two-console infrared communication, and Super Game Boy borders and palettes.
- **Unwired front-end sensors:** Pocket Camera input image (sensor currently reads deterministic
  noise) and MBC7 accelerometer tilt input (sensor currently reads level).
- **Boot program intentional differences:** at `$0100`, our boot programs leave VRAM empty (no
  Nintendo logo) and leave HRAM (`$FF80-$FFEF`) uninitialized instead of holding Nintendo boot-ROM
  internal variables; games that read uninitialized VRAM or HRAM before writing them may behave
  differently ([the boot programs](hw/boot.md)). The Game Boy Pocket, CGB rev 0, and GBA boot ROMs
  were not separately watched and use our DMG/CGB boot programs.
- **PPU odd mode:** the rare PPU odd mode after a mid-frame switch to normal speed is not emulated
  (matching SameBoy 1.0.5).
- **Unsupported cartridge mappers:** Bandai TAMA5 and MBC6 (flash) cartridges are not supported.

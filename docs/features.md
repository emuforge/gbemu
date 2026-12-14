# Features

gbemu implements the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base) shared by
emuforge emulators alongside Game Boy, Game Boy Pocket, and Game Boy Color hardware emulation.
**State** is *done*, *started*, *planned*, *to be surveyed*, or *not for this console* with the
reason.

## The base

| Feature | State |
|---|---|
| Standalone app, `--control`, `--core`, `forge-c` C API (v0.2), libretro core, and WebAssembly core | done: standalone (`apps/gbemu`), dual-export libretro + `forge-c` (`apps/gbemu-libretro`), and zero-import Wasm (`apps/gbemu-wasm`) are published on CI releases ([Releasing](releasing.md)) |
| Open games from file picker or command line | done: `.gb`, `.gbc`, `.sgb`, or `.zip` archives |
| Shared `forge-app` menu overlay: pause, savestates, controls, settings, reset, quit | done (Reset powers the console off and on) |
| Window, fullscreen, 160x144 handheld aspect ratio, integer scaling, VSync, FPS display, screenshots | done |
| Audio output and volume control (48 kHz stereo) | done |
| Gamepad (hot-plugged, with rumble) and keyboard input | done: single-player handheld controller |
| Standard emuforge button mapping, customizable in menu | done ([Using gbemu](using.md#controls)) |
| Console saves (battery-backed cartridge RAM and RTC footer) | done: SameBoy-compatible layout ([cartridges](hw/cartridges.md#battery-saves)) |
| Ten savestate slots per game with thumbnails, `--state` boot, and exposed work RAM | done: 14-section versioned `forge-state` format ([Savestates](savestates.md)) |
| Settings persisted between runs and applied live where hardware allows | done: display, color, audio, RTC, and extras apply live; Model applies on reset ([Using gbemu](using.md#settings)) |
| Rewind and fast forward | done |
| Rumble with menu toggle | done: hardware rumble cartridges (MBC5, TPP1) drive gamepad rumble directly |
| 3D picture options (render scale, antialiasing, anisotropic filtering) | not for this console: 2D PPU |
| Widescreen setting | not for this console: 160x144 handheld LCD |
| Disc speed | not for this console: cartridge handheld |
| CPU backend choice | not for this console: single cycle-accurate SM83 implementation |
| Host performance-profile hold | not for this console: low CPU usage ([Performance](performance.md)) |

## The console's hardware

| Hardware | State |
|---|---|
| File formats: `.gb`, `.gbc`, `.sgb`, and `.zip` archives | done |
| Regions | not for this console: Game Boy hardware is region-free |
| Game Boy (DMG-B), Game Boy Pocket (MGB), Game Boy Color (CGB-E and revisions 0..E), Game Boy Advance (AGB-A), Game Boy Player (GBP-A) | done: all six selectable in the app's Model setting alongside `Auto` |
| Built-in clean-room DMG and CGB boot programs | done ([the boot programs](hw/boot.md)) |
| Color palettes for monochrome games on CGB (Auto + 12 manual button-combo choices) | done ([the boot programs](hw/boot.md#the-players-choice)) |
| DMG shade presets and seven CGB color-correction profiles | done ([the picture](hw/ppu.md#colours)) |
| Audio high-pass filter (`Accurate`, `Remove DC`, `Off`) | done |
| Cartridges: ROM-only, MBC1 (+ multicarts), MBC2, MBC3/MBC30, MBC5 (+ rumble), MMM01, HuC1, HuC3, TPP1 | done ([cartridges](hw/cartridges.md)) |
| Cartridge real-time clocks (MBC3, HuC3, TPP1) | done: supports both host Wall Clock sync (native) and emulated crystal time |
| MBC7 EEPROM and tilt sensor | started: EEPROM is done; tilt sensor reads level until front-end tilt input is wired |
| Pocket Camera | started: hardware registers emulated; sensor reads deterministic noise until camera input is wired |
| Bandai TAMA5 and MBC6 (flash) | to be surveyed |
| Link cable (two consoles), Game Boy Printer, two-console infrared | planned |
| Super Game Boy (borders and SGB palettes) | to be surveyed: SameBoy's SGB support was not ported |

## Extras

[Extras](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras) are optional
features outside the core hardware rules that plug in at the app layer (`apps/gbemu/Cargo.toml`).
All extras below are built by default and do zero extra work when set to `Off` / default:

| Extra | Feature flag | State |
|---|---|---|
| Extra DMG shade presets (`Amber`, `Crimson`, `Ice Blue`) and custom `.pal` files from `palettes/` | `palettes` | done |
| LCD frame blending (`Simple (50:50)`, `Smart`, `LCD Ghosting`) and dark filter (`10%` to `50%`, `forge-extra-lcd`) | `lcd` | done |
| Audio Interference Hum (deterministic 59.7 Hz LCD scan-hum and 9.2 kHz HBlank pulse) | `audio_interference` | done |
| Artificial Rumble (`Light`, `Medium`, `Strong` low-frequency audio-driven haptic rumble for non-rumble cartridges) | `rumble_plus` | done |
| Custom shaders, cheats, HD texture packs | none | planned |

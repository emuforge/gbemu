# Using gbemu

How to run games, configure controls and settings, manage battery saves and savestates, and use
gbemu across supported platforms.

## Starting a game

gbemu opens Game Boy, Game Boy Pocket, and Game Boy Color cartridges in `.gb`, `.gbc`, or `.sgb`
format, either uncompressed or inside a `.zip` archive.

- **Graphical picker:** start `gbemu` with no arguments (from your desktop menu, Finder/Dock on
  macOS, or the app icon on Android/iOS) to open a file picker.
- **Command line:**

```sh
gbemu path/to/game.gb [options]
gbemu path/to/game.gbc [options]
gbemu path/to/game.zip [options]
```

When **Model** is set to `Auto`, cartridges whose header at `$0143` sets bit 7 run on the Game Boy
Color (revision E), and all others run on the monochrome Game Boy (DMG-B).

Common command-line options (shared across `forge-app` emulators):

| Option | Effect |
|---|---|
| `--data-dir DIR` | Override the data folder (saves, states, settings, palettes, screenshots) |
| `--fullscreen` | Start in fullscreen and save the setting |
| `--volume N` | Set output volume (`0` to `100`) for this run |
| `--state N\|FILE` | Start directly from savestate slot `0`..`9` or a `.state` file |
| `--log LEVEL` | Log verbosity: `off`, `error`, `warn`, `info` (default), `debug`, `trace` |
| `--frames N` | Exit after `N` frames (for automated runs) |
| `--screenshot-at N` | Save a screenshot at frame `N` |
| `--screenshot-dir DIR` | Directory for screenshots (default: `screenshots/` in the data folder) |
| `--control[=PATH]` | Open a local Unix control socket alongside the window |
| `--core` | Run headless-menu mode driven by JSON over stdin/stdout for a front end |
| `--install-desktop` | Install the Linux desktop entry and icon in `~/.local/share` |
| `--install-libretro DIR` | Copy the libretro core library and `.info` file into `DIR` |
| `--version`, `--help` | Print build version/commit or command-line help |

## Controls

gbemu is a single-player handheld emulator supporting USB/Bluetooth gamepads (with rumble,
hot-plugged through `gilrs`) and the keyboard. Every binding can be customized from the menu's
**Controls** page and is saved to `controls.txt`.

### Emulator hotkeys

| Key / Input | Action |
|---|---|
| `F1`, `Escape`, or gamepad Guide button | Open or close the menu (pauses the game) |
| `F2` / `F4` | Save / load state in the current slot |
| `F6` / `F7` | Previous / next savestate slot (`0` to `9`) |
| `Tab` (hold) | Fast forward |
| `Backspace` / configured Rewind key | Rewind (shared `forge-app` rewind) |
| `F11`, `Alt+Enter`, or double-click | Toggle fullscreen |
| `F12` | Save a JPEG screenshot |

Because the Game Boy has no hardware reset button, **Reset game** in the menu powers the console
off and back on.

### Default controller mapping

| Gamepad (by position) | Keyboard | Game Boy |
|---|---|---|
| D-pad or left stick | Arrow keys or `W A S D` | Directional pad |
| East | `X` | A |
| South | `Z` | B |
| Start | `Enter` | Start |
| Select | `Backspace` | Select |

Cartridges with a physical rumble motor (MBC5 with rumble, TPP1) drive gamepad rumble whenever
**Rumble** is enabled in the shared menu settings.

## Settings

Press `F1`, `Escape`, or the gamepad Guide button in standalone mode to open the shared
`forge-app` mini-frontend pause menu. It supports gamepad, keyboard, mouse, and touch navigation
across 16 languages (matching the OS locale automatically), with DPI-aware landscape and portrait
layouts, ten savestate slot cards with thumbnails, and categorized display, audio, core, controls,
and touch settings.

The menu contains shared `forge-app` settings (Fullscreen, Aspect, Integer Scale, VSync, Show FPS,
Volume, Rumble) plus the Game Boy settings below (defined in `apps/gbemu/src/lib.rs`). Because the
Game Boy is a handheld, **Aspect** defaults to the screen's own 160x144 (10:9) pixel shape.

### Console and display settings

| Setting | Values (default first) | Applies |
|---|---|---|
| Model | Auto, Game Boy, Game Boy Color, Game Boy Pocket (MGB), Game Boy Advance (AGB), Game Boy Player | On reset |
| Game Boy screen | Olive green, Greyscale, Game Boy Pocket, Game Boy Light, Amber, Crimson, Ice Blue, plus custom `.pal` files in `palettes/` | Immediately |
| Color screen | Modern, balanced; Modern, more contrast; Modern, accurate; As the game wrote it; The console's curves; Less contrast; Low contrast | Immediately |
| Game Boy games on the Color | Auto, by the game; Brown; Red; Dark brown; Blue; Dark blue; Grey; Pastel; Yellow and red; Yellow and brown; Green and orange; Green and blue; Inverted | Immediately |
| Audio High-Pass Filter | Accurate, Remove DC, Off | Immediately |
| Real-Time Clock | Wall Clock, Emulated | Immediately |

Custom monochrome palettes can be added as `.pal` files inside the `palettes/` folder of the data
directory (12-byte or 15-byte binary RGB, or 4 or 5 `#RRGGBB` hex lines from darkest to lightest,
with an optional 5th LCD-off color).

When **Real-Time Clock** is set to `Wall Clock` on native platforms, cartridge RTCs (MBC3, HuC3,
TPP1) synchronize with the host Unix clock at boot, on battery load, and every 60 frames. Choose
`Emulated` to advance the cartridge clock strictly from emulated crystal cycles.

### Default-built extras

These optional extras are built into the standard app and core (`apps/gbemu/Cargo.toml`) and do no
extra work when set to `Off` / built-in default:

| Setting | Values (default first) | Applies |
|---|---|---|
| Frame Blending | Off, Simple (50:50), Smart, LCD Ghosting | Immediately |
| Dark Filter | Off, `10%`, `20%`, `30%`, `40%`, `50%` | Immediately |
| Audio Interference Hum | Off, On (deterministic 59.7 Hz LCD scan-hum and 9.2 kHz HBlank pulse) | Immediately |
| Artificial Rumble | Off, Light, Medium, Strong (audio-driven haptic rumble for non-rumble cartridges when Rumble is enabled) | Immediately |

The extra DMG shade presets (`Amber`, `Crimson`, `Ice Blue`) and custom `.pal` file support are
also provided by the default-built `palettes` extra.

## Data directory, saves, and savestates

Default location: `$XDG_DATA_HOME/gbemu` (or `~/.local/share/gbemu`) on Linux, standard app data
paths on macOS/Windows, and app-private storage on Android/iOS.

| Path | Contents |
|---|---|
| `settings.txt`, `controls.txt` | Saved menu settings and controller bindings (`name = value`) |
| `palettes/` | Optional user `.pal` monochrome palette files |
| `saves/<game id>.sav` | Battery-backed cartridge RAM and RTC footer (SameBoy-compatible layout) |
| `screenshots/` | Screenshots captured with `F12` |
| `states/<game id>/` | Ten savestate slots (`slotN.state` and `slotN.bmp` thumbnails) |

See [Savestates](savestates.md) for the exact savestate format and compatibility guarantees.

## Platform notes and the emuforge ecosystem

- **Linux (x86-64 and arm64, glibc and musl):** Published as `.AppImage` and `.tar.gz` archives
  plus standalone libretro/C core zips. Wayland, X11, and audio backends are loaded at run time.
- **macOS (universal arm64 + x86-64):** Unpack `gbemu.app` from the `.zip`. Pre-releases are
  ad-hoc signed; allow the app once in System Settings > Privacy & Security or remove the
  quarantine attribute (`xattr -dr com.apple.quarantine /Applications/gbemu.app`).
- **Windows (x86-64):** Portable `.zip` with static MSVC CRT (`gbemu.exe` and `gbemu_libretro.dll`).
- **Android (arm64):** Install the `.apk`. Picked files are opened through Android's document
  provider.
- **iOS (arm64):** Published as an unsigned/ad-hoc `.ipa` for sideloading and an iOS core
  framework archive (`-arm64-ios-core.zip`).
- **WebAssembly (`wasm32`) and [wasmemu](https://emuforge.org/web/):** Zero-import `gbemu.wasm`
  module paired with `forge`'s shared `emuforge-worker.mjs` runtime and `wasmemu-ui.wasm`
  in-game overlay, capable of loading `.gb`, `.gbc`, `.sgb`, and `.zip` files directly in a
  browser. Published automatically to the `stable` and `nightly` channels at `wasmemu.emuforge.org`
  for embedding with `<emuforge-player>` or bundling with `wasmemu-pack`.
- **[emuforge frontend](https://emuforge.org/frontend/):** Multi-system desktop and mobile app
  that fetches gbemu's SHA-256-verified `forge-c` core on demand and shares battery saves and
  savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** Self-hosted library server that plays your games
  in any browser via WebAssembly or streams them from the server, pairs with the emuforge app for
  native playback, and syncs saves and savestates across devices.
- **Libretro and `forge-c` front ends:** `apps/gbemu-libretro` dual-exports both the libretro API
  (`retro_*`) and the emuforge C API (`emuforge_*` with embedded icon, controller layout/SVG,
  and ROM header identification). Use the platform `-libretro.zip` archive or run
  `gbemu --install-libretro DIR`.
